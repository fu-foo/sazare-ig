use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

/// Project-level configuration loaded from sazare-ig.toml
#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub style: StyleConfig,
    pub labels: HashMap<String, String>,
    pub messages: HashMap<String, String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct StyleConfig {
    /// Path to custom CSS file (relative to IG project root)
    pub css: Option<String>,
}

impl Config {
    /// Load config from sazare-ig.toml in the project root.
    /// Returns default config if file doesn't exist.
    pub fn load(project_root: &Path) -> Self {
        let config_path = project_root.join("sazare-ig.toml");
        if !config_path.exists() {
            return Self::default();
        }

        match std::fs::read_to_string(&config_path) {
            Ok(content) => match toml::from_str::<Config>(&content) {
                Ok(config) => {
                    tracing::info!("Loaded config from sazare-ig.toml");
                    config
                }
                Err(e) => {
                    tracing::warn!("Failed to parse sazare-ig.toml: {}", e);
                    Self::default()
                }
            },
            Err(e) => {
                tracing::warn!("Failed to read sazare-ig.toml: {}", e);
                Self::default()
            }
        }
    }

    /// Get a label value, falling back to the built-in default
    pub fn label<'a>(&'a self, key: &'a str) -> &'a str {
        self.labels
            .get(key)
            .map(|s| s.as_str())
            .unwrap_or_else(|| default_label(key))
    }

    /// Get a message template, falling back to the built-in default
    pub fn message<'a>(&'a self, key: &'a str) -> &'a str {
        self.messages
            .get(key)
            .map(|s| s.as_str())
            .unwrap_or_else(|| default_message(key))
    }

    /// Format a message template with named parameters.
    /// Template uses `{name}` placeholders, e.g. "Field '{field}' is missing"
    pub fn format_message(&self, key: &str, params: &[(&str, &str)]) -> String {
        let template = self.message(key);
        let mut result = template.to_string();
        for (name, value) in params {
            result = result.replace(&format!("{{{}}}", name), value);
        }
        result
    }

    /// Load custom CSS content if configured
    pub fn load_custom_css(&self, project_root: &Path) -> Option<String> {
        let css_path = self.style.css.as_ref()?;
        let full_path = project_root.join(css_path);
        match std::fs::read_to_string(&full_path) {
            Ok(content) => {
                tracing::info!("Loaded custom CSS from {:?}", full_path);
                Some(content)
            }
            Err(e) => {
                tracing::warn!("Failed to load custom CSS {:?}: {}", full_path, e);
                None
            }
        }
    }
}

fn default_label(key: &str) -> &str {
    match key {
        // Navigation
        "home" => "Home",
        "built_with" => "Built with sazare-ig",

        // Profile page sections
        "introduction" => "Introduction",
        "snapshot" => "Snapshot",
        "differential" => "Differential",
        "bindings" => "Terminology Bindings",
        "constraints" => "Constraints",
        "notes" => "Notes",
        "json" => "JSON",

        // Section hints
        "snapshot_hint" => "Complete list of all elements including inherited definitions.",
        "differential_hint" => {
            "This profile constrains the following elements from the base resource."
        }

        // Artifacts page
        "artifacts" => "Artifacts",

        // Index page
        "profiles" => "Profiles",
        "extensions" => "Extensions",
        "valuesets" => "Value Sets",
        "codesystems" => "Code Systems",
        "searchparameters" => "Search Parameters",
        "examples" => "Examples",
        "other_resources" => "Other Resources",
        "pages" => "Pages",

        // Extension context
        "context" => "Context",

        // Table headers
        "th_name" => "Name",
        "th_url" => "URL",
        "th_type" => "Type",
        "th_path" => "Path",
        "th_cardinality" => "Card.",
        "th_must_support" => "MS",
        "th_description" => "Description",
        "th_code" => "Code",
        "th_display" => "Display",
        "th_definition" => "Definition",
        "th_system" => "System",
        "th_strength" => "Strength",
        "th_valueset" => "ValueSet",
        "th_key" => "Key",
        "th_severity" => "Severity",
        "th_expression" => "Expression",

        _ => key,
    }
}

fn default_message(key: &str) -> &str {
    match key {
        "missing_ig" => "No ImplementationGuide resource found",
        "required_field" => "Required field '{field}' is missing",
        "missing_resource_type" => "Missing resourceType",
        "resource_type_mismatch" => "resourceType mismatch: expected {expected}, got {actual}",
        "no_differential" => "StructureDefinition has no differential",
        "invalid_url" => "URL should be a canonical URL (http/https): {url}",
        "invalid_value" => "Invalid {field} '{value}'. Must be one of: {allowed}",
        "must_be_boolean" => "Field '{field}' must be a boolean",
        "min_not_integer" => "Element 'min' must be a non-negative integer",
        "max_invalid" => "Element 'max' must be a non-negative integer or '*', got '{value}'",
        "min_greater_than_max" => "min ({min}) cannot be greater than max ({max})",
        "unresolved_valueset" => {
            "Binding ValueSet '{url}' ({strength}) could not be resolved locally"
        }
        "code_not_found" => "Code '{code}' not found in CodeSystem '{system}'",
        _ => key,
    }
}
