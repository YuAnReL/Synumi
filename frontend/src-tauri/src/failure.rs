#[derive(Clone, Copy, Debug)]
pub enum Failure {
    Setup,
    Capture,
    Verify,
    Model,
    File(&'static str),
    Copy,
    ApplyUnknown,
}

impl Failure {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Setup => "workerSetup",
            Self::Capture => "captureFailed",
            Self::Verify => "verifyFailed",
            Self::File(key) => key,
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
            Self::File(_) => "Check the document and its extraction settings in the Dashboard.",
            Self::Model => "Could not refine the draft. Check the preview's API settings and connection.",
            Self::Copy => "Could not copy the workflow result.",
            Self::ApplyUnknown => "Could not confirm the update. Check the original input before continuing. Synumi did not send it.",
        }
    }
}
