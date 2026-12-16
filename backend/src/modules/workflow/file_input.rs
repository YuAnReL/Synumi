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
    // Only selected uploads carry a parsed document. Never serialize its contents.
    #[serde(skip)]
    document: Option<Result<Arc<super::ParsedDocument>, &'static str>>,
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
            document: None,
        })
    }

    pub fn document(&self) -> Option<&super::ParsedDocument> {
        self.document.as_ref()?.as_deref().ok()
    }

    pub fn document_error(&self) -> Option<&'static str> {
        self.document.as_ref()?.as_ref().err().copied()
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
            document: None,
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

/// A workflow document contains no path, original bytes or file capability.
/// Only the summary survives serialization to reports and traces. A summary
/// read back from disk cannot satisfy the Input contract.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(transparent)]
pub struct Document(DocumentParts);

// One selection keeps the original v8 object shape. Multiple selections are
// ordered, never nested, and cross the Input boundary as a single capability.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(untagged)]
enum DocumentParts {
    One(DocumentPart),
    Many(Vec<DocumentPart>),
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct DocumentPart {
    format: String,
    status: String,
    #[serde(skip)]
    content: Option<Arc<super::ParsedDocument>>,
}

impl std::fmt::Debug for DocumentPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("format", &self.format)
            .field("status", &self.status)
            .finish()
    }
}

impl Document {
    /// Borrow every live part in submission order. A history summary has no body.
    pub(super) fn contents(&self) -> impl Iterator<Item = Option<&super::ParsedDocument>> {
        let parts = match &self.0 {
            DocumentParts::One(part) => std::slice::from_ref(part),
            DocumentParts::Many(parts) => parts.as_slice(),
        };
        parts.iter().map(|part| part.content.as_deref())
    }

    /// Combine independently parsed selections without reading the originals again.
    pub fn combine(documents: Vec<Self>) -> Option<Self> {
        let mut parts = Vec::with_capacity(documents.len());
        for document in documents {
            let DocumentParts::One(part) = document.0 else {
                return None;
            };
            part.content.as_ref()?;
            parts.push(part);
        }
        match parts.len() {
            0 => None,
            1 => Some(Self(DocumentParts::One(parts.pop()?))),
            _ => Some(Self(DocumentParts::Many(parts))),
        }
    }

    /// Single-file previews must never silently show just the first document.
    pub fn parsed(&self) -> Option<&super::ParsedDocument> {
        match &self.0 {
            DocumentParts::One(part) => part.content.as_deref(),
            DocumentParts::Many(_) => None,
        }
    }

    pub(super) fn valid(&self) -> bool {
        match &self.0 {
            DocumentParts::One(part) => part.content.is_some(),
            DocumentParts::Many(parts) => {
                parts.len() >= 2 && parts.iter().all(|p| p.content.is_some())
            }
        }
    }

    pub(super) fn input_value(&self) -> Option<serde_json::Value> {
        match &self.0 {
            DocumentParts::One(part) => Some(serde_json::json!(part.content.as_deref()?)),
            DocumentParts::Many(parts) if parts.len() >= 2 => parts
                .iter()
                .map(|part| Some(serde_json::json!(part.content.as_deref()?)))
                .collect::<Option<Vec<_>>>()
                .map(serde_json::Value::Array),
            _ => None,
        }
    }

    pub(super) fn summary(&self) -> Self {
        let mut summary = self.clone();
        match &mut summary.0 {
            DocumentParts::One(part) => part.content = None,
            DocumentParts::Many(parts) => {
                for part in parts {
                    part.content = None;
                }
            }
        }
        summary
    }
}

impl From<super::ParsedDocument> for Document {
    fn from(doc: super::ParsedDocument) -> Self {
        Self(DocumentParts::One(DocumentPart {
            format: doc.format.into(),
            status: doc.status.into(),
            content: Some(Arc::new(doc)),
        }))
    }
}

impl FileSnapshot {
    pub fn parse_document(&self) -> Result<Document, &'static str> {
        super::ParsedDocument::from_upload(self.bytes(), self.name()).map(Document::from)
    }
}

/// A local document selection. The original bytes are released after parsing.
/// This is intentionally not serializable as a workflow input or history entry.
pub struct DocumentUpload {
    pub name: String,
    pub size: usize,
    pub document: super::ParsedDocument,
}

pub fn read_document_upload(path: &Path) -> Result<DocumentUpload, &'static str> {
    let snapshot = read_upload(path)?;
    let document = super::ParsedDocument::from_upload(snapshot.bytes(), snapshot.name())?;
    Ok(DocumentUpload {
        name: snapshot.name,
        size: snapshot.size,
        document,
    })
}

/// The general attachment picker and existing file workflows also accept arbitrary
/// binary files. Preserve that input when no document representation exists.
pub fn read_attachment(path: &Path) -> Result<FileSnapshot, &'static str> {
    parse_attachment(path, read_upload(path)?)
}

