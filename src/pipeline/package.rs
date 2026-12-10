use crate::error::Result;
use crate::ig::IgProject;
use flate2::Compression;
use flate2::write::GzEncoder;
use std::path::Path;

/// Create a FHIR npm package (.tgz) from the IG project
pub fn package(project: &IgProject, output_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(output_dir)?;

    let package_name = project.name().replace(' ', "-").to_lowercase();
    let version = project.version();
    let tgz_path = output_dir.join(format!("{}-{}.tgz", package_name, version));

    let file = std::fs::File::create(&tgz_path)?;
    let enc = GzEncoder::new(file, Compression::default());
    let mut tar = tar::Builder::new(enc);

    // Generate package.json
    let package_json = serde_json::json!({
        "name": package_name,
        "version": version,
        "type": "fhir.ig",
        "title": project.title(),
        "canonical": project.url(),
        "fhirVersions": ["4.0.1"],
        "dependencies": {}
    });
    let package_json_str = serde_json::to_string_pretty(&package_json)?;
    add_to_tar(
        &mut tar,
        "package/package.json",
        package_json_str.as_bytes(),
    )?;

    // Generate .index.json and add all resources
    let mut index_entries = Vec::new();

    let resource_types = [
        "StructureDefinition",
        "ValueSet",
        "CodeSystem",
        "CapabilityStatement",
    ];

    for resource_type in &resource_types {
        for resource in project.resources_of_type(resource_type) {
            let id = resource
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            let filename = format!("{}-{}.json", resource_type, id);
            let resource_json = serde_json::to_string_pretty(resource)?;

            add_to_tar(
                &mut tar,
                &format!("package/{}", filename),
                resource_json.as_bytes(),
            )?;

            index_entries.push(serde_json::json!({
                "filename": filename,
                "resourceType": resource_type,
                "id": id,
                "url": resource.get("url").and_then(|v| v.as_str()).unwrap_or(""),
                "version": resource.get("version").and_then(|v| v.as_str()).unwrap_or(""),
                "name": resource.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            }));
        }
    }

    // Add ImplementationGuide resource
    if let Some(ig) = &project.ig_resource {
        let ig_id = ig.get("id").and_then(|v| v.as_str()).unwrap_or("ig");
        let filename = format!("ImplementationGuide-{}.json", ig_id);
        let ig_json = serde_json::to_string_pretty(ig)?;
        add_to_tar(
            &mut tar,
            &format!("package/{}", filename),
            ig_json.as_bytes(),
        )?;

        index_entries.push(serde_json::json!({
            "filename": filename,
            "resourceType": "ImplementationGuide",
            "id": ig_id,
            "url": ig.get("url").and_then(|v| v.as_str()).unwrap_or(""),
            "version": ig.get("version").and_then(|v| v.as_str()).unwrap_or(""),
            "name": ig.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        }));
    }

    // Write .index.json
    let index_json = serde_json::json!({
        "index-version": 1,
        "files": index_entries,
    });
    let index_str = serde_json::to_string_pretty(&index_json)?;
    add_to_tar(&mut tar, "package/.index.json", index_str.as_bytes())?;

    tar.into_inner()?.finish()?;

    tracing::info!("Created package: {:?}", tgz_path);
    Ok(())
}

fn add_to_tar<W: std::io::Write>(tar: &mut tar::Builder<W>, path: &str, data: &[u8]) -> Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, path, data)?;
    Ok(())
}
