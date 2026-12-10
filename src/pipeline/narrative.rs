use crate::config::Config;
use serde_json::Value;

/// Escape special HTML characters
fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', " ")
}

/// Link a FHIR type code to its spec page
fn link_type_code(code: &str) -> String {
    if code.is_empty() {
        return String::new();
    }
    let url = match code {
        "Reference" => "http://hl7.org/fhir/R4/references.html#Reference".to_string(),
        "Extension" => "http://hl7.org/fhir/R4/extensibility.html#Extension".to_string(),
        "BackboneElement" => "http://hl7.org/fhir/R4/backboneelement.html".to_string(),
        "Resource" | "DomainResource" => {
            format!("http://hl7.org/fhir/R4/{}.html", code.to_lowercase())
        }
        _ => format!("http://hl7.org/fhir/R4/datatypes.html#{}", code),
    };
    format!("<a href=\"{}\">{}</a>", url, code)
}

/// Format type information for an element, including targetProfile references as links
fn format_type(element: &Value) -> String {
    let types = match element.get("type").and_then(|v| v.as_array()) {
        Some(t) => t,
        None => return String::new(),
    };

    let parts: Vec<String> = types
        .iter()
        .map(|t| {
            let code = t.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let linked_code = link_type_code(code);

            // Collect targetProfile (for Reference types)
            let targets: Vec<String> = t
                .get("targetProfile")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|u| u.as_str())
                        .map(|url| link_url(url))
                        .collect()
                })
                .unwrap_or_default();

            // Collect profile constraints
            let profiles: Vec<String> = t
                .get("profile")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|u| u.as_str())
                        .map(|url| link_url(url))
                        .collect()
                })
                .unwrap_or_default();

            if !targets.is_empty() {
                format!("{}({})", linked_code, targets.join(" | "))
            } else if !profiles.is_empty() {
                format!("{}({})", linked_code, profiles.join(" | "))
            } else {
                linked_code
            }
        })
        .collect();

    parts.join(", ")
}

/// Make an element path into a link to the FHIR spec definitions page
fn link_path(path: &str, display: &str) -> String {
    if path.is_empty() {
        return display.to_string();
    }
    // Extract base resource type (first segment before '.')
    let base_type = path.split('.').next().unwrap_or(path);
    let base_lower = base_type.to_lowercase();

    if !path.contains('.') {
        // Root element links to the resource page
        format!(
            "<a href=\"http://hl7.org/fhir/R4/{}.html\">{}</a>",
            base_lower, display
        )
    } else {
        // Sub-elements link to the definitions page with anchor
        format!(
            "<a href=\"http://hl7.org/fhir/R4/{}-definitions.html#{}\">{}</a>",
            base_lower, path, display
        )
    }
}

/// Make a URL into a clickable link, showing a short label
fn link_url(url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let label = url.rsplit('/').next().unwrap_or(url);
    // Strip version suffix like |4.0.1
    let label = label.split('|').next().unwrap_or(label);
    format!(
        "<a href=\"{}\">{}</a>",
        escape_html(url),
        escape_html(label)
    )
}

/// Structured narrative sections for a StructureDefinition page
pub struct SdSections {
    pub meta_html: String,
    pub description: String,
    pub differential_html: String,
    pub snapshot_html: String,
    pub bindings_html: String,
    pub constraints_html: String,
    pub context_html: String,
}

