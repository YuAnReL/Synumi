use crate::{
    account::{Account, CHATGPT_LOGIN_EXPIRED},
    desktop, failure::Failure, input::TextInput, model_settings::ModelSettings,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use synumi_refinement::{
    api_provider,
    modules::workflow::{self, AuthorAction, AuthorError, AuthorRequest, Data, Modality, Requirements, Run, Workflow},
    Client, Error as ProviderError, Settings as ProviderSettings,
};


fn connection_error(error: ProviderError) -> &'static str {
    match error {
        ProviderError::Authorization => "providerConnectionAuthorization",
        ProviderError::AccessDenied => "providerConnectionAccessDenied",
        ProviderError::BadRequest | ProviderError::ContextLimit => "providerConnectionBadRequest",
        ProviderError::NotFound => "providerConnectionNotFound",
        ProviderError::RateLimited => "providerConnectionRateLimited",
        ProviderError::ServiceUnavailable => "providerConnectionUnavailable",
        ProviderError::Timeout | ProviderError::ResponseTimeout => "providerConnectionTimeout",
        ProviderError::OutputLimit => "providerConnectionOutputLimit",
        ProviderError::UnexpectedTool => "providerConnectionUnexpectedTool",
        ProviderError::Incomplete => "providerConnectionIncomplete",
        ProviderError::Output => "providerConnectionOutput",
        ProviderError::InvalidDraft | ProviderError::Request => "providerConnectionFailed",
    }
}

fn author_error(error: ProviderError) -> &'static str {
    match error {
        ProviderError::Timeout => "workflowAgentNoResponse",
        ProviderError::ResponseTimeout => "workflowAgentResponseTimeout",
        ProviderError::Authorization | ProviderError::AccessDenied => "workflowAgentAuthorization",
        ProviderError::BadRequest | ProviderError::NotFound => "workflowAgentModel",
        ProviderError::RateLimited => "workflowAgentRateLimited",
        ProviderError::ServiceUnavailable | ProviderError::Request => "workflowAgentUnavailable",
        ProviderError::OutputLimit => "workflowAgentOutputLimit",
        ProviderError::UnexpectedTool => "workflowAgentUnexpectedTool",
        ProviderError::Incomplete => "workflowAgentIncomplete",
        ProviderError::Output => "workflowAgentInvalid",
        ProviderError::InvalidDraft => "workflowInvalidRequest",
        ProviderError::ContextLimit => "workflowAgentContextLimit",
    }
}

pub struct ModuleHost {
    pub input: TextInput,
    client: Client,
    account: Account,
    model_settings: ModelSettings,
    profile_directory: PathBuf,
    dependency_directory: PathBuf,
    dependency_lock: tokio::sync::Mutex<()>,
    settings_lock: tokio::sync::Mutex<()>,
}

impl ModuleHost {
    pub fn new(directory: PathBuf, legacy: PathBuf) -> Result<Self, Failure> {
        let settings = match env::var_os("WORD_REFINER_TAURI_SETTINGS") {
            Some(file) => {
                let file = PathBuf::from(file);
                if !file.is_absolute() || !file.is_file() {
                    return Err(Failure::Setup);
                }
                file
            }
            None => directory.join("provider.json"),
        };
        Ok(Self {
            input: TextInput::new()?,
            client: Client::new().map_err(|_| Failure::Setup)?,
            account: Account::new(directory.clone(), legacy.clone()),
            profile_directory: directory.join("modules").join("providers"),
            dependency_directory: directory.join("modules").join("npm-cache-v1"),
            dependency_lock: tokio::sync::Mutex::new(()),
            model_settings: ModelSettings::new(directory, legacy, settings),
            settings_lock: tokio::sync::Mutex::new(()),
        })
    }

