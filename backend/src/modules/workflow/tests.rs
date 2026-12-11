use super::*;
use crate::Settings;
use serde_json::json;
use std::{fs, path::PathBuf};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("synumi-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        Self(directory)
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn branch_workflow() -> Workflow {
    serde_json::from_value(json!({
        "version":3,"name":"Action items",
        "nodes":[
            {"id":"source","name":"Input","type":"input","source":"clipboard","modalities":["text"]},
            {"id":"branch","name":"Filter","type":"branch","cases":[
                {"when":{"op":"contains","value":"task"},"exit":"match"},
                {"when":{"op":"contains","value":"task"},"exit":"other"}
            ],"default":"other_default"},
            {"id":"format","name":"Format","type":"program","script":"scripts/format.js"},
            {"id":"output","name":"Output","type":"output","action":"show"}
        ],
        "routes":[{"from":"source","to":"branch"},
            {"from":"branch","to":"format","exit":"match"},
            {"from":"branch","to":"output","exit":"other"},
            {"from":"branch","to":"output","exit":"other_default"},
            {"from":"format","to":"output"}],
        "wires":[{"from":"source","to":"branch","field":"text"},
            {"from":"branch","to":"format","field":"text"},
            {"from":"branch","to":"format","field":"vision"},
            {"from":"format","to":"output","field":"text"}],
        "scripts":{"scripts/format.js":"function run(input) { if ('audio' in input || 'vision' in input) throw Error('unexpected'); synumi.writeText('action.txt', input.text); return {text: 'Output: ' + synumi.readText('action.txt')}; }"}
    })).unwrap()
}

#[test]
fn legacy_graphs_preserve_input_prompts_and_output() {
    for (definition, count) in [
        (
            json!({"version":1,"name":"Old","input":"clipboard","instructions":"Translate","output":"copy"}),
            1,
        ),
        (
            json!({"version":2,"name":"Old","input":"clipboard","steps":[{"name":"First","instructions":"Translate"},
            {"name":"Second","instructions":"Summarize"}],"output":"copy"}),
            2,
        ),
    ] {
        let workflow: Workflow = serde_json::from_value(definition).unwrap();
        workflow.validate().unwrap();
        assert_eq!(
            workflow.input(),
            Some((Input::Clipboard, [Modality::Text].as_slice()))
        );
        assert_eq!(workflow.output(), Some(Output::Copy));
        assert_eq!(workflow.nodes.len(), count + 2);
        assert!(
            matches!(&workflow.nodes[1].kind, NodeKind::Llm { instructions, .. } if instructions == "Translate")
        );
        let encoded = serde_json::to_value(&workflow).unwrap();
        assert_eq!(encoded["version"], VERSION);
        serde_json::from_value::<Workflow>(encoded)
            .unwrap()
            .validate()
            .unwrap();
    }
}

#[test]
fn node_descriptions_survive_packaging_and_remain_optional() {
    let mut definition = serde_json::to_value(default_polish(&json!({}))).unwrap();
    let nodes = definition["nodes"].as_array_mut().unwrap();
    nodes[0].as_object_mut().unwrap().remove("description");
    nodes[1]["description"] = json!("Protect code and links in the draft.");
    let translated = nodes[2]["description"].clone();
    let workflow: Workflow = serde_json::from_value(definition).unwrap();
    let imported = bundle::import(&bundle::export(&workflow).unwrap()).unwrap();
    let mut exported = serde_json::to_value(imported).unwrap();
    assert!(exported["nodes"][0].get("description").is_none());
    assert_eq!(
        exported["nodes"][1]["description"],
        "Protect code and links in the draft."
    );
    assert_eq!(exported["nodes"][2]["description"], translated);

    exported["nodes"][1]["description"] = json!(" ");
    let invalid: Workflow = serde_json::from_value(exported).unwrap();
    assert!(matches!(
        invalid.validate(),
        Err("workflowInvalidNodeDescription")
    ));
}

#[test]
fn upgrades_old_polish_nodes_to_ordinary_steps_and_parameters() {
    let legacy = json!({
        "version":3,"name":"Polish text",
        "nodes":[
            {"id":"input","name":"Input","type":"input","source":"focused_text","modalities":["text"]},
            {"id":"polish","name":"Polish","type":"text_editing","options":{"translate":true,"target_language":"ja","style":"technical"}},
            {"id":"output","name":"Output","type":"output","action":"review"}
        ],
        "routes":[{"from":"input","to":"polish"},{"from":"polish","to":"output"}],
        "wires":[{"from":"input","to":"polish","field":"text"},{"from":"polish","to":"output","field":"text"}]
    });
    let workflow = Workflow::read_definition(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    workflow.validate().unwrap();
    assert_eq!(workflow.nodes.len(), 5);
    assert_eq!(workflow.parameter_values()["style"], "technical");
    assert_eq!(workflow.parameter_values()["target_language"], "ja");
    let encoded = bundle::export(&workflow).unwrap();
    let imported = bundle::import(&encoded).unwrap();
    assert_eq!(imported.parameter_values(), workflow.parameter_values());
    assert_eq!(imported.scripts.len(), 2);
}

#[test]
fn custom_polish_style_is_required_only_when_selected_and_stays_saved() {
    let style = "用短句。\nKeep the wording direct.";
    let mut workflow = default_polish(&json!({
        "style": "custom", "custom_style": format!("  {style}\n "),
        "translate": true, "target_language": "ja"
    }));
    workflow.validate().unwrap();
    assert_eq!(
        json!(workflow.parameter_values()),
        json!({
            "style": "custom", "custom_style": style, "translate": true, "target_language": "ja"
        })
    );
    workflow.parameters.get_mut("style").unwrap().value = Some(json!("concise"));
    let mut reopened = bundle::import(&bundle::export(&workflow).unwrap()).unwrap();
    assert!(!reopened.parameter_values().contains_key("custom_style"));
    reopened.parameters.get_mut("style").unwrap().value = Some(json!("custom"));
    assert_eq!(reopened.parameter_values()["custom_style"], style);
    for (value, error) in [
        (" \n ".into(), "workflowParameterTextRequired"),
        ("界".repeat(1001), "workflowInvalidParameters"),
    ] {
        reopened.parameters.get_mut("custom_style").unwrap().value = Some(json!(value));
        assert_eq!(reopened.validate(), Err(error));
    }

    let bad_legacy = default_polish(&json!({
        "style":"custom", "custom_style":" ", "translate":true, "target_language":"ja"
    }));
    bad_legacy.validate().unwrap();
    assert_eq!(bad_legacy.parameter_values()["style"], "preserve");
    assert_eq!(bad_legacy.parameter_values()["target_language"], "ja");
}

#[test]
fn opening_a_stock_polish_workflow_upgrades_the_draft_without_changing_the_saved_graph() {
    let mut old =
        default_polish(&json!({"style":"technical", "translate":true, "target_language":"ja"}));
    old.parameters.remove("custom_style");
    old.parameters
        .get_mut("style")
        .unwrap()
        .choices
        .retain(|choice| choice.value != "custom");
    let NodeKind::Llm { instructions, .. } = &mut old.nodes[2].kind else {
        panic!("missing polish step")
    };
    instructions.truncate(instructions.rfind('\n').unwrap());
    let previous = old.parameter_values();
    let upgraded = upgrade_polish_draft(&old).unwrap();
    upgraded.validate().unwrap();
    assert_eq!(upgraded.parameter_values(), previous);
    assert!(upgraded.parameters.contains_key("custom_style"));
    assert!(!old.parameters.contains_key("custom_style"));
    assert!(upgrade_polish_draft(&upgraded).is_none());

    if let NodeKind::Llm { instructions, .. } = &mut old.nodes[2].kind {
        instructions.push_str("\nUse Australian spelling.");
    }
    assert!(upgrade_polish_draft(&old).is_none());
}

#[tokio::test]
async fn program_parameters_are_validated_and_resolved_on_execution() {
    let mut definition = serde_json::to_value(branch_workflow()).unwrap();
    definition["parameters"] = json!({
        "prefix":{"label":"Prefix","type":"text","default":"Default","value":""},
        "limit":{"label":"Limit","type":"number","default":5,"value":0},
        "enabled":{"label":"Enabled","type":"boolean","default":false},
        "format":{"label":"Format","type":"choice","default":"short","choices":[{"value":"short","label":"Short"}]}
    });
    definition["scripts"]["scripts/format.js"] =
        json!("function run(input, parameters) { return {text: JSON.stringify(parameters)}; }");
    let workflow: Workflow = serde_json::from_value(definition.clone()).unwrap();
    let workspace = Workspace::new();
    let result = execute(
        &workflow,
        Data::text("task".into()),
        &workspace.0,
        None,
        false,
    )
    .await;
    assert_eq!(result.report.error, None);
    let output: serde_json::Value =
        serde_json::from_str(&result.data.unwrap().text.unwrap()).unwrap();
    assert_eq!(
        output,
        json!({"prefix":"","limit":0,"enabled":false,"format":"short"})
    );
    definition["parameters"]["format"]["value"] = json!("invalid");
    let invalid: Workflow = serde_json::from_value(definition).unwrap();
    assert_eq!(invalid.validate(), Err("workflowInvalidParameters"));
}

#[tokio::test]
async fn built_in_polish_scripts_mask_and_restore_literals() {
    let workspace = Workspace::new();
    let workflow = default_polish(&json!({}));
    let input = "  I has `file.txt` at https://example.test.\n\n```js\nalert('secret');\n```\n";
    let (masked, _) = program::run(
        workflow.scripts["scripts/polish_protect.js"].clone(),
        Data::text(input.into()),
        Default::default(),
        workspace.0.clone(),
        false,
    )
    .await;
    let masked = masked.unwrap().text.unwrap();
    assert!(
        !masked.contains("file.txt")
            && !masked.contains("example.test")
            && !masked.contains("secret")
    );
    let restore = workflow.scripts["scripts/polish_restore.js"].clone();
    let (restored, _) = program::run(
        restore.clone(),
        Data::text(masked.replace("I has", "I have")),
        Default::default(),
        workspace.0.clone(),
        false,
    )
    .await;
    assert_eq!(
        restored.unwrap().text.unwrap(),
        input.replace("I has", "I have")
    );
    let (damaged, _) = program::run(
        restore,
        Data::text(masked.replace("__SYNUMI_LITERAL_0__", "")),
        Default::default(),
        workspace.0.clone(),
        false,
    )
    .await;
    assert!(damaged.is_err());
}

#[test]
fn validates_endpoints_routes_conditions_and_script_paths() {
    let mut workflow = branch_workflow();
    workflow.validate().unwrap();
    let mut duplicate = workflow.nodes[3].clone();
    duplicate.id = "duplicate".into();
    workflow.nodes.push(duplicate);
    assert_eq!(workflow.validate(), Err("workflowEndpoints"));
    workflow.nodes.pop();
    workflow.routes[1].to = "branch".into();
    assert_eq!(workflow.validate(), Err("workflowCycle"));
    let mut workflow = branch_workflow();
    workflow.routes.remove(3);
    assert_eq!(workflow.validate(), Err("workflowInvalidRoute"));
    let mut workflow = branch_workflow();
    workflow.nodes[2].kind = NodeKind::Program {
        script: "scripts/../outer.js".into(),
    };
    assert_eq!(workflow.validate(), Err("workflowInvalidScript"));
}

#[tokio::test]
async fn selects_first_matching_branch_and_passes_only_explicit_fields() {
    let fixture = Workspace::new();
    let mut workflow = branch_workflow();
    let input = Data {
        text: Some("task: review".into()),
        audio: Some(Media {
            path: "ignored.wav".into(),
        }),
        vision: None,
    };
    let result = execute(&workflow, input, &fixture.0, None, false).await;
    assert_eq!(result.report.error, None);
    assert_eq!(result.report.nodes[1].exit.as_deref(), Some("match"));
    assert_eq!(
        result.data.unwrap().text.as_deref(),
        Some("Output: task: review")
    );
    assert_eq!(
        fs::read_to_string(fixture.0.join("action.txt")).unwrap(),
        "task: review"
    );

    workflow.wires.push(Wire {
        from: "branch".into(),
        to: "output".into(),
        field: Field::Text,
    });
    let result = execute(
        &workflow,
        Data::text("nothing here".into()),
        &fixture.0,
        None,
        false,
    )
    .await;
    assert_eq!(
        result.report.nodes[1].exit.as_deref(),
        Some("other_default")
    );
    assert_eq!(result.data.unwrap().text.as_deref(), Some("nothing here"));
    assert_eq!(result.report.nodes.last().unwrap().status, "skipped");
}

#[tokio::test]
async fn preview_can_use_workspace_and_blocks_network_until_real_execution() {
    let fixture = Workspace::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let source =
        format!("function run(input) {{ return {{text: http('http://{address}').text}}; }}");
    let (trial, actions) = program::run(
        source.clone(),
        Data::default(),
        Default::default(),
        fixture.0.clone(),
        false,
    )
    .await;
    assert!(trial.is_err());
    assert_eq!(actions[0].status, "preview");
    let worker = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = [0; 1024];
        let _ = stream.read(&mut bytes).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .unwrap();
    });
    let (result, actions) = program::run(
        source,
        Data::default(),
        Default::default(),
        fixture.0.clone(),
        true,
    )
    .await;
    assert_eq!(result.unwrap().text.as_deref(), Some("ok"));
    assert_eq!(actions[0].status, "executed");
    worker.join().unwrap();
}

