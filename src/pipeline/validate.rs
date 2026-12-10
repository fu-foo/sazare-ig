use crate::config::Config;
use crate::ig::IgProject;
use crate::pipeline::terminology::TerminologyService;
use serde_json::Value;
use std::collections::HashMap;

/// Validation result for a single resource
#[derive(Debug)]
pub struct ValidationIssue {
    pub severity: Severity,
    pub resource_id: String,
    pub resource_type: String,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Severity::Error => write!(f, "ERROR"),
            Severity::Warning => write!(f, "WARN"),
            Severity::Info => write!(f, "INFO"),
        }
    }
}

impl std::fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}] {}/{}: {} ({})",
            self.severity, self.resource_type, self.resource_id, self.message, self.path
        )
    }
}

/// Validate all resources in the IG project
pub fn validate(
    project: &IgProject,
    terminology: Option<&TerminologyService>,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let config = &project.config;

    // Validate ImplementationGuide resource
    if let Some(ig) = &project.ig_resource {
        issues.extend(validate_ig_resource(ig, config));
    } else {
        issues.push(ValidationIssue {
            severity: Severity::Warning,
            resource_id: String::new(),
            resource_type: "ImplementationGuide".to_string(),
            path: String::new(),
            message: config.message("missing_ig").to_string(),
        });
    }

    // Build profile URL -> snapshot elements map for instance validation
    let profile_map = build_profile_map(project);

    // Build exampleCanonical map from IG resource: "ResourceType/id" -> profile URL
    let example_profile_map = build_example_profile_map(project);

    // Validate each resource
    for (resource_type, resources) in &project.resources {
        for resource in resources {
            issues.extend(validate_resource(resource_type, resource, config));

            // Binding validation
            if let Some(ts) = terminology {
                issues.extend(validate_bindings(resource_type, resource, ts, config));
            }
        }
    }

    // Validate example/instance resources against their claimed profiles
    for example in &project.examples {
        let rt = example
            .get("resourceType")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown");
        let id = example
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");

        // Determine which profile(s) to validate against
        let mut profile_urls: Vec<String> = Vec::new();

        // Check meta.profile
        if let Some(profiles) = example
            .get("meta")
            .and_then(|m| m.get("profile"))
            .and_then(|p| p.as_array())
        {
            for p in profiles {
                if let Some(url) = p.as_str() {
                    profile_urls.push(url.to_string());
                }
            }
        }

        // Check exampleCanonical from IG definition
        let ref_key = format!("{}/{}", rt, id);
        if let Some(canonical) = example_profile_map.get(&ref_key) {
            if !profile_urls.contains(canonical) {
                profile_urls.push(canonical.clone());
            }
        }

        for profile_url in &profile_urls {
            if let Some(elements) = profile_map.get(profile_url.as_str()) {
                issues.extend(validate_instance_against_profile(
                    example,
                    rt,
                    id,
                    profile_url,
                    elements,
                    terminology,
                    config,
                ));
            }
        }
    }

    let error_count = issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count();
    let warn_count = issues
        .iter()
        .filter(|i| i.severity == Severity::Warning)
        .count();
    tracing::info!(
        "Validation: {} errors, {} warnings",
        error_count,
        warn_count
    );

    issues
}

fn validate_ig_resource(ig: &Value, config: &Config) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let id = ig.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");

    // Check required fields
    for field in &["url", "name", "status", "fhirVersion"] {
        if ig.get(*field).is_none() {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: "ImplementationGuide".to_string(),
                path: field.to_string(),
                message: config.format_message("required_field", &[("field", field)]),
            });
        }
    }

    issues
}