/// Generate structured sections for a StructureDefinition
pub fn generate_sd_sections(sd: &Value, config: &Config) -> SdSections {
    let description = sd.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let base = sd
        .get("baseDefinition")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let kind = sd.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let sd_type = sd.get("type").and_then(|v| v.as_str()).unwrap_or("");

    // Meta table
    let mut meta_html = String::new();
    meta_html.push_str("<table class=\"sd-meta\">\n");
    if !sd_type.is_empty() {
        meta_html.push_str(&format!(
            "<tr><th>Type</th><td>{}</td></tr>\n",
            escape_html(sd_type)
        ));
    }
    if !kind.is_empty() {
        meta_html.push_str(&format!(
            "<tr><th>Kind</th><td>{}</td></tr>\n",
            escape_html(kind)
        ));
    }
    if !base.is_empty() {
        meta_html.push_str(&format!(
            "<tr><th>Base</th><td>{}</td></tr>\n",
            link_url(base)
        ));
    }
    meta_html.push_str("</table>\n");

    // Differential paths
    let diff_paths: Vec<&str> = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.get("path").and_then(|v| v.as_str()))
                .collect()
        })
        .unwrap_or_default();

    // Build snapshot lookup for filling in differential gaps
    let snapshot_elements: std::collections::HashMap<&str, &Value> = sd
        .get("snapshot")
        .and_then(|s| s.get("element"))
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.get("path").and_then(|v| v.as_str()).map(|p| (p, e)))
                .collect()
        })
        .unwrap_or_default();

    // Differential table (with snapshot fallback)
    let differential_html = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array())
        .map(|elements| render_element_table(elements, &diff_paths, &snapshot_elements, config))
        .unwrap_or_default();

    // Snapshot table
    let empty_lookup = std::collections::HashMap::new();
    let snapshot_html = sd
        .get("snapshot")
        .and_then(|s| s.get("element"))
        .and_then(|e| e.as_array())
        .map(|elements| render_element_table(elements, &diff_paths, &empty_lookup, config))
        .unwrap_or_default();

    // Bindings summary
    let bindings_html = generate_bindings_summary(sd, config);

    // Constraints summary
    let constraints_html = generate_constraints_summary(sd, config);

    // Extension context
    let context_html = generate_context_summary(sd, config);

    SdSections {
        meta_html,
        description: escape_html(description),
        differential_html,
        snapshot_html,
        bindings_html,
        constraints_html,
        context_html,
    }
}

/// Generate HTML narrative for a FHIR resource
pub fn generate_narrative(resource: &Value, config: &Config) -> String {
    let resource_type = resource
        .get("resourceType")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");

    match resource_type {
        "StructureDefinition" => generate_structure_definition_narrative(resource, config),
        "ValueSet" => generate_valueset_narrative(resource, config),
        "CodeSystem" => generate_codesystem_narrative(resource, config),
        "SearchParameter" => generate_searchparameter_narrative(resource, config),
        _ => generate_generic_narrative(resource),
    }
}

