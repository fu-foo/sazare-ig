use crate::error::Result;
use crate::ig::IgProject;
use crate::pipeline::narrative;
use std::path::Path;
use tera::{Context, Tera};

/// Insert common context (labels, custom CSS) used by all templates
fn insert_common_context(context: &mut Context, project: &IgProject, custom_css: &Option<String>) {
    context.insert("ig_title", project.title());
    context.insert("ig_name", project.name());

    // Labels as a nested object to avoid naming conflicts with content variables
    let label_keys = [
        "home",
        "built_with",
        "artifacts",
        "introduction",
        "snapshot",
        "differential",
        "bindings",
        "constraints",
        "notes",
        "json",
        "snapshot_hint",
        "differential_hint",
        "profiles",
        "extensions",
        "valuesets",
        "codesystems",
        "searchparameters",
        "examples",
        "other_resources",
        "pages",
        "context",
        "th_name",
        "th_url",
        "th_type",
        "th_path",
        "th_cardinality",
        "th_must_support",
        "th_description",
        "th_code",
        "th_display",
        "th_definition",
        "th_system",
        "th_strength",
        "th_valueset",
        "th_key",
        "th_severity",
        "th_expression",
    ];
    let labels: std::collections::HashMap<&str, &str> = label_keys
        .iter()
        .map(|k| (*k, project.config.label(k)))
        .collect();
    context.insert("labels", &labels);

    // Custom CSS
    if let Some(css) = custom_css {
        context.insert("custom_css", css);
    }
}

/// Render all HTML pages for an IG
pub fn render(project: &IgProject, output_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(output_dir).map_err(crate::error::Error::Io)?;

    let tera = load_templates()?;
    let link_refs = load_link_references_cached(project);
    let custom_css = project.config.load_custom_css(&project.root);

    // Render index page
    render_index(project, &tera, output_dir, &custom_css)?;

    // Render StructureDefinition pages
    for sd in project.resources_of_type("StructureDefinition") {
        render_resource_page(
            project,
            &tera,
            sd,
            "profile.html",
            output_dir,
            &link_refs,
            &custom_css,
        )?;
    }

    // Render ValueSet pages
    for vs in project.resources_of_type("ValueSet") {
        render_resource_page(
            project,
            &tera,
            vs,
            "valueset.html",
            output_dir,
            &link_refs,
            &custom_css,
        )?;
    }

    // Render CodeSystem pages
    for cs in project.resources_of_type("CodeSystem") {
        render_resource_page(
            project,
            &tera,
            cs,
            "codesystem.html",
            output_dir,
            &link_refs,
            &custom_css,
        )?;
    }

    // Render all other resource types with generic template
    let specialized_types = ["StructureDefinition", "ValueSet", "CodeSystem"];
    for (resource_type, resources) in &project.resources {
        if specialized_types.contains(&resource_type.as_str()) {
            continue;
        }
        for resource in resources {
            render_resource_page(
                project,
                &tera,
                resource,
                "resource.html",
                output_dir,
                &link_refs,
                &custom_css,
            )?;
        }
    }

    // Render example resource pages
    for example in &project.examples {
        render_resource_page(
            project,
            &tera,
            example,
            "resource.html",
            output_dir,
            &link_refs,
            &custom_css,
        )?;
    }

    // Render markdown pages
    for page in &project.pages {
        render_markdown_page(project, &tera, page, output_dir, &custom_css)?;
    }

    tracing::info!("Rendered HTML to {:?}", output_dir);
    Ok(())
}

fn load_templates() -> Result<Tera> {
    let mut tera = Tera::default();

    tera.add_raw_templates(vec![
        ("base.html", include_str!("../../templates/base.html")),
        ("index.html", include_str!("../../templates/index.html")),
        ("profile.html", include_str!("../../templates/profile.html")),
        (
            "valueset.html",
            include_str!("../../templates/valueset.html"),
        ),
        (
            "codesystem.html",
            include_str!("../../templates/codesystem.html"),
        ),
        ("page.html", include_str!("../../templates/page.html")),
        (
            "resource.html",
            include_str!("../../templates/resource.html"),
        ),
    ])?;

    Ok(tera)
}

