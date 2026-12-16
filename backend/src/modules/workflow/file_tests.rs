use super::*;
use std::io::{Cursor, Write};

fn graph(script: &str) -> Workflow {
    serde_json::from_value(json!({
        "version":7, "name":"File checks",
        "nodes":[
            {"id":"source","name":"Source","type":"input","script":"scripts/read.js",
             "sources":{"orders":"file"},"modalities":["file","text"],"requires":["file"]},
            {"id":"process","name":"Process","type":"program","script":"scripts/process.js"},
            {"id":"result","name":"Show","type":"output","action":"show"}
        ],
        "routes":[{"from":"source","to":"process"},{"from":"process","to":"result"}],
        "wires":[{"from":"source","to":"process","field":"file"},
                 {"from":"source","to":"process","field":"text"},
                 {"from":"process","to":"result","field":"text"}],
        "scripts":{"scripts/read.js":r#"async function run(input) {
            const file = await input.read("orders","file")
            if (file.status !== "ok") return {status:"no_match", missingModalities:["file"],
                failedChecks:[{modality:"file",condition:"Has a file",reason:file.reason}]}
            if (input.hasFormInput && file.source !== "$form") throw Error()
            const note = await input.read("$form","text")
            return {status:"ready",data:{...file.data,...note.data}}
        }"#,"scripts/process.js":script}
    }))
    .unwrap()
}

fn document_graph() -> Workflow {
    serde_json::from_value(json!({
        "version":8, "name":"Document input",
        "nodes":[
            {"id":"source","name":"Source","type":"input","script":"scripts/read.js",
             "sources":{"orders":"file"},"modalities":["document","text"],"requires":["document"]},
            {"id":"result","name":"Show","type":"output","action":"show"}
        ],
        "routes":[{"from":"source","to":"result"}],
        "wires":[{"from":"source","to":"result","field":"text"}],
        "scripts":{"scripts/read.js":r#"async function run(input) {
            const source = input.hasFormInput ? "$form" : "orders";
            const result = await input.read(source, "document");
            if (result.status !== "ok") return {status:"no_match", missingModalities:["document"],
                failedChecks:[{modality:"document",condition:"Readable document",reason:result.reason}]};
            const {document} = result.data;
            if (result.source !== source || "file" in result.data || "path" in document ||
                document.format !== "text" || document.status !== "complete" ||
                !Object.isFrozen(document.blocks[0]) || !document.blocks[0].text.endsWith("private-end")) throw Error();
            const note = await input.read("$form", "text");
            return {status:"ready",data:{...note.data, document}};
        }"#}
    })).unwrap()
}

#[test]
fn author_keeps_old_graphs_editable_and_rejects_new_raw_file_inputs() {
    let patch = |before: Workflow, after: Workflow| {
        let request: AuthorRequest = serde_json::from_value(json!({
            "instruction":"Change input", "turn":1, "draft":before
        }))
        .unwrap();
        patch_draft(
            &request,
            vec![PatchOperation::SetNode {
                node: after.nodes[0].clone(),
            }],
        )
    };
    let legacy = graph("function run(){return {text:'test'}}");
    assert_eq!(patch(legacy.clone(), legacy.clone()).unwrap().version, 7);
    assert_eq!(
        patch(document_graph(), document_graph()).unwrap().version,
        8
    );
    assert!(matches!(
        patch(document_graph(), legacy),
        Err("workflowInputModalities")
    ));
}

