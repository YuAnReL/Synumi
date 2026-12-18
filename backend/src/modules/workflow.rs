mod acquisition;
pub mod bundle;
mod definition;
mod dependencies;
mod executor;
mod file_input;
mod documents;
mod document_prompt;
pub use documents::{file_error_key, ParsedDocument};
pub use file_input::{acquire_document, acquire_raw_file, read_attachment, read_document_upload, read_form_upload, Document, DocumentUpload, FileSnapshot, MAX_FILE};
mod media;
mod module_loader;
mod parameters;
mod polish;
mod program;
mod testing;
mod trace;
mod validation;
pub use validation::ValidationIssue;
#[cfg(test)]
mod tests;
mod workspace;

pub use acquisition::{
    acquire_input, input_data_modalities, submit_form_input, validate_acquired_input, FailedCheck, InputDiagnostic, InputFault, InputMismatch,
    InputMiss, InputOutcome, InputRead,
};
pub use definition::*;
pub use dependencies::{
    prepare_dependencies, prepared_dependencies, Dependencies, PreparedDependencies,
};
pub use executor::{check_model, execute, execute_prepared, execute_recorded, Model, Report, Run};
pub use media::{
    acquire_bytes, acquire_file, capabilities, file as file_input, read_bounded,
    sample as sample_input, Sample, MAX_SAMPLE_MEDIA,
};
pub use parameters::{Parameter, Parameters};
pub use polish::{default_polish, upgrade_polish_draft, upgrade_polish_input};
pub use testing::{TestExpectation, TestRule};
pub use trace::{trace_node, trace_sample, trace_workflow, RunTrace};
pub use workspace::read_workspace_file;


mod author;
pub use author::*;
use serde_json::{json, Value};

pub(crate) fn schema(name: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "strict": true, "schema": {
        "type":"object", "properties":properties,"required":required,"additionalProperties":false
    }})
}
