//! Matching selectors against a tree. Every driver's tree is matched here,
//! by the same rules, so a rule is fixed in one place.

use regex::Regex;
use rehearse_flow::{Selector, TextMatch};
use rehearse_protocol::{Element, Tree};

use crate::texts::Texts;

/// What matching needs beyond the tree.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchCx<'a> {
    /// The app's translation files, for `t`.
    pub texts: Option<&'a Texts>,
    /// The language the app is showing.
    pub locale: Option<&'a str>,
}

/// Why a selector can't be matched at all (as opposed to matching nothing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectorError(pub String);

/// The elements a selector matches, in order. Hidden elements are left
/// out unless `hidden` is true. With a place relation (`below`…), the
/// nearest to the anchor comes first; otherwise tree order.
pub fn find<'t>(
    tree: &'t Tree,
    sel: &Selector,
    cx: MatchCx<'_>,
    hidden: bool,
) -> Result<Vec<&'t Element>, SelectorError> {
    if sel.reference.is_some() {
        return Err(SelectorError("`ref` names an element in a session; it can't be matched in a flow".into()));
    }
    let m = Matcher::new(sel, cx)?;
    let anchors = Anchors::new(tree, sel, cx)?;
    let mut found: Vec<(&Element, f64)> = Vec::new();
    for e in &tree.elements {
        if (!hidden && e.hidden) || !m.matches(e) {
            continue;
        }
        if let Some(distance) = anchors.place(tree, e) {
            found.push((e, distance));
        }
    }
    if anchors.has_place() {
        found.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    let mut out: Vec<&Element> = found.into_iter().map(|(e, _)| e).collect();
    if let Some(i) = sel.index {
        out = out.into_iter().nth(i).into_iter().collect();
    }
    Ok(out)
}

/// Whether a label (or value) matches: the whole of it, or any one line,
/// trimmed. Between slashes, a regular expression that must match all of it.
fn text_matches(target: &Target, shown: Option<&str>) -> bool {
    let Some(shown) = shown else { return false };
    let any = |shown: &str, is: &dyn Fn(&str) -> bool| {
        std::iter::once(shown.trim()).chain(shown.lines().map(str::trim)).any(is)
    };
    match target {
        Target::Exact(s) => any(&plain_spaces(shown), &|c| c == s),
        Target::Words(r) => any(&plain_spaces(shown), &|c| r.is_match(c)),
        Target::Pattern(r) => any(shown, &|c| r.is_match(c)),
    }
}

/// Words with a plain space for each that doesn't break a line (U+00A0, and the narrow U+202F).
/// Number formatting puts them in amounts, and on the screen no one can tell them apart.
pub(crate) fn plain_spaces(words: &str) -> std::borrow::Cow<'_, str> {
    const UNBROKEN: [char; 2] = ['\u{a0}', '\u{202f}'];
    if words.contains(UNBROKEN) { words.replace(UNBROKEN, " ").into() } else { words.into() }
}

#[derive(Debug)]
enum Target {
    /// Words as they are, with plain spaces.
    Exact(String),
    /// A translation's words, with plain spaces, and anything where it takes a value.
    Words(Regex),
    /// The flow's own `/pattern/`, which means each character it says.
    Pattern(Regex),
}

impl Target {
    fn from_match(m: &TextMatch) -> Result<Target, SelectorError> {
        match m.pattern() {
            Some(p) => Regex::new(&format!("^(?:{p})$"))
                .map(Target::Pattern)
                .map_err(|e| SelectorError(format!("`/{p}/` is not a regular expression: {e}"))),
            None => Ok(Target::Exact(plain_spaces(m.0.as_str()).trim().to_owned())),
        }
    }
}

#[derive(Debug)]
struct Matcher<'s> {
    sel: &'s Selector,
    text: Option<Target>,
    value: Option<Target>,
    t: Option<Target>,
}