#[tokio::test]
async fn document_input_keeps_the_complete_parsed_source_and_question_separate() {
    let dir = Workspace::new();
    let path = dir.0.join("private-source.txt");
    let source = format!("{}private-end", "a".repeat(1024 * 1024 - 11));
    fs::write(&path, &source).unwrap();
    let workflow = bundle::import(&bundle::export(&document_graph()).unwrap()).unwrap();
    let fields = workflow.form_fields();
    assert_eq!(fields[0].modality, Modality::Document);
    assert!(fields[0].required && fields[0].methods == [FormMethod::File]);
    let workspace = dir.0.clone();
    let fixed = acquire_input(&workflow, &dir.0, None, move |alias, kind, mode| {
        assert_eq!(
            (alias.as_str(), kind, mode),
            ("orders", Input::File, Modality::Document)
        );
        let root = workspace.clone();
        async move { acquire_file(&root, &root.join("private-source.txt"), mode) }
    })
    .await;
    let upload = read_document_upload(&path).unwrap();
    fs::write(&path, "replaced").unwrap();
    let mut submitted = Data::text("Question".into());
    submitted.document = Some(upload.document.into());
    let form = submit_form_input(&workflow, &dir.0, submitted).await;
    for (outcome, question) in [(fixed, None), (form, Some("Question"))] {
        let InputOutcome::Ready {
            data,
            original_source: None,
        } = outcome
        else {
            panic!("{:?}", outcome.diagnostic())
        };
        assert!(data.file.is_none());
        assert_eq!(data.text.as_deref(), question);
        assert_eq!(
            data.document.as_ref().unwrap().parsed().unwrap().blocks[0]["text"],
            source
        );
        assert!(!format!("{data:?}").contains("private-end"));
        let summary = json!(data);
        assert_eq!(
            summary["document"],
            json!({"format":"text","status":"complete"})
        );
        let restored: Data = serde_json::from_value(summary).unwrap();
        assert!(!restored.validate());
        if question.is_some() {
            let history = Workspace::new();
            let trace = RunTrace::start(&dir.0, &history.0, &workflow, &data).unwrap();
            let run =
                execute_recorded(&workflow, data, &dir.0, None, false, None, Some(&trace)).await;
            assert_eq!(run.report.error, None);
            let report = json!(run.report);
            assert_eq!(report["nodes"][0]["output"]["document"]["format"], "text");
            assert!(report["nodes"][1]["input"].get("document").is_none());
            assert!(!report.to_string().contains("private-end"));
            assert!(trace_sample(&history.0).is_err());
            assert!(!fs::read_to_string(history.0.join("input.json"))
                .unwrap()
                .contains("private-end"));
        }
    }
}

#[tokio::test]
async fn form_documents_are_ordered_immutable_and_preserve_the_question_and_source() {
    let dir = Workspace::new();
    let path = dir.0.join("private.txt");
    let word = dir.0.join("private.docx");
    fs::write(&path, "private-first").unwrap();
    fs::write(
        &word,
        office(&[(
            "word/document.xml",
            r#"<w:document xmlns:w="urn:test">
        <w:body><w:p><w:r><w:drawing/><w:t>private-second</w:t></w:r></w:p></w:body>
    </w:document>"#,
        )]),
    )
    .unwrap();
    let parts = [&path, &word]
        .into_iter()
        .map(|file| Document::from(read_document_upload(file).unwrap().document))
        .collect();
    fs::write(&path, "changed").unwrap();
    let mut submitted = Data::text("Compare".into());
    submitted.document = Some(Document::combine(parts).unwrap());
    assert!(submitted.validate());
    assert!(Document::combine(vec![]).is_none());
    let mut workflow = document_graph();
    let script = r#"async function run(input) {
        const read = await input.read("orders", "document");
        const {document} = read.data;
        if (read.source !== "$form" || !Array.isArray(document) || document.length !== 2 ||
            !Object.isFrozen(document) || !Object.isFrozen(document[1].blocks[0]) ||
            document[0].blocks[0].text !== "private-first" ||
            document[1].blocks[0].text !== "private-second" ||
            document[0].format !== "text" || document[0].status !== "complete" || document[0].warnings.length ||
            document[1].format !== "docx" || document[1].status !== "partial" ||
            document[1].warnings[0].code !== "image" || !Object.isFrozen(document[1].warnings[0]) ||
            document.some(d => "path" in d || "name" in d)) throw Error();
        const note = await input.read("$form", "text");
        return {status:"ready",data:{...note.data, document}};
    }"#;
    workflow
        .scripts
        .insert("scripts/read.js".into(), script.into());
    let outcome = submit_form_input(&workflow, &dir.0, submitted.clone()).await;
    let InputOutcome::Ready {
        data,
        original_source: None,
    } = outcome
    else {
        panic!("{:?}", outcome.diagnostic());
    };
    assert_eq!(data, submitted);
    let summary = json!(data);
    assert_eq!(
        summary["document"],
        json!([
            {"format":"text","status":"complete"}, {"format":"docx","status":"partial"}
        ])
    );
    assert!(!serde_json::from_value::<Data>(summary).unwrap().validate());
    let history = Workspace::new();
    let trace = RunTrace::start(&dir.0, &history.0, &workflow, &data).unwrap();
    let run = execute_recorded(&workflow, data, &dir.0, None, false, None, Some(&trace)).await;
    assert_eq!(run.report.error, None);
    assert!(!json!(run.report).to_string().contains("private-"));
    assert!(!fs::read_to_string(history.0.join("input.json"))
        .unwrap()
        .contains("private-"));
    assert!(trace_sample(&history.0).is_err());
    for expr in [
        "document[0]",
        "[...document]",
        "document.slice().reverse()",
        "document, toJSON(){return {document:[document[1], document[0]]}}",
    ] {
        workflow.scripts.insert(
            "scripts/read.js".into(),
            script.replace(
                "...note.data, document",
                &format!("...note.data, document:{expr}"),
            ),
        );
        assert!(
            matches!(
                submit_form_input(&workflow, &dir.0, submitted.clone()).await,
                InputOutcome::Error(InputFault::InvalidResult)
            ),
            "{expr}"
        );
    }
}

