use crate::error::{Error, Result};
use crate::pipeline::resolve::ResolvedPackage;
use serde_json::Value;

/// Merge fields from a differential element into a snapshot element
fn merge_element(snapshot: &mut Value, differential: &Value) {
    let snap_obj = match snapshot.as_object_mut() {
        Some(obj) => obj,
        None => return,
    };
    let diff_obj = match differential.as_object() {
        Some(obj) => obj,
        None => return,
    };

    // Fields that can be overridden from differential
    let override_fields = [
        "min",
        "max",
        "short",
        "definition",
        "comment",
        "requirements",
        "mustSupport",
        "isModifier",
        "isSummary",
        "binding",
        "type",
        "example",
        "minValue",
        "maxValue",
        "maxLength",
        "constraint",
        "slicing",
        "sliceName",
    ];

    for field in &override_fields {
        if let Some(value) = diff_obj.get(*field) {
            snap_obj.insert(field.to_string(), value.clone());
        }
    }

    // Handle polymorphic fixed[x] and pattern[x] fields (e.g. fixedCode,
    // fixedUri, patternCodeableConcept, patternCode, etc.)
    for (key, value) in diff_obj {
        if key.starts_with("fixed") || key.starts_with("pattern") {
            snap_obj.insert(key.clone(), value.clone());
        }
    }
}

/// Generate snapshots for all StructureDefinitions in the project.
/// Handles IG-internal inheritance chains by processing in dependency order.
pub fn generate_all_snapshots(
    project: &mut crate::ig::IgProject,
    packages: &[ResolvedPackage],
) -> Result<()> {
    let sds = project
        .resources
        .get("StructureDefinition")
        .cloned()
        .unwrap_or_default();

    // Build a URL -> index map for IG-internal lookup
    let url_map: std::collections::HashMap<String, usize> = sds
        .iter()
        .enumerate()
        .filter_map(|(i, sd)| {
            sd.get("url")
                .and_then(|v| v.as_str())
                .map(|url| (url.to_string(), i))
        })
        .collect();

    // Topological sort: process base profiles before derived ones
    let order = topological_sort(&sds, &url_map);

    // Process in dependency order, accumulating snapshots so derived profiles
    // can find their IG-internal base
    let mut processed: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    let mut result_sds = sds.clone();

    for idx in &order {
        let sd = &sds[*idx];
        let url = sd
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // Try to generate snapshot, looking in both packages and already-processed IG resources
        match generate_snapshot_with_local(sd, packages, &processed) {
            Ok(with_snapshot) => {
                processed.insert(url, with_snapshot.clone());
                result_sds[*idx] = with_snapshot;
            }
            Err(e) => {
                let name = sd.get("name").and_then(|v| v.as_str()).unwrap_or("unknown");
                tracing::warn!("Failed to generate snapshot for {}: {}", name, e);
                // Keep the original (no snapshot)
            }
        }
    }

    project
        .resources
        .insert("StructureDefinition".to_string(), result_sds);

    tracing::info!("Snapshot generation complete");
    Ok(())
}

/// Generate snapshot with lookup into both packages and locally processed SDs
fn generate_snapshot_with_local(
    sd: &Value,
    packages: &[ResolvedPackage],
    local_sds: &std::collections::HashMap<String, Value>,
) -> Result<Value> {
    let mut sd = sd.clone();

    let base_url = sd
        .get("baseDefinition")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::Build("StructureDefinition has no baseDefinition".to_string()))?;

    // First look in already-processed local SDs, then in packages
    let base_sd = local_sds
        .get(base_url)
        .cloned()
        .or_else(|| {
            crate::pipeline::resolve::find_base_definition(packages, base_url)
                .ok()
                .flatten()
        })
        .ok_or_else(|| Error::Build(format!("Base StructureDefinition not found: {}", base_url)))?;

    let base_elements = base_sd
        .get("snapshot")
        .and_then(|s| s.get("element"))
        .and_then(|e| e.as_array())
        .ok_or_else(|| Error::Build(format!("Base {} has no snapshot", base_url)))?
        .clone();

    let diff_elements = sd
        .get("differential")
        .and_then(|d| d.get("element"))
        .and_then(|e| e.as_array())
        .cloned()
        .unwrap_or_default();

    let mut snapshot_elements = base_elements;

    // Rewrite paths if needed
    let sd_type = sd.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if !sd_type.is_empty() {
        let needs_rewrite = snapshot_elements
            .first()
            .and_then(|root| root.get("path").and_then(|v| v.as_str()))
            .and_then(|path| {
                let base_type = path.split('.').next().unwrap_or(path);
                if base_type != sd_type {
                    Some(base_type.to_string())
                } else {
                    None
                }
            });

        if let Some(base_type) = needs_rewrite {
            for elem in &mut snapshot_elements {
                if let Some(path_val) = elem.get("path").and_then(|v| v.as_str()) {
                    let new_path = path_val.replacen(&base_type, sd_type, 1);
                    elem.as_object_mut()
                        .unwrap()
                        .insert("path".to_string(), Value::String(new_path));
                }
                if let Some(id_val) = elem.get("id").and_then(|v| v.as_str()) {
                    let new_id = id_val.replacen(&base_type, sd_type, 1);
                    elem.as_object_mut()
                        .unwrap()
                        .insert("id".to_string(), Value::String(new_id));
                }
            }
        }
    }

    // Apply differential: merge existing elements and insert new ones
    for diff_elem in &diff_elements {
        let diff_path = diff_elem.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let diff_id = diff_elem.get("id").and_then(|v| v.as_str()).unwrap_or("");

        // Slice definitions (ID contains ':') are always inserted as new elements,
        // never merged into the base slicing element.
        let is_slice = diff_id.contains(':');

        if !is_slice {
            if let Some(snapshot_elem) = snapshot_elements
                .iter_mut()
                .find(|e| e.get("path").and_then(|v| v.as_str()) == Some(diff_path))
            {
                merge_element(snapshot_elem, diff_elem);
                continue;
            }
        }

        // New element or slice definition — insert into snapshot
        let mut new_elem = diff_elem.clone();
        if !is_slice {
            expand_from_datatype(&mut new_elem, diff_path, &snapshot_elements, packages);
        }

        // Insert after parent and its existing children/slices
        let parent_path = if is_slice {
            // For slices, insert after the base element and existing slices with the same path
            diff_path
        } else {
            diff_path.rsplit_once('.').map(|(p, _)| p).unwrap_or("")
        };

        let insert_pos = if is_slice {
            // Insert after last element with same path (base + earlier slices)
            snapshot_elements
                .iter()
                .rposition(|e| e.get("path").and_then(|v| v.as_str()) == Some(diff_path))
                .map(|i| i + 1)
                .unwrap_or(snapshot_elements.len())
        } else {
            let prefix = format!("{}.", parent_path);
            snapshot_elements
                .iter()
                .rposition(|e| {
                    e.get("path")
                        .and_then(|v| v.as_str())
                        .map(|p| p == parent_path || p.starts_with(&prefix))
                        .unwrap_or(false)
                })
                .map(|i| i + 1)
                .unwrap_or(snapshot_elements.len())
        };

        snapshot_elements.insert(insert_pos, new_elem);
    }

    sd.as_object_mut().unwrap().insert(
        "snapshot".to_string(),
        serde_json::json!({ "element": snapshot_elements }),
    );

    Ok(sd)
}

