#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Setup,
    Capture,
    Verify,
    Model,
    Workflow { key: &'static str, document: Option<usize> },
    Copy,
    ApplyUnknown,
}

impl Failure {
    pub fn workflow_step(error: &'static str, detail: Option<&str>, builtin: bool) -> Self {
        use synumi_refinement::modules::workflow::file_error_key;
        // Never forward arbitrary script or provider diagnostics to the review window.
        let key = match error {
            "workflowModelFailed" if builtin => return Self::Model,
            "workflowProgramFailed" => file_error_key(detail.unwrap_or_default()).unwrap_or(error),
            "workflowSampleRequired" => "workflowInputFormInvalid",
            "workflowDocumentInvalid" | "workflowDocumentTooLarge" | "workflowModelContextLimit"
            | "workflowMissingField" | "workflowModelModality" | "workflowModelRequired"
            | "workflowModelFailed" | "workflowDependenciesNotPrepared" | "workflowInvalidScript"
            | "workflowOutputTextRequired" | "workflowAmbiguousField" | "workflowInvalidRoute"
            | "workflowInputRequired" | "workflowInputModalities" | "workflowInvalidMedia"
            | "workflowFileSourceRequired" | "workflowWorkspaceFailed" | "workflowResultImagesInvalid" => error,
            _ => file_error_key(error).unwrap_or("workflowOperationFailed"),
        };
        let document = if key == "workflowDocumentInvalid" {
            detail.and_then(|s| s.strip_prefix('#')).and_then(|n| n.parse().ok())
        } else {
            None
        };
        Self::Workflow { key, document }
    }

    pub fn message_key(self) -> &'static str {
        match self {
            Self::Setup => "workerSetup",
            Self::Capture => "captureFailed",
            Self::Verify => "verifyFailed",
            Self::Workflow { key, .. } => key,
            Self::Model => "refinementFailed",
            Self::Copy => "workflowCopyFailed",
            Self::ApplyUnknown => "applyUnknown",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Setup => "Open the Dashboard to configure the provider and credentials.",
            Self::Capture => "Could not read the input. Copy the draft and run the workflow again from the list.",
            Self::Verify => "The original input could not be verified. Review the current draft again.",
            Self::Workflow { .. } => "The workflow failed. Check Recent runs in the Dashboard.",
            Self::Model => "Could not refine the draft. Check the preview's API settings and connection.",
            Self::Copy => "Could not copy the workflow result.",
            Self::ApplyUnknown => "Could not confirm the update. Check the original input before continuing. Synumi did not send it.",
        }
    }
}