#[tokio::test]
async fn document_input_rejects_raw_reads_forgery_and_invalid_bindings() {
    let dir = Workspace::new();
    let path = dir.0.join("source.txt");
    fs::write(&path, "original").unwrap();
    let InputRead::Found(data) = acquire_document(&path).unwrap() else {
        panic!()
    };
    let mut workflow = document_graph();
    let missing = submit_form_input(&workflow, &dir.0, Data::text("question".into())).await;
    assert!(
        matches!(missing, InputOutcome::NoMatch(details) if details.missing_modalities == [Modality::Document])
    );
    for expr in ["{...document}", "null", "{format:'text',status:'complete'}"] {
        workflow.scripts.insert("scripts/read.js".into(), format!(
            "async function run(input){{const {{data:{{document}}}}=await input.read('orders','document');return {{status:'ready',data:{{document:{expr}}}}}}}"));
        assert!(matches!(
            submit_form_input(&workflow, &dir.0, data.clone()).await,
            InputOutcome::Error(InputFault::InvalidResult)
        ));
    }
    workflow.scripts.insert(
        "scripts/read.js".into(),
        "async function run(input){await input.read('$form','file')}".into(),
    );
    assert!(matches!(
        submit_form_input(&workflow, &dir.0, data).await,
        InputOutcome::Error(InputFault::InvalidRead)
    ));
    fs::write(&path, vec![b'x'; 1024 * 1024 + 1]).unwrap();
    assert!(matches!(
        acquire_document(&path),
        Ok(InputRead::Unavailable(InputMiss::DocumentLimit))
    ));
    for version in [5, 6, 7] {
        workflow.version = version;
        assert!(workflow.validate().is_err());
    }
    let mut invalid = json!(document_graph());
    invalid["nodes"][0]["sources"]["orders"] = json!("clipboard");
    assert!(serde_json::from_value::<Workflow>(invalid)
        .unwrap()
        .validate()
        .is_err());
    for name in ["file", "document"] {
        let mut invalid = json!(document_graph());
        invalid["wires"][0]["field"] = json!(name);
        assert_eq!(
            serde_json::from_value::<Workflow>(invalid)
                .unwrap()
                .validate(),
            Err("workflowInvalidWire")
        );
    }
}

fn snapshot(dir: &Workspace, bytes: &[u8]) -> Data {
    let path = dir.0.join("private-source");
    fs::write(&path, bytes).unwrap();
    let InputRead::Found(data) = acquire_raw_file(&path).unwrap() else {
        panic!()
    };
    data
}

#[tokio::test]
async fn complete_snapshot_through_acquisition_form_script_and_history() {
    let source = Workspace::new();
    let root = Workspace::new();
    let path = source.0.join("private-source");
    let bytes = format!("[{}99]", "1234,".repeat(32_000));
    let mut submitted = snapshot(&source, bytes.as_bytes());
    assert!(bytes.len() > MAX_TEXT);
    let workflow = graph(
        r#"function run(input) {
        const f=input.file, all=JSON.parse(synumi.readFileText(f));
        const first=synumi.readFileBytes(f,0,1);
        first[0]=0;
        if(synumi.readFileBytes(f,0,1)[0]!==91 || f.name!=="private-source") throw Error();
        return {text:[f.size,all.length,all[all.length-1],input.text||""].join("/")}
    }"#,
    );
    let portable = bundle::import(&bundle::export(&workflow).unwrap()).unwrap();
    let result = acquire_input(&portable, &root.0, None, move |_, _, _| {
        let path = path.clone();
        async move { acquire_raw_file(&path) }
    })
    .await;
    fs::write(source.0.join("private-source"), b"[]").unwrap();
    submitted.text = Some("note".into());
    let form = submit_form_input(&portable, &root.0, submitted).await;
    for (outcome, note) in [(result, ""), (form, "note")] {
        let InputOutcome::Ready {
            data,
            original_source: None,
        } = outcome
        else {
            panic!("{:?}", outcome.diagnostic())
        };
        let log = Workspace::new();
        let recorder = RunTrace::start(&root.0, &log.0, &portable, &data).unwrap();
        let run =
            execute_recorded(&portable, data, &root.0, None, false, None, Some(&recorder)).await;
        assert_eq!(
            run.report.error,
            None,
            "{}",
            serde_json::to_string(&run.report).unwrap()
        );
        assert_eq!(
            run.data.unwrap().text.unwrap(),
            format!("{}/32001/99/{note}", bytes.len())
        );
        assert!(trace_sample(&log.0).is_err());
        let report = serde_json::to_string(&run.report).unwrap();
        assert!(!report.contains("private-source"));
        assert!(!report.contains("1234,1234"));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }
    assert!(matches!(
        submit_form_input(&portable, &root.0, Data::default()).await,
        InputOutcome::NoMatch(_)
    ));
}

