use crate::error::{Error, Result};
use std::path::PathBuf;

/// FHIR package cache directory (~/.fhir/packages/)
fn cache_dir() -> PathBuf {
    dirs_path().join("packages")
}

fn dirs_path() -> PathBuf {
    home_dir().join(".fhir")
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Represents a resolved FHIR package
#[derive(Debug)]
pub struct ResolvedPackage {
    pub name: String,
    pub version: String,
    pub path: PathBuf,
}

impl ResolvedPackage {
    /// Load a resource JSON by filename from this package
    pub fn load_resource(&self, filename: &str) -> Result<serde_json::Value> {
        let file_path = self.path.join("package").join(filename);
        let content = std::fs::read_to_string(&file_path)
            .map_err(|e| Error::Build(format!("Failed to read {}: {}", file_path.display(), e)))?;
        serde_json::from_str(&content).map_err(|e| e.into())
    }

    /// Load the .index.json and return all resource entries
    pub fn load_index(&self) -> Result<Vec<serde_json::Value>> {
        let index_path = self.path.join("package").join(".index.json");
        if !index_path.exists() {
            return Ok(Vec::new());
        }
        let content = std::fs::read_to_string(&index_path)?;
        let index: serde_json::Value = serde_json::from_str(&content)?;
        Ok(index
            .get("files")
            .and_then(|f| f.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Find a StructureDefinition by URL in this package
    pub fn find_structure_definition(&self, url: &str) -> Result<Option<serde_json::Value>> {
        let index = self.load_index()?;
        for entry in &index {
            let rt = entry
                .get("resourceType")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let entry_url = entry.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if rt == "StructureDefinition" && entry_url == url {
                if let Some(filename) = entry.get("filename").and_then(|v| v.as_str()) {
                    return self.load_resource(filename).map(Some);
                }
            }
        }
        Ok(None)
    }
}

/// Resolve a single package dependency
/// Downloads from packages.fhir.org if not already cached
pub fn resolve_package(name: &str, version: &str) -> Result<ResolvedPackage> {
    let package_dir = cache_dir().join(format!("{}#{}", name, version));

    if package_dir.join("package").join("package.json").exists() {
        tracing::info!("Package {}@{} found in cache", name, version);
        return Ok(ResolvedPackage {
            name: name.to_string(),
            version: version.to_string(),
            path: package_dir,
        });
    }

    tracing::info!("Downloading {}@{} from packages.fhir.org...", name, version);

    let url = format!("https://packages.fhir.org/{}/{}", name, version);
    let response = reqwest::blocking::get(&url)
        .map_err(|e| Error::Build(format!("Failed to download {}: {}", url, e)))?;

    if !response.status().is_success() {
        return Err(Error::Build(format!(
            "Failed to download {}@{}: HTTP {}",
            name,
            version,
            response.status()
        )));
    }

    let bytes = response
        .bytes()
        .map_err(|e| Error::Build(format!("Failed to read response: {}", e)))?;

    // Extract .tgz
    std::fs::create_dir_all(&package_dir)?;

    let decoder = flate2::read::GzDecoder::new(&bytes[..]);
    let mut archive = tar::Archive::new(decoder);
    archive
        .unpack(&package_dir)
        .map_err(|e| Error::Build(format!("Failed to extract package: {}", e)))?;

    tracing::info!("Installed {}@{} to {:?}", name, version, package_dir);

    Ok(ResolvedPackage {
        name: name.to_string(),
        version: version.to_string(),
        path: package_dir,
    })
}

/// Resolve all dependencies from the IG project
/// Reads dependencies from the ImplementationGuide resource or sushi-config
pub fn resolve_all(project: &crate::ig::IgProject) -> Result<Vec<ResolvedPackage>> {
    let mut packages = Vec::new();

    // Look for dependsOn in the ImplementationGuide resource
    if let Some(ig) = &project.ig_resource {
        if let Some(depends_on) = ig.get("dependsOn").and_then(|d| d.as_array()) {
            for dep in depends_on {
                let package_id = dep.get("packageId").and_then(|v| v.as_str());
                let version = dep.get("version").and_then(|v| v.as_str());

                if let (Some(name), Some(ver)) = (package_id, version) {
                    match resolve_package(name, ver) {
                        Ok(pkg) => packages.push(pkg),
                        Err(e) => tracing::warn!("Failed to resolve {}@{}: {}", name, ver, e),
                    }
                }
            }
        }
    }

    // Always ensure hl7.fhir.r4.core is available
    let core_name = "hl7.fhir.r4.core";
    let core_version = "4.0.1";
    if !packages.iter().any(|p| p.name == core_name) {
        match resolve_package(core_name, core_version) {
            Ok(pkg) => packages.push(pkg),
            Err(e) => tracing::warn!("Failed to resolve FHIR core: {}", e),
        }
    }

    tracing::info!("Resolved {} packages", packages.len());
    Ok(packages)
}

/// Find a base StructureDefinition across all resolved packages
pub fn find_base_definition(
    packages: &[ResolvedPackage],
    url: &str,
) -> Result<Option<serde_json::Value>> {
    for pkg in packages {
        if let Some(sd) = pkg.find_structure_definition(url)? {
            return Ok(Some(sd));
        }
    }
    Ok(None)
}
