use super::{Data, InputFault, InputMiss, InputRead};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    sync::Arc,
};

pub const MAX_FILE: usize = 16 * 1024 * 1024;

// Only a size marker goes to traces and reports. The JS bridge explicitly
// supplies the basename to the node receiving this file.
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FileSnapshot {
    #[serde(default, skip_serializing)]
    name: String,
    size: usize,
    #[serde(skip)]
    bytes: Arc<[u8]>,
}

impl std::fmt::Debug for FileSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSnapshot")
            .field("size", &self.size)
            .finish()
    }
}

impl FileSnapshot {
    pub fn synthetic(name: &str, text: &str) -> Option<Self> {
        if name.is_empty()
            || name.len() > 255
            || name.contains(['/', '\\', ':', '\0', '\n', '\r'])
            || matches!(name, "." | "..")
            || text.is_empty()
            || text.len() > 8192
        {
            return None;
        }
        Some(Self {
            name: name.into(),
            size: text.len(),
            bytes: Arc::from(text.as_bytes()),
        })
    }

    pub fn size(&self) -> usize {
        self.size
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub(super) fn valid(&self) -> bool {
        (1..=MAX_FILE).contains(&self.size)
            && self.bytes.len() == self.size
            && !self.name.is_empty()
    }
    pub(super) fn summary(&self) -> Self {
        Self {
            name: String::new(),
            size: self.size,
            bytes: Arc::default(),
        }
    }
    pub(super) fn matches(&self, descriptor: &Self) -> bool {
        self.valid() && self.name == descriptor.name && self.size == descriptor.size
    }
}

impl Data {
    pub(super) fn script_value(&self) -> serde_json::Value {
        let mut data = serde_json::json!(self);
        if let Some(file) = &self.file {
            data["file"]["name"] = serde_json::json!(file.name());
        }
        data
    }
}

pub fn acquire_document(path: &Path) -> Result<InputRead, InputFault> {
    fn read(path: &Path) -> io::Result<InputRead> {
        // Check before opening (e.g. a FIFO) and again on the open handle.
        if !fs::metadata(path)?.is_file() {
            return Ok(InputRead::Unavailable(InputMiss::FormatMissing));
        }
        let mut file = fs::File::open(path)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Ok(InputRead::Unavailable(InputMiss::FormatMissing));
        }
        if before.len() > MAX_FILE as u64 {
            return Ok(InputRead::Unavailable(InputMiss::FileTooLarge));
        }
        let mut bytes = Vec::with_capacity(before.len() as usize);
        (&mut file)
            .take(MAX_FILE as u64 + 1)
            .read_to_end(&mut bytes)?;
        let after = file.metadata()?;
        if before.len() != bytes.len() as u64
            || after.len() != before.len()
            || before.modified().ok() != after.modified().ok()
        {
            return Ok(InputRead::Unavailable(InputMiss::SourceChanged));
        }
        if bytes.is_empty() {
            return Ok(InputRead::Unavailable(InputMiss::Empty));
        }
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("missing file name"))?
            .to_string_lossy()
            .into_owned();
        Ok(InputRead::Found(Data {
            file: Some(FileSnapshot {
                name,
                size: bytes.len(),
                bytes: bytes.into(),
            }),
            ..Data::default()
        }))
    }
    match read(path) {
        Ok(value) => Ok(value),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Ok(InputRead::Unavailable(InputMiss::FileMissing))
        }
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Err(InputFault::PermissionDenied),
        Err(_) => Err(InputFault::ReadFailed),
    }
}
