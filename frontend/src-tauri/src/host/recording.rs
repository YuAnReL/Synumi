//! Explicit microphone capture. Only the requesting window may finish the take.
use base64::{engine::general_purpose::STANDARD, Engine};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, SampleFormat, SizedSample,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use synumi_refinement::modules::workflow::MAX_SAMPLE_MEDIA;

const UNAVAILABLE: &str = "recordingUnavailable";
const STALE: &str = "recordingExpired";
const HEADER: usize = 44;
const MAX_SECONDS: usize = 120;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Start,
    Status { id: String },
    Stop { id: String },
    Cancel { id: String },
}

#[derive(Default)]
pub(super) struct Recorder(Mutex<Option<Take>>);

struct Take {
    owner: String,
    id: String,
    audio: Arc<Mutex<Buffer>>,
    // Disconnecting wakes the worker even if the device supplies no samples.
    _lifetime: mpsc::Sender<()>,
}

#[derive(Default)]
struct Buffer {
    rate: u32,
    limit: usize,
    bytes: Vec<u8>,
    done: bool,
    error: Option<&'static str>,
}

impl Buffer {
    fn configure(&mut self, rate: u32) -> Result<(), &'static str> {
        if !(8000..=384000).contains(&rate) {
            return Err(UNAVAILABLE);
        }
        self.rate = rate;
        self.limit = (MAX_SECONDS * rate as usize).min((MAX_SAMPLE_MEDIA - HEADER) / 2);
        self.bytes = Vec::with_capacity(HEADER + self.limit * 2);
        self.bytes.resize(HEADER, 0);
        Ok(())
    }

    fn frames(&self) -> usize {
        self.bytes.len().saturating_sub(HEADER) / 2
    }

    fn push<T: SizedSample>(&mut self, samples: &[T], channels: usize)
    where
        f32: FromSample<T>,
    {
        if self.done || self.error.is_some() {
            return;
        }
        for frame in samples.chunks_exact(channels) {
            let mono = frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32;
            let sample = (mono.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            self.bytes.extend_from_slice(&sample.to_le_bytes());
            if self.frames() == self.limit {
                self.done = true;
                break;
            }
        }
    }

    fn status(&self) -> Value {
        let rate = self.rate.max(1) as usize;
        json!({"elapsed_ms":self.frames()*1000/rate, "limit_ms":self.limit*1000/rate,
               "ready":self.frames()>0, "done":self.done})
    }

    fn finish(&mut self) -> Result<Vec<u8>, &'static str> {
        self.done = true;
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.frames() == 0 {
            return Err("recordingEmpty");
        }
        let mut bytes = std::mem::take(&mut self.bytes);
        let size = (bytes.len() - HEADER) as u32;
        // PCM16 mono at the device rate, in the same WAV format as uploaded audio.
        bytes[..HEADER]
            .copy_from_slice(b"RIFF....WAVEfmt \x10\0\0\0\x01\0\x01\0........\x02\0\x10\0data....");
        bytes[4..8].copy_from_slice(&(size + 36).to_le_bytes());
        bytes[24..28].copy_from_slice(&self.rate.to_le_bytes());
        bytes[28..32].copy_from_slice(&(self.rate * 2).to_le_bytes());
        bytes[40..44].copy_from_slice(&size.to_le_bytes());
        Ok(bytes)
    }
}

