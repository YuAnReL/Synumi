use super::parameters::{self, Label, ParameterValues, Parameters};
use super::ValidationIssue;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

pub const VERSION: u8 = 3;
pub const DEPENDENCY_VERSION: u8 = 4;
pub const SCRIPTED_INPUT_VERSION: u8 = 5;
pub const INTERACTIVE_INPUT_VERSION: u8 = 6;
pub const FILE_INPUT_VERSION: u8 = 7; // Legacy raw-file graphs only.
pub const DOCUMENT_INPUT_VERSION: u8 = 8;
pub const MAX_TEXT: usize = 128 * 1024;
pub const MAX_SCRIPT: usize = 64 * 1024;
pub const MAX_NODES: usize = 64;

pub(super) fn supported_graph_version(version: u8) -> bool {
    matches!(version, VERSION | DEPENDENCY_VERSION | SCRIPTED_INPUT_VERSION | INTERACTIVE_INPUT_VERSION | FILE_INPUT_VERSION | DOCUMENT_INPUT_VERSION)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Text,
    Audio,
    Vision,
    Document,
    File,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Modality {
    Text,
    Audio,
    Image,
    Video,
    Document,
    File,
}

// Embedded at build time. Imported graphs and local skills cannot extend host permissions.
pub(super) static INPUT_CAPABILITIES: LazyLock<InputCapabilities> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../skills/synumi-workflow/references/input-capabilities.json"
    )).expect("invalid built-in input capabilities")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputCapabilities {
    pub entries: Vec<EntryCapability>,
    pub forms: Vec<FormCapability>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EntryCapability {
    pub kind: Input,
    pub modalities: Vec<Modality>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FormCapability {
    pub modality: Modality,
    pub field: Field,
    pub methods: Vec<FormMethod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_version: Option<u8>,
}

impl Modality {
    pub(super) fn form(self) -> &'static FormCapability {
        INPUT_CAPABILITIES.forms.iter().find(|form| form.modality == self)
            .expect("missing built-in form capability")
    }

    /// Documents are rendered locally and travel on the provider's text channel.
    pub fn model_capability(self) -> Self {
        if self == Self::Document { Self::Text } else { self }
    }

    pub fn field(self) -> Field {
        self.form().field
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Data {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<Media>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision: Option<Media>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<super::FileSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<super::Document>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
    pub path: String,
}

impl Data {
    pub fn text(text: String) -> Self {
        Self {
            text: Some(text),
            ..Self::default()
        }
    }

    pub fn validate(&self) -> bool {
        self.file.as_ref().is_none_or(super::FileSnapshot::valid)
            && self.document.as_ref().is_none_or(|doc| doc.valid() && self.file.is_none())
            && self.text.as_ref().is_none_or(|value| value.len() <= MAX_TEXT && !value.contains('\0'))
            && [&self.audio, &self.vision]
                .into_iter()
                .flatten()
                .all(|media| {
                    !media.path.is_empty() && media.path.len() <= 4096 && !media.path.contains('\0')
                })
    }

    pub fn present(&self, field: Field) -> bool {
        match field {
            Field::Text => self.text.is_some(),
            Field::Document => self.document.is_some(),
            Field::File => self.file.is_some(),
            Field::Audio => self.audio.is_some(),
            Field::Vision => self.vision.is_some(),
        }
    }

    pub fn assign(&mut self, field: Field, from: &Self) {
        match field {
            Field::Text => self.text.clone_from(&from.text),
            Field::Document => self.document.clone_from(&from.document),
            Field::File => self.file.clone_from(&from.file),
            Field::Audio => self.audio.clone_from(&from.audio),
            Field::Vision => self.vision.clone_from(&from.vision),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    FocusedText,
    SelectedText,
    Clipboard,
    Microphone,
    File,
}

impl Input {
    pub fn entry_kinds() -> impl Iterator<Item = Self> {
        INPUT_CAPABILITIES.entries.iter().map(|entry| entry.kind)
    }

    pub fn modalities(self) -> &'static [Modality] {
        &INPUT_CAPABILITIES.entries.iter().find(|entry| entry.kind == self)
            .expect("missing built-in entry capability").modalities
    }

    pub fn is_focused(self) -> bool {
        matches!(self, Self::FocusedText | Self::SelectedText)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixedInput {
    pub source: Input,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptedInput {
    pub script: String,
    pub sources: BTreeMap<String, Input>,
    pub requires: Vec<Modality>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FormMethod {
    Typing,
    Paste,
    File,
    Microphone,
    Screenshot,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FormField {
    pub modality: Modality,
    pub label: Label,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<Label>,
    pub required: bool,
    #[serde(default)]
    pub methods: Vec<FormMethod>,
}

impl FormField {
    fn methods_supported(&self) -> bool {
        let allowed = &self.modality.form().methods;
        self.methods.iter().collect::<HashSet<_>>().len() == self.methods.len()
            && self.methods.iter().all(|method| allowed.contains(method))
    }
}

fn deserialize_form_fields<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<FormField>, D::Error> {
    let mut fields = Vec::<FormField>::deserialize(d)?;
    for field in &mut fields {
        // Expand older drafts and imports before validation, preview and storage.
        // Leave malformed lists intact so validation can report the offending field.
        if field.modality == Modality::Image && field.methods_supported() {
            field.methods.clone_from(&Modality::Image.form().methods);
        }
    }
    Ok(fields)
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FormMode {
    Interactive,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InteractiveInput {
    pub mode: FormMode,
    #[serde(deserialize_with = "deserialize_form_fields")]
    pub fields: Vec<FormField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
}

impl InteractiveInput {
    pub fn field(&self, modality: Modality) -> Option<&FormField> {
        self.fields.iter().find(|field| field.modality == modality)
    }

    pub fn required_modalities(&self) -> impl Iterator<Item = Modality> + '_ {
        self.fields.iter().filter(|field| field.required).map(|field| field.modality)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum InputSource {
    Fixed(FixedInput),
    Scripted(ScriptedInput),
    Interactive(InteractiveInput),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    Show,
    Copy,
    WriteBack,
    Review,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<Label>,
    #[serde(flatten)]
    pub kind: NodeKind,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    Input {
        modalities: Vec<Modality>,
        #[serde(flatten)]
        source: InputSource,
    },
    Llm {
        instructions: String,
        modalities: Vec<Modality>,
    },
    Program {
        script: String,
    },
    Branch {
        cases: Vec<Case>,
        default: String,
    },
    Output {
        action: Output,
    },
}

impl NodeKind {
    pub fn model_modalities(&self) -> Option<&[Modality]> {
        match self {
            Self::Llm { modalities, .. } => Some(modalities),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub when: Condition,
    pub exit: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    Present { field: Field },
    EmptyText,
    Equals { value: String },
    Contains { value: String },
    All { conditions: Vec<Condition> },
    Any { conditions: Vec<Condition> },
    Not { condition: Box<Condition> },
}

impl Condition {
    fn uses_file(&self) -> bool {
        match self {
            Self::Present { field: Field::File } => true,
            Self::All { conditions } | Self::Any { conditions } => conditions.iter().any(Self::uses_file),
            Self::Not { condition } => condition.uses_file(),
            _ => false,
        }
    }

    fn validate(&self, depth: usize) -> bool {
        if depth > 8 {
            return false;
        }
        match self {
            Self::Present { field: Field::Document } => false,
            Self::Equals { value } | Self::Contains { value } => value.len() <= 8192,
            Self::All { conditions } | Self::Any { conditions } => {
                (1..=16).contains(&conditions.len())
                    && conditions
                        .iter()
                        .all(|condition| condition.validate(depth + 1))
            }
            Self::Not { condition } => condition.validate(depth + 1),
            _ => true,
        }
    }

    pub fn evaluate(&self, data: &Data) -> bool {
        match self {
            Self::Present { field } => data.present(*field),
            Self::EmptyText => data
                .text
                .as_deref()
                .is_none_or(|text| text.trim().is_empty()),
            Self::Equals { value } => data.text.as_ref().is_some_and(|text| text == value),
            Self::Contains { value } => data.text.as_ref().is_some_and(|text| text.contains(value)),
            Self::All { conditions } => conditions.iter().all(|condition| condition.evaluate(data)),
            Self::Any { conditions } => conditions.iter().any(|condition| condition.evaluate(data)),
            Self::Not { condition } => !condition.evaluate(data),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wire {
    pub from: String,
    pub to: String,
    pub field: Field,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(try_from = "ReadableWorkflow")]
pub struct Workflow {
    pub version: u8,
    pub name: String,
    pub nodes: Vec<Node>,
    pub routes: Vec<Route>,
    pub wires: Vec<Wire>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: Parameters,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scripts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<super::Dependencies>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ReadableWorkflow {
    Graph(Graph),
    Legacy(Legacy),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Graph {
    version: u8,
    name: String,
    nodes: Vec<ReadableNode>,
    routes: Vec<Route>,
    wires: Vec<Wire>,
    #[serde(default)]
    scripts: BTreeMap<String, String>,
    #[serde(default)]
    parameters: Parameters,
    #[serde(default)]
    dependencies: Option<super::Dependencies>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ReadableNode {
    Current(Node),
    Legacy(LegacyNode),
}

#[derive(Deserialize)]
struct LegacyNode {
    id: String,
    name: String,
    #[serde(flatten)]
    kind: LegacyNodeKind,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum LegacyNodeKind {
    TextEditing { options: Value },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Legacy {
    version: u8,
    name: String,
    input: Input,
    instructions: Option<String>,
    steps: Option<Vec<Step>>,
    output: Output,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    name: String,
    instructions: String,
}

impl TryFrom<ReadableWorkflow> for Workflow {
    type Error = &'static str;

    fn try_from(value: ReadableWorkflow) -> Result<Self, Self::Error> {
        match value {
            ReadableWorkflow::Graph(graph) if supported_graph_version(graph.version) =>
            {
                let mut workflow = Self {
                    version: graph.version,
                    name: graph.name,
                    nodes: Vec::with_capacity(graph.nodes.len()),
                    routes: graph.routes,
                    wires: graph.wires,
                    scripts: graph.scripts,
                    parameters: graph.parameters,
                    dependencies: graph.dependencies,
                };
                let mut legacy = Vec::new();
                for node in graph.nodes {
                    match node {
                        ReadableNode::Current(node) => workflow.nodes.push(node),
                        ReadableNode::Legacy(node) => legacy.push(node),
                    }
                }
                let expose = legacy.len() == 1 && workflow.parameters.is_empty();
                if workflow.version != VERSION && !legacy.is_empty() {
                    return Err("workflowInvalidVersion");
                }
                for node in legacy {
                    let LegacyNodeKind::TextEditing { options } = node.kind;
                    super::polish::upgrade_step(
                        &mut workflow,
                        node.id,
                        node.name,
                        &options,
                        expose,
                    );
                }
                Ok(workflow)
            }
            ReadableWorkflow::Graph(_) => Err("workflowInvalidVersion"),
            ReadableWorkflow::Legacy(legacy) => Self::migrate(legacy),
        }
    }
}

impl Workflow {
    pub(super) fn read_definition(bytes: &[u8]) -> Result<Self, &'static str> {
        let definition: ReadableWorkflow =
            serde_json::from_slice(bytes).map_err(|_| "workflowReadFailed")?;
        if matches!(&definition, ReadableWorkflow::Graph(graph)
            if !graph.scripts.is_empty() || graph.dependencies.is_some())
        {
            return Err("workflowReadFailed");
        }
        definition.try_into()
    }

    pub fn parameter_values(&self) -> ParameterValues {
        parameters::values(&self.parameters)
    }

    fn migrate(legacy: Legacy) -> Result<Self, &'static str> {
        let steps = match (legacy.version, legacy.instructions, legacy.steps) {
            (1, Some(instructions), None) => vec![Step {
                name: legacy.name.clone(),
                instructions,
            }],
            (2, None, Some(steps)) => steps,
            _ => return Err("workflowInvalidVersion"),
        };
        if !(1..=8).contains(&steps.len())
            || matches!(legacy.input, Input::File | Input::Microphone)
            || legacy.output == Output::WriteBack
        {
            return Err("workflowInvalidSteps");
        }
        let mut nodes = vec![Node {
            id: "input".into(),
            name: "Input".into(),
            description: None,
            kind: NodeKind::Input {
                source: InputSource::Fixed(FixedInput { source: legacy.input }),
                modalities: vec![Modality::Text],
            },
        }];
        nodes.extend(steps.into_iter().enumerate().map(|(index, step)| Node {
            id: format!("step_{}", index + 1),
            name: step.name,
            description: None,
            kind: NodeKind::Llm {
                instructions: step.instructions,
                modalities: vec![Modality::Text],
            },
        }));
        nodes.push(Node {
            id: "output".into(),
            name: "Output".into(),
            description: None,
            kind: NodeKind::Output {
                action: legacy.output,
            },
        });
        let routes = nodes
            .windows(2)
            .map(|pair| Route {
                from: pair[0].id.clone(),
                to: pair[1].id.clone(),
                exit: None,
            })
            .collect();
        let wires = nodes
            .windows(2)
            .map(|pair| Wire {
                from: pair[0].id.clone(),
                to: pair[1].id.clone(),
                field: Field::Text,
            })
            .collect();
        Ok(Self {
            version: VERSION,
            name: legacy.name,
            nodes,
            routes,
            wires,
            parameters: BTreeMap::new(),
            scripts: BTreeMap::new(),
            dependencies: None,
        })
    }

    pub fn input(&self) -> Option<(Input, &[Modality])> {
        match self.input_spec()? {
            (InputSource::Fixed(input), modalities) => Some((input.source, modalities)),
            _ => None,
        }
    }

    pub fn scripted_input(&self) -> Option<(&ScriptedInput, &[Modality])> {
        match self.input_spec()? {
            (InputSource::Scripted(input), modalities) => Some((input, modalities)),
            _ => None,
        }
    }

    pub fn interactive_input(&self) -> Option<(&InteractiveInput, &[Modality])> {
        match self.input_spec()? {
            (InputSource::Interactive(input), modalities) => Some((input, modalities)),
            _ => None,
        }
    }

    pub fn required_input_modalities(&self) -> Vec<Modality> {
        match self.input_spec() {
            Some((InputSource::Scripted(input), _)) => input.requires.clone(),
            Some((InputSource::Interactive(input), _)) => input.required_modalities().collect(),
            Some((InputSource::Fixed(_), modes @ [_])) => modes.to_vec(),
            _ => Vec::new(),
        }
    }

    pub fn attachment_modality(&self) -> Option<Modality> {
        INPUT_CAPABILITIES.forms.iter()
            .find(|form| form.attachment_version == Some(self.version))
            .map(|form| form.modality)
    }

    pub fn form_fields(&self) -> Vec<FormField> {
        if let Some((form, _)) = self.interactive_input() {
            return form.fields.clone();
        }
        let Some((_, modalities)) = self.input_spec() else { return Vec::new() };
        let required = self.required_input_modalities();
        modalities.iter().map(|&modality| {
            let (en, cn, tw) = match modality {
                Modality::Text => ("Text", "文本", "文字"),
                Modality::Image => ("Image", "图片", "圖片"),
                Modality::Document => ("Document", "文档", "文件"),
                Modality::File => ("File", "文件", "檔案"),
                Modality::Audio => ("Audio", "音频", "音訊"),
                Modality::Video => ("Video", "视频", "影片"),
            };
            FormField {
                modality,
                label: Label::Localized([("en".into(), en.into()), ("zh-CN".into(), cn.into()), ("zh-TW".into(), tw.into())].into()),
                hint: if matches!(modality, Modality::File | Modality::Document) {
                    self.nodes.iter().find(|n| matches!(n.kind, NodeKind::Input { .. }))
                        .and_then(|n| n.description.clone())
                } else { None },
                required: required.contains(&modality),
                methods: modality.form().methods.clone(),
            }
        }).collect()
    }

    pub fn input_spec(&self) -> Option<(&InputSource, &[Modality])> {
        self.nodes.iter().find_map(|node| match &node.kind {
            NodeKind::Input { source, modalities } => Some((source, modalities.as_slice())),
            _ => None,
        })
    }

    pub fn output(&self) -> Option<Output> {
        self.nodes.iter().find_map(|node| match node.kind {
            NodeKind::Output { action } => Some(action),
            _ => None,
        })
    }

    pub fn script_paths(&self) -> impl Iterator<Item = &str> {
        self.program_paths().chain(self.scripted_input().map(|(input, _)| input.script.as_str()))
            .chain(self.interactive_input().and_then(|(input, _)| input.script.as_deref()))
    }

    pub(super) fn program_paths(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Program { script } => Some(script.as_str()),
            _ => None,
        })
    }

    pub(super) fn without_assets(&self) -> Self {
        Self {
            scripts: BTreeMap::new(),
            dependencies: None,
            ..self.clone()
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        self.validate_detailed().map_err(|issue| issue.code)
    }

    pub(super) fn validate_detailed(&self) -> Result<(), ValidationIssue> {
        self.check_graph()?;
        let dependencies_error = || ValidationIssue::new("workflowDependenciesInvalid", "definition.dependencies",
            "Use a valid manifest with exact versions and a program node, or omit dependencies.");
        match (&self.dependencies, self.version) {
            (None, VERSION | SCRIPTED_INPUT_VERSION | INTERACTIVE_INPUT_VERSION | FILE_INPUT_VERSION | DOCUMENT_INPUT_VERSION) => {}
            (Some(dependencies), DEPENDENCY_VERSION | SCRIPTED_INPUT_VERSION | INTERACTIVE_INPUT_VERSION | FILE_INPUT_VERSION | DOCUMENT_INPUT_VERSION)
                if self.program_paths().next().is_some() => {
                dependencies
                    .check()
                    .map_err(|_| dependencies_error())?;
            }
            _ => return Err(dependencies_error()),
        }
        let paths: HashSet<_> = self.script_paths().collect();
        if self.version != VERSION
            && paths
                .iter()
                .map(|path| path.to_ascii_lowercase())
                .collect::<HashSet<_>>()
                .len()
                != paths.len()
        {
            return Err(ValidationIssue::new("workflowInvalidScript", "scripts",
                "Use distinct script paths even when compared without case."));
        }
        if paths.len() != self.scripts.len()
            || paths.iter().any(|path| {
                self.scripts
                    .get(*path)
                    .is_none_or(|source| !valid_text(source, MAX_SCRIPT))
            })
        {
            return Err(ValidationIssue::new("workflowInvalidScript", "scripts",
                "Provide exactly one nonempty source per referenced script path, up to 64 KiB each, with no extras."));
        }
        Ok(())
    }

    pub fn validate_graph(&self) -> Result<(), &'static str> {
        self.check_graph().map_err(|issue| issue.code)
    }

    fn check_graph(&self) -> Result<(), ValidationIssue> {
        if !supported_graph_version(self.version) {
            return Err(ValidationIssue::new("workflowInvalidVersion", "definition.version",
                "Use graph versions 3 through 8 with the matching Input format."));
        }
        let files = self.version == FILE_INPUT_VERSION;
        let documents = self.version == DOCUMENT_INPUT_VERSION;
        if (files || documents) && self.output() == Some(Output::WriteBack) {
            return Err(ValidationIssue::new("workflowInvalidWriteBack", "definition.nodes",
                "Use show, copy or review for document or file workflows."));
        }
        if !valid_name(&self.name) {
            return Err(ValidationIssue::new("workflowInvalidName", "definition.name",
                "Provide a nonempty single-line name of at most 240 UTF-8 bytes."));
        }
        parameters::validate(&self.parameters).map_err(|code| ValidationIssue::new(code, "definition.parameters",
            "Check parameter keys, types, defaults, choice conditions and required text values. Use at most 32 parameters."))?;
        if !(2..=MAX_NODES).contains(&self.nodes.len())
            || self.routes.len() > MAX_NODES * 8
            || self.wires.len() > MAX_NODES * 8
        {
            return Err(ValidationIssue::new("workflowInvalidSteps", "definition.nodes",
                "Use 2 to 64 nodes and at most 512 routes and 512 wires."));
        }
        let mut nodes = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if let NodeKind::Input { source, modalities } = &node.kind {
                if files != modalities.contains(&Modality::File)
                    || documents != modalities.contains(&Modality::Document)
                    || ((files || documents) && !matches!(source, InputSource::Scripted(spec)
                        if spec.sources.values().any(|kind| *kind == Input::File)))
                {
                    return Err(ValidationIssue::new("workflowInputModalities", format!("definition.nodes[{index}].modalities"),
                        "Use a file source and document modality for v8. Raw file modality is for existing v7 graphs only."));
                }
            }
            if !identifier(&node.id) || nodes.insert(node.id.as_str(), node).is_some() {
                return Err(ValidationIssue::new("workflowInvalidStepName", format!("definition.nodes[{index}].id"),
                    "Provide a unique 1–64 character ASCII ID using letters, digits, _ or -."));
            }
            if !valid_name(&node.name) {
                return Err(ValidationIssue::new("workflowInvalidStepName", format!("definition.nodes[{index}].name"),
                    "Provide a nonempty single-line name of at most 240 UTF-8 bytes."));
            }
            if node
                .description
                .as_ref()
                .is_some_and(|description| !description.valid())
            {
                return Err(ValidationIssue::new("workflowInvalidNodeDescription", format!("definition.nodes[{index}].description"),
                    "Use a nonempty description up to 512 UTF-8 bytes or a locale map with an English fallback."));
            }
            match &node.kind {
                NodeKind::Input { source: InputSource::Fixed(input), modalities } => {
                    if !matches!(self.version, VERSION | DEPENDENCY_VERSION) || matches!(input.source, Input::SelectedText | Input::Microphone) {
                        return Err(ValidationIssue::new("workflowInvalidVersion", format!("definition.nodes[{index}]"),
                            "Fixed Input requires v3 or v4. For selection use scripted Input, and for recording use a form."));
                    }
                    if !valid_modalities(modalities)
                        || (input.source != Input::File && modalities != &[Modality::Text])
                    {
                        return Err(ValidationIssue::new("workflowInputModalities", format!("definition.nodes[{index}].modalities"),
                            "Declare distinct modalities. Fixed non-file sources require text only."));
                    }
                }
                NodeKind::Input { source: InputSource::Scripted(input), modalities } => {
                    if !matches!(self.version, SCRIPTED_INPUT_VERSION | FILE_INPUT_VERSION | DOCUMENT_INPUT_VERSION) {
                        return Err(ValidationIssue::new("workflowInvalidVersion", format!("definition.nodes[{index}]"),
                            "Use v5 for scripted Input, v8 for parsed documents and v7 only for existing raw file graphs."));
                    }
                    if !script_path(&input.script)
                        || self.program_paths().any(|path| path.eq_ignore_ascii_case(&input.script))
                    {
                        return Err(ValidationIssue::new("workflowInvalidScript", format!("definition.nodes[{index}].script"),
                            "Use scripts/<identifier>.js and keep Input and program paths distinct."));
                    }
                    if !(1..=16).contains(&input.sources.len()) || !input.sources.keys().all(|key| identifier(key)) {
                        return Err(ValidationIssue::new("workflowInputBindings", format!("definition.nodes[{index}].sources"),
                            "Declare 1–16 valid entry aliases with identifier keys."));
                    }
                    if !valid_modalities(modalities)
                        || (input.sources.values().any(|source| *source == Input::Microphone)
                            && !modalities.contains(&Modality::Audio))
                        || input.requires.iter().map(|mode| mode.field()).collect::<HashSet<_>>().len() != input.requires.len()
                        || !input.requires.iter().all(|kind| modalities.contains(kind))
                    {
                        return Err(ValidationIssue::new("workflowInputModalities", format!("definition.nodes[{index}].modalities"),
                            "Use distinct modalities and make requires a subset. Microphone requires audio. Image and video share vision."));
                    }
                }
                NodeKind::Input { source: InputSource::Interactive(input), modalities } => {
                    if self.version != INTERACTIVE_INPUT_VERSION {
                        return Err(ValidationIssue::new("workflowInvalidVersion", format!("definition.nodes[{index}]"),
                            "Interactive Input requires version 6."));
                    }
                    if input.script.as_ref().is_some_and(|script| {
                        !script_path(script) || self.program_paths().any(|path| path.eq_ignore_ascii_case(script))
                    }) {
                        return Err(ValidationIssue::new("workflowInvalidScript", format!("definition.nodes[{index}].script"),
                            "Use scripts/<identifier>.js and keep Input and program paths distinct."));
                    }
                    if !valid_modalities(modalities)
                        || modalities.len() != input.fields.len()
                        || !modalities.iter().all(|kind| input.field(*kind).is_some())
                        || input.fields.iter().map(|field| field.modality.field()).collect::<HashSet<_>>().len() != input.fields.len()
                        || input.fields.iter().any(|field| {
                            !field.label.valid() || field.hint.as_ref().is_some_and(|hint| !hint.valid())
                                || field.methods.is_empty()
                                || !field.methods_supported()
                        })
                    {
                        return Err(ValidationIssue::new("workflowInputFormInvalid", format!("definition.nodes[{index}].fields"),
                            "Supply one labelled field per modality, with distinct nonempty methods from input_form_capabilities. Do not combine image and video."));
                    }
                }
                NodeKind::Llm {
                    instructions,
                    modalities,
                } => {
                    if !valid_text(instructions, 8192) || !valid_modalities(modalities)
                        || modalities.contains(&Modality::File)
                        || (!documents && modalities.contains(&Modality::Document)) {
                        return Err(ValidationIssue::new("workflowInvalidInstructions", format!("definition.nodes[{index}]"),
                            "Provide instructions of 1–8192 UTF-8 bytes and distinct supported modalities. Use document only in v8, never file."));
                    }
                }
                NodeKind::Program { script } if !script_path(script) => {
                    return Err(ValidationIssue::new("workflowInvalidScript", format!("definition.nodes[{index}].script"),
                        "Use scripts/<identifier>.js and keep Input and program paths distinct."))
                }
                NodeKind::Branch { cases, default } => {
                    let mut exits = HashSet::from([default.as_str()]);
                    if !identifier(default)
                        || !(1..=8).contains(&cases.len())
                        || cases.iter().any(|case| {
                            !identifier(&case.exit)
                                || !exits.insert(&case.exit)
                                || !case.when.validate(0)
                        })
                    {
                        return Err(ValidationIssue::new("workflowInvalidBranch", format!("definition.nodes[{index}].cases"),
                            "Supply 1–8 valid conditions with unique exit IDs and a separate default exit."));
                    }
                }
                _ => {}
            }
        }
        let mut inputs = self
            .nodes
            .iter()
            .filter(|node| matches!(node.kind, NodeKind::Input { .. }));
        let endpoints = || ValidationIssue::new("workflowEndpoints", "definition.nodes",
            "Include exactly one Input and exactly one Output.");
        let start = inputs.next().ok_or_else(endpoints)?;
        if inputs.next().is_some()
            || self
                .nodes
                .iter()
                .filter(|node| matches!(node.kind, NodeKind::Output { .. }))
                .count()
                != 1
        {
            return Err(endpoints());
        }
        if self.output() == Some(Output::WriteBack) && !match self.input_spec() {
            Some((InputSource::Fixed(input), _)) => input.source == Input::FocusedText,
            Some((InputSource::Scripted(input), modalities)) => modalities.contains(&Modality::Text)
                && input.sources.values().any(|kind| kind.is_focused()),
            Some((InputSource::Interactive(_), _)) | None => false,
        } {
            return Err(ValidationIssue::new("workflowInvalidWriteBack", "definition.nodes",
                "Writeback requires a focused text source. Use show, copy or review for other sources."));
        }
        let mut routes: HashMap<&str, Vec<&Route>> = HashMap::new();
        for (index, route) in self.routes.iter().enumerate() {
            if !nodes.contains_key(route.from.as_str()) {
                return Err(ValidationIssue::new("workflowInvalidRoute", format!("definition.routes[{index}].from"),
                    "Use an existing node ID as the route source."));
            }
            if !nodes.contains_key(route.to.as_str()) || route.to == start.id {
                return Err(ValidationIssue::new("workflowInvalidRoute", format!("definition.routes[{index}].to"),
                    "Target an existing node other than Input."));
            }
            routes.entry(&route.from).or_default().push(route);
        }
        for (index, node) in self.nodes.iter().enumerate() {
            let outgoing = routes
                .get(node.id.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            let valid = match &node.kind {
                NodeKind::Output { .. } => outgoing.is_empty(),
                NodeKind::Branch { cases, default } => {
                    let exits: HashSet<_> = outgoing
                        .iter()
                        .filter_map(|route| route.exit.as_deref())
                        .collect();
                    outgoing.len() == cases.len() + 1
                        && exits.len() == outgoing.len()
                        && exits.contains(default.as_str())
                        && cases.iter().all(|case| exits.contains(case.exit.as_str()))
                }
                _ => matches!(outgoing, [route] if route.exit.is_none()),
            };
            if !valid {
                return Err(ValidationIssue::new("workflowInvalidRoute", format!("definition.nodes[{index}]"),
                    "Provide exactly one outgoing route with no exit, except Output has none and Branch needs one per case and default exit."));
            }
        }
        let mut visited = HashSet::new();
        visit(&start.id, &routes, &mut HashSet::new(), &mut visited)
            .map_err(|code| ValidationIssue::new(code, "definition.routes", "Remove the cycle. Every path must end at Output."))?;
        if visited.len() != nodes.len() {
            return Err(ValidationIssue::new("workflowInvalidRoute", "definition.routes",
                "Connect every node to a path reachable from Input."));
        }
        for (index, node) in self.nodes.iter().enumerate() {
            if node.kind.model_modalities().is_some_and(|m| m.contains(&Modality::Document))
                && !self.wires.iter().any(|w| w.to == node.id && w.field == Field::Document) {
                return Err(ValidationIssue::missing_wire(index, Field::Document, &node.kind));
            }
            if let NodeKind::Branch { cases, .. } = &node.kind {
                if cases.iter().any(|case| case.when.uses_file()) && (!files ||
                    !self.wires.iter().any(|w| w.to == node.id && w.field == Field::File)) {
                    return Err(ValidationIssue::missing_wire(index, Field::File, &node.kind));
                }
            }
        }
        let mut wires = HashSet::new();
        for (index, wire) in self.wires.iter().enumerate() {
            // There is one Input. The duplicate-wire check below guarantees one batch per consumer.
            if wire.field == Field::Document && (!documents || wire.from != start.id
                || !nodes.get(wire.to.as_str()).and_then(|n| n.kind.model_modalities())
                    .is_some_and(|m| m.contains(&Modality::Document))) {
                return Err(ValidationIssue::new("workflowInvalidWire", format!("definition.wires[{index}]"),
                    "Wire document directly from v8 Input to an LLM declaring document."));
            }
            if wire.field == Field::File && (!files
                || !matches!(nodes.get(wire.from.as_str()).map(|n| &n.kind), Some(NodeKind::Input { .. } | NodeKind::Branch { .. }))
                || !matches!(nodes.get(wire.to.as_str()).map(|n| &n.kind), Some(NodeKind::Program { .. } | NodeKind::Branch { .. }))) {
                return Err(ValidationIssue::new("workflowInvalidWire", format!("definition.wires[{index}]"),
                    "In v7 wire file only from Input or Branch to Program or Branch."));
            }
            if !wires.insert((wire.from.as_str(), wire.to.as_str(), wire.field)) {
                return Err(ValidationIssue::new("workflowInvalidWire", format!("definition.wires[{index}]"),
                    "Remove this duplicate wire with the same source, target and field."));
            }
            if !reachable(&wire.from, &wire.to, &routes, &mut HashSet::new()) {
                return Err(ValidationIssue::new("workflowInvalidWire", format!("definition.wires[{index}]"),
                    "Use existing node IDs. The source must reach the target by following routes."));
            }
        }
        Ok(())
    }
}

fn visit<'a>(
    node: &'a str,
    routes: &HashMap<&str, Vec<&'a Route>>,
    active: &mut HashSet<&'a str>,
    visited: &mut HashSet<&'a str>,
) -> Result<(), &'static str> {
    if visited.contains(node) {
        return Ok(());
    }
    if !active.insert(node) {
        return Err("workflowCycle");
    }
    for route in routes.get(node).into_iter().flatten() {
        visit(&route.to, routes, active, visited)?;
    }
    active.remove(node);
    visited.insert(node);
    Ok(())
}

fn reachable<'a>(
    from: &'a str,
    to: &str,
    routes: &HashMap<&str, Vec<&'a Route>>,
    visited: &mut HashSet<&'a str>,
) -> bool {
    visited.insert(from)
        && routes
            .get(from)
            .into_iter()
            .flatten()
            .any(|route| route.to == to || reachable(&route.to, to, routes, visited))
}

pub fn script_path(path: &str) -> bool {
    path.strip_prefix("scripts/")
        .and_then(|file| file.strip_suffix(".js"))
        .is_some_and(identifier)
}

pub(super) fn identifier(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn valid_modalities(modalities: &[Modality]) -> bool {
    !modalities.is_empty() && modalities.iter().collect::<HashSet<_>>().len() == modalities.len()
}

pub(crate) fn valid_text(value: &str, limit: usize) -> bool {
    value.len() <= limit && !value.trim().is_empty() && !value.contains('\0')
}

fn valid_name(value: &str) -> bool {
    valid_text(value, 240) && !value.contains(['\n', '\r'])
}
