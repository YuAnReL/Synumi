use base64::{engine::general_purpose::STANDARD, Engine};
use node_semver::{Range, Version};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) const MANIFEST_FILE: &str = "dependencies/package.json";
pub(super) const LOCK_FILE: &str = "dependencies/package-lock.json";
pub(super) const MANIFEST_LIMIT: usize = 64 * 1024;
pub(super) const LOCK_LIMIT: usize = 512 * 1024;
const MAX_PACKAGES: usize = 128;
const MAX_DEPTH: usize = 16;
const MAX_ARCHIVE: usize = 8 * 1024 * 1024;
const MAX_DOWNLOADS: usize = 64 * 1024 * 1024;
const MAX_EXTRACTED: usize = 24 * 1024 * 1024;
pub(super) const MAX_MODULE: usize = 2 * 1024 * 1024;
const REGISTRY: &str = "https://registry.npmjs.org";

type Versions = BTreeMap<String, String>;
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    private: Option<bool>,
    #[serde(deserialize_with = "unique_map")]
    pub dependencies: Versions,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyLock {
    pub lockfile_version: u8,
    #[serde(deserialize_with = "unique_map")]
    pub packages: BTreeMap<String, LockedPackage>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockedPackage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub dependencies: Versions,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    optional_dependencies: Versions,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    peer_dependencies: Versions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    os: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cpu: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    libc: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    link: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    dev: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    optional: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    in_bundle: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dependencies {
    pub manifest: DependencyManifest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<DependencyLock>,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn unique_map<'de, D, V>(deserializer: D) -> std::result::Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct Visitor<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a map with distinct keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut entries: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) = entries.next_entry()? {
                if values.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("Duplicate dependency key"));
                }
            }
            Ok(values)
        }
    }
    deserializer.deserialize_map(Visitor(std::marker::PhantomData))
}

pub(super) fn package_name(name: &str) -> bool {
    fn part(value: &str) -> bool {
        !value.is_empty()
            && value.as_bytes()[0].is_ascii_alphanumeric()
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'-' | b'_' | b'.')
            })
    }
    name.len() <= 214
        && match name.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(scope, name)| part(scope) && part(name)),
            None => part(name),
        }
}

fn exact_version(version: &str) -> Option<Version> {
    let parsed = version.parse::<Version>().ok()?;
    (parsed.to_string() == version).then_some(parsed)
}

pub(super) fn package_at(location: &str) -> Option<&str> {
    location
        .rsplit_once("/node_modules/")
        .map(|(_, name)| name)
        .or_else(|| location.strip_prefix("node_modules/"))
        .filter(|name| package_name(name))
}

fn parent(location: &str) -> &str {
    location
        .rsplit_once("/node_modules/")
        .map_or("", |(parent, _)| parent)
}

fn location(scope: &str, name: &str) -> String {
    if scope.is_empty() {
        format!("node_modules/{name}")
    } else {
        format!("{scope}/node_modules/{name}")
    }
}

impl DependencyLock {
    pub(super) fn resolve(&self, mut scope: &str, name: &str) -> Option<(&str, &LockedPackage)> {
        loop {
            if let Some((key, value)) = self.packages.get_key_value(&location(scope, name)) {
                return Some((key, value));
            }
            if scope.is_empty() {
                return None;
            }
            scope = parent(scope);
        }
    }

    fn check(&self, manifest: &DependencyManifest) -> Result<()> {
        if self.lockfile_version != 3 || !(2..=MAX_PACKAGES + 1).contains(&self.packages.len()) {
            return Err("Expected an npm lockfile version 3 with at most 128 packages".into());
        }
        let root = self
            .packages
            .get("")
            .filter(|root| root.dependencies == manifest.dependencies)
            .ok_or("The manifest and lockfile disagree")?;
        for (path, entry) in self.packages.iter().filter(|(path, _)| !path.is_empty()) {
            let tail = path
                .strip_prefix("node_modules/")
                .ok_or("Invalid package path in the lockfile")?;
            if !tail.split("/node_modules/").all(package_name)
                || tail.split("/node_modules/").count() > MAX_DEPTH
                || (!parent(path).is_empty() && !self.packages.contains_key(parent(path)))
            {
                return Err("Invalid package path in the lockfile".into());
            }
            entry.check(package_at(path).unwrap())?;
        }
        let mut pending = vec![("", root)];
        let mut visited = BTreeSet::new();
        while let Some((path, entry)) = pending.pop() {
            if !visited.insert(path) {
                continue;
            }
            for (name, requirement) in &entry.dependencies {
                let (target, version) = self
                    .resolve(path, name)
                    .and_then(|(target, package)| {
                        Some((target, exact_version(package.version.as_deref()?)?))
                    })
                    .ok_or_else(|| format!("Missing locked dependency {name}"))?;
                let matches = if path.is_empty() {
                    version.to_string() == *requirement
                } else {
                    requirement
                        .parse::<Range>()
                        .is_ok_and(|range| version.satisfies(&range))
                };
                if !matches {
                    return Err(format!(
                        "Locked version of {name} does not match {requirement}"
                    ));
                }
                pending.push((target, &self.packages[target]));
            }
        }
        if visited.len() != self.packages.len() {
            return Err(
                "The lockfile contains packages outside the declared dependency tree".into(),
            );
        }
        Ok(())
    }
}

