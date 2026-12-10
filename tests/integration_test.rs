use std::process::Command;

#[test]
fn build_minimal_ig() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/minimal-ig");

    // Create a temp copy so we don't mutate the fixture
    let tmp = tempfile::tempdir().expect("failed to create tempdir");
    let work_dir = tmp.path().join("minimal-ig");
    copy_dir_recursive(&fixture, &work_dir);

    // Remove pre-existing output so we can verify it gets created
    let output_dir = work_dir.join("output");
    if output_dir.exists() {
        std::fs::remove_dir_all(&output_dir).unwrap();
    }

    let bin = env!("CARGO_BIN_EXE_sazare-ig");
    let output = Command::new(bin)
        .arg("build")
        .arg(&work_dir)
        .output()
        .expect("failed to run sazare-ig");

    assert!(
        output.status.success(),
        "sazare-ig build exited with {}",
        output.status
    );
    assert!(output_dir.exists(), "output/ directory was not created");
    assert!(
        output_dir.join("index.html").exists(),
        "index.html not found in output"
    );

    // Check that validation found errors for the bad example patient
    // (missing required name and birthDate from MyPatient profile)
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let all_output = format!("{}{}", stdout, stderr);
    assert!(
        all_output.contains("Required element") && all_output.contains("name"),
        "Expected validation error for missing 'name' in bad example patient.\nstdout:\n{}\nstderr:\n{}",
        stdout,
        stderr
    );
    assert!(
        all_output.contains("Required element") && all_output.contains("birthDate"),
        "Expected validation error for missing 'birthDate' in bad example patient.\nstdout:\n{}\nstderr:\n{}",
        stdout,
        stderr
    );
}

fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let dest_path = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_recursive(&entry.path(), &dest_path);
        } else {
            std::fs::copy(entry.path(), &dest_path).unwrap();
        }
    }
}