impl Recorder {
    pub(super) fn active(&self, owner: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|take| take.owner == owner)
    }

    pub(super) fn close(&self, owner: &str) {
        let mut slot = self.0.lock().unwrap();
        if slot.as_ref().is_some_and(|take| take.owner == owner) {
            slot.take();
        }
    }

    pub(super) fn action(
        &self,
        owner: &str,
        command: Command,
    ) -> Result<(Value, Option<Vec<u8>>), &'static str> {
        let mut slot = self.0.lock().unwrap();
        let id = match &command {
            Command::Start => {
                if slot.is_some() {
                    return Err("recordingBusy");
                }
                let (lifetime, closed) = mpsc::channel();
                let audio = Arc::new(Mutex::new(Buffer::default()));
                let worker = audio.clone();
                std::thread::Builder::new()
                    .name("synumi-mic".into())
                    .spawn(move || {
                        if let Err(error) = capture(worker.clone(), closed) {
                            worker.lock().unwrap().error = Some(error);
                        }
                    })
                    .map_err(|_| UNAVAILABLE)?;
                let id = uuid::Uuid::new_v4().to_string();
                *slot = Some(Take {
                    owner: owner.to_owned(),
                    id: id.clone(),
                    audio,
                    _lifetime: lifetime,
                });
                return Ok((json!({"id":id}), None));
            }
            Command::Status { id } | Command::Stop { id } | Command::Cancel { id } => id,
        };
        let take = slot
            .as_ref()
            .filter(|take| take.owner == owner && take.id == *id)
            .ok_or(STALE)?;
        if matches!(command, Command::Status { .. }) {
            let audio = take.audio.lock().unwrap();
            if let Some(error) = audio.error {
                drop(audio);
                slot.take();
                return Err(error);
            }
            return Ok((audio.status(), None));
        }
        let take = slot.take().ok_or(STALE)?;
        drop(slot);
        if matches!(command, Command::Cancel { .. }) {
            return Ok((Value::Null, None));
        }
        let (mut info, bytes) = {
            let mut audio = take.audio.lock().unwrap();
            (audio.status(), audio.finish()?)
        };
        drop(take);
        info["audio"] = Value::String(STANDARD.encode(&bytes));
        Ok((info, Some(bytes)))
    }
}

fn capture(audio: Arc<Mutex<Buffer>>, closed: mpsc::Receiver<()>) -> Result<(), &'static str> {
    let cancelled = |wait| {
        !matches!(
            closed.recv_timeout(wait),
            Err(mpsc::RecvTimeoutError::Timeout)
        )
    };
    #[cfg(target_os = "macos")]
    {
        let mut request = true;
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if cancelled(Duration::ZERO) {
                return Ok(());
            }
            match crate::platform_input::system::microphone_permission(request) {
                Some(true) => break,
                Some(false) => return Err("recordingPermission"),
                None if Instant::now() >= deadline => return Err("recordingPermission"),
                None => request = false,
            }
            if cancelled(Duration::from_millis(100)) {
                return Ok(());
            }
        }
    }
    if cancelled(Duration::ZERO) {
        return Ok(());
    }
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(UNAVAILABLE)?;
    let config = device.default_input_config().map_err(|_| UNAVAILABLE)?;
    let rate = config.sample_rate().0;
    audio.lock().unwrap().configure(rate)?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => input_stream::<f32>(&device, &config.into(), &audio),
        SampleFormat::I16 => input_stream::<i16>(&device, &config.into(), &audio),
        SampleFormat::I32 => input_stream::<i32>(&device, &config.into(), &audio),
        SampleFormat::U16 => input_stream::<u16>(&device, &config.into(), &audio),
        _ => return Err(UNAVAILABLE),
    }?;
    if cancelled(Duration::ZERO) {
        return Ok(());
    }
    stream.play().map_err(|_| UNAVAILABLE)?;
    let start = Instant::now();
    let mut progress = (0, start);
    while !cancelled(Duration::from_millis(100)) {
        let mut buf = audio.lock().unwrap();
        if buf.done || buf.error.is_some() {
            break;
        }
        if buf.frames() != progress.0 {
            progress = (buf.frames(), Instant::now());
        }
        if progress.1.elapsed() > Duration::from_secs(5) {
            return Err(UNAVAILABLE);
        }
        if start.elapsed() >= Duration::from_secs(MAX_SECONDS as u64) {
            buf.done = true;
            break;
        }
    }
    Ok(())
}

