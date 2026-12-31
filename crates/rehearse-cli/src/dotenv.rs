//! `.env` beside the workspace's file: environment variables a person keeps
//! on their machine and out of git.
//!
//! Only the names the workspace asks for are taken from it, so what else the
//! file holds for other programs is neither read into a flow nor complained about.

use std::collections::BTreeMap;
use std::path::Path;

use rehearse_flow::{AiSpec, Workspace};

pub const FILE: &str = ".env";

/// The names a workspace reads from the environment: those flows may read, and its model's key.
fn asked(ws: &Workspace) -> Vec<String> {
    let mut names = ws.env.clone();
    names.push(ws.ai.clone().unwrap_or_default().key_var());
    names
}

/// What `.env` gives of the names the workspace asks for. With no such file, nothing.
fn read(base: &Path, ws: &Workspace) -> Result<BTreeMap<String, String>, String> {
    let file = base.join(FILE);
    // A folder of that name (a Python one, often) is no file of ours.
    if !file.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    parse(&text, &asked(ws)).map_err(|e| format!("{}: {e}", file.display()))
}

/// Gives the workspace's model its key from `.env`, where the file has it.
/// Fails when the file holds a name that is asked for in a way that can't be read.
pub fn give_key(ws: &mut Workspace, base: &Path) -> Result<(), String> {
    let mut found = read(base, ws)?;
    let var = ws.ai.clone().unwrap_or_default().key_var();
    if let Some(key) = found.remove(&var).filter(|k| !k.is_empty()) {
        ws.ai.get_or_insert_with(AiSpec::default).key = Some(key.into());
    }
    Ok(())
}

/// A key by its variable's name: as set in the environment, else as `.env` has it.
pub fn key(base: &Path, name: &str) -> Result<Option<String>, String> {
    let some = |v: String| Some(v).filter(|v| !v.is_empty());
    if let Some(set) = std::env::var(name).ok().and_then(some) {
        return Ok(Some(set));
    }
    let file = base.join(FILE);
    if !file.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut found = parse(&text, &[name.to_string()]).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(found.remove(name).and_then(some))
}

/// The environment variables flows may read: as set, else as `.env` has them.
/// One set to nothing counts as not set.
pub fn variables(ws: &Workspace, base: &Path) -> BTreeMap<String, Option<String>> {
    let kept = read(base, ws).unwrap_or_default();
    ws.env
        .iter()
        .map(|n| {
            let set = std::env::var(n).ok();
            let value = set.clone().filter(|v| !v.is_empty()).or_else(|| kept.get(n).cloned()).or(set);
            (n.clone(), value)
        })
        .collect()
}

/// `NAME=value` lines, an `export` before them allowed. No value is ever in an error.
fn parse(text: &str, names: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else { continue };
        let name = name.trim();
        if names.iter().any(|n| n == name) {
            let value = value_of(value.trim()).map_err(|e| format!("line {}: `{name}` {e}", i + 1))?;
            out.insert(name.to_string(), value);
        }
    }
    Ok(out)
}

/// A value as written: in single quotes as it stands, in double quotes with
/// `\n`, `\"` and the like, or bare up to a ` #` comment. `$` means nothing in any of them.
fn value_of(s: &str) -> Result<String, String> {
    let Some(quote) = s.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        if s.starts_with('#') {
            return Ok(String::new());
        }
        let end = s.find(" #").or_else(|| s.find("\t#")).unwrap_or(s.len());
        return Ok(s[..end].trim_end().to_string());
    };
    let mut out = String::new();
    let mut chars = s[1..].chars();
    while let Some(c) = chars.next() {
        if c == quote {
            let rest = chars.as_str().trim_start();
            return match rest.is_empty() || rest.starts_with('#') {
                true => Ok(out),
                false => Err("has more after its closing quote".into()),
            };
        }
        if c == '\\' && quote == '"' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(c @ ('"' | '\\' | '$')) => out.push(c),
                Some(c) => out.extend(['\\', c]),
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    Err("has a quote that is not closed on its line".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(line: &str) -> Result<String, String> {
        parse(line, &["A".into()]).map(|mut m| m.remove("A").unwrap_or_else(|| "none".into()))
    }

    #[test]
    fn values_as_people_write_them() {
        for (line, value) in [
            ("A=b", "b"),
            ("export A = b c ", "b c"),
            ("A=b#c # note", "b#c"),
            ("A=", ""),
            ("A= # note", ""),
            ("A=x=y==", "x=y=="),
            ("A='a $b \\n \"c\"' # note", "a $b \\n \"c\""),
            ("A=\"a\\nb \\\"c\\\" \\$d # e\"", "a\nb \"c\" $d # e"),
            ("\u{feff}A=b\r\n", "b"),
            ("A=1\nA=2", "2"),
            ("# A=b", "none"),
            ("AB=b", "none"),
        ] {
            assert_eq!(one(line).as_deref(), Ok(value), "{line:?}");
        }
    }

    #[test]
    fn a_fault_names_the_line_and_never_the_value() {
        let e = one("\nA=\"hunter2").unwrap_err();
        assert_eq!(e, "line 2: `A` has a quote that is not closed on its line");
        assert!(!one("A='hunter2' more").unwrap_err().contains("hunter2"));
        // Another program's line is its own business.
        assert_eq!(parse("B=\"open\nno equals\nA=b", &["A".into()]).unwrap()["A"], "b");
    }
}
