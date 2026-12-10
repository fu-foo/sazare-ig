use crate::config::Config;
use crate::error::Result;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Represents a loaded IG project
#[derive(Debug)]
pub struct IgProject {
    pub root: PathBuf,
    pub config: Config,
    pub ig_resource: Option<Value>,
    pub resources: HashMap<String, Vec<Value>>,
    /// Example resources (detected via IG definition or ID containing "example")
    pub examples: Vec<Value>,
    pub pages: Vec<PageContent>,
    /// intro/notes markdown keyed by "{ResourceType}-{id}"
    pub intro_notes: HashMap<String, IntroNotes>,
}

/// Intro and notes markdown for a resource page
#[derive(Debug, Default)]
pub struct IntroNotes {
    pub intro: Option<String>,
    pub notes: Option<String>,
}

/// A markdown page in the IG
#[derive(Debug)]
pub struct PageContent {
    pub filename: String,
    pub title: String,
    pub content: String,
}

impl IgProject {
    /// Load an IG project from a directory
    pub fn load(dir: impl AsRef<Path>) -> Result<Self> {
        let root = dir.as_ref().to_path_buf();
        let config = Config::load(&root);
        let resources_dir = root.join("fsh-generated").join("resources");
        let pagecontent_dir = root.join("input").join("pagecontent");

        let mut ig_resource = None;
        let mut resources: HashMap<String, Vec<Value>> = HashMap::new();
        let mut examples: Vec<Value> = Vec::new();

        // Load FHIR resources from fsh-generated/resources/
        // Two-phase approach: first collect all parsed resources and find the IG,
        // then classify non-IG resources as examples vs conformance.
        let mut all_resources: Vec<(String, Value)> = Vec::new();
        if resources_dir.exists() {
            for entry in
                std::fs::read_dir(&resources_dir).map_err(|e| crate::error::Error::Io(e))?
            {
                let entry = entry.map_err(|e| crate::error::Error::Io(e))?;
                let path = entry.path();

                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }

                let content =
                    std::fs::read_to_string(&path).map_err(|e| crate::error::Error::Io(e))?;
                let value: Value =
                    serde_json::from_str(&content).map_err(|e| crate::error::Error::Json(e))?;

                let resource_type = value
                    .get("resourceType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string();

                if resource_type == "ImplementationGuide" {
                    ig_resource = Some(value);
                } else {
                    all_resources.push((resource_type, value));
                }
            }
        }

        // Build a set of example resource references from the IG definition.
        // Entries with exampleCanonical or exampleBoolean: true are examples.
        let example_refs: HashSet<String> = ig_resource
            .as_ref()
            .and_then(|ig| ig.get("definition"))
            .and_then(|def| def.get("resource"))
            .and_then(|res| res.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|entry| {
                        entry.get("exampleCanonical").is_some()
                            || entry
                                .get("exampleBoolean")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                    })
                    .filter_map(|entry| {
                        entry
                            .get("reference")
                            .and_then(|r| r.get("reference"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();

        // Classify resources: check IG definition first, fall back to ID containing "example"
        for (resource_type, value) in all_resources {
            let id = value.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let ref_string = format!("{}/{}", resource_type, id);
            let is_example = example_refs.contains(&ref_string) || id.contains("example");

            if is_example {
                examples.push(value);
            } else {
                resources.entry(resource_type).or_default().push(value);
            }
        }

        // Load intro-notes from input/intro-notes/
        let intro_notes = load_intro_notes(&root);

        // Load markdown link references from input/includes/
        let link_references = load_link_references(&root);

        // Load page content from input/pagecontent/
        let mut pages = Vec::new();
        if pagecontent_dir.exists() {
            for entry in
                std::fs::read_dir(&pagecontent_dir).map_err(|e| crate::error::Error::Io(e))?
            {
                let entry = entry.map_err(|e| crate::error::Error::Io(e))?;
                let path = entry.path();

                if path.extension().and_then(|s| s.to_str()) != Some("md") {
                    continue;
                }

                let raw_content =
                    std::fs::read_to_string(&path).map_err(|e| crate::error::Error::Io(e))?;

                // Strip IG Publisher Liquid template tags ({% include ... %})
                let mut content: String = raw_content
                    .lines()
                    .filter(|line| {
                        let trimmed = line.trim();
                        !(trimmed.starts_with("{%") && trimmed.ends_with("%}"))
                    })
                    .collect::<Vec<_>>()
                    .join("\n");

                // Append link reference definitions
                if !link_references.is_empty() {
                    content.push_str("\n\n");
                    content.push_str(&link_references);
                }

                let filename = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("untitled")
                    .to_string();

                // Extract title from first # heading, or use filename
                let title = content
                    .lines()
                    .find(|line| line.starts_with("# "))
                    .map(|line| line.trim_start_matches("# ").to_string())
                    .unwrap_or_else(|| filename.clone());

                pages.push(PageContent {
                    filename,
                    title,
                    content,
                });
            }
        }

        tracing::info!(
            "Loaded IG project: {} resource types, {} examples, {} pages, {} intro/notes",
            resources.len(),
            examples.len(),
            pages.len(),
            intro_notes.len()
        );

        Ok(IgProject {
            root,
            config,
            ig_resource,
            resources,
            examples,
            pages,
            intro_notes,
        })
    }

    /// Get the IG name from the ImplementationGuide resource
    pub fn name(&self) -> &str {
        self.ig_resource
            .as_ref()
            .and_then(|ig| ig.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("unknown-ig")
    }

    /// Get the IG version
    pub fn version(&self) -> &str {
        self.ig_resource
            .as_ref()
            .and_then(|ig| ig.get("version"))
            .and_then(|v| v.as_str())
            .unwrap_or("0.1.0")
    }

    /// Get the IG title
    pub fn title(&self) -> &str {
        self.ig_resource
            .as_ref()
            .and_then(|ig| ig.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or(self.name())
    }

    /// Get the IG canonical URL
    pub fn url(&self) -> &str {
        self.ig_resource
            .as_ref()
            .and_then(|ig| ig.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("http://example.org/fhir/ig")
    }

    /// Get all resources of a given type
    pub fn resources_of_type(&self, resource_type: &str) -> &[Value] {
        self.resources
            .get(resource_type)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

/// Load intro and notes markdown from input/intro-notes/
fn load_intro_notes(root: &Path) -> HashMap<String, IntroNotes> {
    let dir = root.join("input").join("intro-notes");
    let mut map: HashMap<String, IntroNotes> = HashMap::new();

    if !dir.exists() {
        return map;
    }

    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("md") {
                continue;
            }
            let stem = match path.file_stem().and_then(|s| s.to_str()) {
                Some(s) => s.to_string(),
                None => continue,
            };

            // Parse "{ResourceType}-{id}-intro" or "{ResourceType}-{id}-notes"
            let (key, kind) = if let Some(k) = stem.strip_suffix("-intro") {
                (k.to_string(), "intro")
            } else if let Some(k) = stem.strip_suffix("-notes") {
                (k.to_string(), "notes")
            } else {
                continue;
            };

            let content = match std::fs::read_to_string(&path) {
                Ok(c) => c,
                Err(_) => continue,
            };

            // Strip Liquid tags
            let content: String = content
                .lines()
                .filter(|line| {
                    let trimmed = line.trim();
                    !(trimmed.starts_with("{%") && trimmed.ends_with("%}"))
                })
                .collect::<Vec<_>>()
                .join("\n");

            let entry = map.entry(key).or_default();
            match kind {
                "intro" => entry.intro = Some(content),
                "notes" => entry.notes = Some(content),
                _ => {}
            }
        }
    }

    map
}

/// Load markdown link reference definitions from input/includes/
fn load_link_references(root: &Path) -> String {
    let includes_dir = root.join("input").join("includes");
    let mut references = String::new();

    if !includes_dir.exists() {
        return references;
    }

    // Read all .md files in includes/ that contain link references
    if let Ok(entries) = std::fs::read_dir(&includes_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("md") {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    // Only include lines that look like link reference definitions: [label]: url
                    // Skip lines inside HTML comments (<!-- ... -->)
                    let mut in_comment = false;
                    for line in content.lines() {
                        let trimmed = line.trim();
                        if trimmed.contains("<!--") {
                            in_comment = true;
                        }
                        if in_comment {
                            if trimmed.contains("-->") {
                                in_comment = false;
                            }
                            continue;
                        }
                        if trimmed.starts_with('[') && trimmed.contains("]:") {
                            references.push_str(trimmed);
                            references.push('\n');
                        }
                    }
                }
            }
        }
    }

    if !references.is_empty() {
        tracing::debug!("Loaded {} link references", references.lines().count());
    }

    references
}
