//! The version `rehearse --version` prints: the crate's, and while Rehearse is young the
//! commit it was built from, so two builds of 0.0.1 can be told apart: `0.0.1 (439d8cc)`.

use std::path::Path;
use std::process::Command;

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|c| !c.is_empty());
    let shown = match commit {
        Some(c) => format!("{version} ({c})"),
        // Built outside a git checkout (a source archive): the version alone.
        None => version.to_string(),
    };
    println!("cargo:rustc-env=REHEARSE_VERSION={shown}");
    // Built again when the checkout moves to another commit.
    let git = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git");
    if git.is_dir() {
        println!("cargo:rerun-if-changed={}", git.join("HEAD").display());
        if let Ok(head) = std::fs::read_to_string(git.join("HEAD")) {
            if let Some(r) = head.trim().strip_prefix("ref: ") {
                println!("cargo:rerun-if-changed={}", git.join(r).display());
            }
        }
        println!("cargo:rerun-if-changed={}", git.join("packed-refs").display());
    }
}