fn archive_url(name: &str, version: &str) -> String {
    let short = name.rsplit('/').next().unwrap();
    format!("{REGISTRY}/{name}/-/{short}-{version}.tgz")
}

impl LockedPackage {
    fn check(&self, name: &str) -> Result<()> {
        let version = self
            .version
            .as_deref()
            .filter(|version| exact_version(version).is_some())
            .ok_or_else(|| format!("{name} needs an exact registry version"))?;
        if self.resolved.as_deref() != Some(archive_url(name, version).as_str()) {
            return Err(format!("Unsupported registry source for {name}@{version}"));
        }
        self.digest()?;
        if self.link
            || self.dev
            || self.optional
            || self.in_bundle
            || !self.os.is_empty()
            || !self.cpu.is_empty()
            || !self.libc.is_empty()
            || !self.optional_dependencies.is_empty()
            || !self.peer_dependencies.is_empty()
        {
            return Err(format!(
                "Unsupported dependency layout for {name}@{version}"
            ));
        }
        if self.dependencies.iter().any(|(name, spec)| {
            !package_name(name) || spec.len() > 256 || spec.parse::<Range>().is_err()
        }) {
            return Err(format!(
                "Unsupported dependency specification in {name}@{version}"
            ));
        }
        Ok(())
    }

    fn digest(&self) -> Result<Vec<u8>> {
        self.integrity
            .as_deref()
            .and_then(|value| value.strip_prefix("sha512-"))
            .and_then(|value| STANDARD.decode(value).ok())
            .filter(|data| data.len() == 64)
            .ok_or_else(|| "Expected a SHA-512 registry integrity value".into())
    }

    fn key(&self) -> Result<String> {
        Ok(self
            .digest()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }
}

impl Dependencies {
    pub fn check(&self) -> Result<()> {
        if self.manifest.dependencies.is_empty() || self.manifest.dependencies.len() > 32 {
            return Err("Declare 1 to 32 direct npm dependencies".into());
        }
        for (name, version) in &self.manifest.dependencies {
            if !package_name(name) || exact_version(version).is_none() {
                return Err(format!(
                    "Expected a registry package and an exact version for {name}"
                ));
            }
        }
        if let Some(lock) = &self.lock {
            lock.check(&self.manifest)?;
        }
        Ok(())
    }