#[tokio::test]
async fn program_file_access_stays_in_workspace_in_both_modes() {
    let fixture = Workspace::new();
    let workspace = fixture.0.join("run");
    fs::create_dir(&workspace).unwrap();
    let adjacent = fixture.0.join("adjacent.txt");
    fs::write(&adjacent, "original").unwrap();
    fs::hard_link(&adjacent, workspace.join("linked.txt")).unwrap();
    let outside = adjacent.to_str().unwrap();

    for real_actions in [false, true] {
        let script = r#"
            function run(input) {
                synumi.writeText("notes.txt", "inside");
                synumi.writeBase64("bytes.txt", "Ynl0ZXM=");
                return {text: synumi.readText(input.text) + ":" + synumi.readBase64("bytes.txt")};
            }
        "#;
        let (result, actions) = program::run(
            script.into(),
            Data::text(workspace.join("notes.txt").to_str().unwrap().into()),
            Default::default(),
            workspace.clone(),
            real_actions,
        )
        .await;
        assert_eq!(result.unwrap().text.as_deref(), Some("inside:Ynl0ZXM="));
        assert!(actions.iter().all(|action| action.status == "executed"));

        for path in [outside, "../adjacent.txt", "linked.txt"] {
            for operation in ["readText", "readBase64", "writeText", "writeBase64"] {
                let script = format!(
                    "function run(input) {{ synumi.{operation}(input.text, 'YQ=='); return {{text: 'done'}}; }}"
                );
                let (result, actions) = program::run(
                    script,
                    Data::text(path.into()),
                    Default::default(),
                    workspace.clone(),
                    real_actions,
                )
                .await;
                assert!(result.is_err(), "{operation} on {path}");
                assert_eq!(actions[0].status, "failed");
            }
        }
        assert_eq!(fs::read_to_string(&adjacent).unwrap(), "original");
    }
}

