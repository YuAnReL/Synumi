use super::*;
use crate::providers::tests::{compatible_settings, loopback_client, mock_server, read_request};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::Write;

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

fn image_workflow() -> Workflow {
    let workflow: Workflow = serde_json::from_value(json!({
        "version":6,"name":"Inspect image",
        "nodes":[
            {"id":"src","type":"input","name":"Image","mode":"interactive","modalities":["image"],
             "fields":[{"modality":"image","label":"Image","methods":["file","screenshot"],"required":true}]},
            {"id":"pass","type":"program","name":"Pass image","script":"scripts/pass.js"},
            {"id":"see","type":"llm","name":"Describe","instructions":"Describe the image.","modalities":["image"]},
            {"id":"end","type":"output","name":"Result","action":"show"}
        ],
        "routes":[{"from":"src","to":"pass"},{"from":"pass","to":"see"},{"from":"see","to":"end"}],
        "wires":[{"from":"src","to":"pass","field":"vision"},{"from":"pass","to":"see","field":"vision"},
                 {"from":"see","to":"end","field":"text"}],
        "scripts":{"scripts/pass.js": "function run(input) { if (!synumi.readBase64(input.vision.path)) throw Error('missing image'); return {vision:input.vision}; }"}
    })).unwrap();
    workflow.validate().unwrap();
    workflow
}

#[tokio::test]
async fn file_and_capture_bytes_reach_the_same_image_only_model_through_a_program() {
    let workspace = Workspace::new();
    let source = Workspace::new();
    let file = source.0.join("original.png");
    let bytes = STANDARD.decode(PNG).unwrap();
    fs::write(&file, &bytes).unwrap();
    let workflow = image_workflow();
    for input in [
        acquire_file(&workspace.0, &file, Modality::Image).unwrap(),
        acquire_bytes(&workspace.0, bytes, Modality::Image).unwrap(),
    ] {
        let InputRead::Found(input) = input else {
            panic!("image missing")
        };
        let InputOutcome::Ready { data, .. } =
            submit_form_input(&workflow, &workspace.0, input).await
        else {
            panic!("image rejected");
        };
        let (base, worker) = mock_server(|_, mut stream| {
            let (headers, body) = read_request(&mut stream);
            assert!(headers.starts_with("POST /v1/chat/completions "));
            let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                request["messages"][1]["content"],
                json!([
                    {"type":"text","text":json!({"text":null}).to_string()},
                    {"type":"image_url","image_url":{"url":format!("data:image/png;base64,{PNG}")}}
                ])
            );
            let reply = json!({"choices":[{"finish_reason":"stop",
                "message":{"role":"assistant","content":json!({"text":"seen"}).to_string()}}]})
            .to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
        });
        let mut settings = compatible_settings(&base, 3);
        settings.provider = "openrouter".into();
        let run = execute(
            &workflow,
            data,
            &workspace.0,
            Some(Model {
                client: &loopback_client(),
                settings: &settings,
                secret: Some("synthetic"),
                capabilities: &capabilities(&settings, &[Modality::Image]),
            }),
            false,
        )
        .await;
        worker.join().unwrap();
        assert_eq!(run.report.error, None);
        assert_eq!(run.data.unwrap().text.as_deref(), Some("seen"));
    }
}

#[test]
fn gateway_image_support_requires_confirmation_and_matching_bytes() {
    let workspace = Workspace::new();
    let mut settings = compatible_settings("http://127.0.0.1:8000", 3);
    settings.model = "gpt-4o".into();
    let image = [Modality::Image];
    let input = Data {
        vision: Some(Media {
            path: "content.png".into(),
        }),
        ..Default::default()
    };
    let path = workspace.0.join("content.png");
    for provider in ["openrouter", "openai_compatible"] {
        settings.provider = provider.into();
        let unverified = capabilities(&settings, &[]);
        let verified = capabilities(&settings, &image);
        fs::write(&path, STANDARD.decode(PNG).unwrap()).unwrap();
        let prepare = |caps: &[Modality]| media::for_model(&workspace.0, &input, &image, caps);
        assert!(matches!(prepare(&unverified), Err("workflowModelModality")));
        assert_eq!(prepare(&verified).unwrap().1[0].encoded, PNG);
        fs::write(&path, b"\x00\x00\x00\x18ftypisom").unwrap();
        assert!(matches!(prepare(&verified), Err("workflowModelModality")));
        fs::write(&path, b"plain text").unwrap();
        assert!(matches!(prepare(&verified), Err("workflowInvalidMedia")));
    }
}

#[tokio::test]
async fn node_retries_only_the_rejected_image_request_and_reports_the_fallback() {
    let workspace = Workspace::new();
    let workflow = image_workflow();
    let InputRead::Found(input) = acquire_bytes(&workspace.0, STANDARD.decode(PNG).unwrap(), Modality::Image).unwrap()
        else { panic!("image missing") };
    let InputOutcome::Ready { data, .. } = submit_form_input(&workflow, &workspace.0, input).await
        else { panic!("image rejected") };
    let (base, worker) = mock_server(|listener, mut stream| {
        let (_, bytes) = read_request(&mut stream);
        let mut first: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(first["model"], "vendor/vision");
        assert!(first["messages"][1]["content"][1]["image_url"]["url"].as_str().unwrap().ends_with(PNG));
        assert_eq!(first.as_object_mut().unwrap().remove("reasoning"), Some(json!({"effort":"low","exclude":true})));
        let error = json!({"error":{"message":"This model does not support reasoning."}}).to_string();
        write!(stream, "HTTP/1.1 400 Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}", error.len()).unwrap();
        drop(stream);
        let mut next = crate::providers::tests::accept_mock_peer(&listener);
        let (_, bytes) = read_request(&mut next);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(), first);
        let reply = json!({"choices":[{"finish_reason":"stop",
            "message":{"role":"assistant","content":json!({"text":"seen"}).to_string()}}]}).to_string();
        write!(next, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", reply.len()).unwrap();
    });
    let mut settings = compatible_settings(&base, 3);
    settings.provider = "openrouter".into();
    settings.openrouter_image_model = Some("vendor/vision".into());
    settings.node_efforts = serde_json::from_value(json!({"see":"low"})).unwrap();
    let run = execute(&workflow, data, &workspace.0, Some(Model {
        client: &loopback_client(), settings: &settings, secret: Some("synthetic"),
        capabilities: &capabilities(&settings, &[Modality::Image]),
    }), false).await;
    worker.join().unwrap();
    assert_eq!(run.report.error, None);
    assert_eq!(json!(run.report)["nodes"][2]["model_request"]["reasoning_fallback"], true);
    assert_eq!(run.data.unwrap().text.as_deref(), Some("seen"));
    assert_eq!(json!(settings.node_efforts), json!({"see":"low"}));
}

