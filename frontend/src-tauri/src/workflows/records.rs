use super::test_cases::{CaseAddress, CaseSource, TestCase};
use super::{definition_path, read_report, valid_id, AppHandle, DebugRun, ModuleHost, Workflows};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};
use synumi_refinement::modules::workflow::{self, TestExpectation, Workflow, MAX_SAMPLE_MEDIA};

#[derive(Deserialize)]
pub(super) struct ReportAddress {
    pub id: String,
    pub session: String,
    pub workflow: Option<String>,
}

#[derive(Deserialize)]
struct Replay {
    record: ReportAddress,
    workflow: Workflow,
    profile: Option<String>,
    #[serde(default)]
    max_output_tokens: synumi_refinement::OutputTokenLimit,
    #[serde(default)]
    node_efforts: synumi_refinement::NodeEfforts,
}

#[derive(Deserialize)]
struct Adopt {
    record: ReportAddress,
    address: CaseAddress,
    revision: Option<String>,
}

impl Workflows {
    pub(super) fn record_directory(
        &self,
        address: &ReportAddress,
    ) -> Result<PathBuf, &'static str> {
        if !valid_id(&address.id) || !valid_id(&address.session) {
            return Err("workflowInvalidRequest");
        }
        match address.workflow.as_deref() {
            Some(id) => Ok(self
                .root
                .join("runs")
                .join(&self.saved(id)?.id)
                .join(&address.id)),
            None => self.trial_directory(&address.session, &address.id),
        }
    }

    pub(super) fn report_view(&self, value: &Value) -> Result<Value, &'static str> {
        let address: ReportAddress = addressed(value)?;
        let directory = self.record_directory(&address)?;
        let record = read_report(&directory)?;
        let definition = workflow::trace_workflow(&directory.join("trace"))
            .ok()
            .or_else(|| {
                let id = address.workflow.as_deref()?;
                let revision = record["revision"].as_str().filter(|rev| valid_id(rev))?;
                workflow::bundle::read_directory(&definition_path(&self.root, id, revision)).ok()
            });
        Ok(json!({"workflow":definition,"record":record}))
    }

    pub(super) fn report_node(&self, value: &Value) -> Result<Value, &'static str> {
        let directory = self.record_directory(&addressed(&value["record"])?)?;
        let node = value["node"].as_str().ok_or("workflowInvalidRequest")?;
        let record = read_report(&directory)?;
        Ok(node_details(&directory, &record, node).unwrap_or_default())
    }

    pub(super) fn report_media(&self, value: &Value) -> Result<Value, &'static str> {
        let directory = self.record_directory(&addressed(&value["record"])?)?;
        let name = value["name"]
            .as_str()
            .filter(|name| {
                name.strip_prefix("media-").is_some_and(|hash| {
                    hash.len() == 43
                        && hash
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                })
            })
            .ok_or("workflowInvalidRequest")?;
        let bytes = workflow::read_workspace_file(&directory.join("trace"), name, MAX_SAMPLE_MEDIA)
            .map_err(|_| "workflowReadFailed")?;
        Ok(json!(STANDARD.encode(bytes)))
    }

    pub(super) fn case_from_record(
        &self,
        address: &ReportAddress,
    ) -> Result<TestCase, &'static str> {
        let directory = self.record_directory(address)?;
        let record = read_report(&directory)?;
        let sample = workflow::trace_sample(&directory.join("trace"))
            .map_err(|e| if e.to_string() == "workflowFileReselect" { "workflowFileReselect" } else { "workflowReplayUnavailable" })?;
        let mut case = TestCase::new(sample, CaseSource::History);
        let expectation = serde_json::from_value::<TestExpectation>(
            record["test_evaluation"]["expectation"].clone(),
        )
        .ok()
        .filter(|expectation| expectation.validate().is_ok());
        case.set_expectation(expectation, CaseSource::History);
        Ok(case)
    }

    pub(super) async fn replay(
        &self,
        app: &AppHandle,
        host: &ModuleHost,
        value: Value,
    ) -> Result<Value, &'static str> {
        let Replay {
            record,
            workflow,
            profile,
            max_output_tokens,
            node_efforts,
        } = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
        let case = self.case_from_record(&record)?;
        let run = DebugRun {
            choose_file: false,
            session: record.session,
            workflow_id: record.workflow,
            source: None,
            profile,
            max_output_tokens,
            node_efforts,
            workflow,
            sample: case.sample.clone(),
            real_actions: false,
            author: None,
            test_case: Some(Arc::new(case)),
            replay_of: Some(record.id),
        };
        self.debug(app, host, run).await
    }

    pub(super) fn adopt_test_case(&self, value: Value) -> Result<Value, &'static str> {
        let Adopt {
            record,
            address,
            revision,
        } = serde_json::from_value(value).map_err(|_| "workflowInvalidRequest")?;
        if record.session != address.session
            || record
                .workflow
                .as_ref()
                .is_some_and(|id| address.workflow.as_ref() != Some(id))
        {
            return Err("workflowInvalidRequest");
        }
        let case = self.case_from_record(&record)?;
        self.update_test_case(&address, revision.as_deref(), &case)?;
        Ok(case.view())
    }
}

fn addressed(value: &Value) -> Result<ReportAddress, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "workflowInvalidRequest")
}

pub(super) fn node_details(directory: &std::path::Path, record: &Value, id: &str) -> Option<Value> {
    let node = record["report"]["nodes"]
        .as_array()?
        .iter()
        .find(|node| node["id"] == id)?;
    let mut node = node.clone();
    if let Ok(trace) = workflow::trace_node(&directory.join("trace"), id) {
        if let Some(input) = trace.input {
            node["input"] = json!(input);
        }
        if let Some(output) = trace.output {
            node["output"] = json!(output);
        }
    }
    Some(node)
}
