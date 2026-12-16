//! Render live document parts only at the model boundary. Never store this in Data.
use super::{parameters::ParameterValues, Document, ParsedDocument};
use serde::Serialize;
use serde_json::Value;
use std::io::{self, Write};

const LIMIT: usize = 1024 * 1024;
const INVALID: &str = "workflowDocumentInvalid";
const LARGE: &str = "workflowDocumentTooLarge";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Serialize)]
struct Payload<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    document: String,
    #[serde(skip_serializing_if = "ParameterValues::is_empty")]
    parameters: &'a ParameterValues,
}

pub(super) fn input(
    document: &Document,
    text: Option<&str>,
    parameters: &ParameterValues,
    detail: &mut Option<String>,
) -> Result<String> {
    let mut xml = Buffer::default();
    xml.add("<documents>")?;
    for (index, part) in document.contents().enumerate() {
        let id = index + 1;
        if let Err(error) = part.ok_or(INVALID).and_then(|doc| xml.document(id, doc)) {
            if error == INVALID {
                *detail = Some(format!("#{id}"));
            }
            return Err(error);
        }
    }
    if !document.valid() {
        return Err(INVALID);
    }
    xml.add("</documents>")?;
    let payload = Payload {
        text,
        document: xml.finish()?,
        parameters,
    };
    let mut encoded = Buffer::default();
    serde_json::to_writer(&mut encoded, &payload).map_err(|_| LARGE)?;
    encoded.finish()
}

// Bound both XML expansion and the final JSON (including quotes, parameters and text).
#[derive(Default)]
struct Buffer(Vec<u8>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > LIMIT - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn string<'a>(block: &'a Value, field: &str) -> Result<&'a str> {
    block[field].as_str().ok_or(INVALID)
}

fn number(block: &Value, field: &str) -> Result<u64> {
    block[field].as_u64().filter(|n| *n > 0).ok_or(INVALID)
}

fn array(value: &Value) -> Result<&[Value]> {
    value.as_array().map(Vec::as_slice).ok_or(INVALID)
}

impl Buffer {
    fn add(&mut self, s: &str) -> Result<()> {
        self.write_all(s.as_bytes()).map_err(|_| LARGE)
    }

    fn finish(self) -> Result<String> {
        String::from_utf8(self.0).map_err(|_| INVALID)
    }