/// Fill in missing base info (min, max, type) for a new snapshot element by
/// looking up the corresponding element in the parent's datatype definition.
/// e.g. for `Patient.telecom.system`, find `ContactPoint.system` from the FHIR package.
fn expand_from_datatype(
    elem: &mut Value,
    path: &str,
    snapshot_elements: &[Value],
    packages: &[ResolvedPackage],
) {
    // Find the parent path and child name
    let (parent_path, child_name) = match path.rsplit_once('.') {
        Some(pair) => pair,
        None => return,
    };

    // Find the parent element in the snapshot to get its type
    let parent_type = snapshot_elements
        .iter()
        .find(|e| e.get("path").and_then(|v| v.as_str()) == Some(parent_path))
        .and_then(|e| e.get("type"))
        .and_then(|t| t.as_array())
        .and_then(|arr| arr.first())
        .and_then(|t| t.get("code"))
        .and_then(|v| v.as_str());

    let type_code = match parent_type {
        Some(tc) => tc,
        None => return,
    };

    // Look up the datatype's StructureDefinition in packages
    let type_url = format!("http://hl7.org/fhir/StructureDefinition/{}", type_code);
    let type_sd = crate::pipeline::resolve::find_base_definition(packages, &type_url)
        .ok()
        .flatten();

    let type_sd = match type_sd {
        Some(sd) => sd,
        None => return,
    };

    // Find the matching element in the datatype's snapshot (e.g. ContactPoint.system)
    let datatype_path = format!("{}.{}", type_code, child_name);
    let base_elem = type_sd
        .get("snapshot")
        .and_then(|s| s.get("element"))
        .and_then(|e| e.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|e| e.get("path").and_then(|v| v.as_str()) == Some(datatype_path.as_str()))
        });

    if let Some(base) = base_elem {
        let obj = match elem.as_object_mut() {
            Some(obj) => obj,
            None => return,
        };
        // Fill in missing base fields
        let base_fields = ["min", "max", "type", "short", "definition"];
        if let Some(base_obj) = base.as_object() {
            for field in &base_fields {
                if !obj.contains_key(*field) {
                    if let Some(val) = base_obj.get(*field) {
                        obj.insert(field.to_string(), val.clone());
                    }
                }
            }
        }
    }
}

/// Topological sort of StructureDefinitions by base dependency
fn topological_sort(
    sds: &[Value],
    url_map: &std::collections::HashMap<String, usize>,
) -> Vec<usize> {
    let n = sds.len();
    let mut visited = vec![false; n];
    let mut order = Vec::with_capacity(n);

    fn visit(
        idx: usize,
        sds: &[Value],
        url_map: &std::collections::HashMap<String, usize>,
        visited: &mut Vec<bool>,
        order: &mut Vec<usize>,
    ) {
        if visited[idx] {
            return;
        }
        visited[idx] = true;

        // Visit base first if it's in the IG
        if let Some(base_url) = sds[idx].get("baseDefinition").and_then(|v| v.as_str()) {
            if let Some(&base_idx) = url_map.get(base_url) {
                visit(base_idx, sds, url_map, visited, order);
            }
        }

        order.push(idx);
    }

    for i in 0..n {
        visit(i, sds, url_map, &mut visited, &mut order);
    }

    order
}
