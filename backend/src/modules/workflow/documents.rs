//! Bounded local extraction. No filenames, external relationships or embedded
//! executable content are passed to an application or to a model.
use roxmltree::{Document, Node, ParsingOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
use zip::ZipArchive;

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "document_invalid";
const RANGE: &str = "document_range_invalid";
const LIMIT: &str = "document_limit";
const LOCKED: &str = "document_encrypted";
const PARTIAL: &str = "document_incomplete";
const EMPTY: &str = "document_no_text";
const UNSUPPORTED: &str = "document_unsupported";
const MAX_PART: usize = 8 * 1024 * 1024;
const MAX_RESULT: usize = 1024 * 1024;
const MAX_CELLS: usize = 10_000;

pub fn file_error_key(message: &str) -> Option<&'static str> {
    [
        INVALID,
        RANGE,
        LIMIT,
        LOCKED,
        PARTIAL,
        EMPTY,
        UNSUPPORTED,
        "file_encoding_invalid",
        "file_text_too_large",
        "file_range_invalid",
        "file_reference_invalid",
        "file_output_too_large",
        "workflowFileProcessingFailed",
    ]
    .into_iter()
    .find(|&code| code == message)
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    pages: Option<Vec<u32>>,
    sheet: Option<String>,
    range: Option<String>,
    allow_partial: bool,
}

struct Extraction<F> {
    options: Options,
    active: F,
    blocks: Vec<Value>,
    warnings: Vec<Value>,
    remaining: usize,
    remaining_cells: usize,
    upload: bool,
}

#[cfg(test)]
pub(super) fn extract(bytes: &[u8], options: &str, active: impl Fn() -> bool) -> Result<Value> {
    extract_report(bytes, options, active, |_, _, _| {})
}

pub(super) fn extract_report(
    bytes: &[u8],
    options: &str,
    active: impl Fn() -> bool,
    report: impl FnOnce(&str, &[Value], bool),
) -> Result<Value> {
    if options.len() > 8192 || !active() {
        return Err(LIMIT);
    }
    let document = parse(
        bytes,
        serde_json::from_str(options).map_err(|_| RANGE)?,
        false,
        active,
        report,
    )?;
    serde_json::to_value(document).map_err(|_| INVALID)
}

/// In-memory output of local ingestion. Only the explicit preview is sent to the UI.
#[derive(Serialize, PartialEq)]
pub struct ParsedDocument {
    pub format: &'static str,
    pub status: &'static str,
    pub blocks: Vec<Value>,
    pub warnings: Vec<Value>,
}

impl ParsedDocument {
    pub(super) fn from_upload(bytes: &[u8], name: &str) -> Result<Self> {
        let start = std::time::Instant::now();
        let active = || start.elapsed() < std::time::Duration::from_secs(15);
        let extension = std::path::Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if bytes.starts_with(b"%PDF-")
            || bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")
        {
            return parse(
                bytes,
                Options {
                    allow_partial: true,
                    ..Default::default()
                },
                true,
                active,
                |_, _, _| {},
            );
        }
        if matches!(extension.as_str(), "pdf" | "docx" | "xlsx") {
            return Err(INVALID);
        }
        if bytes.len() > MAX_RESULT {
            return Err(LIMIT);
        }
        let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map_err(|_| "file_encoding_invalid")?;
        if text
            .chars()
            .any(|c| c.is_ascii_control() && !matches!(c, '\t' | '\r' | '\n' | '\x0c'))
        {
            return Err(UNSUPPORTED);
        }
        if text.trim().is_empty() {
            return Err(EMPTY);
        }
        Ok(Self {
            format: "text",
            status: "complete",
            blocks: vec![json!({"type":"text","text":text})],
            warnings: vec![],
        })
    }
}