fn generate_structure_definition_narrative(sd: &Value, config: &Config) -> String {
    let description = sd.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let base = sd
        .get("baseDefinition")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let kind = sd.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let sd_type = sd.get("type").and_then(|v| v.as_str()).unwrap_or("");

    let mut html = String::new();

    // Metadata table
    html.push_str("<table class=\"sd-meta\">\n");
    if !sd_type.is_empty() {
        html.push_str(&format!(
            "<tr><th>Type</th><td>{}</td></tr>\n",
            escape_html(sd_type)
        ));
    }
    if !kind.is_empty() {
        html.push_str(&format!(
            "<tr><th>Kind</th><td>{}</td></tr>\n",
            escape_html(kind)
        ));
    }
    if !base.is_empty() {
        html.push_str(&format!(
            "<tr><th>Base</th><td>{}</td></tr>\n",
            link_url(base)
        ));
    }
    html.push_str("</table>\n");

    if !description.is_empty() {
        html.push_str(&format!("<p>{}</p>\n", escape_html(description)));
    }

    // Use snapshot if available, otherwise fall back to differential
    let (elements, section_title) = if let Some(snap) = sd
        .get("snapshot")
        .and_then(|s| s.get("element"))
        .and_then(|e| e.as_array())
    {
        (snap, "Snapshot")
    } else if let Some(diff) = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array())
    {
        (diff, "Differential")
    } else {
        return html;
    };

    // Also get differential paths to mark which elements are constrained
    let diff_paths: Vec<&str> = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.get("path").and_then(|v| v.as_str()))
                .collect()
        })
        .unwrap_or_default();

    html.push_str(&format!(
        "<h4>{section_title}</h4>\n\
         <table class=\"sd-elements\">\n\
         <thead><tr>\
         <th>{}</th>\
         <th>{}</th>\
         <th>{}</th>\
         <th>{}</th>\
         <th>{}</th>\
         </tr></thead>\n<tbody>\n",
        config.label("th_path"),
        config.label("th_cardinality"),
        config.label("th_type"),
        config.label("th_must_support"),
        config.label("th_description"),
    ));

    for element in elements {
        let path = element.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let min = element
            .get("min")
            .map(|v| v.to_string())
            .unwrap_or_default();
        let max = element.get("max").and_then(|v| v.as_str()).unwrap_or("");
        let cardinality = if min.is_empty() && max.is_empty() {
            String::new()
        } else {
            format!("{}..{}", min, max)
        };

        let type_str = format_type(element);

        let must_support = element
            .get("mustSupport")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let ms_str = if must_support { "Y" } else { "" };

        // Short description or definition
        let short = element.get("short").and_then(|v| v.as_str()).unwrap_or("");
        let definition = element
            .get("definition")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let desc = escape_html(if !short.is_empty() { short } else { definition });

        // Binding info
        let binding = element.get("binding").and_then(|b| {
            let strength = b.get("strength").and_then(|v| v.as_str()).unwrap_or("");
            let vs = b.get("valueSet").and_then(|v| v.as_str()).unwrap_or("");
            if !strength.is_empty() {
                let vs_name = vs.rsplit('/').next().unwrap_or(vs);
                Some(format!(
                    "{} ({})",
                    escape_html(vs_name),
                    escape_html(strength)
                ))
            } else {
                None
            }
        });

        // Depth indentation
        let depth = path.matches('.').count();
        let indent = "&nbsp;&nbsp;".repeat(depth);
        let leaf = path.rsplit('.').next().unwrap_or(path);
        let linked_leaf = link_path(path, leaf);

        // Highlight elements that are constrained in the differential
        let is_constrained = diff_paths.contains(&path);
        let row_class = if is_constrained {
            " class=\"constrained\""
        } else {
            ""
        };

        html.push_str(&format!(
            "<tr{row_class}><td>{indent}{linked_leaf}</td><td>{cardinality}</td><td><code>{type_str}</code></td><td>{ms_str}</td><td>{desc}"
        ));

        if let Some(bind) = &binding {
            html.push_str(&format!("<br/><small>Binding: {bind}</small>"));
        }

        html.push_str("</td></tr>\n");
    }

    html.push_str("</tbody>\n</table>\n");

    html
}

fn generate_valueset_narrative(vs: &Value, config: &Config) -> String {
    let description = vs.get("description").and_then(|v| v.as_str()).unwrap_or("");

    let mut html = String::new();

    if !description.is_empty() {
        html.push_str(&format!("<p>{}</p>\n", escape_html(description)));
    }

    // Show expansion if available
    if let Some(expansion) = vs.get("expansion") {
        let total = expansion.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
        html.push_str(&format!("<h4>Expansion ({total} codes)</h4>\n"));

        if let Some(contains) = expansion.get("contains").and_then(|c| c.as_array()) {
            html.push_str(&format!(
                "<table>\n<thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
                config.label("th_system"),
                config.label("th_code"),
                config.label("th_display")
            ));
            for entry in contains {
                let system = entry.get("system").and_then(|v| v.as_str()).unwrap_or("");
                let code = entry.get("code").and_then(|v| v.as_str()).unwrap_or("");
                let display = entry.get("display").and_then(|v| v.as_str()).unwrap_or("");
                html.push_str(&format!(
                    "<tr><td><small>{}</small></td><td><code>{}</code></td><td>{}</td></tr>\n",
                    link_url(system),
                    escape_html(code),
                    escape_html(display)
                ));
            }
            html.push_str("</tbody>\n</table>\n");
        }
    }

    // Show compose
    if let Some(include) = vs
        .get("compose")
        .and_then(|c| c.get("include"))
        .and_then(|i| i.as_array())
    {
        html.push_str("<h4>Compose</h4>\n");
        for inc in include {
            let system = inc.get("system").and_then(|v| v.as_str()).unwrap_or("");
            html.push_str(&format!("<p>Include from {}</p>\n", link_url(system)));

            if let Some(concepts) = inc.get("concept").and_then(|c| c.as_array()) {
                html.push_str(&format!(
                    "<table>\n<thead><tr><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
                    config.label("th_code"),
                    config.label("th_display")
                ));
                for concept in concepts {
                    let code = concept.get("code").and_then(|v| v.as_str()).unwrap_or("");
                    let display = concept
                        .get("display")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    html.push_str(&format!(
                        "<tr><td><code>{}</code></td><td>{}</td></tr>\n",
                        escape_html(code),
                        escape_html(display)
                    ));
                }
                html.push_str("</tbody>\n</table>\n");
            }

            // Filters
            if let Some(filters) = inc.get("filter").and_then(|f| f.as_array()) {
                for filter in filters {
                    let property = filter
                        .get("property")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let op = filter.get("op").and_then(|v| v.as_str()).unwrap_or("");
                    let value = filter.get("value").and_then(|v| v.as_str()).unwrap_or("");
                    html.push_str(&format!(
                        "<p><small>Filter: {} {} {}</small></p>\n",
                        escape_html(property),
                        escape_html(op),
                        escape_html(value)
                    ));
                }
            }
        }
    }

    html
}

