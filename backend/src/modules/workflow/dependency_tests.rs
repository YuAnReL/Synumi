use super::*;
use crate::modules::workflow::{bundle, execute_prepared, Data, Workflow};
use serde_json::json;
use std::io::Write;

fn package(
    cache: &Path,
    name: &str,
    version: &str,
    code: &str,
    dependencies: Versions,
) -> LockedPackage {
    let mut tar = tar::Builder::new(Vec::new());
    let metadata = json!({"name":name,"version":version,"type":"module","exports":"./index.js"});
    let metadata = serde_json::to_string(&metadata).unwrap();
    for (path, content) in [
        ("package/package.json", metadata.as_str()),
        ("package/index.js", code),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        header.set_size(content.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, path, content.as_bytes())
            .unwrap();
    }
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&tar.into_inner().unwrap()).unwrap();
    let bytes = gzip.finish().unwrap();
    let package = LockedPackage {
        resolved: Some(archive_url(name, version)),
        version: Some(version.into()),
        integrity: Some(format!(
            "sha512-{}",
            STANDARD.encode(Sha512::digest(&bytes))
        )),
        dependencies,
        ..Default::default()
    };
    publish(
        cache,
        &cache.join(package.key().unwrap()),
        name,
        version,
        &bytes,
    )
    .unwrap();
    package
}

fn workflow(dependencies: &Dependencies, program: &str) -> Workflow {
    serde_json::from_value(json!({
        "version":4,"name":"Dependency test","dependencies":dependencies,
        "nodes":[
            {"id":"source","name":"Input","type":"input","source":"clipboard","modalities":["text"]},
            {"id":"program","name":"Program","type":"program","script":"scripts/main.js"},
            {"id":"output","name":"Output","type":"output","action":"show"}
        ],
        "routes":[{"from":"source","to":"program"},{"from":"program","to":"output"}],
        "wires":[{"from":"source","to":"program","field":"text"},{"from":"program","to":"output","field":"text"}],
        "scripts":{"scripts/main.js":program}
    })).unwrap()
}

fn fixture(cache: &Path) -> Dependencies {
    let one = package(
        cache,
        "value",
        "1.0.0",
        "export const value = 'one';",
        Default::default(),
    );
    let two = package(
        cache,
        "value",
        "2.0.0",
        "export const value = 'two';",
        Default::default(),
    );
    let adapter = package(
        cache,
        "adapter",
        "1.0.0",
        "import {value} from 'value'; export const linked = value;",
        BTreeMap::from([("value".into(), "^1.0.0".into())]),
    );
    let direct = BTreeMap::from([
        ("adapter".into(), "1.0.0".into()),
        ("value".into(), "2.0.0".into()),
    ]);
    Dependencies {
        manifest: DependencyManifest {
            dependencies: direct.clone(),
            ..Default::default()
        },
        lock: Some(DependencyLock {
            lockfile_version: 3,
            packages: BTreeMap::from([
                (
                    "".into(),
                    LockedPackage {
                        dependencies: direct,
                        ..Default::default()
                    },
                ),
                ("node_modules/adapter".into(), adapter),
                ("node_modules/adapter/node_modules/value".into(), one),
                ("node_modules/value".into(), two),
            ]),
        }),
    }
}

