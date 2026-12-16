use super::*;
use crate::providers::tests::{
    accept_mock_peer, compatible_settings, loopback_client, mock_server, read_request,
};
use std::io::Write;

fn example() -> Workflow {
    let mut graph: Workflow = serde_json::from_str(include_str!(
        "../../../../skills/synumi-workflow/assets/document-llm/workflow.json"
    ))
    .unwrap();
    graph.scripts.insert(
        "scripts/input.js".into(),
        include_str!("../../../../skills/synumi-workflow/assets/document-llm/scripts/input.js")
            .into(),
    );
    bundle::import(&bundle::export(&graph).unwrap()).unwrap()
}

fn material(s: &str) -> Document {
    FileSnapshot::synthetic("private-name.txt", s)
        .unwrap()
        .parse_document()
        .unwrap()
}

fn batch() -> Data {
    Data {
        document: Document::combine(vec![
            material("first-private </document>"),
            material("second-private"),
        ]),
        ..Default::default()
    }
}

#[test]
fn only_explicit_document_consumers_accept_one_input_wire() {
    let graph = example();
    for change in [
        "missing",
        "duplicate",
        "undeclared",
        "reverse",
        "file",
        "version",
        "program",
        "output",
    ] {
        let mut bad = json!(&graph);
        match change {
            "missing" => bad["wires"][0]["field"] = json!("text"),
            "duplicate" => bad["wires"]
                .as_array_mut()
                .unwrap()
                .push(json!(graph.wires[0])),
            "undeclared" => bad["nodes"][1]["modalities"] = json!(["text"]),
            "reverse" => bad["wires"][0]["from"] = json!("result"),
            "file" => bad["nodes"][1]["modalities"] = json!(["file"]),
            "version" => bad["version"] = json!(5),
            "program" => {
                bad["nodes"][1] = json!({"id":"extract","type":"program","name":"read","script":"scripts/read.js"});
                bad["scripts"]["scripts/read.js"] =
                    json!("function run() { return {text:'test'}; }");
            }
            _ => bad["wires"][0]["to"] = json!("result"),
        }
        assert!(
            serde_json::from_value::<Workflow>(bad)
                .unwrap()
                .validate()
                .is_err(),
            "{change}"
        );
    }
}

#[tokio::test]
async fn one_batch_per_connected_model_and_no_implicit_forwarding() {
    for reconnect in [false, true] {
        let workspace = Workspace::new();
        let history = Workspace::new();
        let mut graph = example();
        graph.nodes.insert(2,serde_json::from_value(json!({"id":"second","name":"Format","type":"llm",
            "instructions":"Write one sentence.","modalities":if reconnect {vec!["document","text"]} else {vec!["text"]}})).unwrap());
        graph.routes[1].to = "second".into();
        graph.routes.push(Route {
            from: "second".into(),
            to: "result".into(),
            exit: None,
        });
        graph.wires[1].to = "second".into();
        graph.wires.push(Wire {
            from: "second".into(),
            to: "result".into(),
            field: Field::Text,
        });
        if reconnect {
            graph.wires.push(Wire {
                from: "source".into(),
                to: "second".into(),
                field: Field::Document,
            });
        }
        graph.validate().unwrap();
        let InputOutcome::Ready { data, .. } =
            submit_form_input(&graph, &workspace.0, batch()).await
        else {
            panic!()
        };
        let trace = RunTrace::start(&workspace.0, &history.0, &graph, &data).unwrap();
        let (base, worker) = mock_server(move |listener, first| {
            let mut xml = Value::Null;
            for (i, mut socket) in std::iter::once(first)
                .chain(std::iter::once_with(|| accept_mock_peer(&listener)))
                .enumerate()
            {
                let (_, bytes) = read_request(&mut socket);
                let body: Value = serde_json::from_slice(&bytes).unwrap();
                assert!(!body.to_string().contains("private-name"));
                assert!(!body["messages"][0].to_string().contains("first-private"));
                let input: Value =
                    serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
                if i == 0 {
                    assert!(input.get("text").is_none());
                    xml = input["document"].clone();
                    let tree = roxmltree::Document::parse(xml.as_str().unwrap()).unwrap();
                    let docs: Vec<_> = tree.root_element().children().collect();
                    assert_eq!(docs.len(), 2);
                    assert_eq!(docs[0].attribute("id"), Some("1"));
                    assert_eq!(docs[1].attribute("id"), Some("2"));
                    assert_eq!(
                        docs[0].first_child().unwrap().text(),
                        Some("first-private </document>")
                    );
                    assert_eq!(
                        docs[1].first_child().unwrap().text(),
                        Some("second-private")
                    );
                } else {
                    assert_eq!(input["text"], "extracted");
                    if reconnect {
                        assert_eq!(input["document"], xml);
                    } else {
                        assert_eq!(input, json!({"text":"extracted"}));
                    }
                }
                let result = json!({"text":if i==0 {"extracted"}else{"delivered"}});
                let reply=json!({"choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":result.to_string()}}]}).to_string();
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",reply.len(),reply).unwrap();
            }
        });
        let run = execute_recorded(
            &graph,
            data,
            &workspace.0,
            Some(Model {
                client: &loopback_client(),
                settings: &compatible_settings(&base, 3),
                secret: Some("synthetic"),
                capabilities: &[Modality::Text],
            }),
            false,
            None,
            Some(&trace),
        )
        .await;
        worker.join().unwrap();
        assert_eq!(run.report.error, None);
        assert_eq!(run.data.unwrap(), Data::text("delivered".into()));
        let report = json!(run.report);
        assert!(report["nodes"][1]["output"].get("document").is_none());
        assert_eq!(
            report["nodes"][1]["input"]["document"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(!report.to_string().contains("-private"));
        for entry in fs::read_dir(&history.0).unwrap() {
            let bytes = fs::read(entry.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("-private"));
        }
        assert!(trace_sample(&history.0).is_err());
    }
}