fn generate_codesystem_narrative(cs: &Value, config: &Config) -> String {
    let description = cs.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let content = cs.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let count = cs.get("count").and_then(|v| v.as_u64());

    let mut html = String::new();

    if !description.is_empty() {
        html.push_str(&format!("<p>{}</p>\n", escape_html(description)));
    }

    html.push_str(&format!("<p>Content: {}", escape_html(content)));
    if let Some(c) = count {
        html.push_str(&format!(" ({c} concepts)"));
    }
    html.push_str("</p>\n");

    if let Some(concepts) = cs.get("concept").and_then(|c| c.as_array()) {
        html.push_str(&format!(
            "<table>\n<thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
            config.label("th_code"),
            config.label("th_display"),
            config.label("th_definition")
        ));
        render_concepts(concepts, &mut html, 0);
        html.push_str("</tbody>\n</table>\n");
    }

    html
}

fn render_concepts(concepts: &[Value], html: &mut String, depth: usize) {
    let indent = "&nbsp;&nbsp;".repeat(depth);
    for concept in concepts {
        let code = concept.get("code").and_then(|v| v.as_str()).unwrap_or("");
        let display = concept
            .get("display")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let definition = concept
            .get("definition")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        html.push_str(&format!(
            "<tr><td>{indent}<code>{}</code></td><td>{}</td><td>{}</td></tr>\n",
            escape_html(code),
            escape_html(display),
            escape_html(definition)
        ));
        if let Some(children) = concept.get("concept").and_then(|c| c.as_array()) {
            render_concepts(children, html, depth + 1);
        }
    }
}

