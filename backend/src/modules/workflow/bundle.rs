use super::{
    dependencies::{Dependencies, LOCK_FILE, LOCK_LIMIT, MANIFEST_FILE, MANIFEST_LIMIT},
    script_path, Workflow, MAX_SCRIPT,
};
use std::{
    io::{Cursor, Read, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

const MAX_BUNDLE: usize = 8 * 1024 * 1024;
const MAX_DEFINITION: usize = 1024 * 1024;

pub fn export(workflow: &Workflow) -> Result<Vec<u8>, &'static str> {
    workflow.validate()?;
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    archive
        .start_file("workflow.json", options)
        .map_err(|_| "workflowPackageFailed")?;
    let definition = serde_json::to_vec_pretty(&workflow.without_assets())
        .map_err(|_| "workflowPackageFailed")?;
    if definition.len() > MAX_DEFINITION {
        return Err("workflowPackageFailed");
    }
    archive
        .write_all(&definition)
        .map_err(|_| "workflowPackageFailed")?;
    for (name, source) in &workflow.scripts {
        archive
            .start_file(name, options)
            .map_err(|_| "workflowPackageFailed")?;
        archive
            .write_all(source.as_bytes())
            .map_err(|_| "workflowPackageFailed")?;
    }
    for (name, contents) in dependency_files(workflow)? {
        archive
            .start_file(name, options)
            .map_err(|_| "workflowPackageFailed")?;
        archive
            .write_all(&contents)
            .map_err(|_| "workflowPackageFailed")?;
    }
    let bytes = archive
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(|_| "workflowPackageFailed")?;
    (bytes.len() <= MAX_BUNDLE)
        .then_some(bytes)
        .ok_or("workflowPackageFailed")
}

pub fn import(bytes: &[u8]) -> Result<Workflow, &'static str> {
    if bytes.len() > MAX_BUNDLE {
        return Err("workflowPackageInvalid");
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "workflowPackageInvalid")?;
    if !(1..=super::definition::MAX_NODES + 3).contains(&archive.len()) {
        return Err("workflowPackageInvalid");
    }
    let mut workflow: Workflow = {
        let file = archive
            .by_name("workflow.json")
            .map_err(|_| "workflowPackageInvalid")?;
        if !file.is_file() || file.is_symlink() {
            return Err("workflowPackageInvalid");
        }
        let bytes = bounded(file, MAX_DEFINITION)?;
        Workflow::read_definition(&bytes).map_err(|_| "workflowPackageInvalid")?
    };
    let mut count = 0;
    let mut manifest = None;
    let mut lock = None;
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|_| "workflowPackageInvalid")?;
        let name = file.name().to_owned();
        if name == "workflow.json" {
            count += 1;
            continue;
        }
        if !file.is_file() || file.is_symlink() {
            return Err("workflowPackageInvalid");
        }
        match name.as_str() {
            MANIFEST_FILE if manifest.is_none() => {
                manifest = Some(bounded(file, MANIFEST_LIMIT)?);
                continue;
            }
            LOCK_FILE if lock.is_none() => {
                lock = Some(bounded(file, LOCK_LIMIT)?);
                continue;
            }
            path if script_path(path) => {}
            _ => return Err("workflowPackageInvalid"),
        }
        let source =
            String::from_utf8(bounded(file, MAX_SCRIPT)?).map_err(|_| "workflowPackageInvalid")?;
        if workflow.scripts.insert(name, source).is_some() {
            return Err("workflowPackageInvalid");
        }
    }
    if count != 1 {
        return Err("workflowPackageInvalid");
    }
    workflow.dependencies = match (manifest, lock) {
        (None, None) => None,
        (Some(manifest), Some(lock)) => Some(read_dependencies(&manifest, &lock)?),
        _ => return Err("workflowPackageInvalid"),
    };
    workflow.validate()?;
    Ok(workflow)
}