/// A form may only accept media via the matching media field. Inspect the same
/// snapshot that will be parsed or stored, even for an old raw-file workflow.
pub fn read_form_upload(path: &Path, kind: super::Modality) -> Result<Data, &'static str> {
    let snapshot = read_upload(path)?;
    if is_media_upload(snapshot.bytes()) {
        return Err("workflowFormFileType");
    }
    let mut data = Data::default();
    match kind {
        super::Modality::Document => data.document = Some(snapshot.parse_document()?),
        super::Modality::File => data.file = Some(parse_attachment(path, snapshot)?),
        _ => return Err("workflowInputFormInvalid"),
    }
    Ok(data)
}

fn is_media_upload(bytes: &[u8]) -> bool {
    // Also recognize common media containers without a supported decoder.
    if super::media::media_type(bytes).is_some()
        || bytes.get(4..8) == Some(b"ftyp")
        || bytes.starts_with(b"OggS")
        || bytes.starts_with(b"fLaC")
        || bytes.starts_with(b"\x1a\x45\xdf\xa3")
        || bytes.starts_with(b"II*\0")
        || bytes.starts_with(b"MM\0*")
        || bytes.starts_with(b"\0\0\x01\0")
        || (bytes.starts_with(b"BM") && bytes.get(6..10) == Some(&[0; 4]))
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"AVI "))
        || (bytes.starts_with(b"FORM") && matches!(bytes.get(8..12), Some(b"AIFF" | b"AIFC")))
    {
        return true;
    }
    let head = bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .trim_ascii_start();
    if head.starts_with(b"<svg") || head.starts_with(b"<?xml") || head.starts_with(b"<!--") {
        return std::str::from_utf8(head).ok().is_some_and(|xml| {
            roxmltree::Document::parse_with_options(
                xml,
                roxmltree::ParsingOptions {
                    nodes_limit: 100_000,
                    ..Default::default()
                },
            )
            .is_ok_and(|doc| doc.root_element().tag_name().name() == "svg")
        });
    }
    false
}

fn parse_attachment(path: &Path, mut snapshot: FileSnapshot) -> Result<FileSnapshot, &'static str> {
    if super::media::media_type(snapshot.bytes()).is_none() {
        let parsed = super::ParsedDocument::from_upload(snapshot.bytes(), snapshot.name());
        snapshot.document = match parsed {
            Ok(doc) => Some(Ok(Arc::new(doc))),
            // A v7 script may read only a range, or handle non-document binary input.
            Err("document_limit") => Some(Err("document_limit")),
            Err(code @ ("document_unsupported" | "file_encoding_invalid")) => {
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if matches!(
                    ext.as_str(),
                    "txt" | "json" | "csv" | "md" | "tsv" | "pdf" | "docx" | "xlsx"
                ) {
                    return Err(code);
                }
                None
            }
            Err(code) => return Err(code),
        };
    }
    Ok(snapshot)
}

fn read_upload(path: &Path) -> Result<FileSnapshot, &'static str> {
    match read_snapshot(path) {
        Ok(InputRead::Found(snapshot)) => Ok(snapshot),
        Ok(InputRead::Unavailable(InputMiss::Empty)) => Err("workflowFileEmpty"),
        Ok(InputRead::Unavailable(InputMiss::FileTooLarge)) => Err("workflowFileTooLarge"),
        Ok(InputRead::Unavailable(InputMiss::SourceChanged)) => Err("workflowFileChanged"),
        Err(InputFault::PermissionDenied) => Err("workflowInputFault_permission_denied"),
        _ => Err("workflowInputFault_read_failed"),
    }
}

pub fn acquire_document(path: &Path) -> Result<InputRead, InputFault> {
    let snapshot = match read_snapshot(path)? {
        InputRead::Found(snapshot) => snapshot,
        InputRead::Unavailable(reason) => return Ok(InputRead::Unavailable(reason)),
    };
    match snapshot.parse_document() {
        Ok(document) => Ok(InputRead::Found(Data {
            document: Some(document),
            ..Data::default()
        })),
        Err("document_limit") => Ok(InputRead::Unavailable(InputMiss::DocumentLimit)),
        Err("document_unsupported" | "file_encoding_invalid") => {
            Ok(InputRead::Unavailable(InputMiss::FormatMissing))
        }
        Err(_) => Ok(InputRead::Unavailable(InputMiss::DocumentUnreadable)),
    }
}

/// Compatibility adapter only for version 7 scripts.
pub fn acquire_raw_file(path: &Path) -> Result<InputRead, InputFault> {
    Ok(match read_snapshot(path)? {
        InputRead::Found(snapshot) => InputRead::Found(Data {
            file: Some(snapshot),
            ..Data::default()
        }),
        InputRead::Unavailable(reason) => InputRead::Unavailable(reason),
    })
}

fn read_snapshot(path: &Path) -> Result<InputRead<FileSnapshot>, InputFault> {
    fn read(path: &Path) -> io::Result<InputRead<FileSnapshot>> {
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
        Ok(InputRead::Found(FileSnapshot {
            name,
            size: bytes.len(),
            bytes: bytes.into(),
            document: None,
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