fn parse(
    bytes: &[u8],
    options: Options,
    upload: bool,
    active: impl Fn() -> bool,
    report: impl FnOnce(&str, &[Value], bool),
) -> Result<ParsedDocument> {
    let mut result = Extraction {
        options,
        active,
        blocks: Vec::new(),
        warnings: Vec::new(),
        remaining: MAX_RESULT,
        remaining_cells: MAX_CELLS,
        upload,
    };
    let format = if bytes.starts_with(b"%PDF-") {
        result.pdf(bytes)?;
        "pdf"
    } else if bytes.starts_with(b"PK\x03\x04") {
        let mut package = Package::open(bytes)?;
        if result.options.pages.is_some() {
            return Err(RANGE);
        }
        match (
            package.has("word/document.xml"),
            package.has("xl/workbook.xml"),
        ) {
            (true, false) => {
                result.word(&mut package)?;
                "docx"
            }
            (false, true) => {
                result.excel(&mut package)?;
                "xlsx"
            }
            (true, true) => return Err(INVALID),
            _ => return Err(UNSUPPORTED),
        }
    } else if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")
        && bytes
            .windows(32)
            .any(|s| s == b"E\0n\0c\0r\0y\0p\0t\0e\0d\0P\0a\0c\0k\0a\0g\0e\0")
    {
        return Err(LOCKED);
    } else {
        return Err(UNSUPPORTED);
    };
    if !(result.active)() {
        return Err(LIMIT);
    }
    report(
        format,
        &result.warnings,
        result.options.allow_partial && !result.blocks.is_empty(),
    );
    if result.blocks.is_empty() {
        return Err(EMPTY);
    }
    let status = if result.warnings.is_empty() {
        "complete"
    } else if result.options.allow_partial {
        "partial"
    } else {
        return Err(PARTIAL);
    };
    Ok(ParsedDocument {
        format,
        status,
        blocks: result.blocks,
        warnings: result.warnings,
    })
}

impl<F: Fn() -> bool> Extraction<F> {
    fn push(&mut self, value: Value, warning: bool) -> Result<()> {
        if !(self.active)() {
            return Err(LIMIT);
        }
        self.remaining = self
            .remaining
            .checked_sub(value.to_string().len() + 1)
            .ok_or(LIMIT)?;
        if warning {
            self.warnings.push(value);
        } else {
            self.blocks.push(value);
        }
        Ok(())
    }

    fn pdf(&mut self, bytes: &[u8]) -> Result<()> {
        if self.options.sheet.is_some() || self.options.range.is_some() {
            return Err(RANGE);
        }
        let doc = lopdf::Document::load_mem_with_options(
            bytes,
            lopdf::LoadOptions {
                strict: true,
                max_decompressed_size: Some(MAX_PART),
                ..Default::default()
            },
        )
        .map_err(|error| match error {
            lopdf::Error::InvalidPassword | lopdf::Error::Decryption(_) => LOCKED,
            lopdf::Error::RecursionLimit | lopdf::Error::ReferenceLimit => LIMIT,
            _ => INVALID,
        })?;
        if doc.is_encrypted() || doc.encryption_state.is_some() {
            return Err(LOCKED);
        }
        let count = doc.page_iter().take(513).count() as u32;
        if count > 512 {
            return Err(LIMIT);
        }
        if count == 0 {
            return Err(INVALID);
        }
        let pages = self
            .options
            .pages
            .take()
            .unwrap_or_else(|| (1..=count).collect());
        if pages.is_empty()
            || pages.len() > 512
            || pages.iter().any(|&p| p == 0 || p > count)
            || pages.windows(2).any(|p| p[0] >= p[1])
        {
            return Err(RANGE);
        }
        for page in pages {
            if !(self.active)() {
                return Err(LIMIT);
            }
            match doc.extract_text_with_limit(&[page], MAX_PART) {
                Ok(text) if !text.trim().is_empty() && !text.contains('\u{fffd}') => {
                    self.push(json!({"page":page,"type":"page","text":text}), false)?;
                }
                line => self.push(json!({"page":page, "code":if line.is_err() { "page_unreadable" } else { "no_text_layer" }}), true)?,
            }
        }
        Ok(())
    }

