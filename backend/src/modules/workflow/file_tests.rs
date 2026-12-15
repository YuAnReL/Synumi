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

fn snapshot(dir: &Workspace, bytes: &[u8]) -> Data {
    let path = dir.0.join("private-source");
    fs::write(&path, bytes).unwrap();
    let InputRead::Found(data) = acquire_document(&path).unwrap() else {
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
        async move { acquire_document(&path) }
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
        acquire_document(&path),
        Ok(InputRead::Unavailable(InputMiss::Empty))
    ));
    handle.set_len(MAX_FILE as u64 + 1).unwrap();
    assert!(matches!(
        acquire_document(&path),
        Ok(InputRead::Unavailable(InputMiss::FileTooLarge))
    ));
    handle.set_len(MAX_FILE as u64).unwrap();
    let InputRead::Found(data) = acquire_document(&path).unwrap() else {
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