/// Render an element table (used for both differential and snapshot)
/// `snapshot_lookup` is used to fill in missing fields in differential elements.
fn render_element_table(
    elements: &[Value],
    diff_paths: &[&str],
    snapshot_lookup: &std::collections::HashMap<&str, &Value>,
    config: &Config,
) -> String {
    let mut html = String::new();

    html.push_str(&format!(
        "<table class=\"sd-elements\">\n\
         <thead><tr>\
         <th>{}</th>\
         <th>{}</th>\
         <th>{}</th>\
         <th>{}</th>\
         <th>{}</th>\
         </tr></thead>\n<tbody>\n",
        config.label("th_path"),
        config.label("th_cardinality"),
        config.label("th_type"),
        config.label("th_must_support"),
        config.label("th_description"),
    ));

    for element in elements {
        let path = element.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let fallback = snapshot_lookup.get(path).copied();

        // Cardinality: use element value, fall back to snapshot
        let min = element
            .get("min")
            .or_else(|| fallback.and_then(|f| f.get("min")))
            .map(|v| v.to_string())
            .unwrap_or_default();
        let max = element
            .get("max")
            .or_else(|| fallback.and_then(|f| f.get("max")))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let cardinality = if min.is_empty() && max.is_empty() {
            String::new()
        } else {
            format!("{}..{}", min, max)
        };

        // Type: use element value, fall back to snapshot
        let type_str = {
            let t = format_type(element);
            if t.is_empty() {
                fallback.map(|f| format_type(f)).unwrap_or_default()
            } else {
                t
            }
        };

        // Must support: use element value, fall back to snapshot
        let must_support = element
            .get("mustSupport")
            .or_else(|| fallback.and_then(|f| f.get("mustSupport")))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let ms_str = if must_support { "Y" } else { "" };

        let short = element.get("short").and_then(|v| v.as_str()).unwrap_or("");
        let definition = element
            .get("definition")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let desc = escape_html(if !short.is_empty() { short } else { definition });

        let binding = element.get("binding").and_then(|b| {
            let strength = b.get("strength").and_then(|v| v.as_str()).unwrap_or("");
            let vs = b.get("valueSet").and_then(|v| v.as_str()).unwrap_or("");
            if !strength.is_empty() {
                let vs_link = if vs.is_empty() {
                    String::new()
                } else {
                    link_url(vs)
                };
                Some((vs_link, escape_html(strength)))
            } else {
                None
            }
        });

        let slice_name = element
            .get("sliceName")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let has_slicing = element.get("slicing").is_some();

        let depth = path.matches('.').count();
        let leaf = path.rsplit('.').next().unwrap_or(path);

        // Generate CSS guide lines for hierarchy visualization
        let step = 1.0_f64; // rem per depth level
        let guides: String = (0..depth)
            .map(|level| {
                let left = 0.375 + level as f64 * step;
                format!("<span class=\"el-guide\" style=\"left:{left:.3}rem\"></span>")
            })
            .collect();
        let connector = if depth > 0 {
            let left = 0.375 + (depth - 1) as f64 * step;
            let width = step * 0.5;
            format!(
                "<span class=\"el-connector\" style=\"left:{left:.3}rem;width:{width:.3}rem\"></span>"
            )
        } else {
            String::new()
        };
        let pad = 0.375 + depth as f64 * step;

        // Build display name with link: "leaf:sliceName" or "leaf S" or just "leaf"
        let linked_leaf = link_path(path, leaf);
        let display_name = if !slice_name.is_empty() {
            format!("{}:{}", linked_leaf, escape_html(slice_name))
        } else if has_slicing {
            format!("{} <small class=\"slice-marker\">S</small>", linked_leaf)
        } else {
            linked_leaf
        };

        let is_constrained = diff_paths.contains(&path);
        let row_class = if is_constrained && slice_name.is_empty() {
            " class=\"constrained\""
        } else if !slice_name.is_empty() {
            " class=\"constrained slice\""
        } else {
            ""
        };

        html.push_str(&format!(
            "<tr{row_class}><td class=\"el-path\" style=\"padding-left:{pad:.3}rem\">{guides}{connector}{display_name}</td><td>{cardinality}</td><td><code>{type_str}</code></td><td>{ms_str}</td><td>{desc}"
        ));

        if let Some((vs_link, strength)) = &binding {
            if vs_link.is_empty() {
                html.push_str(&format!("<br/><small>Binding: {strength}</small>"));
            } else {
                html.push_str(&format!(
                    "<br/><small>Binding: {vs_link} ({strength})</small>"
                ));
            }
        }

        html.push_str("</td></tr>\n");
    }

    html.push_str("</tbody>\n</table>\n");
    html
}

/// Generate a bindings summary table
fn generate_bindings_summary(sd: &Value, config: &Config) -> String {
    // Collect all bindings from differential elements
    let elements = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array());

    let elements = match elements {
        Some(e) => e,
        None => return String::new(),
    };

    let mut rows = Vec::new();
    for element in elements {
        if let Some(binding) = element.get("binding") {
            let path = element.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let strength = binding
                .get("strength")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let vs_url = binding
                .get("valueSet")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !strength.is_empty() {
                let strength_class = match strength {
                    "required" => "binding-required",
                    "extensible" => "binding-extensible",
                    _ => "binding-other",
                };
                rows.push(format!(
                    "<tr><td><code>{}</code></td><td><span class=\"badge {}\">{}</span></td><td>{}</td></tr>\n",
                    escape_html(path),
                    strength_class,
                    escape_html(strength),
                    link_url(vs_url)
                ));
            }
        }
    }

    if rows.is_empty() {
        return String::new();
    }

    let mut html = String::new();
    html.push_str(&format!(
        "<table>\n\
         <thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
        config.label("th_path"),
        config.label("th_strength"),
        config.label("th_valueset"),
    ));
    for row in &rows {
        html.push_str(row);
    }
    html.push_str("</tbody>\n</table>\n");
    html
}