    pub async fn desktop_settings(
        &self,
        action: &str,
        value: Value,
    ) -> Result<Value, &'static str> {
        let guard = self
            .settings_lock
            .try_lock()
            .map_err(|_| "Another settings action is in progress.")?;
        match action {
            "model_get" => self.model_settings.read(),
            "model_save" => {
                let settings = &value["settings"];
                if settings["provider"] == "openai_chatgpt" {
                    let model = settings["model"].as_str().ok_or("providerFieldsInvalid")?;
                    self.account.authorization(model).await?;
                }
                self.model_settings.save(value)
            }
            "model_test" => {
                let revision = value.as_str().ok_or("providerConnectionChanged")?;
                let settings = self
                    .model_settings
                    .configured_at_revision(revision)
                    .map_err(|_| "providerConnectionChanged")?;
                if !api_provider(&settings.provider) {
                    return Err("providerConnectionFailed");
                }
                let secret = self
                    .model_settings
                    .authorization(&settings)
                    .map_err(|_| "providerConnectionAuthorization")?;
                drop(guard);
                let tested = workflow::check_model(&self.client, &settings, secret.as_deref()).await;
                self.model_settings
                    .configured_at_revision(revision)
                    .map_err(|_| "providerConnectionChanged")?;
                tested.map_err(connection_error)?;
                Ok(Value::Null)
            }
            _ => self.account.settings(action, value).await,
        }
    }

    pub async fn startup(&self, enabled: Option<bool>) -> Result<Value, &'static str> {
        let executable = env::current_exe().map_err(|_| "The app path is unavailable.")?;
        if cfg!(debug_assertions)
            || env::var_os("WORD_REFINER_TAURI_SETTINGS").is_some()
            || env::var_os("WORD_REFINER_TAURI_DATA").is_some()
        {
            return if enabled.is_none() {
                Ok(json!({"available":false,"enabled":false}))
            } else {
                Err("Startup needs a standalone build with permanent provider settings.")
            };
        }
        desktop::startup(&executable, enabled)
    }

    async fn provider(&self) -> Result<(ProviderSettings, Option<String>), &'static str> {
        let setup = Failure::Setup.message_key();
        let _guard = self.settings_lock.try_lock().map_err(|_| setup)?;
        let settings = self
            .model_settings
            .configured()
            .map_err(|_| setup)?;
        let secret = self.secret(&settings).await.map_err(|error| {
            if error == CHATGPT_LOGIN_EXPIRED { error } else { setup }
        })?;
        Ok((settings, secret))
    }

    async fn secret(&self, settings: &ProviderSettings) -> Result<Option<String>, &'static str> {
        if settings.provider == "openai_chatgpt" {
            self.account.authorization(&settings.model).await.map(Some)
        } else {
            self.model_settings.authorization(settings)
        }
    }

    pub async fn author_workflow(
        &self,
        request: &AuthorRequest,
        profile: Option<&str>,
        notes: &Requirements,
        context: &Value,
        diagnostics: &mut workflow::AuthorDiagnostics,
    ) -> Result<AuthorAction, AuthorError<&'static str>> {
        let (settings, secret) = self.provider().await.map_err(AuthorError::Provider)?;
        let capabilities = self.workflow_capabilities(profile).unwrap_or_default();
        let reply = workflow::author_with_diagnostics(
            &self.client,
            &settings,
            secret.as_deref(),
            request,
            &capabilities,
            notes,
            context,
            diagnostics,
        )
        .await
        .map_err(|error| match error {
            AuthorError::Provider(error) => AuthorError::Provider(author_error(error)),
            AuthorError::Invalid(issue) => AuthorError::Invalid(issue),
        })?;
        reply.checked(request, context["state"]["revision"].as_str())
            .map_err(AuthorError::Invalid)
    }

    pub async fn run_workflow(
        &self,
        workflow: &Workflow,
        input: Data,
        workspace: &Path,
        trace_directory: &Path,
        profile: Option<&str>,
        max_output_tokens: synumi_refinement::OutputTokenLimit,
        real_actions: bool,
    ) -> Run {
        let trace = workflow::RunTrace::start(workspace, trace_directory, workflow, &input).ok();
        let prepared = match &workflow.dependencies {
            Some(dependencies) => match workflow::prepared_dependencies(&self.dependency_directory, dependencies) {
                Ok(prepared) => Some(prepared),
                Err(_) => return Run::input_error(workflow, "workflowDependenciesNotPrepared"),
            },
            None => None,
        };
        let selection = if workflow
            .nodes
            .iter()
            .any(|node| node.kind.model_modalities().is_some())
        {
            match self.workflow_profile(profile) {
                Ok((settings, capabilities)) => {
                    let secret = self.secret(&settings).await.ok().flatten();
                    Some((settings.with_output_limit(max_output_tokens), capabilities, secret))
                }
                Err(_) => None,
            }
        } else {
            None
        };
        let model = selection
            .as_ref()
            .map(|(settings, capabilities, secret)| workflow::Model {
                client: &self.client,
                settings,
                secret: secret.as_deref(),
                capabilities,
            });
        workflow::execute_recorded(workflow, input, workspace, model, real_actions, prepared, trace.as_ref()).await
    }

    pub fn dependencies_ready(&self, workflow: &Workflow) -> bool {
        workflow.dependencies.as_ref().is_none_or(|dependencies| {
            workflow::prepared_dependencies(&self.dependency_directory, dependencies).is_ok()
        })
    }

    pub async fn prepare_dependencies(&self, dependencies: workflow::Dependencies) -> Value {
        let _guard = self.dependency_lock.lock().await;
        match tokio::time::timeout(std::time::Duration::from_secs(180),
            workflow::prepare_dependencies(&self.dependency_directory, dependencies)).await {
            Ok(Ok((dependencies, report))) => json!({"dependencies": dependencies, "report": report}),
            Ok(Err(error)) => json!({"error": error}),
            Err(_) => json!({"error_key": "workflowDependenciesTimeout"}),
        }
    }

    pub fn workflow_capabilities(
        &self,
        profile: Option<&str>,
    ) -> Result<Vec<Modality>, &'static str> {
        self.workflow_profile(profile)
            .map(|(_, capabilities)| capabilities)
    }

    fn workflow_profile(
        &self,
        profile: Option<&str>,
    ) -> Result<(ProviderSettings, Vec<Modality>), &'static str> {
        let (settings, verified) = match profile {
            Some(id) => {
                let profile = self.read_profile(id)?;
                let settings =
                    ProviderSettings::parse(&profile.settings).ok_or("workflowModelRequired")?;
                (settings, profile.verified)
            }
            None => (
                self.model_settings
                    .configured()
                    .map_err(|_| "workflowModelRequired")?,
                Vec::new(),
            ),
        };
        let capabilities = workflow::capabilities(&settings, &verified);
        Ok((settings, capabilities))
    }

    fn read_profile(&self, id: &str) -> Result<WorkflowProfile, &'static str> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err("workflowModelRequired");
        }
        let path = self.profile_directory.join(format!("{id}.json"));
        let bytes =
            workflow::read_bounded(&path, 64 * 1024).map_err(|_| "workflowModelRequired")?;
        serde_json::from_slice(&bytes).map_err(|_| "workflowModelRequired")
    }

    pub fn workflow_profiles(&self) -> Result<Value, &'static str> {
        let mut profiles = Vec::new();
        if let Ok(files) = fs::read_dir(&self.profile_directory) {
            for entry in files.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                    continue;
                }
                let Some(id) = path.file_stem().and_then(|name| name.to_str()) else {
                    continue;
                };
                let Ok(profile) = self.read_profile(id) else {
                    continue;
                };
                let Ok((settings, capabilities)) = self.workflow_profile(Some(id)) else {
                    continue;
                };
                profiles.push(json!({"id":id,"name":profile.name,"model":settings.model,"capabilities":capabilities}));
            }
        }
        profiles.sort_by(|first, second| first["name"].as_str().cmp(&second["name"].as_str()));
        Ok(
            json!({"default":self.workflow_capabilities(None).unwrap_or_default(),"profiles":profiles}),
        )
    }

    pub fn save_workflow_profile(&self, value: Value) -> Result<Value, &'static str> {
        let name = value["name"]
            .as_str()
            .filter(|name| {
                !name.trim().is_empty() && name.len() <= 240 && !name.contains(['\n', '\r', '\0'])
            })
            .ok_or("workflowInvalidName")?;
        let verified: Vec<Modality> = serde_json::from_value(value["verified"].clone())
            .map_err(|_| "workflowInvalidRequest")?;
        if verified.iter().any(|mode| matches!(mode, Modality::File | Modality::Document)) {
            return Err("workflowInvalidRequest");
        }
        let settings = self
            .model_settings
            .read()
            .map_err(|_| "workflowModelRequired")?;
        let profile = WorkflowProfile {
            name: name.into(),
            settings: settings["settings"].clone(),
            verified,
        };
        let bytes = serde_json::to_vec(&profile).map_err(|_| "workflowSaveFailed")?;
        fs::create_dir_all(&self.profile_directory).map_err(|_| "workflowSaveFailed")?;
        let id = uuid::Uuid::new_v4().to_string();
        crate::settings::replace(&self.profile_directory.join(format!("{id}.json")), &bytes)
            .map_err(|_| "workflowSaveFailed")?;
        Ok(json!(id))
    }
}

#[derive(Serialize, Deserialize)]
struct WorkflowProfile {
    name: String,
    settings: Value,
    verified: Vec<Modality>,
}