    fn word(&mut self, package: &mut Package<'_>) -> Result<()> {
        if self.options.range.is_some() || self.options.sheet.is_some() {
            return Err(RANGE);
        }
        let content = package.xml("word/document.xml")?;
        let doc = parse_xml(&content)?;
        let root = doc.root_element();
        if !is(root, "document") {
            return Err(INVALID);
        }
        let body = child(root, "body").ok_or(INVALID)?;
        let mut index = 0;
        for node in body.children().filter(Node::is_element) {
            index += 1;
            match node.tag_name().name() {
                "p" => {
                    let text = word_text(node);
                    if !text.trim().is_empty() {
                        self.push(json!({"type":"paragraph","index":index,"text":text}), false)?;
                    }
                }
                "tbl" => {
                    let mut rows = vec![];
                    for row in node.children().filter(|n| is(*n, "tr")) {
                        let cells: Vec<String> = row
                            .children()
                            .filter(|n| is(*n, "tc"))
                            .map(word_text)
                            .collect();
                        rows.push(cells);
                    }
                    self.push(json!({"type":"table","index":index,"rows":rows}), false)?;
                }
                "sectPr" | "bookmarkStart" | "bookmarkEnd" => {}
                _ => self.push(
                    json!({"code":"unsupported_body_element","index":index}),
                    true,
                )?,
            }
        }
        for (tag, code) in [
            ("drawing", "image"),
            ("pict", "image"),
            ("object", "embedded_object"),
            ("headerReference", "header"),
            ("footerReference", "footer"),
            ("commentRangeStart", "comments"),
            ("del", "revisions"),
            ("ins", "revisions"),
            ("footnoteReference", "footnotes"),
            ("endnoteReference", "endnotes"),
        ] {
            if body.descendants().any(|node| is(node, tag)) {
                self.push(json!({"code":code}), true)?;
            }
        }
        Ok(())
    }

