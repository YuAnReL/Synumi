use super::{
    definition::identifier, read_bounded, read_workspace_file, Data, Media, Sample, Workflow,
    MAX_SAMPLE_MEDIA,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const DATA_LIMIT: usize = 2 * 1024 * 1024;
const DEFINITION_LIMIT: usize = 32 * 1024 * 1024;

pub struct RunTrace {
    workspace: PathBuf,
    directory: PathBuf,
}

#[derive(Serialize, Deserialize)]
pub struct NodeTrace {
    pub input: Option<Data>,
    pub output: Option<Data>,
}

impl RunTrace {
    pub fn start(
        workspace: &Path,
        directory: &Path,
        workflow: &Workflow,
        input: &Data,
    ) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let trace = Self {
            workspace: workspace.into(),
            directory: directory.into(),
        };
        write_json(&directory.join("workflow.json"), workflow)?;
        write_json(&directory.join("input.json"), &trace.capture(input)?)?;
        Ok(trace)
    }

    pub(super) fn capture(&self, data: &Data) -> io::Result<Data> {
        Ok(Data {
            text: data.text.clone(),
            document: data.document.as_ref().map(super::Document::summary),
            file: data.file.as_ref().map(super::FileSnapshot::summary),
            audio: self.media(data.audio.as_ref())?,
            vision: self.media(data.vision.as_ref())?,
        })
    }

    pub(super) fn write_node(
        &self,
        node: &str,
        input: Option<Data>,
        output: Option<Data>,
    ) -> io::Result<()> {
        write_json(
            &node_path(&self.directory, node)?,
            &NodeTrace { input, output },
        )
    }

    fn media(&self, media: Option<&Media>) -> io::Result<Option<Media>> {
        media
            .map(|media| {
                let bytes = read_workspace_file(&self.workspace, &media.path, MAX_SAMPLE_MEDIA)?;
                let name = format!("media-{}", URL_SAFE_NO_PAD.encode(Sha256::digest(&bytes)));
                let target = self.directory.join(&name);
                if !target.is_file() {
                    fs::write(target, bytes)?;
                }
                Ok(Media { path: name })
            })
            .transpose()
    }
}

pub fn trace_workflow(directory: &Path) -> io::Result<Workflow> {
    read_json(&directory.join("workflow.json"), DEFINITION_LIMIT)
}

pub fn trace_node(directory: &Path, node: &str) -> io::Result<NodeTrace> {
    read_json(&node_path(directory, node)?, DATA_LIMIT)
}

pub fn trace_sample(directory: &Path) -> io::Result<Sample> {
    let data: Data = read_json(&directory.join("input.json"), DATA_LIMIT)?;
    if data.file.is_some() || data.document.is_some() {
        return Err(io::Error::other("workflowFileReselect"));
    }
    let encode = |media: Option<Media>| {
        media
            .map(|media| {
                read_workspace_file(directory, &media.path, MAX_SAMPLE_MEDIA)
                    .map(|bytes| STANDARD.encode(bytes))
            })
            .transpose()
    };
    Ok(Sample {
        text: data.text,
        audio: encode(data.audio)?,
        vision: encode(data.vision)?,
    })
}

fn node_path(directory: &Path, node: &str) -> io::Result<PathBuf> {
    if identifier(node) {
        Ok(directory.join(format!("node-{node}.json")))
    } else {
        Err(io::Error::other("Invalid workflow node ID"))
    }
}

fn read_json<T: DeserializeOwned>(path: &Path, max: usize) -> io::Result<T> {
    serde_json::from_slice(&read_bounded(path, max)?).map_err(io::Error::other)
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    fs::write(path, serde_json::to_vec(value).map_err(io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_original_input_and_node_data_when_a_working_file_is_overwritten() {
        let root = std::env::temp_dir().join(format!("synumi-run-trace-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("workspace")).unwrap();
        let workspace = root.join("workspace");
        let records = root.join("trace");
        fs::write(workspace.join("recording.wav"), b"original media").unwrap();
        let workflow = super::super::default_polish(&serde_json::Value::Null);
        let data = Data {
            text: Some("原始输入 ".repeat(6000)),
            audio: Some(Media {
                path: "recording.wav".into(),
            }),
            ..Default::default()
        };
        let trace = RunTrace::start(&workspace, &records, &workflow, &data).unwrap();
        trace
            .write_node("input", None, Some(trace.capture(&data).unwrap()))
            .unwrap();
        fs::write(workspace.join("recording.wav"), b"changed media").unwrap();
        let sample = trace_sample(&records).unwrap();
        assert_eq!(sample.text, data.text);
        assert_eq!(sample.audio, Some(STANDARD.encode(b"original media")));
        assert_eq!(
            trace_node(&records, "input").unwrap().output.unwrap().text,
            data.text
        );
        assert_eq!(trace_workflow(&records).unwrap().name, workflow.name);
        assert!(trace_node(&records, "../trace").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
