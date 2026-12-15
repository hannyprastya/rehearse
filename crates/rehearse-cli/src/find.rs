//! Which flow files a command means.

use std::path::{Path, PathBuf};

use regex::Regex;
use rehearse_flow::Workspace;

/// Folders never looked in for flows.
pub const SKIP: &[&str] = &[".git", "target", "node_modules", "build", ".dart_tool", "rehearse-results"];

fn is_flow_file(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "yaml" || e == "yml")
        && !p.file_name().is_some_and(|n| is_workspace_name(&n.to_string_lossy()))
}

/// Whether a file is named as the workspace's is, or as one of its environments': `rehearse.yaml`, `rehearse.stg.yaml`.
pub fn is_workspace_name(name: &str) -> bool {
    name == Workspace::FILE
        || name
            .strip_prefix("rehearse.")
            .and_then(|r| r.strip_suffix(".yaml").or_else(|| r.strip_suffix(".yml")))
            .is_some_and(|env| !env.is_empty() && !env.contains('.'))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if p.file_name().is_some_and(|n| SKIP.iter().any(|s| n == *s)) {
                continue;
            }
            walk(&p, out)?;
        } else if is_flow_file(&p) {
            out.push(p);
        }
    }
    Ok(())
}

/// A glob as a regular expression over `/`-separated relative paths:
/// `**/` is any folders, `*` anything within a name, `?` one character.
pub fn glob_regex(pattern: &str) -> Result<Regex, String> {
    let mut r = String::from("^");
    let mut rest = pattern.replace('\\', "/");
    while !rest.is_empty() {
        if let Some(r2) = rest.strip_prefix("**/") {
            r.push_str("(?:.*/)?");
            rest = r2.to_string();
        } else if let Some(r2) = rest.strip_prefix("**") {
            r.push_str(".*");
            rest = r2.to_string();
        } else {
            let c = rest.remove(0);
            match c {
                '*' => r.push_str("[^/]*"),
                '?' => r.push_str("[^/]"),
                c => r.push_str(&regex::escape(&c.to_string())),
            }
        }
    }
    r.push('$');
    Regex::new(&r).map_err(|e| format!("`{pattern}`: {e}"))
}

/// A pattern of the workspace's `flows` (or a plan's) as a glob: a folder that is there means
/// every flow under it.
fn pattern(p: &str, base: &Path) -> Result<Regex, String> {
    let plain = p.trim_end_matches('/');
    if !plain.is_empty() && !plain.contains(['*', '?']) && base.join(plain).is_dir() {
        return glob_regex(&format!("{plain}/**"));
    }
    glob_regex(p)
}

/// The flow files: those given (folders walked), else the workspace's `flows`.
pub fn flow_files(given: &[PathBuf], ws: &Workspace, base: &Path) -> Result<Vec<PathBuf>, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if given.is_empty() {
        let patterns: Vec<Regex> = ws.flows.iter().map(|p| pattern(p, base)).collect::<Result<_, _>>()?;
        let mut all = Vec::new();
        walk(base, &mut all).map_err(|e| format!("{}: {e}", base.display()))?;
        for p in all {
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if patterns.iter().any(|r| r.is_match(&rel)) {
                out.push(p);
            }
        }
        if out.is_empty() {
            return Err(format!("no flows match {} in {}", ws.flows.join(", "), base.display()));
        }
        return Ok(out);
    }
    for g in given {
        let p = if g.is_absolute() { g.clone() } else { cwd.join(g) };
        if p.is_dir() {
            walk(&p, &mut out).map_err(|e| format!("{}: {e}", p.display()))?;
        } else if p.is_file() {
            out.push(p);
        } else {
            return Err(format!("{}: no such file or folder", g.display()));
        }
    }
    if out.is_empty() {
        return Err("no flow files there".into());
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        let r = glob_regex("flows/**/*.yaml").unwrap();
        assert!(r.is_match("flows/a.yaml"));
        assert!(r.is_match("flows/x/y/a.yaml"));
        assert!(!r.is_match("other/a.yaml"));
        assert!(!r.is_match("flows/a.yml"));
        let r = glob_regex("*.yaml").unwrap();
        assert!(r.is_match("a.yaml"));
        assert!(!r.is_match("x/a.yaml"));
    }

    #[test]
    fn a_folder_in_flows_means_every_flow_under_it() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["flows/login/a.yaml", "flows/login/deep/b.yaml", "flows/login.yaml", "flows/other/c.yaml"] {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let names = |flows: &[&str]| {
            let ws = Workspace { flows: flows.iter().map(|f| (*f).to_string()).collect(), ..Workspace::default() };
            let found = flow_files(&[], &ws, dir.path()).unwrap();
            found
                .iter()
                .map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&["flows/login"]), ["flows/login/a.yaml", "flows/login/deep/b.yaml"]);
        assert_eq!(names(&["flows/login/"]), ["flows/login/a.yaml", "flows/login/deep/b.yaml"]);
        assert_eq!(names(&["flows/login.yaml", "flows/other"]), ["flows/login.yaml", "flows/other/c.yaml"]);
        assert_eq!(names(&["flows/*.yaml"]), ["flows/login.yaml"], "a glob is a glob");
    }

    #[test]
    fn walking_skips_results_and_the_workspace_file() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["flows/a.yaml", "flows/sub/b.yml", "rehearse-results/x/c.yaml", "rehearse.yaml", "notes.txt"] {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let mut out = Vec::new();
        walk(dir.path(), &mut out).unwrap();
        let names: Vec<String> =
            out.iter().map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, ["flows/a.yaml", "flows/sub/b.yml"]);
    }
}