#[tokio::test]
async fn file_workflow_round_trips_with_an_esm_dependency_lock() {
    use crate::modules::workflow::FileSnapshot;
    let root = Staging(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let workspace = root.0.join("run");
    let cache = root.0.join("cache");
    fs::create_dir_all(&workspace).unwrap();
    let deps = fixture(&cache);
    let mut definition = json!(workflow(&deps, r#"
        import {linked} from "adapter";
        export function run(input) {
            return {text:linked + ":" + synumi.readFileText(input.file)};
        }"#));
    definition["version"] = json!(7);
    definition["nodes"][0] = json!({"id":"source","name":"File","type":"input",
        "script":"scripts/read.js","sources":{"source":"file"},"modalities":["file"],"requires":["file"]});
    definition["scripts"]["scripts/read.js"] = json!(r#"async function run(input) {
        const {data} = await input.read("source","file");
        return {status:"ready",data}
    }"#);
    definition["wires"][0]["field"] = json!("file");
    let flow: Workflow = serde_json::from_value(definition).unwrap();
    let path = root.0.join("definition");
    bundle::write_directory(&flow, &path).unwrap();
    let saved = bundle::read_directory(&path).unwrap();
    let imported = bundle::import(&bundle::export(&saved).unwrap()).unwrap();
    let prepared = prepared_dependencies(&cache, imported.dependencies.as_ref().unwrap()).unwrap();
    let input = Data { file: FileSnapshot::synthetic("data", "hello"), ..Data::default() };
    let run = execute_prepared(&imported, input, &workspace, None, false, Some(prepared)).await;
    assert_eq!(run.data.unwrap().text.as_deref(), Some("one:hello"));
}

#[tokio::test]
async fn installed_versions_follow_the_importer_and_keep_workspace_limits() {
    let root = Staging(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let workspace = root.0.join("run");
    let cache = root.0.join("cache");
    fs::create_dir_all(&workspace).unwrap();
    let deps = fixture(&cache);
    let program = r#"
        import {linked} from "adapter";
        import {value} from "value";
        export function run(input) {
            synumi.writeText("result.txt", linked + ":" + value + ":" + input.text);
            return {text: synumi.readText("result.txt")};
        }
    "#;
    let flow = workflow(&deps, program);
    let path = root.0.join("definition");
    bundle::write_directory(&flow, &path).unwrap();
    let saved = bundle::read_directory(&path).unwrap();
    let imported = bundle::import(&bundle::export(&saved).unwrap()).unwrap();
    assert_eq!(imported.scripts["scripts/main.js"], program);
    let prepared = prepared_dependencies(&cache, imported.dependencies.as_ref().unwrap()).unwrap();
    let run = execute_prepared(
        &imported,
        Data::text("hello".into()),
        &workspace,
        None,
        false,
        Some(prepared.clone()),
    )
    .await;
    assert_eq!(run.data.unwrap().text.as_deref(), Some("one:two:hello"));
    let outside = workflow(
        &deps,
        r#"export function run() { return {text:synumi.readText("../other.txt")}; }"#,
    );
    let run = execute_prepared(
        &outside,
        Data::text("hello".into()),
        &workspace,
        None,
        true,
        Some(prepared.clone()),
    )
    .await;
    assert_eq!(run.report.error, Some("workflowProgramFailed"));

    let unsupported = workflow(
        &deps,
        r#"import fs from "node:fs"; export function run() { return {text:"unexpected"}; }"#,
    );
    let run = execute_prepared(
        &unsupported,
        Data::text("hello".into()),
        &workspace,
        None,
        false,
        Some(prepared),
    )
    .await;
    assert_eq!(run.report.error, Some("workflowProgramFailed"));
    assert!(run.report.nodes.iter().any(|node| node
        .detail
        .as_deref()
        .is_some_and(|detail| detail.contains("node:fs"))));
}

#[test]
fn share_package_requires_a_matching_lock_and_registry_sources() {
    let root = Staging(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let mut deps = fixture(&root.0);
    deps.lock
        .as_mut()
        .unwrap()
        .packages
        .get_mut("node_modules/value")
        .unwrap()
        .resolved = Some("https://example.invalid/value-2.0.0.tgz".into());
    assert!(deps.check().is_err());
    deps.lock = None;
    let draft = workflow(&deps, "export function run() { return {text:'ready'}; }");
    assert!(draft.validate().is_ok());
    assert_eq!(
        bundle::export(&draft),
        Err("workflowDependenciesNotPrepared")
    );
}

#[tokio::test]
async fn interrupted_download_retries_without_publishing_a_partial_package() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let worker = std::thread::spawn(move || {
        for data in [b"par".as_slice(), b"complete".as_slice()] {
            let (mut client, _) = server.accept().unwrap();
            let mut reader = std::io::BufReader::new(&mut client);
            use std::io::BufRead;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            client
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n")
                .unwrap();
            client.write_all(data).unwrap();
        }
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let bytes = download(&client, &format!("http://{address}"), 64)
        .await
        .unwrap();
    assert_eq!(bytes, b"complete");
    worker.join().unwrap();
}
