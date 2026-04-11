use crate::error::Result;
use crate::ig::IgProject;
use crate::pipeline;
use std::path::Path;

/// Run the full IG build pipeline
pub fn build(project_dir: &Path) -> Result<()> {
    tracing::info!("Building IG from {:?}", project_dir);

    // Step 1: Load the IG project
    let mut project = IgProject::load(project_dir)?;

    tracing::info!(
        "IG: {} v{} ({})",
        project.name(),
        project.version(),
        project.title()
    );

    let output_dir = project_dir.join("output");

    // Step 2: Resolve package dependencies
    let packages = match pipeline::resolve::resolve_all(&project) {
        Ok(pkgs) => pkgs,
        Err(e) => {
            tracing::warn!("Package resolution failed (continuing without): {}", e);
            Vec::new()
        }
    };

    // Step 3: Generate snapshots
    if let Err(e) = pipeline::snapshot::generate_all_snapshots(&mut project, &packages) {
        tracing::warn!("Snapshot generation failed (continuing without): {}", e);
    }

    // Step 4: Terminology expansion
    let mut terminology = pipeline::terminology::TerminologyService::new();
    terminology.load_from_project(&project);
    terminology.load_from_packages(&packages);
    if let Err(e) = terminology.expand_all(&mut project) {
        tracing::warn!("Terminology expansion failed (continuing without): {}", e);
    }

    // Step 5: Validate (with terminology for binding checks)
    let issues = pipeline::validate::validate(&project, Some(&terminology));
    for issue in &issues {
        match issue.severity {
            pipeline::validate::Severity::Error => tracing::error!("{}", issue),
            pipeline::validate::Severity::Warning => tracing::warn!("{}", issue),
            pipeline::validate::Severity::Info => tracing::info!("{}", issue),
        }
    }

    let error_count = issues
        .iter()
        .filter(|i| i.severity == pipeline::validate::Severity::Error)
        .count();
    if error_count > 0 {
        tracing::warn!("{} validation errors found (continuing build)", error_count);
    }

    // Step 6: Render HTML pages
    pipeline::render::render(&project, &output_dir)?;

    // Step 7: Create package
    pipeline::package::package(&project, &output_dir)?;

    // Step 8: Generate TypeScript/Zod schemas
    if let Err(e) = pipeline::codegen::codegen(&project, &output_dir) {
        tracing::warn!("Codegen failed (continuing): {}", e);
    }

    tracing::info!("Build complete. Output: {:?}", output_dir);
    Ok(())
}