#[tokio::test]
async fn refuses_forged_file_handles_and_disallowed_graphs() {
    let source = Workspace::new();
    let root = Workspace::new();
    let data = snapshot(&source, b"abc");
    let mut workflow = graph("function run(input){return {file:input.file}}");
    for statement in ["{...data.file}", "{name:'private-source',size:3}", "null"] {
        workflow.scripts.insert("scripts/read.js".into(),format!(
            "async function run(input){{const {{data}}=await input.read('$form','file');return {{status:'ready',data:{{file:{statement}}}}}}}"));
        assert!(matches!(
            submit_form_input(&workflow, &root.0, data.clone()).await,
            InputOutcome::Error(InputFault::InvalidResult)
        ));
    }
    let fake: Data =
        serde_json::from_value(json!({"file":{"size":3,"name":"private-source"}})).unwrap();
    assert!(!fake.validate());
    assert!(execute(&workflow, data.clone(), &root.0, None, false)
        .await
        .report
        .error
        .is_some());
    for operation in [
        "synumi.readFileText({...input.file})",
        "synumi.readFileBytes(input.file,-1,1)",
        "synumi.readFileBytes(input.file,0,4)",
        "synumi.readFileBytes(input.file,0,0)",
        "synumi.readFileBytes(input.file,0,0.5)",
        "synumi.readFileBytes(input.file,Number.MAX_SAFE_INTEGER+1,1)",
    ] {
        let run = execute(
            &graph(&format!(
                "function run(input){{{operation};return {{text:'bad'}}}}"
            )),
            data.clone(),
            &root.0,
            None,
            false,
        )
        .await;
        assert_eq!(run.report.error, Some("workflowProgramFailed"));
    }
    let mut llm = workflow.clone();
    llm.nodes[1].kind = NodeKind::Llm {
        instructions: "Summarize".into(),
        modalities: vec![Modality::File],
    };
    assert_eq!(llm.validate_graph(), Err("workflowInvalidInstructions"));
    llm.nodes[1].kind = NodeKind::Llm {
        instructions: "Summarize".into(),
        modalities: vec![Modality::Text],
    };
    assert_eq!(llm.validate_graph(), Err("workflowInvalidWire"));
    let mut legacy = workflow.clone();
    legacy.version = 5;
    assert!(legacy.validate().is_err());
    let mut invalid = workflow.clone();
    invalid.wires[0].to = "result".into();
    assert!(invalid.validate().is_err());
    workflow.nodes[2].kind = NodeKind::Output {
        action: Output::WriteBack,
    };
    assert!(workflow.validate().is_err());
}

#[tokio::test]
async fn file_bounds_and_encoding_are_explicit() {
    let dir = Workspace::new();
    let root = Workspace::new();
    let path = dir.0.join("empty");
    let handle = fs::File::create(&path).unwrap();
    assert!(matches!(
        acquire_raw_file(&path),
        Ok(InputRead::Unavailable(InputMiss::Empty))
    ));
    handle.set_len(MAX_FILE as u64 + 1).unwrap();
    assert!(matches!(
        acquire_raw_file(&path),
        Ok(InputRead::Unavailable(InputMiss::FileTooLarge))
    ));
    handle.set_len(MAX_FILE as u64).unwrap();
    let InputRead::Found(data) = acquire_raw_file(&path).unwrap() else {
        panic!()
    };
    let binary = graph(
        r#"function run({file}){
        let size=0;
        for(let i=0;i<file.size;i+=262144) size+=synumi.readFileBytes(file,i,262144).length;
        return {text:String(size)}
    }"#,
    );
    assert_eq!(
        execute(&binary, data.clone(), &root.0, None, false)
            .await
            .data
            .unwrap()
            .text,
        Some(MAX_FILE.to_string())
    );
    let text = graph("function run({file}){return {text:synumi.readFileText(file)}}");
    for (sample, code) in [
        (data, "file_text_too_large"),
        (snapshot(&dir, b"\xff"), "file_encoding_invalid"),
    ] {
        let run = execute(&text, sample, &root.0, None, false).await;
        assert_eq!(run.report.nodes[1].detail.as_deref(), Some(code));
    }
    assert_eq!(
        execute(
            &text,
            snapshot(&dir, b"\xef\xbb\xbfok"),
            &root.0,
            None,
            false
        )
        .await
        .data
        .unwrap()
        .text
        .as_deref(),
        Some("ok")
    );
}

