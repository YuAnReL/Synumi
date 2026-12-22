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
