//! An app's translation files, so `t:` selectors can be matched by the
//! core: key → words in the language the app shows, and placeholders
//! (`Total: {amount}`) matching anything in their place.
//!
//! Read: ARB files (Flutter's `gen-l10n`) and JSON files, nested objects
//! flattened with dots. The language comes from `@@locale` in an ARB file,
//! else the file's name: `app_en.arb`, `de-CH.json`, `strings_pt_BR.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Texts {
    /// Language → key → words.
    by_locale: BTreeMap<String, BTreeMap<String, String>>,
}

fn norm_locale(l: &str) -> String {
    l.replace('_', "-").to_lowercase()
}

impl Texts {
    /// For tests and for apps that give their words at run time.
    pub fn from_maps<'a, L, K>(maps: L) -> Self
    where
        L: IntoIterator<Item = (&'a str, K)>,
        K: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut t = Texts::default();
        for (locale, keys) in maps {
            let m = t.by_locale.entry(norm_locale(locale)).or_default();
            for (k, v) in keys {
                m.insert(k.into(), v.into());
            }
        }
        t
    }

    pub fn locales(&self) -> Vec<&str> {
        self.by_locale.keys().map(String::as_str).collect()
    }

    /// Reads the files a pattern names: a folder, then a file name that may
    /// hold `*` (`lib/l10n/*.arb`). The folder is relative to `base`.
    pub fn load(pattern: &str, base: &Path) -> Result<Texts, String> {
        let pattern = pattern.replace('\\', "/");
        let (dir, file) = match pattern.rsplit_once('/') {
            Some((d, f)) => (d.to_string(), f.to_string()),
            None => (".".to_string(), pattern.clone()),
        };
        if dir.contains('*') {
            return Err(format!("`texts: {pattern}`: `*` may only be in the file's name, not in its folders"));
        }
        let folder = base.join(&dir);
        let entries = std::fs::read_dir(&folder)
            .map_err(|e| format!("`texts: {pattern}`: can't read {}: {e}", folder.display()))?;
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.file_name().is_some_and(|n| glob_match(&file, &n.to_string_lossy())))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!("`texts: {pattern}` names no file in {}", folder.display()));
        }
        let mut texts = Texts::default();
        for f in files {
            texts.read_file(&f)?;
        }
        Ok(texts)
    }

    fn read_file(&mut self, path: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let json: Value = serde_json::from_str(&text).map_err(|e| format!("{}: not JSON: {e}", path.display()))?;
        let Value::Object(obj) = &json else { return Err(format!("{}: expected an object of keys", path.display())) };
        let locale = obj
            .get("@@locale")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| locale_from_name(path))
            .ok_or_else(|| {
                format!("{}: can't tell its language: name it like app_en.arb or en.json", path.display())
            })?;
        let map = self.by_locale.entry(norm_locale(&locale)).or_default();
        flatten("", &json, map);
        Ok(())
    }

    /// The words for a key, in a language: exactly, else by its first part
    /// (`de` for `de-CH`), else the only language there is.
    pub fn words(&self, key: &str, locale: Option<&str>) -> Option<&str> {
        let map = self.pick(locale)?;
        map.get(key).map(String::as_str)
    }

    fn pick(&self, locale: Option<&str>) -> Option<&BTreeMap<String, String>> {
        if let Some(l) = locale.map(norm_locale) {
            if let Some(m) = self.by_locale.get(&l) {
                return Some(m);
            }
            let lang = l.split('-').next().unwrap_or(&l).to_string();
            if let Some(m) = self.by_locale.get(&lang) {
                return Some(m);
            }
        }
        if self.by_locale.len() == 1 {
            return self.by_locale.values().next();
        }
        None
    }

    /// The key whose words, in this language, are what an element shows:
    /// only when exactly one key gives them (with placeholders, any value in
    /// their place). The way back from the screen to a `t:` selector.
    pub fn key_for(&self, shown: &str, locale: Option<&str>) -> Option<String> {
        let map = self.pick(locale)?;
        let shown = shown.trim();
        let exact: Vec<&String> = map.iter().filter(|(_, w)| w.trim() == shown).map(|(k, _)| k).collect();
        match exact.as_slice() {
            [one] => return Some((*one).clone()),
            [] => {}
            _ => return None,
        }
        let mut fits = map
            .iter()
            .filter(|(_, w)| w.contains('{'))
            .filter(|(k, _)| self.matcher(k, locale).is_ok_and(|r| r.is_match(shown)))
            .map(|(k, _)| k.clone());
        match (fits.next(), fits.next()) {
            (Some(k), None) => Some(k),
            _ => None,
        }
    }

    /// A pattern matching what the key shows on screen, once that has plain spaces.
    pub fn matcher(&self, key: &str, locale: Option<&str>) -> Result<Regex, String> {
        let Some(map) = self.pick(locale) else {
            return Err(format!(
                "the app shows `{}`, and the translation files have {}",
                locale.unwrap_or("an unknown language"),
                self.locales().join(", ")
            ));
        };
        let Some(words) = map.get(key) else {
            let near: Vec<&str> = map
                .keys()
                .map(|k| (strsim::jaro_winkler(k, key), k.as_str()))
                .filter(|(s, _)| *s > 0.85)
                .map(|(_, k)| k)
                .take(3)
                .collect();
            let hint = if near.is_empty() { String::new() } else { format!(" Nearest: {}.", near.join(", ")) };
            return Err(format!("`{key}` is not a key in the app's translation files.{hint}"));
        };
        Regex::new(&format!("^{}$", words_pattern(&crate::select::plain_spaces(words))))
            .map_err(|e| format!("`{key}`: {e}"))
    }
}

