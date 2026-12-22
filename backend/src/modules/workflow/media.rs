use super::{Data, Media, Modality};
use crate::{providers::MediaPart, Settings};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

pub const MAX_SAMPLE_MEDIA: usize = 16 * 1024 * 1024;
const MAX_MEDIA: usize = MAX_SAMPLE_MEDIA;
const MAX_TEXT: usize = super::MAX_TEXT;

#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Sample {
    pub text: Option<String>,
    pub audio: Option<String>,
    pub vision: Option<String>,
}

impl Sample {
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.audio.is_none() && self.vision.is_none()
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.text.as_ref().is_some_and(|text| text.len() > MAX_TEXT || text.contains('\0')) {
            return Err("workflowSampleRequired");
        }
        for (encoded, field) in [(&self.audio, super::Field::Audio), (&self.vision, super::Field::Vision)] {
            if let Some(encoded) = encoded {
                let bytes = decode(encoded)?;
                if media_type(&bytes).is_none_or(|(kind, _, _)| kind.field() != field) {
                    return Err("workflowInvalidMedia");
                }
            }
        }
        Ok(())
    }
}
pub fn read_bounded(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    super::workspace::read_limited(file, limit)
}

pub(super) fn media_type(bytes: &[u8]) -> Option<(Modality, &'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some((Modality::Image, "image/png", "png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some((Modality::Image, "image/jpeg", "jpg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some((Modality::Image, "image/gif", "gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some((Modality::Image, "image/webp", "webp"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        Some((Modality::Audio, "audio/wav", "wav"))
    } else if bytes.starts_with(b"ID3")
        || matches!(bytes.get(..2), Some([0xff, second]) if second & 0xe6 == 0xe2)
    {
        Some((Modality::Audio, "audio/mp3", "mp3"))
    } else if bytes.get(4..8) == Some(b"ftyp")
        && !matches!(bytes.get(8..12), Some(b"M4A " | b"M4B "))
    {
        Some((Modality::Video, "video/mp4", "mp4"))
    } else if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
        && bytes
            .get(..bytes.len().min(128))
            .is_some_and(|prefix| prefix.windows(4).any(|window| window == b"webm"))
    {
        Some((Modality::Video, "video/webm", "webm"))
    } else {
        None
    }
}

fn store_media(path: &Path, bytes: &[u8], extension: &str) -> Result<Media, &'static str> {
    let filename = format!("input.{extension}");
    fs::write(path.join(&filename), bytes).map_err(|_| "workflowWorkspaceFailed")?;
    Ok(Media { path: filename })
}

fn decode(encoded: &str) -> Result<Vec<u8>, &'static str> {
    if encoded.len() > 4 * MAX_MEDIA.div_ceil(3) {
        return Err("workflowInvalidMedia");
    }
    STANDARD
        .decode(encoded)
        .ok()
        .filter(|bytes| bytes.len() <= MAX_MEDIA)
        .ok_or("workflowInvalidMedia")
}

pub fn sample(
    workspace: &Path,
    sample: Sample,
    allowed: &[Modality],
) -> Result<Data, &'static str> {
    let mut data = Data {
        text: sample.text,
        ..Data::default()
    };
    if data.text.is_some() && !allowed.contains(&Modality::Text) {
        return Err("workflowInputModalities");
    }
    for (encoded, field) in [
        (sample.audio, super::Field::Audio),
        (sample.vision, super::Field::Vision),
    ] {
        if let Some(encoded) = encoded {
            let bytes = decode(&encoded)?;
            let (kind, _, extension) = media_type(&bytes).ok_or("workflowInvalidMedia")?;
            if kind.field() != field || !allowed.contains(&kind) {
                return Err("workflowInputModalities");
            }
            let media = store_media(workspace, &bytes, extension)?;
            match field {
                super::Field::Audio => data.audio = Some(media),
                super::Field::Vision => data.vision = Some(media),
                super::Field::Text | super::Field::File | super::Field::Document => unreachable!(),
            }
        }
    }
    if !data.validate() || data == Data::default() {
        return Err("workflowSampleRequired");
    }
    Ok(data)
}

pub fn file(workspace: &Path, path: &Path, allowed: &[Modality]) -> Result<Data, &'static str> {
    let bytes = read_bounded(path, MAX_MEDIA).map_err(|_| "workflowInvalidMedia")?;
    if let Some((kind, _, extension)) = media_type(&bytes) {
        if !allowed.contains(&kind) {
            return Err("workflowInputModalities");
        }
        let media = store_media(workspace, &bytes, extension)?;
        return Ok(match kind {
            Modality::Audio => Data {
                audio: Some(media),
                ..Data::default()
            },
            _ => Data {
                vision: Some(media),
                ..Data::default()
            },
        });
    }
    if allowed.contains(&Modality::Text) && bytes.len() <= MAX_TEXT {
        if let Ok(text) = String::from_utf8(bytes) {
            if !text.contains('\0') {
                return Ok(Data::text(text));
            }
        }
    }
    Err("workflowInvalidMedia")
}