fn read_dependencies(manifest: &[u8], lock: &[u8]) -> Result<Dependencies, &'static str> {
    let result = Dependencies {
        manifest: serde_json::from_slice(manifest).map_err(|_| "workflowDependenciesInvalid")?,
        lock: Some(serde_json::from_slice(lock).map_err(|_| "workflowDependenciesInvalid")?),
    };
    result.locked().map_err(|_| "workflowDependenciesInvalid")?;
    Ok(result)
}

fn dependency_files(workflow: &Workflow) -> Result<Vec<(&'static str, Vec<u8>)>, &'static str> {
    let Some(dependencies) = &workflow.dependencies else {
        return Ok(Vec::new());
    };
    let lock = dependencies
        .locked()
        .map_err(|_| "workflowDependenciesNotPrepared")?;
    let manifest = serde_json::to_vec_pretty(&dependencies.manifest)
        .map_err(|_| "workflowDependenciesInvalid")?;
    let lock = serde_json::to_vec_pretty(lock).map_err(|_| "workflowDependenciesInvalid")?;
    if manifest.len() > MANIFEST_LIMIT || lock.len() > LOCK_LIMIT {
        return Err("workflowDependenciesInvalid");
    }
    Ok(vec![(MANIFEST_FILE, manifest), (LOCK_FILE, lock)])
}

fn bounded(file: impl Read, limit: usize) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "workflowPackageInvalid")?;
    (bytes.len() <= limit)
        .then_some(bytes)
        .ok_or("workflowPackageInvalid")
}

pub fn write_directory(workflow: &Workflow, directory: &Path) -> Result<(), &'static str> {
    use std::fs;
    workflow.validate()?;
    let dependency_files = dependency_files(workflow)?;
    fs::create_dir(directory).map_err(|_| "workflowSaveFailed")?;
    if !workflow.scripts.is_empty() {
        fs::create_dir(directory.join("scripts")).map_err(|_| "workflowSaveFailed")?;
        for (name, source) in &workflow.scripts {
            fs::write(directory.join(name), source).map_err(|_| "workflowSaveFailed")?;
        }
    }
    if !dependency_files.is_empty() {
        fs::create_dir(directory.join("dependencies")).map_err(|_| "workflowSaveFailed")?;
        for (name, content) in dependency_files {
            fs::write(directory.join(name), content).map_err(|_| "workflowSaveFailed")?;
        }
    }
    let definition =
        serde_json::to_vec_pretty(&workflow.without_assets()).map_err(|_| "workflowSaveFailed")?;
    fs::write(directory.join("workflow.json"), definition).map_err(|_| "workflowSaveFailed")
}

pub fn read_directory(directory: &Path) -> Result<Workflow, &'static str> {
    let definition = super::media::read_bounded(&directory.join("workflow.json"), MAX_DEFINITION)
        .map_err(|_| "workflowReadFailed")?;
    let mut workflow = Workflow::read_definition(&definition)?;
    workflow.validate_graph()?;
    let read_dependency = |name, limit| {
        super::read_workspace_file(directory, name, limit).map_err(|_| "workflowDependenciesInvalid")
    };
    if workflow.version == super::DEPENDENCY_VERSION
        || (matches!(workflow.version, super::SCRIPTED_INPUT_VERSION | super::INTERACTIVE_INPUT_VERSION | super::FILE_INPUT_VERSION | super::DOCUMENT_INPUT_VERSION)
            && directory.join("dependencies").exists())
    {
        let manifest = read_dependency(MANIFEST_FILE, MANIFEST_LIMIT)?;
        let lock = read_dependency(LOCK_FILE, LOCK_LIMIT)?;
        workflow.dependencies = Some(read_dependencies(&manifest, &lock)?);
    }
    let paths = workflow
        .script_paths()
        .filter(|name| !workflow.scripts.contains_key(*name))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for name in paths {
        let bytes = super::media::read_bounded(&directory.join(&name), MAX_SCRIPT)
            .map_err(|_| "workflowReadFailed")?;
        let source = String::from_utf8(bytes).map_err(|_| "workflowReadFailed")?;
        workflow.scripts.insert(name, source);
    }
    workflow.validate()?;
    Ok(workflow)
}
