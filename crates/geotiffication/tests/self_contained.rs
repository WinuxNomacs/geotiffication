//! The program works on its own, whatever other GIS software has left on the machine.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const CONVERTED: &str = "(500000.0000, 4982950.4002)";

fn run(folder: &Path, proj_data: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_geotiffication"));
    command
        .current_dir(folder)
        .env_remove("PROJ_DATA")
        .env_remove("PROJ_LIB");
    if let Some(path) = proj_data {
        command.env("PROJ_DATA", path).env("PROJ_LIB", path);
    }
    command.output().unwrap()
}

fn assert_converts(output: &Output) {
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && text.contains(CONVERTED),
        "stdout: {text}\nstderr: {errors}"
    );
    assert_eq!(errors, "");
}

#[test]
fn a_broken_proj_database_named_by_the_environment_is_ignored() {
    let folder = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("proj.db"), "not a database").unwrap();
    assert_converts(&run(elsewhere.path(), Some(folder.path())));
}

#[test]
fn a_broken_proj_database_in_the_current_folder_is_ignored() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("proj.db"), "not a database").unwrap();
    assert_converts(&run(folder.path(), None));
}
