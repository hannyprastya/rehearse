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
    walk_to(dir, None, out)
}

/// The flow files under `dir`, `levels` deep at most (1: its own files only), or at any depth.
fn walk_to(dir: &Path, levels: Option<usize>, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if p.file_name().is_some_and(|n| SKIP.iter().any(|s| n == *s)) || levels.is_some_and(|l| l <= 1) {
                continue;
            }
            walk_to(&p, levels.map(|l| l - 1), out)?;
        } else if is_flow_file(&p) {
            out.push(p);
        }
    }
    Ok(())
}

/// Where a glob's files can be: the folder its leading plain parts name, and how many levels
/// below it they may be (`None` past a `**`). So `tests/flows/*.yaml` reads one folder, and not
/// a workspace's apps beside it.
fn reach(glob: &str) -> (String, Option<usize>) {
    let parts: Vec<&str> = glob.split('/').collect();
    // A pattern with no wildcard names a file: its folder is the place.
    let plain = parts.iter().position(|p| p.contains(['*', '?'])).unwrap_or(parts.len().saturating_sub(1));
    let rest = &parts[plain..];
    let levels = if rest.iter().any(|p| p.contains("**")) { None } else { Some(rest.len()) };
    (parts[..plain].join("/"), levels)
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
fn as_glob(p: &str, base: &Path) -> String {
    let p = p.replace('\\', "/");
    let plain = p.trim_end_matches('/');
    if !plain.is_empty() && !plain.contains(['*', '?']) && base.join(plain).is_dir() {
        return format!("{plain}/**");
    }
    p
}

/// The flow files: those given (folders walked), else the workspace's `flows`.
pub fn flow_files(given: &[PathBuf], ws: &Workspace, base: &Path) -> Result<Vec<PathBuf>, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if given.is_empty() {
        let globs: Vec<String> = ws.flows.iter().map(|p| as_glob(p, base)).collect();
        let patterns: Vec<Regex> = globs.iter().map(|g| glob_regex(g)).collect::<Result<_, _>>()?;
        // Each pattern's own folder, walked only as deep as it reaches: a workspace's flows may sit
        // beside apps of thousands of files, which reading every time would make Studio crawl.
        let mut all = Vec::new();
        for g in &globs {
            let (folder, levels) = reach(g);
            let at = base.join(&folder);
            // Never above the workspace's folder, as walking from it never was.
            let inside = Path::new(&folder).components().all(|c| matches!(c, std::path::Component::Normal(_)));
            if !inside || !at.is_dir() {
                continue;
            }
            walk_to(&at, levels, &mut all).map_err(|e| format!("{}: {e}", at.display()))?;
        }
        all.sort();
        all.dedup();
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
    fn a_pattern_reaches_only_as_far_as_it_can_match() {
        assert_eq!(reach("tests/flows/*.yaml"), ("tests/flows".into(), Some(1)));
        assert_eq!(reach("flows/**/*.yaml"), ("flows".into(), None));
        assert_eq!(reach("flows/a/*/b.yaml"), ("flows/a".into(), Some(2)));
        assert_eq!(reach("**/*.yaml"), (String::new(), None));
        assert_eq!(reach("*.yaml"), (String::new(), Some(1)));
        assert_eq!(reach("flows/one.yaml"), ("flows".into(), Some(1)));
        assert_eq!(reach("flows/login/**"), ("flows/login".into(), None));
    }

    #[test]
    fn the_folders_beside_the_flows_are_not_read() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["tests/flows/a.yaml", "tests/flows/deep/b.yaml", "apps/x/c.yaml", "top.yaml"] {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        // A folder that can't be read would fail the walk: it isn't one this pattern reaches.
        let names = |flows: &[&str]| {
            let ws = Workspace { flows: flows.iter().map(|f| (*f).to_string()).collect(), ..Workspace::default() };
            let found = flow_files(&[], &ws, dir.path()).unwrap();
            found
                .iter()
                .map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&["tests/flows/*.yaml"]), ["tests/flows/a.yaml"]);
        assert_eq!(
            names(&["tests/flows/**/*.yaml", "tests/flows/*.yaml"]),
            ["tests/flows/a.yaml", "tests/flows/deep/b.yaml"]
        );
        assert_eq!(
            names(&["**/*.yaml"]),
            ["apps/x/c.yaml", "tests/flows/a.yaml", "tests/flows/deep/b.yaml", "top.yaml"]
        );
        assert_eq!(names(&["*.yaml", "../*.yaml"]), ["top.yaml"]);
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