fn render_index(
    project: &IgProject,
    tera: &Tera,
    output_dir: &Path,
    custom_css: &Option<String>,
) -> Result<()> {
    let mut context = Context::new();
    insert_common_context(&mut context, project, custom_css);
    context.insert("ig_version", project.version());
    context.insert("ig_url", project.url());

    // Collect resource summaries for index — split SDs into profiles vs extensions
    let mut profiles: Vec<serde_json::Value> = Vec::new();
    let mut extensions: Vec<serde_json::Value> = Vec::new();
    for sd in project.resources_of_type("StructureDefinition") {
        let is_extension = sd.get("type").and_then(|v| v.as_str()) == Some("Extension");
        if is_extension {
            extensions.push(resource_summary(sd));
        } else {
            profiles.push(resource_summary(sd));
        }
    }

    let valuesets: Vec<_> = project
        .resources_of_type("ValueSet")
        .iter()
        .map(|r| resource_summary(r))
        .collect();
    let codesystems: Vec<_> = project
        .resources_of_type("CodeSystem")
        .iter()
        .map(|r| resource_summary(r))
        .collect();

    // SearchParameter summaries with extra fields
    let searchparameters: Vec<serde_json::Value> = project
        .resources_of_type("SearchParameter")
        .iter()
        .map(|sp| {
            let id = sp.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
            let base: Vec<&str> = sp
                .get("base")
                .and_then(|b| b.as_array())
                .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            serde_json::json!({
                "id": id,
                "name": sp.get("name").and_then(|v| v.as_str()).unwrap_or(id),
                "title": sp.get("title").and_then(|v| v.as_str())
                    .or_else(|| sp.get("name").and_then(|v| v.as_str()))
                    .unwrap_or(id),
                "url": sp.get("url").and_then(|v| v.as_str()).unwrap_or(""),
                "filename": format!("SearchParameter-{}.html", id),
                "base": base.join(", "),
                "sp_type": sp.get("type").and_then(|v| v.as_str()).unwrap_or(""),
                "code": sp.get("code").and_then(|v| v.as_str()).unwrap_or(""),
            })
        })
        .collect();

    // Example summaries
    let examples: Vec<serde_json::Value> = project
        .examples
        .iter()
        .map(|ex| {
            let rt = ex
                .get("resourceType")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown");
            let id = ex.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
            serde_json::json!({
                "resource_type": rt,
                "id": id,
                "title": ex.get("title").and_then(|v| v.as_str())
                    .or_else(|| ex.get("name").and_then(|v| v.as_str()))
                    .unwrap_or(id),
                "filename": format!("{}-{}.html", rt, id),
            })
        })
        .collect();

    let pages: Vec<_> = project
        .pages
        .iter()
        .map(|p| {
            serde_json::json!({
                "filename": p.filename,
                "title": p.title,
            })
        })
        .collect();

    // Collect other resource types (exclude specialized ones)
    let specialized_types = [
        "StructureDefinition",
        "ValueSet",
        "CodeSystem",
        "SearchParameter",
    ];
    let mut other_resources: Vec<serde_json::Value> = Vec::new();
    for (resource_type, resources) in &project.resources {
        if specialized_types.contains(&resource_type.as_str()) {
            continue;
        }
        for r in resources {
            let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
            other_resources.push(serde_json::json!({
                "resource_type": resource_type,
                "id": id,
                "name": r.get("name").and_then(|v| v.as_str()).unwrap_or(id),
                "title": r.get("title").and_then(|v| v.as_str()).unwrap_or(id),
                "filename": format!("{}-{}.html", resource_type, id),
            }));
        }
    }

    context.insert("profiles", &profiles);
    context.insert("extensions", &extensions);
    context.insert("valuesets", &valuesets);
    context.insert("codesystems", &codesystems);
    context.insert("searchparameters", &searchparameters);
    context.insert("examples", &examples);
    context.insert("other_resources", &other_resources);
    context.insert("pages", &pages);

    let html = tera.render("index.html", &context)?;
    // Use "artifacts.html" to avoid overwriting markdown index.md → index.html
    std::fs::write(output_dir.join("artifacts.html"), html)?;

    Ok(())
}