pub fn acquire_file(
    workspace: &Path,
    path: &Path,
    modality: Modality,
) -> Result<super::InputRead, super::InputFault> {
    if modality == Modality::Document {
        return super::acquire_document(path);
    }
    if modality == Modality::File {
        return super::acquire_raw_file(path);
    }
    let bytes = match read_bounded(path, MAX_MEDIA) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(super::InputRead::Unavailable(super::InputMiss::FileMissing));
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return Err(super::InputFault::PermissionDenied);
        }
        Err(_) => return Err(super::InputFault::ReadFailed),
    };
    acquire_bytes(workspace, bytes, modality)
}

pub fn acquire_bytes(
    workspace: &Path,
    bytes: Vec<u8>,
    modality: Modality,
) -> Result<super::InputRead, super::InputFault> {
    use super::{InputFault, InputMiss, InputRead};
    if bytes.is_empty() {
        return Ok(InputRead::Unavailable(InputMiss::Empty));
    }
    if bytes.len() > MAX_MEDIA {
        return Err(InputFault::ReadFailed);
    }
    if let Some((kind, _, extension)) = media_type(&bytes) {
        if kind != modality {
            return Ok(InputRead::Unavailable(InputMiss::FormatMissing));
        }
        let filename = format!("input-{}.{extension}", uuid::Uuid::new_v4());
        fs::write(workspace.join(&filename), bytes).map_err(|_| InputFault::ReadFailed)?;
        let value = Some(Media { path: filename });
        return Ok(InputRead::Found(if kind == Modality::Audio {
            Data { audio: value, ..Data::default() }
        } else {
            Data { vision: value, ..Data::default() }
        }));
    }
    if modality == Modality::Text && bytes.len() <= MAX_TEXT {
        if let Ok(text) = String::from_utf8(bytes) {
            if !text.contains('\0') {
                return Ok(if text.trim().is_empty() {
                    InputRead::Unavailable(InputMiss::Empty)
                } else {
                    InputRead::Found(Data::text(text))
                });
            }
        }
    }
    Ok(InputRead::Unavailable(InputMiss::FormatMissing))
}

pub fn capabilities(settings: &Settings, verified: &[Modality]) -> Vec<Modality> {
    if settings.model.trim().is_empty() {
        return Vec::new();
    }
    let model = settings.model.to_ascii_lowercase();
    let builtin_image = match settings.provider.as_str() {
        "openai_api" | "openai_chatgpt" => {
            matches!(
                model.as_str(),
                "gpt-4o"
                    | "gpt-4o-mini"
                    | "gpt-4.1"
                    | "gpt-4.1-mini"
                    | "gpt-4.1-nano"
                    | "gpt-5"
                    | "gpt-5-mini"
                    | "gpt-5-nano"
            ) || model.starts_with("gpt-4o-20")
                || model.starts_with("gpt-4.1-20")
                || model.starts_with("gpt-5.")
                || (model.starts_with("gpt-6-") || model.starts_with("gpt-6."))
                    && ["-luna", "-sol", "-astra", "-terra"].iter().any(|family| model.contains(family))
        }
        "anthropic" => ["claude-3", "claude-sonnet-", "claude-opus-", "claude-haiku-"]
            .iter().any(|prefix| model.starts_with(prefix)),
        "openrouter" => settings.openrouter_image_model.is_some(),
        _ => false,
    };
    let mut supported = vec![Modality::Text];
    if builtin_image || verified.contains(&Modality::Image) {
        supported.push(Modality::Image);
    }
    if matches!(
        settings.provider.as_str(),
        "openai_compatible" | "openrouter"
    ) && verified.contains(&Modality::Audio)
    {
        supported.push(Modality::Audio);
    }
    if settings.provider == "openrouter" && verified.contains(&Modality::Video) {
        supported.push(Modality::Video);
    }
    supported
}

pub(crate) fn for_model(
    workspace: &Path,
    input: &Data,
    requested: &[Modality],
    supported: &[Modality],
) -> Result<(Option<String>, Vec<MediaPart>), &'static str> {
    if requested.iter().any(|kind| !supported.contains(&kind.model_capability())) {
        return Err("workflowModelModality");
    }
    let text = if requested.contains(&Modality::Text) {
        Some(input.text.clone().ok_or("workflowMissingField")?)
    } else {
        None
    };
    let mut media = Vec::new();
    for (field, file) in [
        (super::Field::Audio, &input.audio),
        (super::Field::Vision, &input.vision),
    ] {
        if !requested.iter().any(|kind| kind.field() == field) {
            continue;
        }
        let path = &file.as_ref().ok_or("workflowMissingField")?.path;
        let bytes = super::read_workspace_file(workspace, path, MAX_MEDIA)
            .map_err(|_| "workflowInvalidMedia")?;
        let (kind, mime, _) = media_type(&bytes).ok_or("workflowInvalidMedia")?;
        if kind.field() != field || !requested.contains(&kind) || !supported.contains(&kind) {
            return Err("workflowModelModality");
        }
        media.push(MediaPart {
            mime,
            encoded: STANDARD.encode(bytes),
        });
    }
    Ok((text, media))
}