fn validate_resource(
    resource_type: &str,
    resource: &Value,
    config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let id = resource
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    // Check resourceType is present and matches
    match resource.get("resourceType").and_then(|v| v.as_str()) {
        None => {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: "resourceType".to_string(),
                message: config.message("missing_resource_type").to_string(),
            });
        }
        Some(rt) if rt != resource_type => {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: "resourceType".to_string(),
                message: config.format_message(
                    "resource_type_mismatch",
                    &[("expected", resource_type), ("actual", rt)],
                ),
            });
        }
        _ => {}
    }

    // Only validate conformance resources (not instance/example resources)
    let conformance_types = [
        "StructureDefinition",
        "ValueSet",
        "CodeSystem",
        "CapabilityStatement",
        "SearchParameter",
        "OperationDefinition",
        "ImplementationGuide",
        "ConceptMap",
        "CompartmentDefinition",
    ];

    // NamingSystem has no canonical URL by spec design
    if resource_type == "NamingSystem" {
        return issues;
    }

    if !conformance_types.contains(&resource_type) {
        // Instance resources: only check resourceType (already done above)
        return issues;
    }

    match resource_type {
        "StructureDefinition" => {
            issues.extend(check_required_fields(
                resource,
                resource_type,
                id,
                &[
                    "url",
                    "name",
                    "status",
                    "kind",
                    "abstract",
                    "type",
                    "baseDefinition",
                ],
                config,
            ));

            if resource.get("differential").is_none() {
                issues.push(ValidationIssue {
                    severity: Severity::Warning,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: "differential".to_string(),
                    message: config.message("no_differential").to_string(),
                });
            }
        }
        "ValueSet" => {
            issues.extend(check_required_fields(
                resource,
                resource_type,
                id,
                &["url", "name", "status"],
                config,
            ));
        }
        "CodeSystem" => {
            issues.extend(check_required_fields(
                resource,
                resource_type,
                id,
                &["url", "name", "status", "content"],
                config,
            ));
        }
        _ => {
            issues.extend(check_required_fields(
                resource,
                resource_type,
                id,
                &["url", "status"],
                config,
            ));
        }
    }

    // Check URL is canonical
    if let Some(url) = resource.get("url").and_then(|v| v.as_str()) {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            issues.push(ValidationIssue {
                severity: Severity::Warning,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: "url".to_string(),
                message: config.format_message("invalid_url", &[("url", url)]),
            });
        }
    }

    // Value constraint checks
    issues.extend(check_value_constraints(resource, resource_type, id, config));

    issues
}

/// Check that coded fields have values from their allowed value sets
fn check_value_constraints(
    resource: &Value,
    resource_type: &str,
    id: &str,
    config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    // status: common to all conformance resources
    const PUBLICATION_STATUS: &[&str] = &["draft", "active", "retired", "unknown"];
    if let Some(status) = resource.get("status").and_then(|v| v.as_str()) {
        if !PUBLICATION_STATUS.contains(&status) {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: "status".to_string(),
                message: config.format_message(
                    "invalid_value",
                    &[
                        ("field", "status"),
                        ("value", status),
                        ("allowed", &PUBLICATION_STATUS.join(", ")),
                    ],
                ),
            });
        }
    }

    // StructureDefinition-specific constraints
    if resource_type == "StructureDefinition" {
        const SD_KIND: &[&str] = &["primitive-type", "complex-type", "resource", "logical"];
        if let Some(kind) = resource.get("kind").and_then(|v| v.as_str()) {
            if !SD_KIND.contains(&kind) {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: "kind".to_string(),
                    message: config.format_message(
                        "invalid_value",
                        &[
                            ("field", "kind"),
                            ("value", kind),
                            ("allowed", &SD_KIND.join(", ")),
                        ],
                    ),
                });
            }
        }

        // derivation
        const SD_DERIVATION: &[&str] = &["specialization", "constraint"];
        if let Some(derivation) = resource.get("derivation").and_then(|v| v.as_str()) {
            if !SD_DERIVATION.contains(&derivation) {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: "derivation".to_string(),
                    message: config.format_message(
                        "invalid_value",
                        &[
                            ("field", "derivation"),
                            ("value", derivation),
                            ("allowed", &SD_DERIVATION.join(", ")),
                        ],
                    ),
                });
            }
        }

        // abstract must be boolean
        if let Some(abs) = resource.get("abstract") {
            if !abs.is_boolean() {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: "abstract".to_string(),
                    message: config.format_message("must_be_boolean", &[("field", "abstract")]),
                });
            }
        }

        // Element-level checks in differential
        if let Some(elements) = resource
            .get("differential")
            .and_then(|d| d.get("element"))
            .and_then(|e| e.as_array())
        {
            for element in elements {
                issues.extend(check_element_constraints(
                    element,
                    resource_type,
                    id,
                    config,
                ));
            }
        }
    }

    // CodeSystem-specific constraints
    if resource_type == "CodeSystem" {
        const CS_CONTENT: &[&str] = &[
            "not-present",
            "example",
            "fragment",
            "complete",
            "supplement",
        ];
        if let Some(content) = resource.get("content").and_then(|v| v.as_str()) {
            if !CS_CONTENT.contains(&content) {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: "content".to_string(),
                    message: config.format_message(
                        "invalid_value",
                        &[
                            ("field", "content"),
                            ("value", content),
                            ("allowed", &CS_CONTENT.join(", ")),
                        ],
                    ),
                });
            }
        }
    }

    issues
}