#[test]
fn model_media_must_be_in_the_run_workspace() {
    let fixture = Workspace::new();
    let workspace = fixture.0.join("run");
    fs::create_dir(&workspace).unwrap();
    let png = b"\x89PNG\r\n\x1a\n";
    let adjacent = fixture.0.join("adjacent.png");
    fs::write(&adjacent, png).unwrap();
    fs::write(workspace.join("input.png"), png).unwrap();

    let modalities = [Modality::Image];
    let media = |path: &str| Data {
        vision: Some(Media { path: path.into() }),
        ..Data::default()
    };
    assert!(matches!(
        super::media::for_model(
            &workspace,
            &media(adjacent.to_str().unwrap()),
            &modalities,
            &modalities
        ),
        Err("workflowInvalidMedia")
    ));
    let (_, attachments) =
        super::media::for_model(&workspace, &media("input.png"), &modalities, &modalities).unwrap();
    assert_eq!(attachments.len(), 1);
}

#[cfg(unix)]
#[test]
fn workspace_file_operations_reject_an_external_symbolic_link() {
    let fixture = Workspace::new();
    let workspace = fixture.0.join("run");
    fs::create_dir(&workspace).unwrap();
    let adjacent = fixture.0.join("adjacent.txt");
    fs::write(&adjacent, "original").unwrap();
    std::os::unix::fs::symlink(&adjacent, workspace.join("linked.txt")).unwrap();
    let workspace = super::workspace::Workspace::open(&workspace).unwrap();
    assert!(workspace.read("linked.txt", 1024).is_err());
    assert!(workspace.write("linked.txt", b"changed").is_err());
    assert_eq!(fs::read_to_string(adjacent).unwrap(), "original");
}