#[tokio::test]
async fn openrouter_binds_the_image_reader_and_text_summary_to_different_models() {
    use crate::providers::tests::accept_mock_peer;
    let workspace = Workspace::new();
    for question in [false, true] {
        let mut graph = json!(image_workflow());
        if question {
            graph["nodes"][0]["modalities"] = json!(["image", "text"]);
            graph["nodes"][0]["fields"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "modality":"text","methods":["typing"],"required":true,"label":"Question"
                }));
            graph["nodes"][2]["modalities"] = json!(["text", "image"]);
            graph["wires"]
                .as_array_mut()
                .unwrap()
                .push(json!({"from":"src","to":"see","field":"text"}));
        }
        graph["nodes"].as_array_mut().unwrap().insert(3,json!({
            "id":"summarize","name":"Summary","type":"llm","instructions":"Summarize","modalities":["text"]
        }));
        graph["routes"][2]["to"] = json!("summarize");
        graph["routes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from":"summarize","to":"end"}));
        graph["wires"][2]["to"] = json!("summarize");
        graph["wires"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from":"summarize","to":"end","field":"text"}));
        let workflow: Workflow = serde_json::from_value(graph).unwrap();
        workflow.validate().unwrap();
        let InputRead::Found(mut input) =
            acquire_bytes(&workspace.0, STANDARD.decode(PNG).unwrap(), Modality::Image).unwrap()
        else {
            panic!()
        };
        input.text = question.then(|| "What?".into());
        let (base, worker) = mock_server(move |listener, first| {
            for (i, mut socket) in std::iter::once(first)
                .chain(std::iter::once_with(|| accept_mock_peer(&listener)))
                .enumerate()
            {
                let (_, bytes) = read_request(&mut socket);
                let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(body["max_tokens"], 8192);
                let content = &body["messages"][1]["content"];
                if i == 0 {
                    assert_eq!(body["model"], "vendor/vision");
                    assert_eq!(content[1]["type"], "image_url");
                    assert_eq!(
                        content[0]["text"].as_str().unwrap().contains("What?"),
                        question
                    );
                } else {
                    assert_eq!(body["model"], "vendor/text");
                    assert_eq!(content, &json!({"text":"read"}).to_string());
                    assert!(!body.to_string().contains(PNG));
                }
                let result = if i == 0 { "read" } else { "done" };
                let reply = json!({"choices":[{"finish_reason":"stop",
                    "message":{"role":"assistant","content":json!({"text": result}).to_string()}}]})
                .to_string();
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            }
        });
        let mut settings = Settings::parse(&json!({"provider":"openrouter","model":"vendor/text",
            "openrouter_image_model":"vendor/vision","max_output_tokens":8192,"timeout_seconds":3}))
        .unwrap();
        settings.base_url = base;
        let run = execute(
            &workflow,
            input,
            &workspace.0,
            Some(Model {
                client: &loopback_client(),
                settings: &settings,
                secret: Some("synthetic"),
                capabilities: &capabilities(&settings, &[]),
            }),
            false,
        )
        .await;
        worker.join().unwrap();
        assert_eq!(run.report.error, None);
        assert_eq!(run.report.nodes[2].model.as_deref(), Some("vendor/vision"));
        assert_eq!(run.report.nodes[3].model.as_deref(), Some("vendor/text"));
        assert_eq!(settings.model, "vendor/text");
        assert_eq!(run.data.unwrap().text.as_deref(), Some("done"));
    }
}

#[test]
fn single_model_providers_keep_their_own_ids_and_router_ids_are_validated() {
    for (provider, model) in [
        ("openai_chatgpt", "gpt-6-luna"),
        ("openai_api", "gpt-5.4-mini"),
        ("anthropic", "claude-haiku-5-5"),
    ] {
        let mut config = json!({"provider":provider,"model":model});
        let settings = Settings::parse(&config).unwrap();
        assert!(capabilities(&settings, &[]).contains(&Modality::Image));
        config["openrouter_image_model"] = json!("unrelated");
        assert!(Settings::parse(&config).is_none());
    }
    let old = Settings::parse(&json!({"provider":"openrouter","model":"custom"})).unwrap();
    assert_eq!(capabilities(&old, &[]), [Modality::Text]);
    assert!(capabilities(&old, &[Modality::Image]).contains(&Modality::Image));
    for id in [
        json!(""),
        json!("bad id"),
        json!("x".repeat(257)),
        json!(23),
        json!(null),
    ] {
        assert!(Settings::parse(
            &json!({"provider":"openrouter","model":"text","openrouter_image_model":id})
        )
        .is_none());
    }
}
