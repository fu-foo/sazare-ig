use crate::error::Result;
use crate::pipeline::resolve::ResolvedPackage;
use serde_json::Value;
use std::collections::HashMap;

/// Local terminology service that expands ValueSets from loaded CodeSystems
pub struct TerminologyService {
    /// CodeSystem URL -> concepts
    code_systems: HashMap<String, Vec<Concept>>,
    /// ValueSet URL -> set of (system, code) pairs (populated after expansion)
    valueset_codes: HashMap<String, Vec<(String, String)>>,
}

#[derive(Debug, Clone)]
pub struct Concept {
    pub code: String,
    pub display: String,
    pub definition: String,
}

impl Default for TerminologyService {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminologyService {
    pub fn new() -> Self {
        Self {
            code_systems: HashMap::new(),
            valueset_codes: HashMap::new(),
        }
    }

    /// Load CodeSystems from the IG project's resources
    pub fn load_from_project(&mut self, project: &crate::ig::IgProject) {
        for cs in project.resources_of_type("CodeSystem") {
            self.load_code_system(cs);
        }
    }

    /// Load CodeSystems and ValueSets from resolved packages
    pub fn load_from_packages(&mut self, packages: &[ResolvedPackage]) {
        for pkg in packages {
            if let Ok(index) = pkg.load_index() {
                for entry in &index {
                    let rt = entry
                        .get("resourceType")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let filename = match entry.get("filename").and_then(|v| v.as_str()) {
                        Some(f) => f,
                        None => continue,
                    };
                    match rt {
                        "CodeSystem" => {
                            if let Ok(cs) = pkg.load_resource(filename) {
                                self.load_code_system(&cs);
                            }
                        }
                        "ValueSet" => {
                            if let Ok(vs) = pkg.load_resource(filename) {
                                self.index_valueset_expansion(&vs);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Index codes from a ValueSet that already has an expansion
    fn index_valueset_expansion(&mut self, vs: &Value) {
        let url = match vs.get("url").and_then(|v| v.as_str()) {
            Some(u) => u.to_string(),
            None => return,
        };
        if self.valueset_codes.contains_key(&url) {
            return;
        }

        // If it has an expansion, index the codes
        if let Some(contains) = vs
            .get("expansion")
            .and_then(|e| e.get("contains"))
            .and_then(|c| c.as_array())
        {
            let codes: Vec<(String, String)> = contains
                .iter()
                .filter_map(|entry| {
                    let sys = entry.get("system")?.as_str()?.to_string();
                    let code = entry.get("code")?.as_str()?.to_string();
                    Some((sys, code))
                })
                .collect();
            if !codes.is_empty() {
                self.valueset_codes.insert(url, codes);
            }
            return;
        }

        // Otherwise try to expand from compose using loaded CodeSystems
        if let Some(include) = vs
            .get("compose")
            .and_then(|c| c.get("include"))
            .and_then(|i| i.as_array())
        {
            let mut codes = Vec::new();
            for inc in include {
                let system = inc.get("system").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(concepts) = inc.get("concept").and_then(|c| c.as_array()) {
                    for concept in concepts {
                        if let Some(code) = concept.get("code").and_then(|v| v.as_str()) {
                            codes.push((system.to_string(), code.to_string()));
                        }
                    }
                } else if let Some(cs_concepts) = self.code_systems.get(system) {
                    for c in cs_concepts {
                        codes.push((system.to_string(), c.code.clone()));
                    }
                }
            }
            if !codes.is_empty() {
                self.valueset_codes.insert(url, codes);
            }
        }
    }

    fn load_code_system(&mut self, cs: &Value) {
        let url = match cs.get("url").and_then(|v| v.as_str()) {
            Some(u) => u.to_string(),
            None => return,
        };

        let mut concepts = Vec::new();
        if let Some(concept_array) = cs.get("concept").and_then(|c| c.as_array()) {
            collect_concepts(concept_array, &mut concepts);
        }

        if !concepts.is_empty() {
            tracing::debug!("Loaded CodeSystem {} ({} concepts)", url, concepts.len());
            self.code_systems.insert(url, concepts);
        }
    }

    /// Check if a code is valid in a ValueSet (by URL)
    pub fn code_in_valueset(&self, valueset_url: &str, system: &str, code: &str) -> Option<bool> {
        self.valueset_codes
            .get(valueset_url)
            .map(|codes| codes.iter().any(|(s, c)| s == system && c == code))
    }

    /// Check if a code is valid in a ValueSet, matching any system (for bare code elements)
    pub fn code_in_valueset_any_system(&self, valueset_url: &str, code: &str) -> Option<bool> {
        self.valueset_codes
            .get(valueset_url)
            .map(|codes| codes.iter().any(|(_, c)| c == code))
    }

    /// Check if a ValueSet URL is known (has been expanded)
    pub fn has_valueset(&self, url: &str) -> bool {
        self.valueset_codes.contains_key(url)
    }

    /// Get all known CodeSystem URLs
    pub fn known_codesystem_urls(&self) -> Vec<&str> {
        self.code_systems.keys().map(|s| s.as_str()).collect()
    }

    /// Expand a ValueSet using locally loaded CodeSystems
    /// Returns the ValueSet with an expansion section added
    pub fn expand_valueset(&mut self, vs: &Value) -> Result<Value> {
        let mut vs = vs.clone();
        let mut expansion_contains = Vec::new();

        if let Some(include) = vs
            .get("compose")
            .and_then(|c| c.get("include"))
            .and_then(|i| i.as_array())
        {
            for inc in include {
                let system = inc.get("system").and_then(|v| v.as_str()).unwrap_or("");

                // If concepts are explicitly listed in the include
                if let Some(concepts) = inc.get("concept").and_then(|c| c.as_array()) {
                    for concept in concepts {
                        let code = concept.get("code").and_then(|v| v.as_str()).unwrap_or("");
                        let display = concept
                            .get("display")
                            .and_then(|v| v.as_str())
                            .or_else(|| {
                                // Look up display from loaded CodeSystem
                                self.code_systems.get(system).and_then(|cs| {
                                    cs.iter()
                                        .find(|c| c.code == code)
                                        .map(|c| c.display.as_str())
                                })
                            })
                            .unwrap_or("");

                        expansion_contains.push(serde_json::json!({
                            "system": system,
                            "code": code,
                            "display": display,
                        }));
                    }
                }
                // If the entire CodeSystem is included (no concept filter)
                else if let Some(concepts) = self.code_systems.get(system) {
                    for concept in concepts {
                        expansion_contains.push(serde_json::json!({
                            "system": system,
                            "code": concept.code,
                            "display": concept.display,
                        }));
                    }
                }
            }
        }

        // Record codes for binding validation
        if let Some(vs_url) = vs.get("url").and_then(|v| v.as_str()) {
            let code_pairs: Vec<(String, String)> = expansion_contains
                .iter()
                .filter_map(|entry| {
                    let sys = entry.get("system")?.as_str()?.to_string();
                    let code = entry.get("code")?.as_str()?.to_string();
                    Some((sys, code))
                })
                .collect();
            self.valueset_codes.insert(vs_url.to_string(), code_pairs);
        }

        // Add expansion to the ValueSet
        vs.as_object_mut().unwrap().insert(
            "expansion".to_string(),
            serde_json::json!({
                "timestamp": chrono::Utc::now().to_rfc3339(),
                "total": expansion_contains.len(),
                "contains": expansion_contains,
            }),
        );

        let name = vs.get("name").and_then(|v| v.as_str()).unwrap_or("unknown");
        tracing::debug!(
            "Expanded ValueSet {} ({} codes)",
            name,
            vs["expansion"]["total"]
        );

        Ok(vs)
    }

    /// Expand all ValueSets in the project
    pub fn expand_all(&mut self, project: &mut crate::ig::IgProject) -> Result<()> {
        let valuesets = project
            .resources
            .get("ValueSet")
            .cloned()
            .unwrap_or_default();

        let mut expanded = Vec::new();
        for vs in &valuesets {
            match self.expand_valueset(vs) {
                Ok(expanded_vs) => expanded.push(expanded_vs),
                Err(e) => {
                    let name = vs.get("name").and_then(|v| v.as_str()).unwrap_or("unknown");
                    tracing::warn!("Failed to expand ValueSet {}: {}", name, e);
                    expanded.push(vs.clone());
                }
            }
        }

        if !expanded.is_empty() {
            project.resources.insert("ValueSet".to_string(), expanded);
        }

        tracing::info!("Terminology expansion complete");
        Ok(())
    }

    /// Validate a code against a ValueSet URL
    pub fn validate_code(&self, system: &str, code: &str) -> bool {
        self.code_systems
            .get(system)
            .is_some_and(|concepts| concepts.iter().any(|c| c.code == code))
    }
}

/// Recursively collect concepts from a CodeSystem concept hierarchy
fn collect_concepts(concept_array: &[Value], result: &mut Vec<Concept>) {
    for concept in concept_array {
        let code = concept
            .get("code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let display = concept
            .get("display")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let definition = concept
            .get("definition")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        result.push(Concept {
            code,
            display,
            definition,
        });

        // Handle nested concepts
        if let Some(children) = concept.get("concept").and_then(|c| c.as_array()) {
            collect_concepts(children, result);
        }
    }
}