#[tokio::test]
async fn file_read_and_output_limits_are_independent() {
    let dir = Workspace::new();
    let root = Workspace::new();
    let at_limit = snapshot(&dir, &vec![b'a'; 1024 * 1024]);
    let script =
        graph("function run({file}){return {text:String(synumi.readFileText(file).length)}}");
    let run = execute(&script, at_limit.clone(), &root.0, None, false).await;
    assert_eq!(run.data.unwrap().text.as_deref(), Some("1048576"));
    for (expression, code) in [
        ("synumi.readFileText(file)", "file_output_too_large"),
        ("synumi.readFileBytes(file,0,262145)", "file_range_invalid"),
        (
            "JSON.parse(synumi.readFileText(file))",
            "workflowFileProcessingFailed",
        ),
    ] {
        let flow = graph(&format!(
            "function run({{file}}){{return {{text:{expression}}}}}"
        ));
        let run = execute(&flow, at_limit.clone(), &root.0, None, false).await;
        assert_eq!(run.report.nodes[1].detail.as_deref(), Some(code));
    }
}

#[test]
fn rejects_encrypted_damaged_and_oversized_document_parts() {
    let mut encrypted = vec![0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
    encrypted.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    let large = office(&[("word/document.xml", &" ".repeat(8 * 1024 * 1024 + 1))]);
    for (bytes, error) in [
        (encrypted.as_slice(), "document_encrypted"),
        (large.as_slice(), "document_limit"),
        (&b"PK\x03\x04broken"[..], "document_invalid"),
        (&b"ordinary text"[..], "document_unsupported"),
    ] {
        assert_eq!(documents::extract(bytes, "{}", || true).unwrap_err(), error);
    }
}

#[tokio::test]
async fn optional_file_takes_only_its_active_branch_and_never_grants_writeback() {
    let source = Workspace::new();
    let root = Workspace::new();
    let mut def = json!(graph(
        r#"function run(input) { return {text:synumi.readFileText(input.file)} }"#
    ));
    def["nodes"][0]["requires"] = json!([]);
    def["nodes"].as_array_mut().unwrap().push(json!({
        "id":"route","name":"Has file","type":"branch",
        "cases":[{"when":{"op":"present","field":"file"},"exit":"yes"}],"default":"none"
    }));
    def["routes"] = json!([
        {"from":"source","to":"route"},{"from":"route","exit":"yes","to":"process"},
        {"from":"route","exit":"none","to":"result"},{"from":"process","to":"result"}
    ]);
    def["wires"] = json!([
        {"from":"source","to":"route","field":"file"},{"from":"source","to":"route","field":"text"},
        {"from":"route","to":"process","field":"file"},{"from":"route","to":"result","field":"text"},
        {"from":"process","to":"result","field":"text"}
    ]);
    def["scripts"]["scripts/read.js"] = json!(
        r#"async function run(input) {
        const file=await input.read("$form","file");
        const note=await input.read("$form","text");
        return {status:"ready",data:{...file.data,...note.data}}
    }"#
    );
    let flow: Workflow = serde_json::from_value(def.clone()).unwrap();
    flow.validate().unwrap();
    for has_file in [true, false] {
        let mut data = Data::text("fallback".into());
        if has_file {
            data.file = snapshot(&source, b"document").file;
        }
        let InputOutcome::Ready {
            data,
            original_source: None,
        } = submit_form_input(&flow, &root.0, data).await
        else {
            panic!()
        };
        let result = execute(&flow, data, &root.0, None, false).await;
        assert_eq!(
            result.data.unwrap().text.as_deref(),
            Some(if has_file { "document" } else { "fallback" })
        );
    }
    def["nodes"][2]["action"] = json!("write_back");
    assert!(serde_json::from_value::<Workflow>(def)
        .unwrap()
        .validate()
        .is_err());
}

#[tokio::test]
async fn partial_extraction_is_visible_in_the_delivered_result() {
    let dir = Workspace::new();
    let root = Workspace::new();
    let bytes = office(&[(
        "word/document.xml",
        "<document><body><p><t>Hello</t><drawing/></p></body></document>",
    )]);
    let data = snapshot(&dir, &bytes);
    let flow = graph("function run({file}) {return {text:synumi.extractDocument(file,{allowPartial:true}).blocks[0].text}}");
    let result = execute(&flow, data, &root.0, None, false).await;
    let text = result.data.unwrap().text.unwrap();
    assert!(text.contains("Hello") && text.contains("image"));
    assert_eq!(result.report.nodes[1].actions[0].status, "partial");
}

