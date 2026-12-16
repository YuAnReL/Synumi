use super::acquisition::choose_file;
use serde_json::{json, Value};
use std::{collections::HashSet, path::PathBuf};
use synumi_refinement::modules::workflow;
use tauri::AppHandle;

// Form and conversation summaries never contain cell values or document text.
pub(crate) fn document_summary(file: &workflow::FileSnapshot) -> Option<Value> {
    if let Some(code) = file.document_error() {
        return Some(json!({"status":"unavailable", "code":code}));
    }
    file.document().map(summary)
}

pub(crate) fn input_summary(data: &workflow::Data) -> Option<Value> {
    data.document
        .as_ref()
        .and_then(workflow::Document::parsed)
        .map(summary)
        .or_else(|| data.file.as_ref().and_then(document_summary))
}

pub(crate) async fn select_input(
    path: PathBuf,
    modality: workflow::Modality,
) -> Result<workflow::Data, &'static str> {
    let mut data = workflow::Data::default();
    match modality {
        workflow::Modality::Document => {
            let upload =
                tauri::async_runtime::spawn_blocking(move || workflow::read_document_upload(&path))
                    .await
                    .map_err(|_| "document_invalid")?
                    .map_err(upload_error)?;
            data.document = Some(upload.document.into());
        }
        workflow::Modality::File => data.file = Some(upload_attachment(path).await?),
        _ => return Err("workflowInputModalities"),
    }
    Ok(data)
}

fn summary(doc: &workflow::ParsedDocument) -> Value {
    let mut warnings = Vec::new();
    for warning in &doc.warnings {
        if let Some(code) = warning["code"].as_str() {
            if !warnings.contains(&code) {
                warnings.push(code);
            }
        }
    }
    let count = if doc.format == "xlsx" {
        doc.blocks
            .iter()
            .filter_map(|block| block["sheet"].as_str())
            .collect::<HashSet<_>>()
            .len()
    } else {
        doc.blocks.len()
    };
    json!({
        "format":doc.format, "status":doc.status, "count":count,
        "warnings":warnings, "warning_count":doc.warnings.len(),
        "missing_pages":doc.warnings.iter().filter_map(|w| w["page"].as_u64()).take(12).collect::<Vec<_>>(),
    })
}

pub(super) fn excerpt(doc: &workflow::ParsedDocument) -> String {
    let mut remaining = 1000;
    let mut output = String::new();
    let mut append = |text: &str| {
        let start = output.len();
        output.extend(text.chars().take(remaining));
        remaining -= output[start..].chars().count();
        remaining > 0
    };
    for block in &doc.blocks {
        if let Some(text) = block["text"].as_str() {
            if !append(text) || !append("\n") {
                break;
            }
        } else if let Some(rows) = block["rows"].as_array() {
            for row in rows.iter().filter_map(Value::as_array) {
                for cell in row {
                    if !append(cell.as_str().unwrap_or_default()) || !append("\t") {
                        return output;
                    }
                }
                if !append("\n") {
                    return output;
                }
            }
        } else if let Some(sheet) = block["sheet"].as_str() {
            if !append(sheet) {
                break;
            }
            if let Some(cells) = block["cells"].as_array() {
                for cell in cells {
                    if !append("\t") || !append(cell["value"].as_str().unwrap_or_default()) {
                        return output;
                    }
                }
            }
            if !append("\n") {
                break;
            }
        }
    }
    output
}

pub(crate) fn upload_error(code: &'static str) -> &'static str {
    match code {
        "document_unsupported" => "documentUploadUnsupported",
        "document_limit" => "documentUploadLimit",
        _ => code,
    }
}

pub(crate) async fn upload_attachment(
    path: PathBuf,
) -> Result<workflow::FileSnapshot, &'static str> {
    tauri::async_runtime::spawn_blocking(move || workflow::read_attachment(&path))
        .await
        .map_err(|_| "document_invalid")?
        .map_err(upload_error)
}

fn document_preview(upload: &workflow::DocumentUpload) -> Value {
    json!({
        "file":{"name":upload.name, "size":upload.size},
        "document":summary(&upload.document),
        "excerpt":excerpt(&upload.document),
    })
}

pub(super) async fn preview_upload(path: PathBuf) -> Result<Value, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        workflow::read_document_upload(&path).map(|upload| document_preview(&upload))
    })
    .await
    .map_err(|_| "document_invalid")?
    .map_err(upload_error)
}

pub(super) async fn choose_input(
    app: &AppHandle,
    mode: Option<&str>,
) -> Result<Value, &'static str> {
    let selected = choose_file(app).await?;
    let Some(path) = selected.as_str() else {
        return Ok(Value::Null);
    };
    match mode {
        Some("document") => {
            let mut preview = preview_upload(PathBuf::from(path)).await?;
            preview["path"] = selected;
            Ok(preview)
        }
        Some("attachment") => {
            let file = upload_attachment(PathBuf::from(path)).await?;
            Ok(json!({"path":path, "name":file.name(), "document":document_summary(&file)}))
        }
        _ => Ok(selected),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_local_preview_includes_an_excerpt_and_it_is_bounded_by_characters() {
        let path = std::env::temp_dir().join(format!("{}.txt", uuid::Uuid::new_v4()));
        std::fs::write(&path, format!("{}private-end", "测".repeat(1200))).unwrap();
        let selected = workflow::read_document_upload(&path).unwrap();
        let file = workflow::read_attachment(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let result = document_preview(&selected);
        assert_eq!(result["excerpt"], "测".repeat(1000));
        assert_eq!(result["document"], document_summary(&file).unwrap());
        assert!(!result["document"].to_string().contains('测'));
        assert!(!result.to_string().contains("private-end"));
        assert!(!result.to_string().contains(path.to_str().unwrap()));
    }
}
