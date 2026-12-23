use super::*;
use crate::Settings;
use serde_json::json;
use std::{fs, path::PathBuf};

#[path = "file_tests.rs"]
mod file_tests;
#[path = "document_model_tests.rs"]
mod document_model_tests;
#[path = "image_model_tests.rs"]
mod image_model_tests;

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

fn scripted_workflow() -> serde_json::Value {
    let mut definition = serde_json::to_value(branch_workflow()).unwrap();
    definition["version"] = json!(SCRIPTED_INPUT_VERSION);
    definition["nodes"][0] = json!({
        "id":"source", "name":"Input", "type":"input",
        "script":"scripts/input.js", "sources":{"clipboard":"clipboard", "file":"file"},
        "modalities":["image","text"], "requires":["image"]
    });
    definition["scripts"]["scripts/input.js"] = json!("async function run(input) { return input.read('clipboard', 'image'); }");
    definition
}

#[tokio::test]
async fn only_declared_png_writes_from_the_final_display_program_are_delivered() {
    let workspace = Workspace::new();
    let mut graph = branch_workflow();
    let input = Data::text("task".into());
    let script = |files: &str| format!(r#"
        function run() {{
          for (let i=0; i<65; i++) synumi.writeText("intermediate.txt","x");
          for (const name of ["b.png","a.png","temp.png"]) synumi.writeBase64(name, "iVBORw0KGgo=");
          synumi.writeBase64("bad.png","YWJj");
          return {{text:"Done",files:{files}}};
        }}"#);
    fs::write(workspace.0.join("original.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    let path = "scripts/format.js";
    graph.scripts.insert(path.into(), script("['b.png','a.png']"));
    let run = execute(&graph, input.clone(), &workspace.0, None, false).await;
    assert_eq!(run.report.error, None);
    assert_eq!(run.images.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["b.png", "a.png"]);
    assert_eq!(run.data.unwrap().text.as_deref(), Some("Done"));
    let bypass = execute(&graph, Data::text("skip".into()), &workspace.0, None, false).await;
    assert!(bypass.images.is_empty());
    for files in [
        "['original.png']", "['../a.png']", "['a.png','a.png']", "['bad.png']",
        "['C:/a.png']", "['missing.png']", "Array(17).fill('a.png')", "['a.png',42]",
    ] {
        graph.scripts.insert(path.into(), script(files));
        let run = execute(&graph, input.clone(), &workspace.0, None, false).await;
        assert_eq!(run.report.error, Some("workflowResultImagesInvalid"), "{files}");
        assert!(run.data.is_none() && run.images.is_empty());
    }
    graph.scripts.insert(path.into(), script("['b.png']"));
    graph.nodes.last_mut().unwrap().kind = NodeKind::Output { action: Output::Copy };
    let run = execute(&graph, input, &workspace.0, None, false).await;
    assert_eq!(run.report.error, Some("workflowResultImagesInvalid"));
    assert!(run.images.is_empty());
}

#[tokio::test]
async fn advertised_entries_can_be_read_and_have_unique_modalities() {
    let workspace = Workspace::new();
    let mut entries = std::collections::HashSet::new();
    for kind in Input::entry_kinds() {
        assert!(entries.insert(kind));
        let modes = kind.modalities();
        assert!(!modes.is_empty());
        let mut checked = std::collections::HashSet::new();
        for &mode in modes {
            assert!(checked.insert(mode));
            let mut definition = scripted_workflow();
            definition["nodes"][0]["sources"] = json!({"entry":kind});
            definition["nodes"][0]["modalities"] = json!([mode]);
            definition["nodes"][0]["requires"] = json!([mode]);
            if mode == Modality::Document {
                definition["version"] = json!(DOCUMENT_INPUT_VERSION);
            }
            definition["scripts"]["scripts/input.js"] = json!(r#"
                async function run(input) {
                    const read = await input.read("entry");
                    return { status:"no_match", missingModalities:[],
                        failedChecks:[{source:"entry", condition:"Available", reason:read.reason}] };
                }
            "#);
            let workflow: Workflow = serde_json::from_value(definition).unwrap();
            let outcome = acquire_input(&workflow, &workspace.0, None, move |_, source, modality| async move {
                assert_eq!((source, modality), (kind, mode));
                Ok(InputRead::Unavailable(InputMiss::Empty))
            }).await;
            assert!(matches!(outcome, InputOutcome::NoMatch(_)), "{kind:?} {mode:?}");
        }
    }
}

#[tokio::test]
async fn microphone_is_an_audio_source_and_form_input_keeps_its_provenance() {
    let mut definition = scripted_workflow();
    let node = &mut definition["nodes"][0];
    node["sources"] = json!({"voice":"microphone"});
    node["modalities"] = json!(["audio"]);
    node["requires"] = json!(["audio"]);
    definition["scripts"]["scripts/input.js"] = json!(r#"
        async function run(input) {
            const result = await input.read("voice", "audio");
            if (result.status !== "ok") return {status:"no_match", missingModalities:["audio"],
                failedChecks:[{source:"voice", modality:"audio", condition:"Record",reason:result.reason}]};
            if (result.source !== (input.hasFormInput ? "$form" : "voice") || !result.data.audio.path.endsWith(".wav"))
                throw Error();
            return {status:"ready",data:result.data};
        }"#);
    let workflow: Workflow = serde_json::from_value(definition.clone()).unwrap();
    let workflow = bundle::import(&bundle::export(&workflow).unwrap()).unwrap();
    assert_eq!(workflow.form_fields()[0].methods, [FormMethod::File, FormMethod::Microphone]);
    let dir = Workspace::new();
    let missing = acquire_input(&workflow, &dir.0, None, |_, kind, mode| async move {
        assert_eq!((kind, mode), (Input::Microphone, Modality::Audio));
        Ok(InputRead::Unavailable(InputMiss::RecordingRequired))
    }).await;
    assert!(matches!(missing, InputOutcome::NoMatch(ref miss) if miss.missing_modalities == [Modality::Audio]));
    let InputRead::Found(input) = acquire_bytes(&dir.0, b"RIFF....WAVE".to_vec(), Modality::Audio).unwrap()
        else { panic!("expected WAV") };
    assert!(matches!(submit_form_input(&workflow, &dir.0, input.clone()).await,
        InputOutcome::Ready { data, original_source: None } if data == input));
    let probe = acquire_input(&workflow, &dir.0, None, move |_, _, _| {
        let audio = input.clone();
        async move { Ok(InputRead::Found(audio)) }
    }).await;
    assert!(matches!(probe, InputOutcome::Ready { original_source: None, .. }));
    definition["nodes"][0]["modalities"] = json!(["text"]);
    definition["nodes"][0]["requires"] = json!(["text"]);
    assert_eq!(serde_json::from_value::<Workflow>(definition).unwrap().validate(), Err("workflowInputModalities"));
    let mut form = interactive_workflow();
    form["nodes"][0]["fields"][1]["methods"] = json!(["microphone"]);
    assert!(serde_json::from_value::<Workflow>(form.clone()).unwrap().validate().is_err());
    form["nodes"][0]["modalities"][1] = json!("audio");
    form["nodes"][0]["fields"][1]["modality"] = json!("audio");
    serde_json::from_value::<Workflow>(form).unwrap().validate().unwrap();
}

fn interactive_workflow() -> serde_json::Value {
    let mut definition = serde_json::to_value(branch_workflow()).unwrap();
    definition["version"] = json!(INTERACTIVE_INPUT_VERSION);
    definition["nodes"][0] = json!({
        "id":"source", "name":"Input", "type":"input", "mode":"interactive",
        "modalities":["text","image"],
        "fields":[
            {"modality":"text","label":"Task","required":true,"methods":["typing","paste"]},
            {"modality":"image","label":{"en":"Reference"},"required":false,"methods":["file","paste","screenshot"]}
        ],
        "script":"scripts/check.js",
    });
    definition["scripts"]["scripts/check.js"] = json!(r#"
        async function run(input) {
            const text = await input.read("provided", "text");
            if (!text.data.text.startsWith("task")) return {
                status: "no_match", missingModalities: [],
                failedChecks: [{ source: "provided", modality: "text", condition: "Starts with task", reason: "Prefix missing." }]
            };
            const image = await input.read("provided", "image");
            return { status:"ready", data: { ...text.data, ...(image.status === "ok" ? image.data : {}) } };
        }
    "#);
    definition
}

#[test]
fn image_fields_offer_all_methods_in_drafts_and_packages() {
    for methods in [json!(["screenshot"]), json!(["file"]), json!(["paste"]),
        json!(["paste","file"]), json!([]), json!(null)] {
        let mut definition = interactive_workflow();
        let fields = &mut definition["nodes"][0]["fields"];
        fields[0]["methods"] = json!(["typing"]);
        fields[1]["required"] = json!(methods == json!(["screenshot"]));
        if methods.is_null() {
            fields[1].as_object_mut().unwrap().remove("methods");
        } else {
            fields[1]["methods"] = methods;
        }
        let workflow: Workflow = serde_json::from_value(definition.clone()).unwrap();
        definition["nodes"][0]["fields"][1]["methods"] = json!(["file","paste","screenshot"]);
        assert_eq!(json!(workflow), definition);
        let imported = bundle::import(&bundle::export(&workflow).unwrap()).unwrap();
        assert_eq!(json!(imported), definition);
        assert_eq!(imported.form_fields()[1].methods, [FormMethod::File, FormMethod::Paste, FormMethod::Screenshot]);
    }
}

#[test]
fn interactive_input_round_trips_and_rejects_nonportable_or_writeback_fields() {
    let definition = interactive_workflow();
    let workflow: Workflow = serde_json::from_value(definition.clone()).unwrap();
    let workspace = Workspace::new();
    let saved = workspace.0.join("revision");
    bundle::write_directory(&workflow, &saved).unwrap();
    for imported in [
        bundle::import(&bundle::export(&workflow).unwrap()).unwrap(),
        bundle::read_directory(&saved).unwrap(),
    ] {
        assert_eq!(json!(imported), definition);
    }

    for (field, invalid, error) in [
        ("/nodes/0/fields/0/methods", json!(["file"]), "workflowInputFormInvalid"),
        ("/nodes/0/fields/1/methods", json!(["file","file"]), "workflowInputFormInvalid"),
        ("/nodes/0/fields/1/methods", json!(["typing"]), "workflowInputFormInvalid"),
        ("/nodes/0/fields/1/modality", json!("text"), "workflowInputFormInvalid"),
        ("/nodes/3/action", json!("write_back"), "workflowInvalidWriteBack"),
        ("/version", json!(5), "workflowInvalidVersion"),
    ] {
        let mut invalid_definition = definition.clone();
        *invalid_definition.pointer_mut(field).unwrap() = invalid;
        assert_eq!(serde_json::from_value::<Workflow>(invalid_definition).unwrap().validate(), Err(error));
    }

    let mut local_path = definition;
    local_path["nodes"][0]["fields"][1]["path"] = json!("/tmp/private.png");
    assert!(serde_json::from_value::<Workflow>(local_path).is_err());
}

fn screenshot_workflow() -> Workflow {
    let mut workflow: Workflow = serde_json::from_str(include_str!(
        "../../../../skills/synumi-workflow/assets/screenshot/workflow.json"
    )).unwrap();
    workflow.scripts.insert("scripts/input.js".into(), include_str!(
        "../../../../skills/synumi-workflow/assets/screenshot/scripts/input.js"
    ).into());
    workflow.validate().unwrap();
    workflow
}

#[tokio::test]
async fn screenshot_example_supplies_the_model_with_or_without_a_question() {
    let workflow = screenshot_workflow();
    let workspace = Workspace::new();
    let InputRead::Found(mut input) = acquire_bytes(&workspace.0, b"\x89PNG\r\n\x1a\n".to_vec(), Modality::Image).unwrap()
        else { panic!("expected image") };
    for question in [None, Some("What is selected?")] {
        input.text = question.map(str::to_owned);
        let InputOutcome::Ready { data, original_source: None } =
            submit_form_input(&workflow, &workspace.0, input.clone()).await
            else { panic!("form should accept a screenshot") };
        let modes = [Modality::Image, Modality::Text];
        let (text, parts) = media::for_model(&workspace.0, &data, &modes, &modes).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(data.vision, input.vision);
        assert_eq!(text.as_deref(), Some(question.unwrap_or("请简要说明截图中的主要内容。")));
    }
    let missing_image = Data::text("Question alone".into());
    assert!(matches!(submit_form_input(&workflow, &workspace.0, missing_image).await,
        InputOutcome::NoMatch(ref miss) if miss.missing_modalities == [Modality::Image]));
}

#[tokio::test]
async fn openrouter_preserves_formatted_results_and_rejects_missing_or_invalid_text_envelopes() {
    use crate::providers::tests::{compatible_settings, loopback_client, mock_server, read_request};
    use std::io::Write;

    let workspace = Workspace::new();
    let mut workflow = screenshot_workflow();
    let NodeKind::Llm { instructions, .. } = &mut workflow.nodes[1].kind else { panic!() };
    *instructions = "Output only a Markdown table containing the selected JSON.".into();
    let InputRead::Found(mut input) = acquire_bytes(&workspace.0, b"\x89PNG\r\n\x1a\n".to_vec(), Modality::Image).unwrap()
        else { panic!("expected image") };
    input.text = Some("Which row is selected?".into());
    let table = "| JSON |\n| --- |\n| {\"path\":\"a\\\\b\"} |";
    for (reply, accepted) in [
        (format!("```json\n{}\n```", json!({"text":table})), true),
        (table.to_owned(), false),
        (json!({"text":{"path":"a"}}).to_string(), false),
        (json!({"text":table,"extra":true}).to_string(), false),
    ] {
        let (base, worker) = mock_server(move |_, mut stream| {
            let (_, bytes) = read_request(&mut stream);
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert!(body.get("response_format").is_none());
            assert_eq!(body["messages"][1]["content"][1]["type"], "image_url");
            let chunk = json!({"choices":[{"index":0,"delta":{"content":reply},"finish_reason":"stop"}]});
            let events = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}", events.len()).unwrap();
        });
        let mut settings = compatible_settings(&base, 3);
        settings.provider = "openrouter".into();
        let run = execute(&workflow, input.clone(), &workspace.0, Some(Model {
            client: &loopback_client(),
            settings: &settings,
            secret: Some("synthetic"),
            capabilities: &[Modality::Text, Modality::Image],
        }), false).await;
        worker.join().unwrap();
        if accepted {
            assert_eq!(run.report.error, None);
            assert_eq!(run.data.unwrap().text.as_deref(), Some(table));
        } else {
            assert_eq!(run.report.error, Some("workflowModelFailed"));
            assert_eq!(run.report.nodes[1].detail.as_deref(), Some("Output"));
            assert!(run.data.is_none());
        }
    }
}

#[tokio::test]
async fn interactive_submission_checks_required_fields_and_only_reads_submitted_data() {
    let mut workflow: Workflow = serde_json::from_value(interactive_workflow()).unwrap();
    let workspace = Workspace::new();
    let submit = |data| submit_form_input(&workflow, &workspace.0, data);
    assert!(matches!(submit(Data::default()).await,
        InputOutcome::NoMatch(ref miss) if miss.missing_modalities == [Modality::Text]));
    assert!(matches!(submit(Data::text("unmatched".into())).await,
        InputOutcome::NoMatch(ref miss) if miss.failed_checks[0].condition == "Starts with task"));
    let InputRead::Found(mut input) = acquire_bytes(&workspace.0, b"\x89PNG\r\n\x1a\n".to_vec(), Modality::Image).unwrap()
        else { panic!("expected image") };
    input.text = Some("task: review".into());
    assert!(matches!(submit(input.clone()).await,
        InputOutcome::Ready { data, original_source: None } if data == input));

    workflow.scripts.insert("scripts/check.js".into(), "async function run(input) { await input.read('clipboard', 'text'); }".into());
    assert!(matches!(submit_form_input(&workflow, &workspace.0, input).await, InputOutcome::Error(InputFault::InvalidRead)));
}

#[tokio::test]
async fn form_supplies_all_required_modalities_to_the_existing_input_script() {
    let mut definition = scripted_workflow();
    definition["nodes"][0]["modalities"] = json!(["text", "image", "audio"]);
    definition["nodes"][0]["requires"] = json!(["text", "audio", "image"]);
    definition["nodes"][0]["sources"] = json!({"selection":"selected_text","photo":"clipboard","recording":"file"});
    definition["scripts"]["scripts/input.js"] = json!(r#"
        async function run(input) {
            if (input.hasFormInput && (input.lastCopyAgeMs !== null || (await input.read("selection")).source !== "$form"))
                throw Error("A form run must use its own source");
            const note = await input.read(input.hasFormInput ? "$form" : "selection", "text");
            const image = await input.read(input.hasFormInput ? "$form" : "photo", "image");
            const audio = await input.read(input.hasFormInput ? "$form" : "recording", "audio");
            if (!note.data.text.startsWith("task")) return { status: "no_match", missingModalities: [],
                failedChecks: [{ modality: "text", condition: "Starts with task", reason: "Prefix missing" }] };
            return { status: "ready", data: { ...note.data, ...image.data, ...audio.data } };
        }
    "#);
    let workflow: Workflow = serde_json::from_value(definition).unwrap();
    workflow.validate().unwrap();
    let fields = workflow.form_fields();
    assert_eq!(fields.iter().map(|field| field.modality).collect::<Vec<_>>(),
        [Modality::Text, Modality::Image, Modality::Audio]);
    assert!(fields.iter().all(|field| field.required));

    let workspace = Workspace::new();
    let InputRead::Found(mut input) = acquire_bytes(&workspace.0, b"\x89PNG\r\n\x1a\n".to_vec(), Modality::Image).unwrap()
        else { panic!("expected image") };
    input.text = Some("task: review".into());
    assert!(matches!(submit_form_input(&workflow, &workspace.0, input.clone()).await,
        InputOutcome::NoMatch(ref miss) if miss.missing_modalities == [Modality::Audio]));
    let InputRead::Found(audio) = acquire_bytes(&workspace.0, b"RIFF\x00\x00\x00\x00WAVE".to_vec(), Modality::Audio).unwrap()
        else { panic!("expected audio") };
    input.audio = audio.audio;
    assert!(matches!(submit_form_input(&workflow, &workspace.0, input.clone()).await,
        InputOutcome::Ready { data, original_source: None } if data == input));

    input.text = Some("an invalid note".into());
    assert!(matches!(submit_form_input(&workflow, &workspace.0, input.clone()).await,
        InputOutcome::NoMatch(ref miss) if miss.failed_checks[0].condition == "Starts with task"));
    let acquisition = acquire_input(&workflow, &workspace.0, Some(1), move |_, _, modality| {
        let mut data = Data::default();
        data.assign(modality.field(), &input);
        async move { Ok(InputRead::Found(data)) }
    });
    assert!(matches!(acquisition.await,
        InputOutcome::NoMatch(ref miss) if miss.failed_checks[0].condition == "Starts with task"));
}

#[tokio::test]
async fn the_builtin_form_source_provides_data_without_focused_provenance() {
    let workflow = default_polish(&json!({}));
    let workspace = Workspace::new();
    let input = Data::text("Synthetic note".into());
    assert!(matches!(submit_form_input(&workflow, &workspace.0, input.clone()).await,
        InputOutcome::Ready { data, original_source: None } if data == input));
    assert!(matches!(acquire_input(&workflow, &workspace.0, None, move |_, _, _| {
        let data = input.clone();
        async move { Ok(InputRead::Found(data)) }
    }).await, InputOutcome::Ready { original_source: Some(alias), .. } if alias == "focused"));
}

#[test]
fn scripted_input_round_trips_in_packages_and_frozen_definitions() {
    let workflow: Workflow = serde_json::from_value(scripted_workflow()).unwrap();
    let check = |workflow: Workflow| {
        let (input, allowed) = workflow.scripted_input().unwrap();
        assert_eq!(input.requires, [Modality::Image]);
        assert_eq!(allowed, [Modality::Image, Modality::Text]);
        assert_eq!(input.sources["file"], Input::File);
        assert!(workflow.scripts.contains_key(&input.script));
    };
    check(bundle::import(&bundle::export(&workflow).unwrap()).unwrap());
    let workspace = Workspace::new();
    let definition = workspace.0.join("revision");
    bundle::write_directory(&workflow, &definition).unwrap();
    check(bundle::read_directory(&definition).unwrap());

    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(definition.join("workflow.json")).unwrap()).unwrap();
    assert!(document.get("scripts").is_none());
    assert_eq!(document["nodes"][0]["sources"]["file"], "file");
}

#[test]
fn rejects_mixed_or_impossible_scripted_inputs() {
    let mut definition = scripted_workflow();
    definition["nodes"][0]["source"] = json!("clipboard");
    assert!(serde_json::from_value::<Workflow>(definition).is_err());
    let mut definition = scripted_workflow();
    definition["nodes"][0]["sources"]["file"] = json!({ "path": "/tmp/private.png" });
    assert!(serde_json::from_value::<Workflow>(definition).is_err());
    let mut definition = scripted_workflow();
    definition["nodes"][0]["requires"] = json!(["image", "video"]);
    definition["nodes"][0]["modalities"] = json!(["image", "video"]);
    let workflow: Workflow = serde_json::from_value(definition).unwrap();
    assert_eq!(workflow.validate(), Err("workflowInputModalities"));
    let mut definition = scripted_workflow();
    definition["version"] = json!(VERSION);
    let workflow: Workflow = serde_json::from_value(definition).unwrap();
    assert_eq!(workflow.validate(), Err("workflowInvalidVersion"));
}

#[tokio::test]
async fn scripted_acquisition_only_reads_matching_sources_and_explains_misses() {
    let workspace = Workspace::new();
    let mut definition = scripted_workflow();
    definition["scripts"]["scripts/input.js"] = json!(r#"
        async function run(input) {
            const failedChecks = [];
            if (input.lastCopyAgeMs !== null && input.lastCopyAgeMs <= 15000) {
                const copied = await input.read("clipboard", "image");
                if (copied.status === "ok") return { status: "ready", data: copied.data };
                failedChecks.push({ source: "clipboard", modality: "image", condition: "Image on clipboard", reason: copied.reason });
            } else {
                failedChecks.push({ source: "clipboard", modality: "image", condition: "Recent copy", reason: input.lastCopyAgeMs === null ? "No copy observed" : "Copy too old" });
            }
            const file = await input.read("file", "image");
            if (file.status === "ok") return { status: "ready", data: file.data };
            failedChecks.push({ source: "file", modality: "image", condition: "File is an image", reason: file.reason });
            return { status: "no_match", missingModalities: ["image"], failedChecks };
        }
    "#);
    let workflow: Workflow = serde_json::from_value(definition).unwrap();
    for (age, fallback_valid, expected_calls) in [
        (Some(14_999), true, vec!["clipboard"]),
        (Some(15_000), true, vec!["clipboard"]),
        (Some(15_001), true, vec!["file"]),
        (None, false, vec!["file"]),
    ] {
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let result = acquire_input(&workflow, &workspace.0, age, {
            let calls = calls.clone();
            let dir = workspace.0.clone();
            move |alias, _, mode| {
                calls.lock().unwrap().push(alias);
                let dir = dir.clone();
                async move {
                    if fallback_valid {
                        acquire_bytes(&dir, b"\x89PNG\r\n\x1a\n".to_vec(), mode)
                    } else {
                        Ok(InputRead::Unavailable(InputMiss::FormatMissing))
                    }
                }
            }
        }).await;
        assert_eq!(*calls.lock().unwrap(), expected_calls);
        if fallback_valid {
            assert!(matches!(result, InputOutcome::Ready { data, original_source: None } if data.vision.is_some()));
        } else {
            let diagnostic = json!(result.diagnostic());
            assert_eq!(diagnostic["status"], "no_match");
            assert_eq!(diagnostic["missingModalities"], json!(["image"]));
            assert_eq!(diagnostic["failedChecks"][0]["condition"], "Recent copy");
            assert_eq!(diagnostic["failedChecks"][0]["reason"], "No copy observed");
            assert_eq!(diagnostic["failedChecks"][1]["source"], "file");
        }
    }

    let denied = acquire_input(&workflow, &workspace.0, Some(0), |_, _, _| async {
        Err(InputFault::PermissionDenied)
    }).await;
    assert!(matches!(denied, InputOutcome::Error(InputFault::PermissionDenied)));
}

#[tokio::test]
async fn readiness_checks_media_and_focus_provenance_after_script_execution() {
    let workspace = Workspace::new();
    let mut definition = scripted_workflow();
    definition["nodes"][0]["modalities"] = json!(["text","image"]);
    for (kind, script, requires, originated) in [
        (Input::FocusedText, "return {status:'ready', data:(await input.read('active')).data};", vec!["text"], true),
        (Input::SelectedText, "return {status:'ready', data:(await input.read('active')).data};", vec!["text"], true),
        (Input::SelectedText, "const {data}=await input.read('active'); return {status:'ready', data:{...data}};", vec!["text"], false),
        (Input::FocusedText, "return {status:'ready', data:(await input.read('active')).data};", vec!["image"], false),
    ] {
        definition["nodes"][0]["sources"] = json!({"active":kind});
        definition["nodes"][0]["requires"] = json!(requires);
        definition["scripts"]["scripts/input.js"] = json!(format!("async function run(input) {{ {script} }}"));
        let workflow: Workflow = serde_json::from_value(definition.clone()).unwrap();
        let outcome = acquire_input(&workflow, &workspace.0, None, move |_, source, _| async move {
            assert_eq!(source, kind);
            Ok(InputRead::Found(Data::text("Keep the selected draft".into())))
        }).await;
        if requires == ["image"] {
            assert_eq!(json!(outcome.diagnostic())["missingModalities"], json!(["image"]));
        } else {
            assert!(matches!(outcome, InputOutcome::Ready { original_source, .. } if original_source.is_some() == originated));
        }
    }
}

#[tokio::test]
async fn scripted_acquisition_bounds_execution_and_reports_faults() {
    let workspace = Workspace::new();
    let mut definition = scripted_workflow();
    for (script, expected) in [
        ("throw new Error('test failure');", InputFault::ScriptFailed),
        ("return {status:'unexpected'};", InputFault::InvalidResult),
        ("return await input.read('unbound', 'image');", InputFault::InvalidRead),
        ("return await input.read('clipboard', 'image');", InputFault::BindingMissing),
        ("while (true) {}", InputFault::Timeout),
    ] {
        definition["scripts"]["scripts/input.js"] =
            json!(format!("async function run(input) {{ {script} }}"));
        let workflow: Workflow = serde_json::from_value(definition.clone()).unwrap();
        let outcome = acquire_input(&workflow, &workspace.0, None, |_, _, _| async {
            Err(InputFault::BindingMissing)
        }).await;
        assert!(matches!(outcome, InputOutcome::Error(code) if code == expected));
    }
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
        document: None,
        file: None,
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