/// Generate a constraints summary table
fn generate_constraints_summary(sd: &Value, config: &Config) -> String {
    let elements = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array());

    let elements = match elements {
        Some(e) => e,
        None => return String::new(),
    };

    let mut rows = Vec::new();
    for element in elements {
        let path = element.get("path").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(constraints) = element.get("constraint").and_then(|c| c.as_array()) {
            for constraint in constraints {
                let key = constraint.get("key").and_then(|v| v.as_str()).unwrap_or("");
                let severity = constraint
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let human = constraint
                    .get("human")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let expression = constraint
                    .get("expression")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");

                let sev_class = if severity == "error" {
                    "badge-error"
                } else {
                    "badge-warning"
                };

                rows.push(format!(
                    "<tr><td><code>{}</code></td><td><code>{}</code></td><td><span class=\"badge {}\">{}</span></td><td>{}</td><td><code>{}</code></td></tr>\n",
                    escape_html(path),
                    escape_html(key),
                    sev_class,
                    escape_html(severity),
                    escape_html(human),
                    escape_html(expression)
                ));
            }
        }
    }

    if rows.is_empty() {
        return String::new();
    }

    let mut html = String::new();
    html.push_str(&format!(
        "<table>\n\
         <thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
        config.label("th_path"),
        config.label("th_key"),
        config.label("th_severity"),
        config.label("th_description"),
        config.label("th_expression"),
    ));
    for row in &rows {
        html.push_str(row);
    }
    html.push_str("</tbody>\n</table>\n");
    html
}

/// Generate a context summary for Extension StructureDefinitions
fn generate_context_summary(sd: &Value, _config: &Config) -> String {
    let contexts = match sd.get("context").and_then(|c| c.as_array()) {
        Some(c) if !c.is_empty() => c,
        _ => return String::new(),
    };

    let mut html = String::new();
    html.push_str("<table>\n<thead><tr><th>Type</th><th>Expression</th></tr></thead>\n<tbody>\n");
    for ctx in contexts {
        let ctx_type = ctx.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let expression = ctx.get("expression").and_then(|v| v.as_str()).unwrap_or("");
        html.push_str(&format!(
            "<tr><td>{}</td><td><code>{}</code></td></tr>\n",
            escape_html(ctx_type),
            escape_html(expression)
        ));
    }
    html.push_str("</tbody>\n</table>\n");
    html
}

fn generate_searchparameter_narrative(sp: &Value, _config: &Config) -> String {
    let description = sp.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let code = sp.get("code").and_then(|v| v.as_str()).unwrap_or("");
    let sp_type = sp.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let expression = sp.get("expression").and_then(|v| v.as_str()).unwrap_or("");
    let bases: Vec<&str> = sp
        .get("base")
        .and_then(|b| b.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();

    let mut html = String::new();

    if !description.is_empty() {
        html.push_str(&format!("<p>{}</p>\n", escape_html(description)));
    }

    html.push_str("<table class=\"sd-meta\">\n");
    if !code.is_empty() {
        html.push_str(&format!(
            "<tr><th>Code</th><td><code>{}</code></td></tr>\n",
            escape_html(code)
        ));
    }
    if !bases.is_empty() {
        let base_links: Vec<String> = bases
            .iter()
            .map(|b| {
                format!(
                    "<a href=\"http://hl7.org/fhir/R4/{}.html\">{}</a>",
                    b.to_lowercase(),
                    b
                )
            })
            .collect();
        html.push_str(&format!(
            "<tr><th>Base</th><td>{}</td></tr>\n",
            base_links.join(", ")
        ));
    }
    if !sp_type.is_empty() {
        html.push_str(&format!(
            "<tr><th>Type</th><td>{}</td></tr>\n",
            escape_html(sp_type)
        ));
    }
    html.push_str("</table>\n");

    if !expression.is_empty() {
        html.push_str(&format!(
            "<h4>Expression</h4>\n<pre><code>{}</code></pre>\n",
            escape_html(expression)
        ));
    }

    html
}

fn generate_generic_narrative(resource: &Value) -> String {
    let resource_type = resource
        .get("resourceType")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let id = resource
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    format!("<h3>{resource_type}/{id}</h3>\n")
}