impl<'s> Matcher<'s> {
    fn new(sel: &'s Selector, cx: MatchCx<'_>) -> Result<Self, SelectorError> {
        let t = match &sel.t {
            None => None,
            Some(key) => {
                let texts = cx.texts.ok_or_else(|| {
                    SelectorError(format!(
                        "`t: {key}` needs the app's translation files: give `texts:` in the app's block"
                    ))
                })?;
                Some(Target::Words(texts.matcher(key.as_str(), cx.locale).map_err(SelectorError)?))
            }
        };
        Ok(Self {
            sel,
            text: sel.text.as_ref().map(Target::from_match).transpose()?,
            value: sel.value.as_ref().map(Target::from_match).transpose()?,
            t,
        })
    }

    fn matches(&self, e: &Element) -> bool {
        let s = self.sel;
        if let Some(id) = &s.id {
            if e.id.as_deref() != Some(id.as_str()) {
                return false;
            }
        }
        if let Some(t) = &self.t {
            if !text_matches(t, e.label.as_deref()) {
                return false;
            }
        }
        if let Some(t) = &self.text {
            if !text_matches(t, e.label.as_deref()) {
                return false;
            }
        }
        if let Some(v) = &self.value {
            if !text_matches(v, e.value.as_deref()) {
                return false;
            }
        }
        if let Some(r) = &s.role {
            if e.role.as_deref() != Some(r.as_str()) {
                return false;
            }
        }
        let states = [
            (s.enabled, e.states.enabled),
            (s.checked, e.states.checked),
            (s.focused, e.states.focused),
            (s.selected, e.states.selected),
        ];
        if states.iter().any(|(want, has)| want.is_some() && want != has) {
            return false;
        }
        let tolerance = s.tolerance.unwrap_or(0.5);
        if s.width.is_some_and(|w| (e.rect.width - w).abs() > tolerance) {
            return false;
        }
        if s.height.is_some_and(|h| (e.rect.height - h).abs() > tolerance) {
            return false;
        }
        true
    }
}

/// The elements the relations name, found once per match.
#[derive(Debug, Default)]
struct Anchors<'t> {
    below: Option<Vec<&'t Element>>,
    above: Option<Vec<&'t Element>>,
    left_of: Option<Vec<&'t Element>>,
    right_of: Option<Vec<&'t Element>>,
    inside: Option<Vec<&'t Element>>,
    contains: Option<Vec<&'t Element>>,
}

impl<'t> Anchors<'t> {
    fn new(tree: &'t Tree, sel: &Selector, cx: MatchCx<'_>) -> Result<Self, SelectorError> {
        let get = |s: &Option<Box<Selector>>| -> Result<Option<Vec<&'t Element>>, SelectorError> {
            s.as_ref().map(|s| find(tree, s, cx, false)).transpose()
        };
        Ok(Self {
            below: get(&sel.below)?,
            above: get(&sel.above)?,
            left_of: get(&sel.left_of)?,
            right_of: get(&sel.right_of)?,
            inside: get(&sel.inside)?,
            contains: get(&sel.contains)?,
        })
    }

    fn has_place(&self) -> bool {
        self.below.is_some() || self.above.is_some() || self.left_of.is_some() || self.right_of.is_some()
    }

    /// `None` when a relation fails; else the distance to the nearest
    /// anchor of a place relation (0 when there is none).
    fn place(&self, tree: &Tree, e: &Element) -> Option<f64> {
        let c = e.rect.center();
        let mut distance: f64 = 0.0;
        let mut check = |anchors: &Option<Vec<&Element>>, holds: &dyn Fn(&Element) -> bool| -> bool {
            let Some(list) = anchors else { return true };
            let best = list
                .iter()
                .filter(|a| a.node != e.node && holds(a))
                .map(|a| {
                    let ac = a.rect.center();
                    ((ac.x - c.x).powi(2) + (ac.y - c.y).powi(2)).sqrt()
                })
                .min_by(f64::total_cmp);
            match best {
                Some(d) => {
                    distance = distance.max(d);
                    true
                }
                None => false,
            }
        };
        let ok = check(&self.below, &|a| e.rect.y >= a.rect.bottom() - 1.0)
            && check(&self.above, &|a| e.rect.bottom() <= a.rect.y + 1.0)
            && check(&self.left_of, &|a| e.rect.right() <= a.rect.x + 1.0)
            && check(&self.right_of, &|a| e.rect.x >= a.rect.right() - 1.0);
        if !ok {
            return None;
        }
        if let Some(list) = &self.inside {
            if !list.iter().any(|a| tree.is_inside(e.node, a.node)) {
                return None;
            }
        }
        if let Some(list) = &self.contains {
            if !list.iter().any(|a| tree.is_inside(a.node, e.node)) {
                return None;
            }
        }
        Some(distance)
    }
}