    fn excel(&mut self, package: &mut Package<'_>) -> Result<()> {
        let book_xml = package.xml("xl/workbook.xml")?;
        let book = parse_xml(&book_xml)?;
        if !is(book.root_element(), "workbook") {
            return Err(INVALID);
        }
        let sheets = child(book.root_element(), "sheets").ok_or(INVALID)?;
        let requested = self.options.sheet.clone();
        let selected =
            sheets
                .children()
                .filter(|n| is(*n, "sheet"))
                .filter(|node| match &requested {
                    Some(name) => node.attribute("name") == Some(name),
                    None => node.attribute("state").unwrap_or("visible") == "visible",
                });
        let rel_xml = package.xml("xl/_rels/workbook.xml.rels")?;
        let rels = parse_xml(&rel_xml)?;
        let strings = if package.has("xl/sharedStrings.xml") {
            let xml = package.xml("xl/sharedStrings.xml")?;
            let sst = parse_xml(&xml)?;
            sst.root_element()
                .children()
                .filter(|n| is(*n, "si"))
                .map(rich_string)
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        // v7's scripted extractor defaults to one sheet. A new upload includes
        // every visible worksheet in workbook order, with one shared budget.
        let mut count = 0;
        for sheet in selected {
            count += 1;
            if count > 256 || !(self.active)() {
                return Err(LIMIT);
            }
            self.sheet(package, sheet, &rels, &strings)?;
            if !self.upload {
                break;
            }
        }
        if count == 0 {
            return Err(if self.upload { EMPTY } else { RANGE });
        }
        Ok(())
    }

    fn sheet_warning(&mut self, name: &str, mut warning: Value) -> Result<()> {
        if self.upload {
            warning["sheet"] = json!(name);
        }
        self.push(warning, true)
    }

    fn sheet(
        &mut self,
        package: &mut Package<'_>,
        sheet: Node<'_, '_>,
        rels: &Document<'_>,
        strings: &[String],
    ) -> Result<()> {
        let name = sheet.attribute("name").ok_or(INVALID)?;
        if name.is_empty() || name.len() > 256 {
            return Err(INVALID);
        }
        if sheet.attribute("state").unwrap_or("visible") != "visible" {
            self.push(json!({"code":"hidden_sheet"}), true)?;
        }
        let id = sheet
            .attributes()
            .find(|a| a.name() == "id")
            .ok_or(INVALID)?
            .value();
        let link = rels
            .root_element()
            .children()
            .find(|n| is(*n, "Relationship") && n.attribute("Id") == Some(id))
            .ok_or(INVALID)?;
        if link
            .attribute("TargetMode")
            .is_some_and(|mode| mode != "Internal")
        {
            return Err(INVALID);
        }
        let path = link.attribute("Target").ok_or(INVALID)?;
        let path = path.strip_prefix("/xl/").unwrap_or(path);
        if !path.starts_with("worksheets/") || path.contains("..") || path.contains('\\') {
            return Err(INVALID);
        }
        let xml = package.xml(&format!("xl/{path}"))?;
        let doc = parse_xml(&xml)?;
        if !is(doc.root_element(), "worksheet") {
            return Err(INVALID);
        }
        let data = child(doc.root_element(), "sheetData").ok_or(INVALID)?;
        let bounds = self.options.range.as_deref().map(rectangle).transpose()?;
        let mut extent = ((u32::MAX, u32::MAX), (0, 0));
        let mut cells = HashMap::new();
        let mut budget = MAX_RESULT;
        for cell in data.descendants().filter(|n| is(*n, "c")) {
            if !(self.active)() {
                return Err(LIMIT);
            }
            let address = cell.attribute("r").ok_or(INVALID)?;
            let (r, c) = coordinate(address)?;
            if bounds.is_some_and(|((top, left), (bottom, right))| {
                r < top || r > bottom || c < left || c > right
            }) {
                continue;
            }
            let ((top, left), (bottom, right)) = extent;
            extent = ((top.min(r), left.min(c)), (bottom.max(r), right.max(c)));
            let value = child(cell, "v").and_then(|v| v.text());
            let formula = child(cell, "f").is_some();
            if formula && value.is_none() {
                self.sheet_warning(name, json!({"code":"formula_uncached","cell":address}))?;
            }
            let raw = match (cell.attribute("t"), value) {
                (Some("s"), Some(i)) => Some(
                    strings
                        .get(i.parse::<usize>().map_err(|_| INVALID)?)
                        .ok_or(INVALID)?
                        .as_str()
                        .to_owned(),
                ),
                (Some("inlineStr"), _) => child(cell, "is").map(rich_string),
                (_, v) => v.map(str::to_owned),
            };
            budget = budget
                .checked_sub(raw.as_ref().map_or(0, String::len) + 1)
                .ok_or(LIMIT)?;
            if cells
                .insert((r, c), (raw, formula, cell.attribute("t").unwrap_or("n")))
                .is_some()
            {
                return Err(INVALID);
            }
            if cells.len() > self.remaining_cells {
                return Err(LIMIT);
            }
        }
        if bounds.is_none() && cells.is_empty() {
            if self.upload {
                return self.push(json!({"type":"empty_sheet","sheet":name}), false);
            }
            return Err(EMPTY);
        }
        let ((top, left), (bottom, right)) = bounds.unwrap_or(extent);
        let area = u64::from(bottom - top + 1) * u64::from(right - left + 1);
        if area > self.remaining_cells as u64 {
            return Err(LIMIT);
        }
        self.remaining_cells -= area as usize;
        for merged in doc.descendants().filter(|n| is(*n, "mergeCell")) {
            let address = merged.attribute("ref").ok_or(INVALID)?;
            let ((a, b), (x, y)) = rectangle(address)?;
            if x >= top && a <= bottom && y >= left && b <= right {
                self.sheet_warning(name, json!({"code":"merged_cells","range":address}))?;
            }
        }
        for row in top..=bottom {
            let mut values = Vec::new();
            for col in left..=right {
                let (value, formula, kind) =
                    cells.remove(&(row, col)).unwrap_or((None, false, "blank"));
                values.push(json!({"column":col,"value":value,"formula":formula,"kind":kind}));
            }
            self.push(
                json!({"type":"row","sheet":name,"row":row,"cells":values}),
                false,
            )?;
        }
        Ok(())
    }
}

type Point = (u32, u32);
fn coordinate(input: &str) -> Result<Point> {
    let split = input.find(|c: char| c.is_ascii_digit()).ok_or(RANGE)?;
    if !(1..=3).contains(&split) || input.len() > 10 {
        return Err(RANGE);
    }
    let mut col = 0u32;
    for c in input[..split].bytes() {
        if !c.is_ascii_alphabetic() {
            return Err(RANGE);
        }
        col = col * 26 + u32::from(c.to_ascii_uppercase() - b'A' + 1);
    }
    let row = input[split..].parse().map_err(|_| RANGE)?;
    if row == 0 || row > 1_048_576 || col > 16_384 {
        return Err(RANGE);
    }
    Ok((row, col))
}

fn rectangle(input: &str) -> Result<(Point, Point)> {
    let (a, b) = input.split_once(':').unwrap_or((input, input));
    let (start, end) = (coordinate(a)?, coordinate(b)?);
    if start.0 > end.0 || start.1 > end.1 {
        return Err(RANGE);
    }
    Ok((start, end))
}

fn is(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}
fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|n| is(*n, name))
}
fn rich_string(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| is(*n, "t"))
        .filter_map(|n| n.text())
        .collect()
}
fn word_text(node: Node<'_, '_>) -> String {
    let mut text = String::new();
    for n in node.descendants().filter(Node::is_element) {
        match n.tag_name().name() {
            "p" if !text.is_empty() => text.push('\n'),
            "t" => text.push_str(n.text().unwrap_or_default()),
            "tab" => text.push('\t'),
            "br" | "cr" => text.push('\n'),
            _ => {}
        }
    }
    text
}

