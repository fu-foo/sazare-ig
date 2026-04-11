use crate::config::Config;
use crate::ig::IgProject;
use crate::pipeline::terminology::TerminologyService;
use serde_json::Value;

/// Validation result for a single resource
#[derive(Debug)]
pub struct ValidationIssue {
    pub severity: Severity,
    pub resource_id: String,
    pub resource_type: String,
    pub path: String,
    pub message: String,
}

#[derive(Debug, PartialEq, Eq)]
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
pub fn validate(project: &IgProject, terminology: Option<&TerminologyService>) -> Vec<ValidationIssue> {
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

    let error_count = issues.iter().filter(|i| i.severity == Severity::Error).count();
    let warn_count = issues.iter().filter(|i| i.severity == Severity::Warning).count();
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

fn validate_resource(resource_type: &str, resource: &Value, config: &Config) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let id = resource.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");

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
                message: config.format_message("resource_type_mismatch", &[
                    ("expected", resource_type),
                    ("actual", rt),
                ]),
            });
        }
        _ => {}
    }

    // Only validate conformance resources (not instance/example resources)
    let conformance_types = [
        "StructureDefinition", "ValueSet", "CodeSystem", "CapabilityStatement",
        "SearchParameter", "OperationDefinition",
        "ImplementationGuide", "ConceptMap", "CompartmentDefinition",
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
                &["url", "name", "status", "kind", "abstract", "type", "baseDefinition"],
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
                message: config.format_message("invalid_value", &[
                    ("field", "status"),
                    ("value", status),
                    ("allowed", &PUBLICATION_STATUS.join(", ")),
                ]),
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
                    message: config.format_message("invalid_value", &[
                        ("field", "kind"),
                        ("value", kind),
                        ("allowed", &SD_KIND.join(", ")),
                    ]),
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
                    message: config.format_message("invalid_value", &[
                        ("field", "derivation"),
                        ("value", derivation),
                        ("allowed", &SD_DERIVATION.join(", ")),
                    ]),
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
                issues.extend(check_element_constraints(element, resource_type, id, config));
            }
        }
    }

    // CodeSystem-specific constraints
    if resource_type == "CodeSystem" {
        const CS_CONTENT: &[&str] = &["not-present", "example", "fragment", "complete", "supplement"];
        if let Some(content) = resource.get("content").and_then(|v| v.as_str()) {
            if !CS_CONTENT.contains(&content) {
                issues.push(ValidationIssue {
                    severity: Severity::Error,
                    resource_id: id.to_string(),
                    resource_type: resource_type.to_string(),
                    path: "content".to_string(),
                    message: config.format_message("invalid_value", &[
                        ("field", "content"),
                        ("value", content),
                        ("allowed", &CS_CONTENT.join(", ")),
                    ]),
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
                    message: config.format_message("min_greater_than_max", &[
                        ("min", &min.to_string()),
                        ("max", &max.to_string()),
                    ]),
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
                    message: config.format_message("invalid_value", &[
                        ("field", "binding strength"),
                        ("value", strength),
                        ("allowed", &BINDING_STRENGTH.join(", ")),
                    ]),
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
    let id = resource.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");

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
                        let strength = binding.get("strength").and_then(|v| v.as_str()).unwrap_or("");
                        let vs_url = binding.get("valueSet").and_then(|v| v.as_str()).unwrap_or("");

                        if !vs_url.is_empty() && (strength == "required" || strength == "extensible") {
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
                                    message: config.format_message("unresolved_valueset", &[
                                        ("url", vs_url),
                                        ("strength", strength),
                                    ]),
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
                                        message: config.format_message("code_not_found", &[
                                            ("code", code),
                                            ("system", system),
                                        ]),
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