fn input_stream<T: SizedSample>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    audio: &Arc<Mutex<Buffer>>,
) -> Result<cpal::Stream, &'static str>
where
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    if channels == 0 {
        return Err(UNAVAILABLE);
    }
    let output = audio.clone();
    let errors = audio.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| output.lock().unwrap().push(data, channels),
            move |_| errors.lock().unwrap().error = Some(UNAVAILABLE),
            None,
        )
        .map_err(|_| UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use synumi_refinement::modules::workflow::{acquire_bytes, InputRead, Modality};

    #[test]
    fn mono_pcm_is_bounded_and_accepted_by_the_audio_input() {
        let mut audio = Buffer::default();
        audio.configure(96_000).unwrap();
        assert_eq!(audio.limit * 2 + HEADER, MAX_SAMPLE_MEDIA);
        audio.configure(48_000).unwrap();
        assert_eq!(audio.limit, 120 * 48_000);
        audio.limit = 3;
        audio.push(&[1.0_f32, -1.0, 0.5, 0.5, -2.0, -2.0, 1.0, 1.0], 2);
        assert!(audio.done);
        let wav = audio.finish().unwrap();
        assert_eq!(wav.len(), HEADER + 6);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[4..8], &42u32.to_le_bytes());
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(&wav[20..24], &[1, 0, 1, 0]);
        assert_eq!(&wav[24..28], &48000u32.to_le_bytes());
        assert_eq!(&wav[28..32], &96000u32.to_le_bytes());
        assert_eq!(&wav[32..40], b"\x02\0\x10\0data");
        assert_eq!(&wav[40..44], &6u32.to_le_bytes());
        assert_eq!(&wav[44..], &[0, 0, 0, 64, 1, 128]);
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let InputRead::Found(data) = acquire_bytes(&dir, wav.clone(), Modality::Audio).unwrap()
        else {
            panic!()
        };
        let path = dir.join(data.audio.unwrap().path);
        assert_eq!(std::fs::read(&path).unwrap(), wav);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    fn simulated() -> (Recorder, mpsc::Receiver<()>) {
        let (sender, receiver) = mpsc::channel();
        let mut buffer = Buffer::default();
        buffer.configure(16000).unwrap();
        buffer.push(&[42_i16; 1600], 1);
        let take = Take {
            owner: "form-1".into(),
            id: "current".into(),
            audio: Arc::new(Mutex::new(buffer)),
            _lifetime: sender,
        };
        (Recorder(Mutex::new(Some(take))), receiver)
    }

    #[test]
    fn only_the_owner_can_finish_a_take_and_only_once() {
        let (recorder, closed) = simulated();
        let stop = || Command::Stop {
            id: "current".into(),
        };
        assert_eq!(recorder.action("settings", stop()), Err(STALE));
        assert_eq!(
            recorder.action("form-1", Command::Cancel { id: "old".into() }),
            Err(STALE)
        );
        assert_eq!(
            recorder.action("settings", Command::Start),
            Err("recordingBusy")
        );
        recorder.close("settings");
        let (info, _) = recorder
            .action(
                "form-1",
                Command::Status {
                    id: "current".into(),
                },
            )
            .unwrap();
        assert_eq!(info["elapsed_ms"], 100);
        assert!(info.get("audio").is_none());
        let (preview, wav) = recorder.action("form-1", stop()).unwrap();
        assert_eq!(
            STANDARD.decode(preview["audio"].as_str().unwrap()).unwrap(),
            wav.unwrap()
        );
        assert_eq!(recorder.action("form-1", stop()), Err(STALE));
        assert!(matches!(
            closed.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn cancellation_window_close_and_device_failure_release_capture_without_audio() {
        for event in ["cancel", "close", "error"] {
            let (recorder, closed) = simulated();
            let id = "current".into();
            match event {
                "cancel" => assert_eq!(
                    recorder.action("form-1", Command::Cancel { id }),
                    Ok((Value::Null, None))
                ),
                "close" => recorder.close("form-1"),
                _ => {
                    recorder
                        .0
                        .lock()
                        .unwrap()
                        .as_ref()
                        .unwrap()
                        .audio
                        .lock()
                        .unwrap()
                        .error = Some(UNAVAILABLE);
                    assert_eq!(
                        recorder.action("form-1", Command::Status { id }),
                        Err(UNAVAILABLE)
                    );
                }
            }
            assert!(!recorder.active("form-1"));
            assert!(matches!(
                closed.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));
        }
        let mut empty = Buffer::default();
        empty.configure(44100).unwrap();
        assert_eq!(empty.finish(), Err("recordingEmpty"));
    }
}