    fn escape(&mut self, s: &str, attribute: bool, cell: bool) -> Result<()> {
        let mut chars = s.char_indices().peekable();
        let mut start = 0;
        while let Some((pos, c)) = chars.next() {
            let code;
            let escaped = match c {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' if attribute => "&quot;",
                '\t' if attribute => "&#9;",
                '\n' if attribute => "&#10;",
                '\r' if attribute => "&#13;",
                '\\' if cell => "\\\\",
                '|' if cell => "\\|",
                '\r' | '\n' => {
                    if cell {
                        "\\n"
                    } else {
                        "\n"
                    }
                }
                '\t' => continue,
                '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {
                    code = format!("\\u{{{:X}}}", c as u32);
                    &code
                }
                _ => continue,
            };
            self.add(&s[start..pos])?;
            self.add(escaped)?;
            start = pos + c.len_utf8();
            if c == '\r' && !attribute && chars.next_if(|(_, ch)| *ch == '\n').is_some() {
                start += 1;
            }
        }
        self.add(&s[start..])
    }

    fn attr(&mut self, key: &str, value: &str) -> Result<()> {
        self.add(" ")?;
        self.add(key)?;
        self.add("=\"")?;
        self.escape(value, true, false)?;
        self.add("\"")
    }

    fn document(&mut self, id: usize, doc: &ParsedDocument) -> Result<()> {
        if !matches!(
            (doc.status, doc.warnings.is_empty()),
            ("complete", true) | ("partial", false)
        ) {
            return Err(INVALID);
        }
        self.add(&format!("<document id=\"{id}\""))?;
        self.attr("format", doc.format)?;
        self.attr("status", doc.status)?;
        self.add(">")?;
        let mut readable = false;
        match doc.format {
            "text" | "docx" => {
                self.add("<body>")?;
                for (i, block) in doc.blocks.iter().enumerate() {
                    if i != 0 {
                        self.add("\n\n")?;
                    }
                    match (doc.format, string(block, "type")?) {
                        ("text", "text") | ("docx", "paragraph") => {
                            let s = string(block, "text")?;
                            readable |= !s.trim().is_empty();
                            self.escape(s, false, false)?;
                        }
                        ("docx", "table") => readable |= self.word_table(array(&block["rows"])?)?,
                        _ => return Err(INVALID),
                    }
                }
                self.add("</body>")?;
            }
            "pdf" => {
                for page in &doc.blocks {
                    if string(page, "type")? != "page" {
                        return Err(INVALID);
                    }
                    self.add(&format!("<page number=\"{}\">", number(page, "page")?))?;
                    let s = string(page, "text")?;
                    readable |= !s.trim().is_empty();
                    self.escape(s, false, false)?;
                    self.add("</page>")?;
                }
            }
            "xlsx" => readable = self.workbook(&doc.blocks)?,
            _ => return Err(INVALID),
        }
        if !readable {
            return Err(INVALID);
        }
        if !doc.warnings.is_empty() {
            self.add("<warnings>")?;
            for warning in &doc.warnings {
                self.add("<warning")?;
                self.attr("code", string(warning, "code")?)?;
                for key in ["page", "index", "sheet", "cell", "range"] {
                    if let Some(value) = warning.get(key) {
                        if let Some(n) = value.as_u64() {
                            self.attr(key, &n.to_string())?;
                        } else {
                            self.attr(key, value.as_str().ok_or(INVALID)?)?;
                        }
                    }
                }
                self.add("/>")?;
            }
            self.add("</warnings>")?;
        }
        self.add("</document>")
    }

    fn cell(&mut self, text: &str) -> Result<bool> {
        self.add(" ")?;
        self.escape(text, false, true)?;
        self.add(" |")?;
        Ok(!text.trim().is_empty())
    }

    fn divider(&mut self, width: usize) -> Result<()> {
        self.add("\n|")?;
        for _ in 0..width {
            self.add(" --- |")?;
        }
        Ok(())
    }

    fn word_table(&mut self, rows: &[Value]) -> Result<bool> {
        let mut width = 0;
        for row in rows {
            width = width.max(array(row)?.len());
        }
        if width == 0 {
            return Ok(false);
        }
        self.add("|")?;
        for i in 1..=width {
            self.cell(&format!("C{i}"))?;
        }
        self.divider(width)?;
        let mut readable = false;
        for row in rows {
            self.add("\n|")?;
            let cells = array(row)?;
            for i in 0..width {
                let text = match cells.get(i) {
                    Some(v) => v.as_str().ok_or(INVALID)?,
                    None => "",
                };
                readable |= self.cell(text)?;
            }
        }
        Ok(readable)
    }

    fn workbook(&mut self, mut blocks: &[Value]) -> Result<bool> {
        let mut readable = false;
        while let Some(first) = blocks.first() {
            let name = string(first, "sheet")?;
            self.add("<sheet")?;
            self.attr("name", name)?;
            if string(first, "type")? == "empty_sheet" {
                self.add(" empty=\"true\"/>")?;
                blocks = &blocks[1..];
                continue;
            }
            let columns = array(&first["cells"])?;
            self.add(">\n| 行 |")?;
            for cell in columns {
                let mut n = number(cell, "column")?;
                let mut label = String::new();
                while n > 0 {
                    n -= 1;
                    label.insert(0, (b'A' + (n % 26) as u8) as char);
                    n /= 26;
                }
                self.cell(&label)?;
            }
            self.divider(1 + columns.len())?;
            while let Some(row) = blocks.first() {
                if string(row, "sheet")? != name {
                    break;
                }
                if string(row, "type")? != "row" {
                    return Err(INVALID);
                }
                let cells = array(&row["cells"])?;
                if cells.len() != columns.len() {
                    return Err(INVALID);
                }
                self.add(&format!("\n| {} |", number(row, "row")?))?;
                for (cell, column) in cells.iter().zip(columns) {
                    if cell["column"] != column["column"] {
                        return Err(INVALID);
                    }
                    let value = cell.get("value").ok_or(INVALID)?;
                    readable |= self.cell(if value.is_null() {
                        ""
                    } else {
                        value.as_str().ok_or(INVALID)?
                    })?;
                }
                blocks = &blocks[1..];
            }
            self.add("\n</sheet>")?;
        }
        Ok(readable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(format: &'static str, blocks: Vec<Value>) -> Document {
        Document::from(ParsedDocument {
            format,
            blocks,
            status: "complete",
            warnings: vec![],
        })
    }
    fn text(s: &str) -> Document {
        doc("text", vec![json!({"type":"text","text":s})])
    }

    #[test]
    fn escaped_documents_round_trip_as_separate_elements() {
        let docs = Document::combine(vec![
            text(" a\r\n</document>&\u{c}"),
            doc("docx",vec![json!({"type":"table","rows":[["a\\|b\nc",""],["last"]]})]),
            doc("xlsx",vec![json!({"type":"empty_sheet","sheet":"Empty"}),
              json!({"type":"row","sheet":"a\"&\t","row":4,"cells":[{"column":26,"value":null},{"column":27,"value":"0"}]})]),
            Document::from(ParsedDocument{format:"pdf",status:"partial",blocks:vec![json!({"type":"page","page":3,"text":"data"})],
                warnings:vec![json!({"code":"no_text_layer","page":2,"extra":"private"})]})
        ]).unwrap();
        let params = [("currency".into(), json!("CNY"))].into();
        let payload: Value =
            serde_json::from_str(&input(&docs, Some("criteria"), &params, &mut None).unwrap())
                .unwrap();
        assert_eq!(payload["parameters"]["currency"], "CNY");
        assert_eq!(payload["text"], "criteria");
        let s = payload["document"].as_str().unwrap();
        let tree = roxmltree::Document::parse(s).unwrap();
        let parts: Vec<_> = tree
            .root_element()
            .children()
            .filter(|n| n.is_element())
            .collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(
            parts[0].first_child().unwrap().text(),
            Some(" a\n</document>&\\u{C}")
        );
        let table = parts[1].first_child().unwrap().text().unwrap();
        assert!(table.contains(r"a\\\|b\nc"));
        assert!(table.ends_with("| last |  |"));
        assert_eq!(
            parts[2].first_child().unwrap().attribute("empty"),
            Some("true")
        );
        let sheet = parts[2].last_child().unwrap();
        assert_eq!(sheet.attribute("name"), Some("a\"&\t"));
        assert!(sheet
            .text()
            .unwrap()
            .contains("| 行 | Z | AA |\n| --- | --- | --- |\n| 4 |  | 0 |"));
        assert_eq!(
            parts[3].first_child().unwrap().attribute("number"),
            Some("3")
        );
        assert_eq!(
            parts[3]
                .descendants()
                .find(|n| n.has_tag_name("warning"))
                .unwrap()
                .attribute("page"),
            Some("2")
        );
        assert!(!s.contains("private"));
    }

    #[test]
    fn reject_empty_second_part_and_bound_final_json_after_escaping() {
        let docs = Document::combine(vec![
            text("first"),
            doc("xlsx", vec![json!({"type":"empty_sheet","sheet":"empty"})]),
        ])
        .unwrap();
        let mut detail = None;
        assert_eq!(
            input(&docs, None, &Default::default(), &mut detail),
            Err(INVALID)
        );
        assert_eq!(detail.as_deref(), Some("#2"));
        let encode = |s: &str| input(&text(s), None, &Default::default(), &mut None);
        let mut s = "\"&中".to_owned();
        s.push_str(&"x".repeat(LIMIT - encode(&s).unwrap().len()));
        assert_eq!(encode(&s).unwrap().len(), LIMIT);
        s.push('x');
        assert_eq!(encode(&s), Err(LARGE));
        assert_eq!(encode(&"&".repeat(LIMIT / 4)), Err(LARGE));
    }
}