/// Check constraints on individual elements in a StructureDefinition differential
fn check_element_constraints(
    element: &Value,
    resource_type: &str,
    id: &str,
    config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let path = element.get("path").and_then(|v| v.as_str()).unwrap_or("");

    // min must be non-negative integer
    if let Some(min) = element.get("min") {
        if min.as_u64().is_none() {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: format!("{}.min", path),
                message: config.message("min_not_integer").to_string(),
            });
        }
    }

    // max must be a non-negative integer or "*"
    if let Some(max) = element.get("max").and_then(|v| v.as_str()) {
        if max != "*" && max.parse::<u64>().is_err() {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: format!("{}.max", path),
                message: config.format_message("max_invalid", &[("value", max)]),
            });
        }
    }

    // min <= max (when both are numeric)
    if let (Some(min), Some(max_str)) = (
        element.get("min").and_then(|v| v.as_u64()),
        element.get("max").and_then(|v| v.as_str()),
    ) {
        if let Ok(max) = max_str.parse::<u64>() {
            if min > max {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: format!("{}.min/max", path),
                    message: config.format_message(
                        "min_greater_than_max",
                        &[("min", &min.to_string()), ("max", &max.to_string())],
                    ),
                });
            }
        }
    }

    // binding.strength must be valid
    if let Some(binding) = element.get("binding") {
        const BINDING_STRENGTH: &[&str] = &["required", "extensible", "preferred", "example"];
        if let Some(strength) = binding.get("strength").and_then(|v| v.as_str()) {
            if !BINDING_STRENGTH.contains(&strength) {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: format!("{}.binding.strength", path),
                    message: config.format_message(
                        "invalid_value",
                        &[
                            ("field", "binding strength"),
                            ("value", strength),
                            ("allowed", &BINDING_STRENGTH.join(", ")),
                        ],
                    ),
                });
            }
        }
    }

    issues
}