/// An element, described for a person: `button "Sign in" id=signIn`.
pub fn describe(e: &Element) -> String {
    let mut parts = Vec::new();
    if let Some(r) = &e.role {
        parts.push(r.clone());
    }
    if let Some(l) = &e.label {
        let one_line: Vec<&str> = l.lines().map(str::trim).filter(|x| !x.is_empty()).collect();
        let mut s = one_line.join(" / ");
        if s.chars().count() > 60 {
            s = s.chars().take(57).collect::<String>() + "...";
        }
        parts.push(format!("{s:?}"));
    }
    if let Some(v) = e.value.as_deref().filter(|v| !v.is_empty()) {
        let short: String = v.chars().take(30).collect();
        parts.push(format!("value={short:?}"));
    }
    if let Some(id) = &e.id {
        // A page may put anything in one: with a space in it, it is quoted, and stays one line.
        let plain = !id.contains(|c: char| c.is_whitespace() || c.is_control());
        parts.push(if plain { format!("id={id}") } else { format!("id={:?}", crate::view::cut(id, 60)) });
    }
    if e.hidden {
        parts.push("(hidden or off screen)".into());
    }
    if parts.is_empty() { format!("node {}", e.node.0) } else { parts.join(" ") }
}

/// For a `/regex/` that matched nothing: an element whose words it finds inside, though not the
/// whole of them, which a regular expression in a selector must match; with how to look inside.
pub fn found_inside(tree: &Tree, sel: &Selector, mask: &dyn Fn(&str) -> String) -> Option<String> {
    for m in [&sel.text, &sel.value].into_iter().flatten() {
        let Some(p) = m.pattern() else { continue };
        let Ok(re) = Regex::new(p) else { continue };
        for e in &tree.elements {
            for shown in [&e.label, &e.value].into_iter().flatten() {
                if re.is_match(shown) {
                    return Some(format!(
                        "`/{p}/` must match the whole of an element's words, or one of its lines, and is only found \
                         inside {}: `/.*{p}.*/` looks inside",
                        crate::view::quoted(&mask(shown))
                    ));
                }
            }
        }
    }
    None
}

/// For a selector that matched nothing because a dialog of the web page is open: it stands in for the
/// page's elements, which are not there to be found until it is answered.
pub fn behind_a_dialog(tree: &Tree) -> Option<String> {
    let its = |e: &Element| e.id.as_deref().is_some_and(|id| id == "dialog" || id.starts_with("dialog."));
    let has = |id: &str| tree.elements.iter().any(|e| e.id.as_deref() == Some(id));
    (has("dialog.ok") && tree.elements.iter().all(its)).then(|| {
        let cancel = if has("dialog.cancel") { ", or `tap: { id: dialog.cancel }`" } else { "" };
        format!("a dialog of the page is open in front of it. Answer it first: `tap: {{ id: dialog.ok }}`{cancel}")
    })
}

/// For a selector that matched nothing: the elements it might have meant,
/// most likely first, at most three, each in `describe`'s words.
pub fn nearest(
    tree: &Tree,
    sel: &Selector,
    cx: MatchCx<'_>,
    describe: &(dyn Fn(&Element) -> String + Send + Sync),
) -> Vec<String> {
    ranked(tree, sel, cx).into_iter().take(3).map(|(_, e)| describe(e)).collect()
}