fn locale_from_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let looks_like = |s: &str| {
        let mut parts = s.split(['-', '_']);
        parts.next().is_some_and(|p| (2..=3).contains(&p.len()) && p.chars().all(|c| c.is_ascii_lowercase()))
            && parts.all(|p| (2..=4).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
    };
    // app_en, strings_pt_BR: the part after the first `_`, when there is one.
    if let Some((_, rest)) = stem.split_once('_') {
        if looks_like(rest) {
            return Some(rest.to_string());
        }
    }
    // en, de-CH: the whole name.
    looks_like(&stem).then_some(stem)
}

fn flatten(prefix: &str, v: &Value, out: &mut BTreeMap<String, String>) {
    if let Value::Object(o) = v {
        for (k, v) in o {
            if k.starts_with('@') {
                continue; // ARB's own data: descriptions, placeholders, the locale
            }
            let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
            match v {
                Value::String(s) => {
                    out.insert(key, s.clone());
                }
                Value::Object(_) => flatten(&key, v, out),
                _ => {}
            }
        }
    }
}

/// Literal words become themselves; `{name}` and ICU messages
/// (`{count, plural, …}`) match anything in their place.
fn words_pattern(words: &str) -> String {
    let mut out = String::new();
    let mut literal = String::new();
    let mut depth = 0usize;
    for c in words.chars() {
        match c {
            '{' => {
                if depth == 0 {
                    out.push_str(&regex::escape(&literal));
                    literal.clear();
                    out.push_str(".+?");
                }
                depth += 1;
            }
            '}' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            _ => literal.push(c),
        }
    }
    out.push_str(&regex::escape(&literal));
    out
}

fn glob_match(pattern: &str, name: &str) -> bool {
    let regex = format!("^{}$", regex::escape(pattern).replace("\\*", ".*").replace("\\?", "."));
    Regex::new(&regex).is_ok_and(|r| r.is_match(name))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn arb_and_json_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app_en.arb"),
            r#"{ "@@locale": "en", "signIn": "Sign in", "@signIn": { "description": "x" }, "total": "Total: {amount}" }"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("app_de.arb"), r#"{ "signIn": "Anmelden", "total": "Summe: {amount}" }"#)
            .unwrap();
        std::fs::write(dir.path().join("notes.txt"), "not a translation").unwrap();
        let t = Texts::load("*.arb", dir.path()).unwrap();
        assert_eq!(t.locales(), ["de", "en"]);
        assert_eq!(t.words("signIn", Some("de-CH")), Some("Anmelden"), "de-CH falls back to de");
        assert_eq!(t.words("signIn", Some("en")), Some("Sign in"));
        assert!(t.words("signIn", Some("fr")).is_none(), "two languages and neither is fr");
        let m = t.matcher("total", Some("en")).unwrap();
        assert!(m.is_match("Total: 4.50"));
        assert!(!m.is_match("Summe: 4.50"));
    }

    #[test]
    fn nested_json_flattens_with_dots() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("i18n")).unwrap();
        std::fs::write(dir.path().join("i18n/en.json"), r#"{ "till": { "sale": { "paid": "Paid" } } }"#).unwrap();
        let t = Texts::load("i18n/*.json", dir.path()).unwrap();
        assert_eq!(t.words("till.sale.paid", Some("en-US")), Some("Paid"));
    }

    #[test]
    fn icu_messages_match_any_count() {
        let t = Texts::from_maps([("en", [("items", "{count, plural, =1{1 item} other{{count} items}} in cart")])]);
        let m = t.matcher("items", None).unwrap();
        assert!(m.is_match("3 items in cart"));
        assert!(!m.is_match("in cart"));
    }

    #[test]
    fn a_missing_key_names_the_nearest() {
        let t = Texts::from_maps([("en", [("auth.signIn", "Sign in")])]);
        let e = t.matcher("auth.signin", None).unwrap_err();
        assert!(e.contains("Nearest: auth.signIn"), "{e}");
    }

    #[test]
    fn errors_are_plain() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Texts::load("*/x.arb", dir.path()).unwrap_err().contains("may only be in the file's name"));
        assert!(Texts::load("*.arb", dir.path()).unwrap_err().contains("names no file"));
        std::fs::write(dir.path().join("strings.json"), "{}").unwrap();
        assert!(Texts::load("*.json", dir.path()).unwrap_err().contains("can't tell its language"));
    }

    #[test]
    fn languages_from_file_names() {
        assert_eq!(locale_from_name(Path::new("app_pt_BR.arb")).as_deref(), Some("pt_BR"));
        assert_eq!(locale_from_name(Path::new("de-CH.json")).as_deref(), Some("de-CH"));
        assert_eq!(locale_from_name(Path::new("intl_en.arb")).as_deref(), Some("en"));
        assert_eq!(locale_from_name(Path::new("strings.json")), None);
    }
}