fn render_resource_page(
    project: &IgProject,
    tera: &Tera,
    resource: &serde_json::Value,
    template_name: &str,
    output_dir: &Path,
    link_refs: &str,
    custom_css: &Option<String>,
) -> Result<()> {
    let resource_type = resource
        .get("resourceType")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let id = resource
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    let mut context = Context::new();
    insert_common_context(&mut context, project, custom_css);
    context.insert("resource_type", resource_type);
    context.insert("id", id);
    context.insert(
        "name",
        resource.get("name").and_then(|v| v.as_str()).unwrap_or(id),
    );
    context.insert(
        "title",
        resource.get("title").and_then(|v| v.as_str()).unwrap_or(id),
    );
    context.insert(
        "status",
        resource
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown"),
    );
    context.insert(
        "url",
        resource.get("url").and_then(|v| v.as_str()).unwrap_or(""),
    );
    context.insert(
        "description",
        resource
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );
    context.insert(
        "narrative",
        &narrative::generate_narrative(resource, &project.config),
    );
    context.insert(
        "json_content",
        &serde_json::to_string_pretty(resource).unwrap_or_default(),
    );

    // For StructureDefinitions, generate sectioned content
    if resource_type == "StructureDefinition" {
        let sections = narrative::generate_sd_sections(resource, &project.config);
        context.insert("sd_meta", &sections.meta_html);
        context.insert("sd_description", &sections.description);
        context.insert("sd_differential", &sections.differential_html);
        context.insert("sd_snapshot", &sections.snapshot_html);
        context.insert("sd_bindings", &sections.bindings_html);
        context.insert("sd_constraints", &sections.constraints_html);
        context.insert("sd_context", &sections.context_html);

        // Find examples that reference this profile via meta.profile
        let sd_url = resource.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if !sd_url.is_empty() {
            let sd_examples: Vec<serde_json::Value> = project
                .examples
                .iter()
                .filter(|ex| {
                    ex.get("meta")
                        .and_then(|m| m.get("profile"))
                        .and_then(|p| p.as_array())
                        .map(|arr| arr.iter().any(|v| v.as_str() == Some(sd_url)))
                        .unwrap_or(false)
                })
                .map(|ex| {
                    let rt = ex
                        .get("resourceType")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown");
                    let ex_id = ex.get("id").and_then(|v| v.as_str()).unwrap_or("unknown");
                    serde_json::json!({
                        "resource_type": rt,
                        "title": ex.get("title").and_then(|v| v.as_str())
                            .or_else(|| ex.get("name").and_then(|v| v.as_str()))
                            .unwrap_or(ex_id),
                        "filename": format!("{}-{}.html", rt, ex_id),
                    })
                })
                .collect();
            context.insert("sd_examples", &sd_examples);
        }
    }

    // Render intro/notes markdown if available
    let key = format!("{}-{}", resource_type, id);
    let (intro_html, notes_html) = if let Some(intro_notes) = project.intro_notes.get(&key) {
        let intro = intro_notes
            .intro
            .as_ref()
            .map(|md| render_md_with_links(md, link_refs))
            .unwrap_or_default();
        let notes = intro_notes
            .notes
            .as_ref()
            .map(|md| render_md_with_links(md, link_refs))
            .unwrap_or_default();
        (intro, notes)
    } else {
        (String::new(), String::new())
    };
    context.insert("intro", &intro_html);
    context.insert("notes", &notes_html);

    let html = tera.render(template_name, &context)?;
    let filename = format!("{}-{}.html", resource_type, id);
    std::fs::write(output_dir.join(&filename), html)?;

    tracing::debug!("Rendered {}", filename);
    Ok(())
}

fn render_markdown_page(
    project: &IgProject,
    tera: &Tera,
    page: &crate::ig::PageContent,
    output_dir: &Path,
    custom_css: &Option<String>,
) -> Result<()> {
    use pulldown_cmark::{Options, Parser, html};

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(&page.content, options);
    let mut html_content = String::new();
    html::push_html(&mut html_content, parser);

    let mut context = Context::new();
    insert_common_context(&mut context, project, custom_css);
    context.insert("title", &page.title);
    context.insert("content", &html_content);

    let html = tera.render("page.html", &context)?;
    let filename = format!("{}.html", page.filename);
    std::fs::write(output_dir.join(&filename), html)?;

    tracing::debug!("Rendered page {}", filename);
    Ok(())
}

fn render_md_with_links(md: &str, link_refs: &str) -> String {
    use pulldown_cmark::{Options, Parser, html};

    let mut full_md = md.to_string();
    if !link_refs.is_empty() {
        full_md.push_str("\n\n");
        full_md.push_str(link_refs);
    }

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(&full_md, options);
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);
    html_out
}

fn load_link_references_cached(project: &IgProject) -> String {
    // Re-load link references (they're already loaded in ig.rs but not stored as a field)
    // For simplicity, re-derive from the root path
    let includes_dir = project.root.join("input").join("includes");
    let mut references = String::new();
    if !includes_dir.exists() {
        return references;
    }
    if let Ok(entries) = std::fs::read_dir(&includes_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("md") {
                if let Ok(content) = std::fs::read_to_string(&path) {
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
    references
}

fn resource_summary(resource: &serde_json::Value) -> serde_json::Value {
    let resource_type = resource
        .get("resourceType")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let id = resource
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    serde_json::json!({
        "id": id,
        "name": resource.get("name").and_then(|v| v.as_str()).unwrap_or(id),
        "title": resource.get("title").and_then(|v| v.as_str()).unwrap_or(id),
        "url": resource.get("url").and_then(|v| v.as_str()).unwrap_or(""),
        "filename": format!("{}-{}.html", resource_type, id),
    })
}