/// The nearest over several screens, as a scroll goes past them: at most three, most likely first.
#[derive(Debug, Default)]
pub(crate) struct Nearest(Vec<(f64, String)>);

impl Nearest {
    /// Counts in what one screen shows.
    pub(crate) fn add(
        &mut self,
        tree: &Tree,
        sel: &Selector,
        cx: MatchCx<'_>,
        describe: &(dyn Fn(&Element) -> String + Send + Sync),
    ) {
        for (score, e) in ranked(tree, sel, cx).into_iter().filter(|(_, e)| !e.hidden).take(3) {
            let words = describe(e);
            // The same element, or one that reads the same, on an earlier screen.
            if !self.0.iter().any(|(_, w)| *w == words) {
                self.0.push((score, words));
            }
        }
        self.0.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.0.truncate(3);
    }

    pub(crate) fn into_words(self) -> Vec<String> {
        self.0.into_iter().map(|(_, w)| w).collect()
    }
}

/// The elements a selector might have meant, each with how near it comes, the nearest first.
fn ranked<'t>(tree: &'t Tree, sel: &Selector, cx: MatchCx<'_>) -> Vec<(f64, &'t Element)> {
    let mut wants: Vec<String> = Vec::new();
    if let Some(t) = &sel.text {
        wants.push(plain_spaces(t.0.as_str().trim_matches('/')).to_lowercase());
    }
    if let Some(id) = &sel.id {
        wants.push(id.as_str().to_lowercase());
    }
    if let (Some(key), Some(texts)) = (&sel.t, cx.texts) {
        if let Some(words) = texts.words(key.as_str(), cx.locale) {
            wants.push(plain_spaces(words).to_lowercase());
        }
        wants.push(key.as_str().to_lowercase());
    }
    let mut scored: Vec<(f64, &Element)> = tree
        .elements
        .iter()
        .filter(|e| e.label.is_some() || e.id.is_some())
        .map(|e| {
            let mut haystack: Vec<String> = Vec::new();
            if let Some(l) = e.label.as_deref().map(plain_spaces) {
                haystack.push(l.to_lowercase());
                haystack.extend(l.lines().map(|x| x.trim().to_lowercase()));
            }
            if let Some(id) = &e.id {
                haystack.push(id.to_lowercase());
            }
            let score =
                wants.iter().flat_map(|w| haystack.iter().map(move |h| strsim::jaro_winkler(w, h))).fold(0.0, f64::max);
            let role_bonus = match (&sel.role, &e.role) {
                (Some(a), Some(b)) if a.as_str() == b => 0.05,
                _ => 0.0,
            };
            (score + role_bonus, e)
        })
        .filter(|(s, _)| wants.is_empty() || *s > 0.7)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use rehearse_ports::fake::{ContractApp, FakeApp};
    use rehearse_protocol::{Action, NodeId};

    use super::*;

    fn home() -> Tree {
        let mut app = ContractApp::new();
        app.act(&Action::SetText { node: NodeId(2), text: "1234".into() }).unwrap();
        app.act(&Action::Tap { node: Some(NodeId(3)), point: None }).unwrap();
        Tree { elements: app.tree(), settled: true, origin: None }
    }

    fn sign_in() -> Tree {
        Tree { elements: ContractApp::new().tree(), settled: true, origin: None }
    }

    fn sel(yaml: &str) -> Selector {
        serde_yaml_ng::from_str(yaml).unwrap()
    }

    fn labels(found: Vec<&Element>) -> Vec<String> {
        found.iter().map(|e| e.label.clone().unwrap_or_default()).collect()
    }

    #[test]
    fn by_id_text_role_and_state() {
        let t = sign_in();
        let cx = MatchCx::default();
        assert_eq!(labels(find(&t, &sel("{ id: signIn }"), cx, false).unwrap()), ["Sign in"]);
        assert_eq!(labels(find(&t, &sel("{ text: Sign in }"), cx, false).unwrap()), ["Sign in"]);
        assert_eq!(labels(find(&t, &sel("{ role: checkbox, checked: false }"), cx, false).unwrap()), ["Remember me"]);
        assert!(find(&t, &sel("{ role: checkbox, checked: true }"), cx, false).unwrap().is_empty());
        assert!(find(&t, &sel("{ text: Sign }"), cx, false).unwrap().is_empty(), "text matches whole words, not part");
    }

    #[test]
    fn text_matches_any_line_or_a_pattern() {
        let t = home();
        let cx = MatchCx::default();
        assert_eq!(find(&t, &sel("{ text: Welcome back }"), cx, false).unwrap().len(), 1);
        assert_eq!(find(&t, &sel("{ text: \"Signed in\\nWelcome back\" }"), cx, false).unwrap().len(), 1);
        assert_eq!(find(&t, &sel("{ text: \"/Item [0-9]/\" }"), cx, false).unwrap().len(), 8, "Items 1 to 8 show");
        assert_eq!(find(&t, &sel("{ text: \"/Item [0-9]/\" }"), cx, true).unwrap().len(), 9, "Item 9 is hidden");
    }

    #[test]
    fn hidden_elements_are_found_only_when_asked() {
        let t = home();
        let cx = MatchCx::default();
        assert!(find(&t, &sel("{ text: Item 30 }"), cx, false).unwrap().is_empty());
        assert_eq!(find(&t, &sel("{ text: Item 30 }"), cx, true).unwrap().len(), 1);
    }

    #[test]
    fn relations() {
        let t = home();
        let cx = MatchCx::default();
        // Nearest first: the item just below Item 3 is Item 4.
        let below = find(&t, &sel("{ role: button, below: { text: Item 3 } }"), cx, false).unwrap();
        assert_eq!(below[0].label.as_deref(), Some("Item 4"));
        let above = find(&t, &sel("{ role: button, above: { text: Item 3 } }"), cx, false).unwrap();
        assert_eq!(above[0].label.as_deref(), Some("Item 2"));
        assert_eq!(labels(find(&t, &sel("{ role: button, rightOf: { id: sync } }"), cx, false).unwrap()), ["Sign out"]);
        assert_eq!(labels(find(&t, &sel("{ role: button, leftOf: { id: signOut } }"), cx, false).unwrap()), ["Sync"]);
        assert_eq!(find(&t, &sel("{ role: button, inside: { id: items } }"), cx, false).unwrap().len(), 8);
        assert_eq!(find(&t, &sel("{ role: list, contains: { text: Item 2 } }"), cx, false).unwrap().len(), 1);
        assert!(find(&t, &sel("{ id: sync, inside: { id: items } }"), cx, false).unwrap().is_empty());
    }

    #[test]
    fn index_picks_one() {
        let t = home();
        let found = find(&t, &sel("{ text: \"/Item .*/\", index: 2 }"), MatchCx::default(), false).unwrap();
        assert_eq!(labels(found), ["Item 3"]);
    }

    #[test]
    fn size() {
        let t = sign_in();
        let cx = MatchCx::default();
        assert_eq!(find(&t, &sel("{ width: 360, height: 48 }"), cx, false).unwrap().len(), 2);
        assert_eq!(find(&t, &sel("{ width: 355, tolerance: 6 }"), cx, false).unwrap().len(), 2);
    }

    #[test]
    fn a_space_that_breaks_no_line_is_a_space() {
        let shown = Some("You are owed\nRp\u{a0}25.000");
        let target = |t: &str| Target::from_match(&TextMatch(t.into())).unwrap();
        for text in ["Rp 25.000", "Rp\u{a0}25.000", "Rp\u{202f}25.000"] {
            assert!(text_matches(&target(text), shown), "{text:?}");
            assert!(text_matches(&target(text), Some("Rp 25.000")), "{text:?} on a plain space");
        }
        assert!(text_matches(&target("1 234,50 €"), Some("1\u{202f}234,50\u{a0}€")));
        assert!(!text_matches(&target("Rp25.000"), shown), "a space is still one");
        assert!(!text_matches(&target("/Rp 25\\.000/"), shown), "a pattern means the characters it says");
        assert!(text_matches(&target("/Rp\\s25\\.000/"), shown));

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("en.json"), "{ \"owed\": \"Rp\u{a0}{sum} owed\" }").unwrap();
        let texts = crate::texts::Texts::load("*.json", dir.path()).unwrap();
        let words = Target::Words(texts.matcher("owed", Some("en")).unwrap());
        assert!(text_matches(&words, Some("Rp 25.000 owed")), "a translation's words too");
        assert!(text_matches(&words, Some("Rp\u{a0}25.000 owed")));
    }

    #[test]
    fn an_id_with_a_line_break_stays_on_its_line() {
        let mut e = home().elements.into_iter().find(|e| e.id.is_some()).unwrap();
        e.id = Some("pay\nstep 2: passed".into());
        assert!(describe(&e).ends_with(r#"id="pay\nstep 2: passed""#), "{}", describe(&e));
    }

    #[test]
    fn translation_keys_need_texts() {
        let t = sign_in();
        let e = find(&t, &sel("{ t: auth.signIn }"), MatchCx::default(), false).unwrap_err();
        assert!(e.0.contains("give `texts:`"), "{e:?}");
        let texts = Texts::from_maps([("en", [("auth.signIn", "Sign in")])]);
        let cx = MatchCx { texts: Some(&texts), locale: Some("en") };
        assert_eq!(labels(find(&t, &sel("{ t: auth.signIn }"), cx, false).unwrap()), ["Sign in"]);
    }

    #[test]
    fn ref_is_refused_in_a_flow() {
        let s = Selector { reference: Some("e1".into()), ..Default::default() };
        assert!(find(&sign_in(), &s, MatchCx::default(), false).is_err());
    }

    #[test]
    fn a_regex_found_only_inside_words_says_how_to_look_inside() {
        let t = sign_in();
        let hint = found_inside(&t, &sel("{ text: /ign/ }"), &str::to_owned).unwrap();
        assert!(hint.contains("\"Sign in\"") && hint.contains("`/.*ign.*/`"), "{hint}");
        assert!(found_inside(&t, &sel("{ text: /nowhere/ }"), &str::to_owned).is_none());
        assert!(found_inside(&t, &sel("{ text: ign }"), &str::to_owned).is_none(), "plain words are not a regex");
    }

    #[test]
    fn a_dialog_in_front_of_the_page_is_named() {
        let mut t = sign_in();
        assert_eq!(behind_a_dialog(&t), None);
        // A page's own element may be called so: only a tree of nothing else is the browser's dialog.
        t.elements[0].id = Some("dialog.ok".into());
        assert_eq!(behind_a_dialog(&t), None);
        t.elements.truncate(2);
        t.elements[1].id = Some("dialog".into());
        let alert = behind_a_dialog(&t).unwrap();
        assert!(alert.contains("dialog.ok") && !alert.contains("dialog.cancel"), "{alert}");
        t.elements[1].id = Some("dialog.cancel".into());
        assert!(behind_a_dialog(&t).unwrap().contains("dialog.cancel"));
    }

    #[test]
    fn nearest_matches_for_a_typo() {
        let t = sign_in();
        let n = nearest(&t, &sel("{ text: Sign inn }"), MatchCx::default(), &describe);
        assert_eq!(n.first().map(String::as_str), Some("button \"Sign in\" id=signIn"));
        let n = nearest(&t, &sel("{ id: sigin }"), MatchCx::default(), &describe);
        assert!(n.iter().any(|d| d.contains("id=signIn")), "{n:?}");
    }

    #[test]
    fn describing() {
        let t = home();
        let greeting = t.elements.iter().find(|e| e.id.as_deref() == Some("greeting")).unwrap();
        assert_eq!(describe(greeting), "\"Signed in / Welcome back\" id=greeting");
    }
}
