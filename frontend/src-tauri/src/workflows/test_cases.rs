use super::{settings, valid_id, Workflows};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use synumi_refinement::modules::workflow::{self, Sample, TestExpectation, MAX_SAMPLE_MEDIA};
use uuid::Uuid;

const CASE_LIMIT: usize = 8 * MAX_SAMPLE_MEDIA.div_ceil(3) + 2 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CaseSource {
    User,
    Agent,
    History,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TestCase {
    pub id: String,
    pub revision: String,
    pub sample: Sample,
    pub input_source: CaseSource,
    pub expectation: Option<TestExpectation>,
    pub expectation_source: Option<CaseSource>,
}

impl TestCase {
    pub fn new(sample: Sample, input_source: CaseSource) -> Self {
        Self {
            id: uuid(),
            revision: uuid(),
            sample,
            input_source,
            expectation: None,
            expectation_source: None,
        }
    }

    pub fn revise(&mut self) {
        self.revision = uuid();
    }

    pub fn set_expectation(&mut self, expectation: Option<TestExpectation>, source: CaseSource) {
        self.expectation_source = expectation.as_ref().map(|_| source);
        self.expectation = expectation;
    }

    pub fn view(&self) -> Value {
        json!({"id":self.id,"revision":self.revision,"input_source":self.input_source,
            "text":self.sample.text,"has_audio":self.sample.audio.is_some(),
            "has_vision":self.sample.vision.is_some(),"expectation":self.expectation,
            "expectation_source":self.expectation_source})
    }

    pub fn snapshot(&self) -> Value {
        json!({"id":self.id,"revision":self.revision,"input_source":self.input_source,
            "expectation":self.expectation,"expectation_source":self.expectation_source})
    }
}

#[derive(Deserialize)]
pub(super) struct CaseAddress {
    pub session: String,
    pub workflow: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CaseEdit {
    pub address: CaseAddress,
    pub revision: Option<String>,
    pub sample: Sample,
    pub expectation: Option<TestExpectation>,
    #[serde(default)]
    pub keep_audio: bool,
    #[serde(default)]
    pub keep_vision: bool,
}

impl Workflows {
    pub(super) fn case_path(&self, address: &CaseAddress) -> Result<PathBuf, &'static str> {
        if !valid_id(&address.session) {
            return Err("workflowInvalidRequest");
        }
        if let Some(id) = &address.workflow {
            return Ok(self.saved_case_path(&self.saved(id)?.id));
        }
        Ok(self
            .root
            .join("trials")
            .join(&address.session)
            .join(".synumi-test-case.json"))
    }

    pub(super) fn saved_case_path(&self, id: &str) -> PathBuf {
        self.root.join("test-cases").join(format!("{id}.json"))
    }

    pub(super) fn load_test_case(
        &self,
        address: &CaseAddress,
    ) -> Result<Option<TestCase>, &'static str> {
        read_case(&self.case_path(address)?)
    }

    pub(super) fn edit_test_case(&self, edit: CaseEdit) -> Result<Value, &'static str> {
        let CaseEdit {
            address,
            revision,
            mut sample,
            expectation,
            keep_audio,
            keep_vision,
        } = edit;
        if let Some(expectation) = &expectation {
            expectation.validate()?;
        }
        let path = self.case_path(&address)?;
        let _lock = self.test_cases.lock().unwrap();
        let prior = read_case(&path)?;
        if prior.as_ref().map(|case| case.revision.as_str()) != revision.as_deref() {
            return Err("workflowTestCaseChanged");
        }
        if let Some(prior) = &prior {
            if keep_audio && sample.audio.is_none() {
                sample.audio = prior.sample.audio.clone();
            }
            if keep_vision && sample.vision.is_none() {
                sample.vision = prior.sample.vision.clone();
            }
        }
        sample.validate()?;
        let mut case = prior.unwrap_or_else(|| TestCase::new(Sample::default(), CaseSource::User));
        if case.sample != sample {
            case.sample = sample;
            case.input_source = CaseSource::User;
        }
        if case.expectation != expectation {
            case.set_expectation(expectation, CaseSource::User);
        }
        case.revise();
        write_case(&path, &case)?;
        Ok(case.view())
    }

    pub(super) fn update_test_case(
        &self,
        address: &CaseAddress,
        revision: Option<&str>,
        case: &TestCase,
    ) -> Result<(), &'static str> {
        let path = self.case_path(address)?;
        let _lock = self.test_cases.lock().unwrap();
        if read_case(&path)?
            .as_ref()
            .map(|case| case.revision.as_str())
            != revision
        {
            return Err("workflowTestCaseChanged");
        }
        write_case(&path, case)
    }
}

pub(super) fn read_case(path: &Path) -> Result<Option<TestCase>, &'static str> {
    match workflow::read_bounded(path, CASE_LIMIT) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "workflowReadFailed"),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("workflowReadFailed"),
    }
}

pub(super) fn write_case(path: &Path, case: &TestCase) -> Result<(), &'static str> {
    let data = serde_json::to_vec(case).map_err(|_| "workflowSaveFailed")?;
    if data.len() > CASE_LIMIT {
        return Err("workflowFileTooLarge");
    }
    fs::create_dir_all(path.parent().ok_or("workflowSaveFailed")?)
        .map_err(|_| "workflowSaveFailed")?;
    settings::replace(path, &data).map_err(|_| "workflowSaveFailed")
}

fn uuid() -> String {
    Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_user_expectation_when_an_agent_writes_using_an_old_revision() {
        let root = std::env::temp_dir().join(format!("synumi-test-case-{}", uuid()));
        let address = CaseAddress {
            session: uuid(),
            workflow: Some(super::super::DEFAULT_WORKFLOW_ID.into()),
        };
        let workflow =
            Workflows::load(&root, settings::DEFAULT_SHORTCUT.into(), Value::Null).unwrap();
        let first = TestCase::new(
            Sample {
                text: Some("first input".into()),
                ..Default::default()
            },
            CaseSource::Agent,
        );
        workflow.update_test_case(&address, None, &first).unwrap();
        let mut user = workflow.load_test_case(&address).unwrap().unwrap();
        user.set_expectation(
            Some(TestExpectation::Text {
                text: "user's expectation".into(),
            }),
            CaseSource::User,
        );
        user.revise();
        workflow
            .update_test_case(&address, Some(&first.revision), &user)
            .unwrap();
        assert_eq!(
            workflow.update_test_case(&address, Some(&first.revision), &first),
            Err("workflowTestCaseChanged")
        );
        let reopened =
            Workflows::load(&root, settings::DEFAULT_SHORTCUT.into(), Value::Null).unwrap();
        let case = reopened.load_test_case(&address).unwrap().unwrap();
        assert_eq!(case.sample.text.as_deref(), Some("first input"));
        assert_eq!(case.expectation, user.expectation);
        fs::remove_dir_all(root).unwrap();
    }
}