#[test]
fn packages_keep_separate_scripts_and_reject_mismatched_paths() {
    let fixture = branch_workflow();
    let bytes = bundle::export(&fixture).unwrap();
    let archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(archive.len(), 2);
    let reopened = bundle::import(&bytes).unwrap();
    assert_eq!(
        serde_json::to_value(&fixture).unwrap(),
        serde_json::to_value(&reopened).unwrap()
    );
    let workspace = Workspace::new();
    let revision = workspace.0.join("revision");
    bundle::write_directory(&reopened, &revision).unwrap();
    let manifest = fs::read_to_string(revision.join("workflow.json")).unwrap();
    assert!(!manifest.contains("function run"));
    fs::remove_file(revision.join("scripts/format.js")).unwrap();
    assert!(bundle::read_directory(&revision).is_err());
}

#[test]
fn image_capability_is_validated_at_the_model_boundary() {
    let fixture = Workspace::new();
    let settings = Settings::parse(&json!({"provider":"openai_api","model":"gpt-4o"})).unwrap();
    fs::write(fixture.0.join("sample.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    let data = Data {
        vision: Some(Media {
            path: "sample.png".into(),
        }),
        ..Data::default()
    };
    let caps = capabilities(&settings, &[]);
    let (_, media) = super::media::for_model(&fixture.0, &data, &[Modality::Image], &caps).unwrap();
    assert_eq!(media[0].mime, "image/png");
    for caps in [&[Modality::Text][..], &[Modality::Video][..]] {
        assert!(super::media::for_model(&fixture.0, &data, &[Modality::Image], caps).is_err());
    }
}