/// Validate bindings in StructureDefinitions and codes in ValueSets
fn validate_bindings(
    resource_type: &str,
    resource: &Value,
    terminology: &TerminologyService,
    config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let id = resource
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    match resource_type {
        "StructureDefinition" => {
            // Check that binding ValueSet URLs can be resolved
            let elements = resource
                .get("differential")
                .and_then(|d| d.get("element"))
                .and_then(|e| e.as_array());

            if let Some(elements) = elements {
                for element in elements {
                    let path = element.get("path").and_then(|v| v.as_str()).unwrap_or("");

                    if let Some(binding) = element.get("binding") {
                        let strength = binding
                            .get("strength")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let vs_url = binding
                            .get("valueSet")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");

                        if !vs_url.is_empty()
                            && (strength == "required" || strength == "extensible")
                        {
                            // Strip version suffix (e.g., "url|4.0.1" -> "url")
                            let vs_url_clean = vs_url.split('|').next().unwrap_or(vs_url);

                            if !terminology.has_valueset(vs_url_clean) {
                                issues.push(ValidationIssue {
                                    severity: if strength == "required" {
                                        Severity::Warning
                                    } else {
                                        Severity::Info
                                    },
                                    resource_id: id.to_string(),
                                    resource_type: resource_type.to_string(),
                                    path: format!("{}.binding.valueSet", path),
                                    message: config.format_message(
                                        "unresolved_valueset",
                                        &[("url", vs_url), ("strength", strength)],
                                    ),
                                });
                            }
                        }
                    }
                }
            }
        }
        "ValueSet" => {
            // Check that codes in compose.include.concept exist in the referenced CodeSystem
            if let Some(include) = resource
                .get("compose")
                .and_then(|c| c.get("include"))
                .and_then(|i| i.as_array())
            {
                for inc in include {
                    let system = inc.get("system").and_then(|v| v.as_str()).unwrap_or("");
                    if system.is_empty() {
                        continue;
                    }

                    if let Some(concepts) = inc.get("concept").and_then(|c| c.as_array()) {
                        for concept in concepts {
                            let code = concept.get("code").and_then(|v| v.as_str()).unwrap_or("");
                            if !code.is_empty() && !terminology.validate_code(system, code) {
                                // Only warn if we actually have the CodeSystem loaded
                                // (if we don't have it, we can't validate)
                                if terminology.known_codesystem_urls().contains(&system) {
                                    issues.push(ValidationIssue {
                                        severity: Severity::Warning,
                                        resource_id: id.to_string(),
                                        resource_type: resource_type.to_string(),
                                        path: format!("compose.include[system={}].concept", system),
                                        message: config.format_message(
                                            "code_not_found",
                                            &[("code", code), ("system", system)],
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    issues
}

fn check_required_fields(
    resource: &Value,
    resource_type: &str,
    id: &str,
    fields: &[&str],
    config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    for field in fields {
        if resource.get(*field).is_none() {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: field.to_string(),
                message: config.format_message("required_field", &[("field", field)]),
            });
        }
    }
    issues
}

// ---------------------------------------------------------------------------
// Profile-based instance validation
// ---------------------------------------------------------------------------

/// Build a map of profile URL -> snapshot elements from all StructureDefinitions
fn build_profile_map(project: &IgProject) -> HashMap<String, Vec<Value>> {
    let mut map = HashMap::new();
    for sd in project.resources_of_type("StructureDefinition") {
        let url = match sd.get("url").and_then(|v| v.as_str()) {
            Some(u) => u,
            None => continue,
        };
        // Only constraint profiles (not specializations / base types)
        let derivation = sd.get("derivation").and_then(|v| v.as_str()).unwrap_or("");
        if derivation != "constraint" {
            continue;
        }
        if let Some(elements) = sd
            .get("snapshot")
            .and_then(|s| s.get("element"))
            .and_then(|e| e.as_array())
        {
            map.insert(url.to_string(), elements.clone());
        }
    }
    map
}

/// Build a map from "ResourceType/id" -> profile URL using exampleCanonical in IG definition
fn build_example_profile_map(project: &IgProject) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(ig) = &project.ig_resource {
        if let Some(resources) = ig
            .get("definition")
            .and_then(|d| d.get("resource"))
            .and_then(|r| r.as_array())
        {
            for entry in resources {
                let canonical = match entry.get("exampleCanonical").and_then(|v| v.as_str()) {
                    Some(c) => c.to_string(),
                    None => continue,
                };
                if let Some(reference) = entry
                    .get("reference")
                    .and_then(|r| r.get("reference"))
                    .and_then(|v| v.as_str())
                {
                    map.insert(reference.to_string(), canonical);
                }
            }
        }
    }
    map
}

/// Validate an instance resource against a profile's snapshot elements
fn validate_instance_against_profile(
    instance: &Value,
    resource_type: &str,
    id: &str,
    profile_url: &str,
    elements: &[Value],
    terminology: Option<&TerminologyService>,
    config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    // Skip the root element (first element is e.g. "Patient")
    for element in elements.iter().skip(1) {
        let path = match element.get("path").and_then(|v| v.as_str()) {
            Some(p) => p,
            None => continue,
        };
        let elem_id = element.get("id").and_then(|v| v.as_str()).unwrap_or(path);

        // Skip slice definition elements (they have ':' in their id) — we check
        // them structurally only via the base element cardinality.
        if elem_id.contains(':') {
            continue;
        }

        // Determine the JSON field name from the FHIR path.
        // "Patient.name" -> "name", "Observation.effective[x]" -> "effective" (polymorphic)
        let field_name = match path.rsplit_once('.') {
            Some((_, child)) => child,
            None => continue,
        };

        // Only validate top-level elements (one level deep).
        // Nested elements (e.g. Patient.name.family) require deeper traversal that
        // is not yet implemented.
        let depth = path.matches('.').count();
        if depth != 1 {
            continue;
        }

        let is_choice = field_name.ends_with("[x]");
        let base_name = if is_choice {
            &field_name[..field_name.len() - 3]
        } else {
            field_name
        };

        // Resolve the value in the instance
        let value = if is_choice {
            // Choice types: look for any field starting with base_name
            find_choice_value(instance, base_name)
        } else {
            instance.get(field_name)
        };

        let min = element.get("min").and_then(|v| v.as_u64()).unwrap_or(0);
        let max_str = element.get("max").and_then(|v| v.as_str()).unwrap_or("*");

        // Required element check (min >= 1)
        if min >= 1 && value.is_none() {
            issues.push(ValidationIssue {
                severity: Severity::Error,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: path.to_string(),
                message: format!(
                    "Required element '{}' (min={}) is missing (profile: {})",
                    field_name, min, profile_url
                ),
            });
            continue;
        }

        let value = match value {
            Some(v) => v,
            None => continue,
        };

        // Max cardinality check
        if max_str != "*" {
            if let Ok(max) = max_str.parse::<u64>() {
                let count = if let Some(arr) = value.as_array() {
                    arr.len() as u64
                } else {
                    1
                };
                if count > max {
                    issues.push(ValidationIssue {
                        severity: Severity::Error,
                        resource_id: id.to_string(),
                        resource_type: resource_type.to_string(),
                        path: path.to_string(),
                        message: format!(
                            "Element '{}' has {} values but max is {} (profile: {})",
                            field_name, count, max, profile_url
                        ),
                    });
                }
            }
        }

        // Binding validation for coded elements
        if let Some(ts) = terminology {
            if let Some(binding) = element.get("binding") {
                let strength = binding
                    .get("strength")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let vs_url = binding
                    .get("valueSet")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");

                if !vs_url.is_empty() && (strength == "required" || strength == "extensible") {
                    let vs_url_clean = vs_url.split('|').next().unwrap_or(vs_url);
                    issues.extend(validate_coded_value(
                        value,
                        ts,
                        vs_url_clean,
                        strength,
                        path,
                        resource_type,
                        id,
                        profile_url,
                        config,
                    ));
                }
            }
        }

        // Reference type validation
        if let Some(types) = element.get("type").and_then(|t| t.as_array()) {
            for type_entry in types {
                let code = type_entry
                    .get("code")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if code == "Reference" {
                    if let Some(target_profiles) =
                        type_entry.get("targetProfile").and_then(|t| t.as_array())
                    {
                        issues.extend(validate_reference_type(
                            value,
                            target_profiles,
                            path,
                            resource_type,
                            id,
                            profile_url,
                        ));
                    }
                }
            }
        }
    }

    issues
}

/// Find a choice-type value in an instance (e.g. "effective" matches "effectiveDateTime")
fn find_choice_value<'a>(instance: &'a Value, base_name: &str) -> Option<&'a Value> {
    if let Some(obj) = instance.as_object() {
        for (key, value) in obj {
            if key.starts_with(base_name) && key.len() > base_name.len() {
                // Verify the character after base_name is uppercase (choice type convention)
                let suffix = &key[base_name.len()..];
                if suffix.starts_with(|c: char| c.is_uppercase()) {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// Validate a coded value (code, Coding, or CodeableConcept) against a ValueSet
fn validate_coded_value(
    value: &Value,
    ts: &TerminologyService,
    vs_url: &str,
    strength: &str,
    path: &str,
    resource_type: &str,
    id: &str,
    profile_url: &str,
    _config: &Config,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    // Only validate if we actually have the ValueSet expanded
    if !ts.has_valueset(vs_url) {
        return issues;
    }

    let severity = if strength == "required" {
        Severity::Error
    } else {
        Severity::Warning
    };

    // Extract codings from the value
    let codings = extract_codings(value);

    if codings.is_empty() && strength == "required" {
        // No coding found but binding is required — skip if value itself is absent
        // (absence is handled by required element check)
        return issues;
    }

    for (system, code) in &codings {
        // For bare codes (no system), check if the code matches any entry in the
        // ValueSet regardless of system. This is the FHIR behavior for "code" type
        // elements which don't carry a system (e.g. status fields).
        let is_valid = if system.is_empty() {
            ts.code_in_valueset_any_system(vs_url, code)
        } else {
            ts.code_in_valueset(vs_url, system, code)
        };

        if let Some(false) = is_valid {
            issues.push(ValidationIssue {
                severity,
                resource_id: id.to_string(),
                resource_type: resource_type.to_string(),
                path: path.to_string(),
                message: format!(
                    "Code '{}#{}' is not in ValueSet '{}' ({} binding, profile: {})",
                    system, code, vs_url, strength, profile_url
                ),
            });
        }
    }

    issues
}

/// Extract (system, code) pairs from a value that could be a code, Coding, or CodeableConcept
fn extract_codings(value: &Value) -> Vec<(String, String)> {
    let mut codings = Vec::new();

    // Simple string code (no system)
    if let Some(code) = value.as_str() {
        codings.push((String::new(), code.to_string()));
        return codings;
    }

    // CodeableConcept: has "coding" array
    if let Some(coding_array) = value.get("coding").and_then(|c| c.as_array()) {
        for coding in coding_array {
            let system = coding
                .get("system")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let code = coding
                .get("code")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !code.is_empty() {
                codings.push((system, code));
            }
        }
        return codings;
    }

    // Single Coding object
    if let Some(code) = value.get("code").and_then(|v| v.as_str()) {
        let system = value
            .get("system")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        codings.push((system, code.to_string()));
    }

    codings
}

/// Validate a Reference value against allowed target profiles
fn validate_reference_type(
    value: &Value,
    target_profiles: &[Value],
    path: &str,
    resource_type: &str,
    id: &str,
    profile_url: &str,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    // Extract the reference string
    let reference = match value.get("reference").and_then(|v| v.as_str()) {
        Some(r) => r,
        None => return issues,
    };

    // Extract the resource type from the reference (e.g. "Patient/123" -> "Patient")
    let ref_type = match reference.split('/').next() {
        Some(t) if !t.is_empty() && !t.contains(':') => t,
        _ => return issues, // Can't determine type from absolute URLs or other formats
    };

    // Check if the reference type matches any of the target profiles
    // Target profiles are URLs like "http://hl7.org/fhir/StructureDefinition/Patient"
    let allowed_types: Vec<&str> = target_profiles
        .iter()
        .filter_map(|p| p.as_str())
        .filter_map(|url| url.rsplit('/').next())
        .collect();

    if !allowed_types.is_empty() && !allowed_types.contains(&ref_type) {
        issues.push(ValidationIssue {
            severity: Severity::Warning,
            resource_id: id.to_string(),
            resource_type: resource_type.to_string(),
            path: path.to_string(),
            message: format!(
                "Reference '{}' has type '{}' but allowed types are [{}] (profile: {})",
                reference,
                ref_type,
                allowed_types.join(", "),
                profile_url
            ),
        });
    }

    issues
}