#[tokio::test]
async fn skipped_document_step_does_not_read_or_forward_the_batch() {
    let workspace = Workspace::new();
    let mut definition = json!(example());
    definition["nodes"][0]["modalities"] = json!(["document", "text"]);
    definition["nodes"][0]["requires"] = json!(["text"]);
    definition["nodes"].as_array_mut().unwrap().push(json!({
        "id":"route", "name":"Select", "type":"branch",
        "cases":[{"when":{"op":"equals","value":"extract"},"exit":"model"}],
        "default":"direct"
    }));
    definition["routes"] = json!([
        {"from":"source","to":"route"},
        {"from":"route","to":"result","exit":"direct"},
        {"from":"route","to":"extract","exit":"model"},
        {"from":"extract","to":"result"}
    ]);
    definition["wires"].as_array_mut().unwrap().extend([
        json!({"from":"source","to":"route","field":"text"}),
        json!({"from":"route","to":"result","field":"text"}),
    ]);
    let workflow: Workflow = serde_json::from_value(definition).unwrap();
    let mut data = batch();
    data.text = Some("local".into());
    let run = execute(&workflow, data, &workspace.0, None, false).await;
    assert_eq!(run.data.unwrap(), Data::text("local".into()));
    assert!(run
        .report
        .nodes
        .iter()
        .any(|s| s.id == "extract" && s.status == "skipped"));

    let client = loopback_client();
    let settings = compatible_settings("http://127.0.0.1:1", 1);
    let run = execute(
        &workflow,
        Data::text("extract".into()),
        &workspace.0,
        Some(Model {
            client: &client,
            settings: &settings,
            secret: Some("synthetic"),
            capabilities: &[Modality::Text],
        }),
        false,
    )
    .await;
    assert_eq!(run.report.error, Some("workflowMissingField"));
}

#[test]
fn document_capability_does_not_request_unwired_text_or_grant_image_support() {
    use Modality::{Document, Image, Text};
    let workspace = Workspace::new();
    let mut data = batch();
    data.text = Some("unwired".into());
    fs::write(workspace.0.join("chart.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    data.vision = Some(Media {
        path: "chart.png".into(),
    });
    let model_input = |requested: &[Modality], supported: &[Modality]| {
        media::for_model(&workspace.0, &data, requested, supported)
    };
    assert!(matches!(
        model_input(&[Document, Image], &[Text]),
        Err("workflowModelModality")
    ));
    let (text, parts) = model_input(&[Document, Image], &[Text, Image]).unwrap();
    assert!(text.is_none());
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].mime, "image/png");
    let (text, parts) = model_input(&[Text, Document], &[Text]).unwrap();
    assert_eq!(text, data.text);
    assert!(parts.is_empty());
}

#[tokio::test]
async fn document_errors_stop_before_sending_or_classify_the_provider_response() {
    let dir = Workspace::new();
    let graph = example();
    let client = loopback_client();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let settings = compatible_settings(&format!("http://{}", listener.local_addr().unwrap()), 1);
    let mut invalid = batch();
    invalid.document = Document::combine(vec![
        material("ok"),
        Document::from(ParsedDocument {
            format: "xlsx",
            status: "complete",
            blocks: vec![json!({"type":"empty_sheet","sheet":"Data"})],
            warnings: vec![],
        }),
    ]);
    let huge = Data {
        document: Some(Document::from(ParsedDocument {
            format: "text",
            status: "complete",
            blocks: vec![json!({"type":"text","text":"&".repeat(220000)})],
            warnings: vec![],
        })),
        ..Default::default()
    };
    for (data, capabilities, error) in [
        (invalid, vec![Modality::Text], "workflowDocumentInvalid"),
        (huge, vec![Modality::Text], "workflowDocumentTooLarge"),
        (batch(), vec![], "workflowModelModality"),
    ] {
        let run = execute(
            &graph,
            data,
            &dir.0,
            Some(Model {
                client: &client,
                settings: &settings,
                secret: Some("synthetic"),
                capabilities: &capabilities,
            }),
            false,
        )
        .await;
        assert_eq!(run.report.error, Some(error));
        if error == "workflowDocumentInvalid" {
            assert_eq!(run.report.nodes[1].detail.as_deref(), Some("#2"));
        }
        assert!(run.data.is_none());
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    for (code, expected) in [
        ("context_length_exceeded", "workflowModelContextLimit"),
        ("invalid_request", "workflowModelFailed"),
    ] {
        let (base, worker) = mock_server(move |_, mut socket| {
            read_request(&mut socket);
            let error = json!({"error":{"code":code}}).to_string();
            write!(socket,"HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",error.len(),error).unwrap();
        });
        let run = execute(
            &graph,
            batch(),
            &dir.0,
            Some(Model {
                client: &client,
                settings: &compatible_settings(&base, 3),
                secret: Some("synthetic"),
                capabilities: &[Modality::Text],
            }),
            false,
        )
        .await;
        worker.join().unwrap();
        assert_eq!(run.report.error, Some(expected));
        assert!(run.data.is_none());
    }
}
