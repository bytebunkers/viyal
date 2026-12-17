use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DependencySpec {
    Version(String),
    Path { path: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub package: Package,
    #[serde(default)]
    pub dependencies: BTreeMap<String, DependencySpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockEntry {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Lockfile {
    pub package: Vec<LockEntry>,
}

pub fn init_project(name: &str) -> Result<(), String> {
    let project_dir = Path::new(name);

    if project_dir.exists() {
        return Err(format!("Directory '{}' already exists.", name));
    }

    fs::create_dir_all(project_dir.join("src")).map_err(|e| e.to_string())?;

    let manifest = Manifest {
        package: Package {
            name: name.to_string(),
            version: "0.1.0".to_string(),
        },
        dependencies: BTreeMap::new(),
    };

    let toml_string = toml::to_string(&manifest).map_err(|e| e.to_string())?;
    fs::write(project_dir.join("viyal.toml"), toml_string).map_err(|e| e.to_string())?;

    let main_code = format!(
        "class Main {{\n    void run() {{\n        print(\"Hello from {}!\");\n    }}\n}}\n",
        name
    );
    fs::write(project_dir.join("src").join("main.vyl"), main_code).map_err(|e| e.to_string())?;

    Ok(())
}

pub fn find_project_root() -> Result<PathBuf, String> {
    let mut current_dir = std::env::current_dir().map_err(|e| e.to_string())?;

    loop {
        let manifest_path = current_dir.join("viyal.toml");
        if manifest_path.exists() {
            return Ok(current_dir);
        }

        if !current_dir.pop() {
            return Err(
                "Could not find viyal.toml in the current or parent directories.".to_string(),
            );
        }
    }
}

pub fn read_manifest(path: &Path) -> Result<Manifest, String> {
    let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let manifest: Manifest = toml::from_str(&content).map_err(|e| e.to_string())?;
    Ok(manifest)
}

pub fn write_manifest(path: &Path, manifest: &Manifest) -> Result<(), String> {
    let content = toml::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(path, content).map_err(|e| e.to_string())
}

pub fn add_dependency(
    project_root: &Path,
    name: &str,
    spec: DependencySpec,
) -> Result<(), String> {
    let manifest_path = project_root.join("viyal.toml");
    let mut manifest = read_manifest(&manifest_path)?;
    manifest.dependencies.insert(name.to_string(), spec);
    write_manifest(&manifest_path, &manifest)
}

pub fn resolve_dependencies(project_root: &Path) -> Result<Vec<PathBuf>, String> {
    let map = resolve_dependency_map(project_root)?;
    Ok(map.into_values().collect())
}

pub fn resolve_dependency_map(
    project_root: &Path,
) -> Result<std::collections::HashMap<String, PathBuf>, String> {
    let manifest = read_manifest(&project_root.join("viyal.toml"))?;
    let mut resolved_map = std::collections::HashMap::new();
    let mut lock = Lockfile::default();

    for (name, spec) in &manifest.dependencies {
        match spec {
            DependencySpec::Path { path } => {
                let dep_path = project_root.join(path);
                if !dep_path.exists() {
                    return Err(format!(
                        "Dependency '{}' path does not exist: {}",
                        name,
                        dep_path.display()
                    ));
                }
                let canonical = dep_path.canonicalize().unwrap_or(dep_path);
                lock.package.push(LockEntry {
                    name: name.clone(),
                    source: format!("path:{}", path),
                });
                resolved_map.insert(name.clone(), canonical);
            }
            DependencySpec::Version(ver) => {
                let cached = project_root.join(".viyal").join("pkg").join(name).join(ver);
                lock.package.push(LockEntry {
                    name: name.clone(),
                    source: format!("registry:{}", ver),
                });
                if cached.exists() {
                    resolved_map.insert(name.clone(), cached);
                }
            }
        }
    }

    let lock_toml = toml::to_string_pretty(&lock).map_err(|e| e.to_string())?;
    fs::write(project_root.join("viyal.lock"), lock_toml).map_err(|e| e.to_string())?;

    Ok(resolved_map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_manifest_dependencies_and_lockfile() {
        let base = std::env::temp_dir().join("viyal_pub_test_proj");
        let dep_dir = base.join("local_dep");
        let app_dir = base.join("my_app");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(dep_dir.join("src")).unwrap();
        fs::create_dir_all(app_dir.join("src")).unwrap();

        let manifest = Manifest {
            package: Package {
                name: "my_app".to_string(),
                version: "0.1.0".to_string(),
            },
            dependencies: BTreeMap::new(),
        };
        write_manifest(&app_dir.join("viyal.toml"), &manifest).unwrap();

        add_dependency(
            &app_dir,
            "local_dep",
            DependencySpec::Path {
                path: "../local_dep".to_string(),
            },
        )
        .unwrap();

        let paths = resolve_dependencies(&app_dir).unwrap();
        assert_eq!(paths.len(), 1);
        assert!(app_dir.join("viyal.lock").exists());

        let _ = fs::remove_dir_all(&base);
    }
}
