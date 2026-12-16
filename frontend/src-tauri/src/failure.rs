#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Setup,
    Capture,
    Verify,
    Model,
    WorkflowInput { key: &'static str, document: Option<usize> },
    Copy,
    ApplyUnknown,
}

impl Failure {
    pub fn workflow_step(error: &'static str, detail: Option<&str>) -> Option<Self> {
        // Never forward arbitrary script or provider diagnostics to the review window.
        let key = match error {
            "workflowDocumentInvalid" | "workflowDocumentTooLarge" | "workflowModelContextLimit"
            | "workflowMissingField" | "workflowModelModality" => error,
            _ => synumi_refinement::modules::workflow::file_error_key(detail.unwrap_or(error))?,
        };
        let document = if key == "workflowDocumentInvalid" {
            detail.and_then(|s| s.strip_prefix('#')).and_then(|n| n.parse().ok())
        } else {
            None
        };
        Some(Self::WorkflowInput { key, document })
    }

    pub fn message_key(self) -> &'static str {
        match self {
            Self::Setup => "workerSetup",
            Self::Capture => "captureFailed",
            Self::Verify => "verifyFailed",
            Self::WorkflowInput { key, .. } => key,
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
            Self::WorkflowInput { .. } => "Check the workflow inputs and model settings in the Dashboard.",
            Self::Model => "Could not refine the draft. Check the preview's API settings and connection.",
            Self::Copy => "Could not copy the workflow result.",
            Self::ApplyUnknown => "Could not confirm the update. Check the original input before continuing. Synumi did not send it.",
        }
    }
}