fn parse_xml(content: &str) -> Result<Document<'_>> {
    let doc = Document::parse_with_options(
        content,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .map_err(|_| INVALID)?;
    if doc.descendants().any(|n| n.ancestors().nth(64).is_some()) {
        return Err(LIMIT);
    }
    Ok(doc)
}

struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    remaining: usize,
}
impl<'a> Package<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self> {
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID)?;
        if zip.len() > 2048 {
            return Err(LIMIT);
        }
        // Open only known XML parts, never extract the archive to disk.
        Ok(Self {
            zip,
            remaining: 24 * 1024 * 1024,
        })
    }
    fn has(&self, path: &str) -> bool {
        self.zip.index_for_name(path).is_some()
    }
    fn xml(&mut self, path: &str) -> Result<String> {
        let index = self.zip.index_for_name(path).ok_or(INVALID)?;
        let raw = self.zip.by_index_raw(index).map_err(|_| INVALID)?;
        if raw.encrypted() {
            return Err(LOCKED);
        }
        let max = MAX_PART.min(self.remaining);
        if raw.size() > max as u64 {
            return Err(LIMIT);
        }
        drop(raw);
        let mut content = String::new();
        self.zip
            .by_name(path)
            .map_err(|_| INVALID)?
            .take(max as u64 + 1)
            .read_to_string(&mut content)
            .map_err(|_| INVALID)?;
        if content.len() > max {
            return Err(LIMIT);
        }
        self.remaining -= content.len();
        Ok(content)
    }
}