#[test]
fn document_upload_preserves_complete_utf8_but_does_not_expose_text_in_the_attachment() {
    let dir = Workspace::new();
    let path = dir.0.join("notes");
    let source = format!("{}\r\nLAST", "中文".repeat(30000));
    fs::write(&path, format!("\u{feff}{source}")).unwrap();
    let upload = read_document_upload(&path).unwrap();
    let attachment = read_attachment(&path).unwrap();
    fs::write(&path, b"changed").unwrap();
    assert_eq!(upload.name, "notes");
    assert_eq!(upload.size, source.len() + 3);
    assert_eq!(upload.document.format, "text");
    assert_eq!(upload.document.blocks[0]["text"], source);
    assert_eq!(
        attachment.document().unwrap().blocks,
        upload.document.blocks
    );
    assert_eq!(json!(attachment), json!({"size":source.len()+3}));
    assert!(!format!("{attachment:?}").contains("LAST"));
    assert_eq!(
        read_document_upload(&path).unwrap().document.blocks[0]["text"],
        "changed"
    );
}

#[test]
fn document_upload_rejects_bad_inputs_without_a_text_fallback() {
    let dir = Workspace::new();
    for (name, data, error) in [
        ("empty", &b""[..], "workflowFileEmpty"),
        ("spaces", b"\xef\xbb\xbf \r\n", "document_no_text"),
        ("bad.pdf", b"not a PDF", "document_invalid"),
        ("bad.docx", b"PK\x03\x04broken", "document_invalid"),
        ("bad.xlsx", b"missing workbook", "document_invalid"),
        ("input.txt", b"bad\xff", "file_encoding_invalid"),
        ("binary", b"text\0more", "document_unsupported"),
    ] {
        let path = dir.0.join(name);
        fs::write(&path, data).unwrap();
        assert_eq!(read_document_upload(&path).err(), Some(error));
    }
    let path = dir.0.join("long.txt");
    fs::write(&path, vec![b'a'; 1024 * 1024 + 1]).unwrap();
    assert_eq!(read_document_upload(&path).err(), Some("document_limit"));
    let legacy = read_attachment(&path).unwrap();
    assert_eq!(legacy.document_error(), Some("document_limit"));
    assert!(legacy.document().is_none());
    assert_eq!(legacy.size(), 1024 * 1024 + 1);
    fs::write(&path, [0xff]).unwrap();
    assert_eq!(read_attachment(&path).unwrap_err(), "file_encoding_invalid");
    let image = dir.0.join("image.png");
    fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();
    assert!(read_attachment(&image).unwrap().document().is_none());
}

#[test]
fn form_files_cannot_smuggle_media_through_a_document_or_raw_file_field() {
    let dir = Workspace::new();
    let path = dir.0.join("notes.txt");
    for bytes in [
        b"\x89PNG\r\n\x1a\n".as_slice(),
        b"GIF89a",
        b"RIFF1234WAVE",
        b"ID3\x04\0",
        b"1234ftypM4A ",
        b"OggS\0",
        b"fLaC\0",
        b"1234ftypisom",
        br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"/>"#,
    ] {
        fs::write(&path, bytes).unwrap();
        for kind in [Modality::File, Modality::Document] {
            assert_eq!(
                read_form_upload(&path, kind).unwrap_err(),
                "workflowFormFileType"
            );
        }
    }
    fs::write(&path, "Ordinary notes").unwrap();
    assert!(read_form_upload(&path, Modality::Document)
        .unwrap()
        .document
        .is_some());
    assert!(read_form_upload(&path, Modality::File)
        .unwrap()
        .file
        .is_some());
    let binary = dir.0.join("data.bin");
    fs::write(&binary, [0xff, 0, 7]).unwrap();
    assert!(read_form_upload(&binary, Modality::File)
        .unwrap()
        .file
        .is_some());
}

