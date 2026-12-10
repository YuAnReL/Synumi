use super::dependencies::{package_at, package_name, safe_component, PreparedDependencies};
use rquickjs::{
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
    Ctx, Error, Module,
};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

const WORKFLOW: &str = "@workflow";

#[derive(Clone)]
pub(super) struct ModuleSources {
    scripts: Arc<BTreeMap<String, String>>,
    dependencies: Arc<PreparedDependencies>,
}

impl ModuleSources {
    pub fn new(scripts: BTreeMap<String, String>, dependencies: PreparedDependencies) -> Self {
        Self {
            scripts: Arc::new(scripts),
            dependencies: Arc::new(dependencies),
        }
    }

    pub fn entry(script: &str) -> String {
        format!("{WORKFLOW}:{script}")
    }

    fn resolve_module(&self, base: &str, name: &str) -> Result<String, String> {
        let (scope, file) = base.split_once(':').ok_or("Unknown importing module")?;
        if name.starts_with("./") || name.starts_with("../") {
            let directory = file.rsplit_once('/').map_or("", |(parent, _)| parent);
            return Ok(format!("{scope}:{}", normalize(directory, name)?));
        }
        let (package, subpath) =
            split_package(name).ok_or("Expected a declared npm package or relative module")?;
        let lock = &self.dependencies.lock;
        let owner = if scope == WORKFLOW { "" } else { scope };
        let target = if package_at(owner) == Some(package) {
            owner
        } else {
            if !lock
                .packages
                .get(owner)
                .is_some_and(|entry| entry.dependencies.contains_key(package))
            {
                return Err(format!(
                    "{package} is absent from the importing package's lock entry"
                ));
            }
            lock.resolve(owner, package)
                .map(|(path, _)| path)
                .ok_or("Dependency is absent from the lockfile")?
        };
        let cache = self
            .dependencies
            .packages
            .get(target)
            .ok_or("Dependency is absent from the local cache")?;
        let entry = package_entry(&cache.metadata, subpath)?;
        Ok(format!("{target}:{entry}"))
    }
}

fn split_package(name: &str) -> Option<(&str, &str)> {
    let begin = if name.starts_with('@') {
        name.find('/')? + 1
    } else {
        0
    };
    let end = name[begin..]
        .find('/')
        .map_or(name.len(), |index| begin + index);
    let package = &name[..end];
    let subpath = name.get(end + 1..).unwrap_or("");
    (package_name(package) && (subpath.is_empty() || subpath.split('/').all(safe_component)))
        .then_some((package, subpath))
}

fn normalize(directory: &str, path: &str) -> Result<String, String> {
    let mut parts: Vec<_> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." if parts.pop().is_some() => {}
            part if safe_component(part) => parts.push(part),
            _ => return Err("Module path is outside the package".into()),
        }
    }
    let result = parts.join("/");
    if result.len() > 512 || !(result.ends_with(".js") || result.ends_with(".mjs")) {
        return Err("Only explicit .js or .mjs module paths are supported".into());
    }
    Ok(result)
}

fn conditional_entry(value: &Value) -> Option<&str> {
    if let Some(path) = value.as_str() {
        return Some(path);
    }
    let conditions = value.as_object()?;
    conditions
        .get("import")
        .and_then(conditional_entry)
        .or_else(|| conditions.get("default").and_then(conditional_entry))
}

fn package_entry(metadata: &Value, subpath: &str) -> Result<String, String> {
    if let Some(exports) = metadata.get("exports") {
        let key = if subpath.is_empty() {
            ".".into()
        } else {
            format!("./{subpath}")
        };
        let entry = match exports.get(&key) {
            Some(value) => conditional_entry(value),
            None if subpath.is_empty() => conditional_entry(exports),
            None => None,
        }
        .ok_or_else(|| format!("Unsupported or missing ESM export {key}"))?;
        if !entry.starts_with("./") {
            return Err("Package exports must refer to a local file".into());
        }
        return normalize("", entry);
    }
    let entry = if subpath.is_empty() {
        metadata["main"].as_str().unwrap_or("index.js")
    } else {
        subpath
    };
    normalize("", entry)
}

impl Resolver for ModuleSources {
    fn resolve<'js>(
        &mut self,
        _: &Ctx<'js>,
        base: &str,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if attributes.is_some_and(|attributes| attributes.keys().next().is_some()) {
            return Err(Error::new_resolving_message(
                base,
                name,
                "Import attributes are unsupported",
            ));
        }
        self.resolve_module(base, name)
            .map_err(|error| Error::new_resolving_message(base, name, error))
    }
}

impl Loader for ModuleSources {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let invalid = |message| Error::new_loading_message(name, message);
        let (scope, file) = name
            .split_once(':')
            .ok_or_else(|| invalid("Unknown module".into()))?;
        let source = if scope == WORKFLOW {
            self.scripts
                .get(file)
                .map(|source| source.as_bytes().to_vec())
                .ok_or_else(|| invalid("Module is not listed in the workflow".into()))?
        } else {
            let package = self
                .dependencies
                .packages
                .get(scope)
                .ok_or_else(|| invalid("Unknown package".into()))?;
            if file.ends_with(".js") && package.metadata["type"] != "module" {
                return Err(invalid(
                    "CommonJS modules are unsupported. Choose a package with an ESM entry.".into(),
                ));
            }
            package.source(file).map_err(invalid)?
        };
        Module::declare(ctx.clone(), name, source)
    }
}