    pub fn locked(&self) -> Result<&DependencyLock> {
        self.check()?;
        self.lock
            .as_ref()
            .ok_or_else(|| "Prepare this workflow's dependencies first".into())
    }
}

#[derive(Deserialize)]
struct RegistryVersion {
    dist: Distribution,
    #[serde(flatten)]
    package: LockedPackage,
}

#[derive(Deserialize)]
struct Distribution {
    tarball: String,
    integrity: String,
}

#[derive(Deserialize)]
struct RegistryPackage {
    versions: BTreeMap<String, RegistryVersion>,
}

enum TransferError {
    Http(reqwest::Error),
    Invalid(&'static str),
}

async fn download_once(
    client: &reqwest::Client,
    url: &str,
    limit: usize,
) -> std::result::Result<Vec<u8>, TransferError> {
    let mut response = client
        .get(url)
        .header(
            "Accept",
            "application/vnd.npm.install-v1+json, application/octet-stream",
        )
        .header("Accept-Encoding", "identity")
        .send()
        .await
        .map_err(TransferError::Http)?
        .error_for_status()
        .map_err(TransferError::Http)?;
    if !response.status().is_success() {
        return Err(TransferError::Invalid("Unexpected npm registry response"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(TransferError::Http)? {
        if chunk.len() > limit.saturating_sub(body.len()) {
            return Err(TransferError::Invalid(
                "Registry response exceeds the download limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    for delay in [Some(250), Some(500), None] {
        match download_once(client, url, limit).await {
            Ok(body) => return Ok(body),
            Err(TransferError::Invalid(message)) => return Err(message.into()),
            Err(TransferError::Http(error)) => {
                let transient = error.is_timeout()
                    || error.is_connect()
                    || error.is_body()
                    || error.is_decode()
                    || error.status().is_some_and(|status| {
                        status.is_server_error() || matches!(status.as_u16(), 408 | 429)
                    });
                if let Some(delay) = delay.filter(|_| transient) {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                } else {
                    return Err(error.without_url().to_string());
                }
            }
        }
    }
    unreachable!()
}

async fn registry_json<T: DeserializeOwned>(client: &reqwest::Client, url: &str) -> Result<T> {
    serde_json::from_slice(&download(client, url, 16 * 1024 * 1024).await?)
        .map_err(|error| format!("Invalid registry metadata: {error}"))
}

async fn resolve_lock(
    client: &reqwest::Client,
    manifest: &DependencyManifest,
) -> Result<DependencyLock> {
    let mut lock = DependencyLock {
        lockfile_version: 3,
        packages: BTreeMap::from([(
            String::new(),
            LockedPackage {
                dependencies: manifest.dependencies.clone(),
                ..LockedPackage::default()
            },
        )]),
    };
    let mut pending: Vec<_> = manifest
        .dependencies
        .iter()
        .map(|(name, version)| (String::new(), name.clone(), version.clone()))
        .collect();
    // Install all exact root entries before resolving their transitive imports.
    let mut children = Vec::new();
    while !pending.is_empty() {
        for (scope, name, request) in pending.drain(..) {
            if scope.is_empty() {
                let data: RegistryVersion = registry_json(
                    client,
                    &format!("{REGISTRY}/{}/{request}", name.replace('/', "%2F")),
                )
                .await
                .map_err(|error| format!("{name}@{request}: {error}"))?;
                let path = location("", &name);
                let entry = registry_entry(data, &name, &request)?;
                children.extend(
                    entry
                        .dependencies
                        .iter()
                        .map(|(key, value)| (path.clone(), key.clone(), value.clone())),
                );
                lock.packages.insert(path, entry);
                continue;
            }
            let range = request
                .parse::<Range>()
                .map_err(|_| format!("Unsupported dependency range {name}@{request}"))?;
            if lock
                .resolve(&scope, &name)
                .and_then(|(_, package)| exact_version(package.version.as_deref()?))
                .is_some_and(|version| version.satisfies(&range))
            {
                continue;
            }
            let path = location(&scope, &name);
            if lock.packages.len() > MAX_PACKAGES
                || path.split("/node_modules/").count() > MAX_DEPTH
            {
                return Err("Dependency tree exceeds the supported size".into());
            }
            let registry: RegistryPackage =
                registry_json(client, &format!("{REGISTRY}/{}", name.replace('/', "%2F")))
                    .await
                    .map_err(|error| format!("{name}: {error}"))?;
            let (_, version, data) = registry
                .versions
                .into_iter()
                .filter_map(|(name, data)| Some((exact_version(&name)?, name, data)))
                .filter(|(version, _, _)| version.satisfies(&range))
                .max_by(|a, b| a.0.cmp(&b.0))
                .ok_or_else(|| format!("No registry version matches {name}@{request}"))?;
            let entry = registry_entry(data, &name, &version)?;
            children.extend(
                entry
                    .dependencies
                    .iter()
                    .map(|(key, value)| (path.clone(), key.clone(), value.clone())),
            );
            lock.packages.insert(path, entry);
        }
        std::mem::swap(&mut pending, &mut children);
    }
    lock.check(manifest)?;
    Ok(lock)
}

fn registry_entry(data: RegistryVersion, name: &str, version: &str) -> Result<LockedPackage> {
    let mut package = data.package;
    package.version = Some(version.into());
    package.resolved = Some(data.dist.tarball);
    package.integrity = Some(data.dist.integrity);
    package.check(name)?;
    Ok(package)
}

#[derive(Debug, Default, Serialize)]
pub struct PrepareReport {
    pub packages: usize,
    pub reused: usize,
    pub downloaded_bytes: usize,
    pub cached_bytes: usize,
}

pub async fn prepare_dependencies(
    cache: &Path,
    mut dependencies: Dependencies,
) -> Result<(Dependencies, PrepareReport)> {
    dependencies.check()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    if dependencies.lock.is_none() {
        dependencies.lock = Some(resolve_lock(&client, &dependencies.manifest).await?);
    }
    let lock = dependencies.locked()?;
    fs::create_dir_all(cache).map_err(|error| error.to_string())?;
    let mut report = PrepareReport::default();
    let mut seen = BTreeSet::new();
    for (location, package) in lock
        .packages
        .iter()
        .filter(|(location, _)| !location.is_empty())
    {
        let key = package.key()?;
        if !seen.insert(key.clone()) {
            continue;
        }
        report.packages += 1;
        let destination = cache.join(key);
        let name = package_at(location).unwrap();
        let version = package.version.as_deref().unwrap();
        let existing = CachedPackage::open(&destination)
            .ok()
            .filter(|entry| entry.matches(name, version) && entry.check_files().is_ok());
        if let Some(existing) = existing {
            report.reused += 1;
            report.cached_bytes += existing.index.bytes;
            continue;
        }
        let remaining = MAX_DOWNLOADS.saturating_sub(report.downloaded_bytes);
        let bytes = download(
            &client,
            package.resolved.as_deref().unwrap(),
            MAX_ARCHIVE.min(remaining),
        )
        .await
        .map_err(|error| format!("{}: {error}", package_at(location).unwrap()))?;
        report.downloaded_bytes += bytes.len();
        let digest = package.digest()?;
        if Sha512::digest(&bytes).as_slice() != digest.as_slice() {
            return Err(format!(
                "Integrity check failed for {}@{}",
                package_at(location).unwrap(),
                package.version.as_deref().unwrap()
            ));
        }
        let cache = cache.to_path_buf();
        let name = package_at(location).unwrap().to_owned();
        let version = package.version.clone().unwrap();
        let size = tokio::task::spawn_blocking(move || {
            publish(&cache, &destination, &name, &version, &bytes)
        })
        .await
        .map_err(|error| error.to_string())??;
        report.cached_bytes += size;
    }
    Ok((dependencies, report))
}

#[derive(Clone, Deserialize, Serialize)]
struct PackageIndex {
    files: BTreeMap<String, String>,
    bytes: usize,
}

#[derive(Clone)]
pub(super) struct CachedPackage {
    root: PathBuf,
    index: PackageIndex,
    pub metadata: serde_json::Value,
}

impl CachedPackage {
    fn open(root: &Path) -> Result<Self> {
        let index = super::read_workspace_file(root, "index.json", LOCK_LIMIT)
            .map_err(|error| error.to_string())?;
        let index = serde_json::from_slice(&index).map_err(|error| error.to_string())?;
        let mut package = Self {
            root: root.join("files"),
            index,
            metadata: serde_json::Value::Null,
        };
        package.metadata = serde_json::from_slice(&package.source("package.json")?)
            .map_err(|error| error.to_string())?;
        Ok(package)
    }

    fn matches(&self, name: &str, version: &str) -> bool {
        self.metadata["name"].as_str() == Some(name)
            && self.metadata["version"].as_str() == Some(version)
    }

    pub(super) fn source(&self, path: &str) -> Result<Vec<u8>> {
        let expected = self
            .index
            .files
            .get(path)
            .ok_or_else(|| format!("Package file {path} is missing"))?;
        let bytes = super::read_workspace_file(&self.root, path, MAX_MODULE)
            .map_err(|error| error.to_string())?;
        if &fingerprint(&bytes) != expected {
            return Err(format!("Cached package file {path} changed"));
        }
        Ok(bytes)
    }

    fn check_files(&self) -> Result<()> {
        for path in self.index.files.keys() {
            self.source(path)?;
        }
        Ok(())
    }
}

fn fingerprint(bytes: &[u8]) -> String {
    STANDARD.encode(Sha256::digest(bytes))
}

pub(super) fn safe_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.ends_with([' ', '.'])
        && !part.chars().any(|ch| {
            ch.is_control() || matches!(ch, '/' | '\\' | ':' | '?' | '*' | '"' | '<' | '>' | '|')
        })
        && !matches!(
            part.split('.')
                .next()
                .unwrap()
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "NUL"
                | "PRN"
                | "AUX"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
                | "COM¹"
                | "COM²"
                | "COM³"
                | "LPT¹"
                | "LPT²"
                | "LPT³"
        )
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn publish(
    cache: &Path,
    destination: &Path,
    name: &str,
    version: &str,
    archive: &[u8],
) -> Result<usize> {
    let stage = Staging(cache.join(format!(".prepare-{}", uuid::Uuid::new_v4())));
    let files = stage.0.join("files");
    fs::create_dir_all(&files).map_err(|error| error.to_string())?;
    let decoder = flate2::read::GzDecoder::new(archive).take(MAX_EXTRACTED as u64 + 1);
    let mut tar = tar::Archive::new(decoder);
    let mut index = PackageIndex {
        files: BTreeMap::new(),
        bytes: 0,
    };
    let mut names = BTreeSet::new();
    for entry in tar.entries().map_err(|error| error.to_string())? {
        let mut entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.header().entry_type();
        let raw = entry.path_bytes();
        let path = std::str::from_utf8(&raw).map_err(|_| "Package path is not UTF-8")?;
        let path = path.trim_end_matches('/');
        if kind.is_dir() && path == "package" {
            continue;
        }
        let path = path
            .strip_prefix("package/")
            .filter(|path| path.len() <= 512 && path.split('/').all(safe_component))
            .ok_or("Invalid path in npm archive")?
            .to_owned();
        if !kind.is_file() && !kind.is_dir() {
            return Err("Only regular files and directories are allowed in npm archives".into());
        }
        if !names.insert(path.to_lowercase()) || names.len() > 4096 {
            return Err("Duplicate paths or too many entries in npm archive".into());
        }
        if kind.is_dir()
            || !(path == "package.json" || path.ends_with(".js") || path.ends_with(".mjs"))
        {
            continue;
        }
        let content = super::workspace::read_limited(&mut entry, MAX_MODULE)
            .map_err(|error| error.to_string())?;
        index.bytes += content.len();
        if index.bytes > MAX_EXTRACTED {
            return Err("Unpacked npm package is too large".into());
        }
        let destination = files.join(&path);
        fs::create_dir_all(destination.parent().unwrap()).map_err(|error| error.to_string())?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(|error| error.to_string())?;
        use io::Write;
        file.write_all(&content)
            .map_err(|error| error.to_string())?;
        index.files.insert(path, fingerprint(&content));
    }
    let bytes =
        fs::read(files.join("package.json")).map_err(|_| "npm package has no package.json")?;
    let metadata: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if metadata["name"].as_str() != Some(name) || metadata["version"].as_str() != Some(version) {
        return Err(format!("Archive identity does not match {name}@{version}"));
    }
    let data = serde_json::to_vec(&index).map_err(|error| error.to_string())?;
    if data.len() > LOCK_LIMIT {
        return Err("Package file index exceeds its size limit".into());
    }
    fs::write(stage.0.join("index.json"), data).map_err(|error| error.to_string())?;
    if destination.exists() {
        if let Ok(existing) = CachedPackage::open(destination) {
            if existing.matches(name, version) && existing.check_files().is_ok() {
                return Ok(existing.index.bytes);
            }
        }
        let invalid = Staging(cache.join(format!(".invalid-{}", uuid::Uuid::new_v4())));
        fs::rename(destination, &invalid.0).map_err(|error| error.to_string())?;
    }
    fs::rename(&stage.0, destination).map_err(|error| error.to_string())?;
    Ok(index.bytes)
}

#[derive(Clone)]
pub struct PreparedDependencies {
    pub(super) lock: DependencyLock,
    pub(super) packages: BTreeMap<String, CachedPackage>,
}

pub fn prepared_dependencies(
    cache: &Path,
    dependencies: &Dependencies,
) -> Result<PreparedDependencies> {
    let lock = dependencies.locked()?;
    let mut packages = BTreeMap::new();
    for (path, package) in lock.packages.iter().filter(|(path, _)| !path.is_empty()) {
        let name = package_at(path).unwrap();
        let version = package.version.as_deref().unwrap();
        let entry = CachedPackage::open(&cache.join(package.key()?))
            .ok()
            .filter(|entry| entry.matches(name, version))
            .ok_or_else(|| format!("Prepare {name}@{version} before running this workflow"))?;
        packages.insert(path.clone(), entry);
    }
    Ok(PreparedDependencies {
        lock: lock.clone(),
        packages,
    })
}

#[cfg(test)]
#[path = "dependency_tests.rs"]
mod tests;