#[test]
fn upload_reads_visible_sheets_including_empty_sheets_and_preserves_positions() {
    let dir = Workspace::new();
    let path = dir.0.join("workbook.xlsx");
    let book = r#"<workbook xmlns:r="urn:id"><sheets>
      <sheet name="First" r:id="a"/><sheet name="Hidden" state="hidden" r:id="b"/>
      <sheet name="Empty" r:id="c"/><sheet name="Last" r:id="d"/>
      <sheet name="Other" state="veryHidden" r:id="e"/>
    </sheets></workbook>"#;
    let rels = r#"<Relationships>
      <Relationship Id="d" Target="/xl/worksheets/d.xml"/>
      <Relationship Id="c" Target="worksheets/c.xml"/>
      <Relationship Id="a" Target="worksheets/a.xml"/>
    </Relationships>"#;
    let workbook = |last: &str| {
        office(&[
            ("xl/workbook.xml", book),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/sharedStrings.xml", "<sst><si><t>收入</t></si></sst>"),
            (
                "xl/worksheets/a.xml",
                r#"<worksheet><sheetData><row><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#,
            ),
            ("xl/worksheets/c.xml", "<worksheet><sheetData/></worksheet>"),
            ("xl/worksheets/d.xml", last),
        ])
    };
    let bytes = workbook(
        r#"<worksheet><sheetData><row><c r="B5" t="s"><v>0</v></c>
      <c r="D5"><f>1+2</f><v>3</v></c><c r="E5"><f>SUM(D5)</f></c></row></sheetData></worksheet>"#,
    );
    fs::write(&path, &bytes).unwrap();
    let doc = read_document_upload(&path).unwrap().document;
    assert_eq!(doc.format, "xlsx");
    assert_eq!(doc.status, "partial");
    assert_eq!(
        doc.blocks
            .iter()
            .map(|b| b["sheet"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["First", "Empty", "Last"]
    );
    assert_eq!(doc.blocks[1]["type"], "empty_sheet");
    assert_eq!(doc.blocks[2]["row"], 5);
    assert_eq!(doc.blocks[2]["cells"][0]["value"], "收入");
    assert!(doc.blocks[2]["cells"][1]["value"].is_null());
    assert_eq!(doc.blocks[2]["cells"][2]["value"], "3");
    assert_eq!(
        doc.warnings[0],
        json!({"sheet":"Last","cell":"E5","code":"formula_uncached"})
    );
    let payload = document_prompt::input(&doc.into(), None, &Default::default(), &mut None).unwrap();
    let request: Value = serde_json::from_str(&payload).unwrap();
    let xml = request["document"].as_str().unwrap();
    assert!(xml.contains("<sheet name=\"Empty\" empty=\"true\"/>"));
    assert!(xml.contains("| 5 | 收入 |  | 3 |  |"));
    assert!(xml.contains("code=\"formula_uncached\" sheet=\"Last\" cell=\"E5\""));
    assert_eq!(
        documents::extract(&bytes, "{}", || true).unwrap()["blocks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fs::write(
        &path,
        workbook(
            r#"<worksheet><sheetData><row><c r="A1"/><c r="CV100"/></row></sheetData></worksheet>"#,
        ),
    )
    .unwrap();
    assert_eq!(read_document_upload(&path).err(), Some("document_limit"));
}

#[test]
fn upload_preserves_word_body_order_and_reports_omitted_images() {
    let dir = Workspace::new();
    let path = dir.0.join("word.docx");
    fs::write(
        &path,
        office(&[(
            "word/document.xml",
            r#"<w:document xmlns:w="urn:test"><w:body>
        <w:p><w:r><w:t>Intro</w:t></w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>amount</w:t></w:r></w:p></w:tc><w:tc/></w:tr></w:tbl>
        <w:p><w:r><w:drawing/><w:t>End</w:t></w:r></w:p></w:body></w:document>"#,
        )]),
    )
    .unwrap();
    let doc = read_document_upload(&path).unwrap().document;
    assert_eq!(doc.status, "partial");
    assert_eq!(doc.blocks[0]["text"], "Intro");
    assert_eq!(doc.blocks[1]["rows"], json!([["amount", ""]]));
    assert_eq!(doc.blocks[2]["text"], "End");
    assert_eq!(doc.warnings[0]["code"], "image");
    let payload = document_prompt::input(&doc.into(), None, &Default::default(), &mut None).unwrap();
    let request: Value = serde_json::from_str(&payload).unwrap();
    assert!(request["document"].as_str().unwrap().contains("Intro\n\n| C1 | C2 |\n| --- | --- |\n| amount |  |\n\nEnd"));
}

fn office(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in parts {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(xml.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[tokio::test]
async fn word_body_preserves_paragraph_table_order_and_rejects_doctypes() {
    let dir = Workspace::new();
    let root = Workspace::new();
    let doc = office(&[(
        "word/document.xml",
        r#"<w:document xmlns:w="urn:test"><w:body>
        <w:p><w:r><w:t>甲 &amp; </w:t></w:r><w:r><w:t>乙</w:t></w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc/></w:tr></w:tbl>
        <w:p><w:r><w:t>End</w:t></w:r></w:p></w:body></w:document>"#,
    )]);
    let script = graph(
        r#"function run({file}){let d=synumi.extractDocument(file);
        return {text:JSON.stringify(d.blocks.map(b=>b.rows||b.text))}}"#,
    );
    let run = execute(&script, snapshot(&dir, &doc), &root.0, None, false).await;
    assert_eq!(
        run.data.unwrap().text.unwrap(),
        r#"["甲 & 乙",[["A",""]],"End"]"#
    );
    let bad = office(&[(
        "word/document.xml",
        r#"<!DOCTYPE x [<!ENTITY x "xx">]><document><body><p><t>&x;</t></p></body></document>"#,
    )]);
    assert!(documents::extract(&bad, "{}", || true).is_err());
    assert!(documents::extract(&doc, "{}", || false).is_err());
}

#[test]
fn workbook_preserves_sparse_cells_and_never_computes_formulas() {
    let workbook = office(&[
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="urn:id"><sheets><sheet name="Hidden" state="hidden" r:id="r1"/><sheet name="Stats" r:id="r2"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="r2" Target="worksheets/s2.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><r><t>Q</t></r><r><t>1</t></r></si></sst>"#,
        ),
        (
            "xl/worksheets/s2.xml",
            r#"<worksheet><sheetData>
         <row r="2"><c r="A2" t="s"><v>0</v></c><c r="C2"><f>1+2</f><v>3</v></c></row>
         <row r="4"><c r="B4"><f>SUM(C2)</f></c></row></sheetData></worksheet>"#,
        ),
    ]);
    let result =
        documents::extract(&workbook, r#"{"sheet":"Stats","range":"A2:C3"}"#, || true).unwrap();
    let cells = &result["blocks"][0]["cells"];
    assert_eq!(cells[0]["value"], "Q1");
    assert!(cells[1]["value"].is_null());
    assert_eq!(cells[2]["value"], "3");
    assert_eq!(result["blocks"][1]["row"], 3);
    assert_eq!(
        documents::extract(&workbook, "{}", || true).unwrap_err(),
        "document_incomplete"
    );
    let result = documents::extract(&workbook, r#"{"allowPartial":true}"#, || true).unwrap();
    assert_eq!(result["warnings"][0]["cell"], "B4");
    assert_eq!(result["status"], "partial");
    assert!(documents::extract(&workbook, r#"{"range":"A1:XFD1000000"}"#, || true).is_err());
}

#[test]
fn pdf_reports_missing_text_by_page_and_checks_range() {
    use lopdf::{dictionary, Document, Stream};
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let font =
        doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let resources = doc.add_object(dictionary! {"Font"=>dictionary!{"F1"=>font}});
    let stream = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /F1 12 Tf (Hello) Tj ET".to_vec(),
    ));
    let first = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream});
    let last = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages});
    doc.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>vec![first.into(),last.into()],
        "Count"=>2,"Resources"=>resources,"MediaBox"=>vec![0.into(),0.into(),600.into(),800.into()]}
        .into(),
    );
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let dir = Workspace::new();
    let path = dir.0.join("mixed.pdf");
    fs::write(&path, &bytes).unwrap();
    let parsed = read_document_upload(&path).unwrap().document;
    assert_eq!(parsed.format, "pdf");
    assert_eq!(parsed.status, "partial");
    assert_eq!(parsed.blocks[0]["page"], 1);
    assert_eq!(parsed.blocks[0]["text"].as_str().unwrap().trim(), "Hello");
    assert_eq!(parsed.warnings[0], json!({"code":"no_text_layer","page":2}));
    let payload = document_prompt::input(&parsed.into(), None, &Default::default(), &mut None).unwrap();
    let request: Value = serde_json::from_str(&payload).unwrap();
    let xml = request["document"].as_str().unwrap();
    assert!(xml.contains("<page number=\"1\">"));
    assert!(xml.contains("<warning code=\"no_text_layer\" page=\"2\"/>"));
    let result = documents::extract(&bytes, r#"{"pages":[1]}"#, || true).unwrap();
    assert_eq!(
        result["blocks"][0]["text"].as_str().unwrap().trim(),
        "Hello"
    );
    assert_eq!(
        documents::extract(&bytes, "{}", || true).unwrap_err(),
        "document_incomplete"
    );
    let result = documents::extract(&bytes, r#"{"allowPartial":true}"#, || true).unwrap();
    assert_eq!(result["warnings"][0]["page"], 2);
    assert_eq!(
        documents::extract(&bytes, r#"{"pages":[2],"allowPartial":true}"#, || true).unwrap_err(),
        "document_no_text"
    );
    assert!(documents::extract(&bytes, r#"{"pages":[3]}"#, || true).is_err());
    assert!(documents::extract(b"%PDF-broken", "{}", || true).is_err());
}
