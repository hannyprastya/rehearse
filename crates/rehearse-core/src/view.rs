//! What a session shows an agent: the tree as short lines, each element
//! named by a ref (`e12`), and, when a step used a ref, the selector a flow
//! should use for that element instead.

use std::collections::BTreeMap;

use rehearse_flow::steps::{ChooseFile, DoubleTap, LongPress, NotSee, Read, Scroll, See, SetText, System, Tap};
use rehearse_flow::{SYSTEM, Selector, Step, StepKind, Text, TextMatch};
use rehearse_protocol::{Element, NodeId, Rect, States, Tree};
use serde::Serialize;

use crate::select::{self, MatchCx};
use crate::texts::Texts;

/// What a ref stands for: an app's element, and enough of it to tell when a
/// node handle has come to mean another element.
#[derive(Debug, Clone, PartialEq)]
struct Named {
    app: String,
    node: NodeId,
    role: Option<String>,
    id: Option<String>,
    /// Kept for the system's screens only, whose node handles are positions in a dump.
    label: Option<String>,
}

impl Named {
    fn of(app: &str, e: &Element) -> Self {
        Named {
            app: app.to_string(),
            node: e.node,
            role: e.role.clone(),
            id: e.id.clone(),
            label: if app == SYSTEM { e.label.clone() } else { None },
        }
    }

    fn is(&self, e: &Element) -> bool {
        e.node == self.node && e.role == self.role && e.id == self.id && (self.label.is_none() || e.label == self.label)
    }
}

/// The names a session has given elements. A name, once given, keeps meaning
/// the same element for as long as it is on screen.
#[derive(Debug, Clone, Default)]
pub struct Refs {
    by_name: BTreeMap<String, Named>,
    by_element: BTreeMap<(String, NodeId), String>,
    next: u64,
}

/// A ref that no longer names an element on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefError {
    Unknown,
    OtherApp(String),
}

impl Refs {
    /// The ref for an element, given now if it has none.
    pub fn name(&mut self, app: &str, e: &Element) -> String {
        let key = (app.to_string(), e.node);
        if let Some(r) = self.by_element.get(&key) {
            if self.by_name.get(r).is_some_and(|n| n.is(e)) {
                return r.clone();
            }
        }
        self.next += 1;
        let r = format!("e{}", self.next);
        self.by_name.insert(r.clone(), Named::of(app, e));
        self.by_element.insert(key, r.clone());
        r
    }

    /// Lets go of every name given to an app's elements, as it starts again: it numbers its nodes
    /// from the beginning then, and an old number would pass for the same element. The names
    /// themselves are not given again.
    pub fn forget(&mut self, app: &str) {
        self.by_name.retain(|_, n| n.app != app);
        self.by_element.retain(|(a, _), _| a != app);
    }

    /// The element a ref names in this app's tree, if it is still there.
    pub fn find<'t>(&self, app: &str, r: &str, tree: &'t Tree) -> Result<Option<&'t Element>, RefError> {
        let named = self.by_name.get(r).ok_or(RefError::Unknown)?;
        if named.app != app {
            return Err(RefError::OtherApp(named.app.clone()));
        }
        Ok(tree.elements.iter().find(|e| named.is(e)))
    }
}

/// Whether an element says anything: a wrapper with no words, id, value or
/// action is left out of the view (its children are kept).
fn worth_showing(e: &Element) -> bool {
    !e.hidden
        && (e.label.as_deref().is_some_and(|l| !l.trim().is_empty())
            || e.id.is_some()
            || e.value.as_deref().is_some_and(|v| !v.is_empty())
            || !e.actions.is_empty()
            || e.states.checked.is_some())
}

/// One line for an element: `e12 button "Pay" id=pay t=till.pay`.
pub fn line(r: &str, e: &Element, key: Option<&str>) -> String {
    let mut s = format!("{r} {}", e.role.as_deref().unwrap_or("group"));
    if let Some(l) = e.label.as_deref().filter(|l| !l.trim().is_empty()) {
        s.push_str(&format!(" {:?}", short(l)));
    }
    if let Some(v) = e.value.as_deref().filter(|v| !v.is_empty()) {
        s.push_str(&format!(" value={:?}", short(v)));
    }
    if let Some(id) = &e.id {
        s.push_str(&format!(" id={id}"));
    }
    if let Some(k) = key {
        s.push_str(&format!(" t={k}"));
    }
    match e.states.checked {
        Some(true) => s.push_str(" checked"),
        Some(false) => s.push_str(" unchecked"),
        None => {}
    }
    if e.states.enabled == Some(false) {
        s.push_str(" disabled");
    }
    if e.states.focused == Some(true) {
        s.push_str(" focused");
    }
    if e.states.selected == Some(true) {
        s.push_str(" selected");
    }
    s
}

fn short(s: &str) -> String {
    cut(&s.split_whitespace().collect::<Vec<_>>().join(" "), 80)
}

/// An app's words within one of Rehearse's own sentences: in quotes, on one line, and not too long.
pub(crate) fn quoted(s: &str) -> String {
    format!("{:?}", cut(&s.split_whitespace().collect::<Vec<_>>().join(" "), 300))
}

/// Words with each web address cut before its `?` or `#`, and without what signs in to it: that is
/// where one holds a key or a password, and a page the run's settings. An address may hold almost any
/// character, another address too, so the cut goes on to the next space: more goes rather than less.
pub(crate) fn bare_addresses(words: &str) -> String {
    // Whether the `:` in `site` stands before a port, and no password: only of a host that is surely one.
    let has_port = |site: &str| {
        let host = |h: &str| h == "localhost" || h.parse::<std::net::Ipv4Addr>().is_ok() || h.starts_with('[');
        site.rsplit_once(':').is_some_and(|(h, port)| host(h) && port.parse::<u16>().is_ok())
    };
    let word = |piece: &str| {
        let word = piece.trim_end();
        let mut parts = word.split("://");
        let mut out = parts.next().unwrap_or_default().to_string();
        for address in parts {
            out.push_str("://");
            let site = &address[..address.find(['/', '?', '#']).unwrap_or(address.len())];
            // A password may have a `/` or a `?` of its own.
            let password = site.contains(':') && !has_port(site);
            let signs_in = if password { address.rfind('@') } else { site.rfind('@') };
            let shown = signs_in.map_or(address, |at| {
                out.push('…');
                &address[at..]
            });
            if let Some(end) = shown.find(['?', '#']) {
                out.push_str(&shown[..end]);
                out.push('…');
                break;
            }
            out.push_str(shown);
        }
        out + &piece[word.len()..]
    };
    words.split_inclusive(char::is_whitespace).map(word).collect()
}

/// Words of `most` characters at the most, with `…` for the rest.
pub(crate) fn cut(s: &str, most: usize) -> String {
    if s.chars().count() > most { format!("{}…", s.chars().take(most - 1).collect::<String>()) } else { s.into() }
}

/// A screen as data, for a client that draws it (Studio): its picture's
/// size, and each element worth showing, with where it is and the steps that fit it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenView {
    pub app: String,
    /// The picture's size in pixels, which the elements' rectangles are in.
    pub width: f64,
    pub height: f64,
    pub elements: Vec<ElementView>,
    /// What was seen, in short: two looks at an unchanged screen give the same.
    pub seen: String,
    /// A PNG; none when the driver takes no pictures.
    #[serde(skip)]
    pub picture: Option<Vec<u8>>,
}

/// An element of a [`ScreenView`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementView {
    #[serde(rename = "ref")]
    pub reference: String,
    /// How deep it sits among the elements shown.
    pub depth: usize,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The translation key that gives its words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
    pub states: States,
    pub rect: Rect,
    /// The selector a flow should use for it.
    pub selector: Selector,
    pub steps: Vec<FittingStep>,
}

/// A step that fits an element, with that element's selector.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FittingStep {
    pub step: Step,
    /// The verb's argument a person has yet to give: `to`, for `setText`; `file`, for `chooseFile`; `as`, for `read`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<&'static str>,
}

/// The step that gives files to the chooser a tap on this opens, in the tap's place.
pub(crate) fn choose_file_for(tap: &Step, tapped: &Selector) -> FittingStep {
    let choose = ChooseFile { selector: tapped.clone(), files: vec![Text(String::new())] };
    FittingStep { step: Step { kind: StepKind::ChooseFile(choose), ..tap.clone() }, needs: Some("file") }
}

/// The steps that fit an element, the likeliest first.
fn fitting(app: &str, on: Option<&str>, e: &Element, selector: &Selector) -> Vec<FittingStep> {
    let does = |a: &str| e.actions.iter().any(|x| x == a);
    let role = e.role.as_deref().unwrap_or_default();
    let selector = || selector.clone();
    let mut kinds: Vec<(StepKind, Option<&'static str>)> = Vec::new();
    if does("chooseFile") {
        let step = ChooseFile { selector: selector(), files: vec![Text(String::new())] };
        kinds.push((StepKind::ChooseFile(step), Some("file")));
    } else if does("setText") || role == "textField" {
        kinds.push((StepKind::SetText(SetText { selector: selector(), to: Text(String::new()) }), Some("to")));
    }
    if does("tap") {
        kinds.push((StepKind::Tap(Tap { selector: selector(), point: None }), None));
    }
    kinds.push((StepKind::See(See { selector: selector() }), None));
    kinds.push((StepKind::NotSee(NotSee { selector: selector() }), None));
    kinds.push((StepKind::Read(Read { selector: selector(), into: "value".into() }), Some("as")));
    if does("longPress") {
        kinds.push((StepKind::LongPress(LongPress { selector: selector(), point: None, duration: None }), None));
    }
    if does("doubleTap") && !crate::run::is_system(app) {
        kinds.push((StepKind::DoubleTap(DoubleTap { selector: selector(), point: None }), None));
    }
    if does("scroll") || role == "list" {
        kinds.push((StepKind::Scroll(Scroll { area: selector(), ..Scroll::default() }), None));
    }
    kinds.into_iter().map(|(kind, needs)| FittingStep { step: on_app(app, on, kind), needs }).collect()
}

/// A step as a flow writes it for this app: with the `on:` it needs, and
/// held in a `system:` step when it is the device's own screens.
fn on_app(app: &str, on: Option<&str>, kind: StepKind) -> Step {
    let mut s = Step::new(if crate::run::is_system(app) {
        StepKind::System(System::Step(Box::new(Step::new(kind))))
    } else {
        kind
    });
    s.on = on.map(String::from);
    s
}

/// The elements worth showing, as [`render`] chooses, orders and names them, but as data.
/// `on` is what a step for this app needs beside its verb, if anything.
pub(crate) fn elements(app: &str, on: Option<&str>, tree: &Tree, refs: &mut Refs, cx: MatchCx<'_>) -> Vec<ElementView> {
    let mut out = Vec::new();
    for (e, depth) in shown(tree) {
        let selector = selector_for(e, tree, cx);
        out.push(ElementView {
            reference: refs.name(app, e),
            depth,
            role: e.role.clone().unwrap_or_else(|| "group".into()),
            label: e.label.clone().filter(|l| !l.trim().is_empty()),
            value: e.value.clone().filter(|v| !v.is_empty()),
            hint: e.hint.clone(),
            id: e.id.clone(),
            t: cx.texts.and_then(|t| e.label.as_deref().and_then(|l| t.key_for(l, cx.locale))),
            states: e.states,
            rect: e.rect,
            steps: fitting(app, on, e, &selector),
            selector,
        });
    }
    out
}

/// The elements worth showing, each with its depth among them.
fn shown(tree: &Tree) -> Vec<(&Element, usize)> {
    let mut depth: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for e in &tree.elements {
        let parent_depth = e.parent.and_then(|p| depth.get(&p).copied());
        if worth_showing(e) {
            let d = parent_depth.map_or(0, |d| d + 1);
            depth.insert(e.node, d);
            out.push((e, d));
        } else if let Some(d) = parent_depth {
            // Left out: its children sit one below its shown parent, as if they were that parent's own.
            depth.insert(e.node, d);
        }
    }
    out
}

/// The tree as lines, indented by depth among the elements shown, each with its ref.
pub fn render(app: &str, tree: &Tree, refs: &mut Refs, texts: Option<&Texts>, locale: Option<&str>) -> Vec<String> {
    render_masked(app, tree, refs, texts, locale, None)
}

/// As [`render`], with every word an element holds put through `mask` first: a
/// line cuts and escapes its words, after which a secret in them may no longer read as itself.
pub(crate) fn render_masked(
    app: &str,
    tree: &Tree,
    refs: &mut Refs,
    texts: Option<&Texts>,
    locale: Option<&str>,
    mask: Option<&dyn Fn(&str) -> String>,
) -> Vec<String> {
    shown(tree)
        .into_iter()
        .map(|(e, d)| {
            let key = texts.and_then(|t| e.label.as_deref().and_then(|l| t.key_for(l, locale)));
            // Named by the element as it is, so it keeps the ref it has.
            let name = refs.name(app, e);
            let line = match mask {
                None => line(&name, e, key.as_deref()),
                Some(mask) => line(&name, &masked(e, mask), key.as_deref()),
            };
            format!("{}{line}", "  ".repeat(d))
        })
        .collect()
}

/// An element with every word it holds put through `mask`.
pub(crate) fn masked(e: &Element, mask: &dyn Fn(&str) -> String) -> Element {
    let m = |s: &Option<String>| s.as_deref().map(mask);
    Element { label: m(&e.label), value: m(&e.value), hint: m(&e.hint), id: m(&e.id), ..e.clone() }
}

/// What changed between two renderings: elements gone (`- …`), new (`+ …`),
/// and changed (`~ …`, as they are now), each by its ref.
pub fn changes(before: &[String], after: &[String]) -> Vec<String> {
    let trim = |s: &String| s.trim_start().to_string();
    let old: Vec<String> = before.iter().map(trim).collect();
    let new: Vec<String> = after.iter().map(trim).collect();
    let name = |l: &String| l.split_whitespace().next().unwrap_or_default().to_string();
    let old_refs: Vec<String> = old.iter().map(name).collect();
    let new_refs: Vec<String> = new.iter().map(name).collect();
    let mut out: Vec<String> =
        old.iter().filter(|l| !new.contains(l) && !new_refs.contains(&name(l))).map(|l| format!("- {l}")).collect();
    for l in new.iter().filter(|l| !old.contains(l)) {
        let mark = if old_refs.contains(&name(l)) { "~" } else { "+" };
        out.push(format!("{mark} {l}"));
    }
    out
}

/// The selector a flow should use for an element a session named by ref: its
/// `id`, else its translation key, else its words, else its role and words,
/// each only if it matches that element alone in this tree; else the
/// first of those that matches it, with an `index`.
///
/// What the app shows is data. A flow runs `${…}` as JavaScript and reads
/// `/…/` as a regular expression, so words that hold either never go into one:
/// the element is named some other way.
pub fn selector_for(e: &Element, tree: &Tree, cx: MatchCx<'_>) -> Selector {
    let mut tries: Vec<Selector> = Vec::new();
    let plain = |s: &str| !(s.contains("${") || s.len() >= 2 && s.starts_with('/') && s.ends_with('/'));
    let role = e.role.clone().filter(|r| plain(r));
    if let Some(id) = e.id.as_ref().filter(|i| plain(i)) {
        tries.push(Selector { id: Some(Text(id.clone())), ..Selector::default() });
    }
    let label = e.label.as_deref().filter(|l| !l.trim().is_empty());
    if let (Some(t), Some(l)) = (cx.texts, label) {
        if let Some(k) = t.key_for(l, cx.locale).filter(|k| plain(k)) {
            tries.push(Selector { t: Some(Text(k)), ..Selector::default() });
        }
    }
    if let Some(first) = label.map(|l| l.lines().next().unwrap_or(l).trim().to_string()).filter(|f| plain(f)) {
        tries.push(Selector { text: Some(TextMatch(Text(first.clone()))), ..Selector::default() });
        tries.push(Selector {
            text: Some(TextMatch(Text(first))),
            role: role.clone().map(Text),
            ..Selector::default()
        });
    }
    if let Some(r) = role {
        tries.push(Selector { role: Some(Text(r.clone())), ..Selector::default() });
    }
    for s in &tries {
        if let Ok(found) = select::find(tree, s, cx, true) {
            if found.len() == 1 && found[0].node == e.node {
                return s.clone();
            }
        }
    }
    for s in tries {
        if let Ok(found) = select::find(tree, &s, cx, true) {
            if let Some(i) = found.iter().position(|f| f.node == e.node) {
                return Selector { index: Some(i), ..s };
            }
        }
    }
    Selector::default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use rehearse_protocol::{Rect, States};

    fn el(node: u64, parent: Option<u64>, role: &str, label: Option<&str>, id: Option<&str>) -> Element {
        Element {
            node: NodeId(node),
            parent: parent.map(NodeId),
            id: id.map(String::from),
            role: Some(role.into()),
            label: label.map(String::from),
            rect: Rect { x: 0.0, y: node as f64 * 10.0, width: 100.0, height: 10.0 },
            actions: if role == "button" { vec!["tap".into()] } else { Vec::new() },
            ..Element::default()
        }
    }

    fn tree() -> Tree {
        Tree {
            elements: vec![
                el(1, None, "group", None, None),
                el(2, Some(1), "button", Some("Sign in"), Some("signIn")),
                el(3, Some(1), "button", Some("Item"), None),
                el(4, Some(1), "button", Some("Item"), None),
                Element {
                    states: States { checked: Some(true), ..States::default() },
                    ..el(5, Some(1), "checkbox", Some("Remember me"), None)
                },
            ],
            settled: true,
            origin: None,
        }
    }

    #[test]
    fn a_file_field_is_given_a_file_and_never_typed_into() {
        let mut field = el(1, None, "textField", Some("Upload"), Some("upload"));
        field.actions = vec!["tap".into(), "chooseFile".into()];
        let steps = fitting("app", None, &field, &Selector { id: Some("upload".into()), ..Selector::default() });
        assert_eq!((steps[0].step.kind.verb(), steps[0].needs), ("chooseFile", Some("file")));
        assert!(steps.iter().all(|s| s.step.kind.verb() != "setText"));
    }

    #[test]
    fn an_address_is_told_without_its_query_or_sign_in() {
        for (words, bare) in [
            (
                "404 https://a.example/x.js?key=s3cret\n at wss://b.example/#t0ken why? #1",
                "404 https://a.example/x.js…\n at wss://b.example/… why? #1",
            ),
            // Several, however they are joined.
            (
                r#"{"a":"https://a.example/x","b":"https://u:pw@b.example/y"}"#,
                r#"{"a":"https://a.example/x","b":"https://…@b.example/y"}"#,
            ),
            ("https://a.example/x,https://u:pw@b.example/y,1", "https://a.example/x,https://…@b.example/y,1"),
            ("https://a.example/x?k=1,https://u:pw@b.example/y", "https://a.example/x…"),
            ("https://a.example/x?next=https://b.example/y&token=s3cret", "https://a.example/x…"),
            // Characters that end no address: more goes rather than less.
            ("https://a.example/x,y?key=s3cret", "https://a.example/x,y…"),
            ("https://a.example/x?key=it's<s3cret>\"1 more", "https://a.example/x… more"),
            ("https://u:p'w/d?1#\"2@a.example/x", "https://…@a.example/x"),
            ("https://u:12/pw@a.example/x", "https://…@a.example/x"),
            ("https://u:/pw@a.example/x", "https://…@a.example/x"),
            ("https://key@a.example/x", "https://…@a.example/x"),
            ("https://a.example:8443/x", "https://a.example:8443/x"),
            ("http://localhost:5000/@me", "http://localhost:5000/@me"),
            ("at http://127.0.0.1:5000/app.js:1:55", "at http://127.0.0.1:5000/app.js:1:55"),
            ("http://127.0.0.1:5000/x?to=ada@b.example", "http://127.0.0.1:5000/x…"),
            ("https://a.example/@me", "https://a.example/@me"),
            ("no renderer, ada@b.example ://", "no renderer, ada@b.example ://"),
        ] {
            assert_eq!(bare_addresses(words), bare);
        }
    }

    #[test]
    fn the_view_leaves_out_wrappers_and_names_each_element_once() {
        let mut refs = Refs::default();
        let lines = render("app", &tree(), &mut refs, None, None);
        assert_eq!(
            lines,
            [
                "e1 button \"Sign in\" id=signIn",
                "e2 button \"Item\"",
                "e3 button \"Item\"",
                "e4 checkbox \"Remember me\" checked"
            ]
        );
        let again = render("app", &tree(), &mut refs, None, None);
        assert_eq!(lines, again, "the same elements keep their refs");
    }

    #[test]
    fn a_ref_stops_naming_an_element_that_changed() {
        let mut refs = Refs::default();
        render("app", &tree(), &mut refs, None, None);
        let t = tree();
        assert_eq!(refs.find("app", "e1", &t).unwrap().unwrap().node, NodeId(2));
        assert_eq!(refs.find("other", "e1", &t), Err(RefError::OtherApp("app".into())));
        assert_eq!(refs.find("app", "e99", &t), Err(RefError::Unknown));
        let mut changed = tree();
        changed.elements[1].role = Some("text".into());
        assert!(refs.find("app", "e1", &changed).unwrap().is_none(), "node 2 is now something else");
    }

    #[test]
    fn an_app_that_starts_again_takes_its_refs_with_it_and_no_other_apps() {
        let mut refs = Refs::default();
        render("app", &tree(), &mut refs, None, None);
        render("other", &tree(), &mut refs, None, None);
        refs.forget("app");
        assert_eq!(refs.find("app", "e1", &tree()), Err(RefError::Unknown));
        assert!(refs.find("other", "e5", &tree()).unwrap().is_some());
        let again = render("app", &tree(), &mut refs, None, None);
        assert_eq!(again[0], "e9 button \"Sign in\" id=signIn", "the numbers go on");
    }

    #[test]
    fn changes_are_elements_gone_new_and_changed() {
        let before =
            vec!["e1 button \"A\"".to_string(), "  e2 text \"B\"".to_string(), "e4 textField \"PIN\"".to_string()];
        let after = vec![
            "e1 button \"A\"".to_string(),
            "  e3 text \"C\"".to_string(),
            "e4 textField \"PIN\" value=\"12\"".to_string(),
        ];
        assert_eq!(
            changes(&before, &after),
            ["- e2 text \"B\"", "+ e3 text \"C\"", "~ e4 textField \"PIN\" value=\"12\""]
        );
    }

    #[test]
    fn the_selector_for_an_element_is_the_plainest_that_finds_it_alone() {
        let t = tree();
        let cx = MatchCx { texts: None, locale: None };
        assert_eq!(selector_for(&t.elements[1], &t, cx).describe(), "id=signIn");
        assert_eq!(selector_for(&t.elements[4], &t, cx).describe(), "text=\"Remember me\"");
        let second = selector_for(&t.elements[3], &t, cx);
        assert_eq!(second.index, Some(1), "two buttons say Item: the second by index");
    }

    #[test]
    fn what_an_app_shows_never_becomes_script_or_a_pattern_in_a_flow() {
        let cx = MatchCx { texts: None, locale: None };
        for words in ["${env.TOKEN}", "Total ${http.get('http://x')}", "/.*/"] {
            let t = Tree {
                elements: vec![
                    el(1, None, "group", None, None),
                    el(2, Some(1), "button", Some("Item"), None),
                    el(3, Some(1), "button", Some(words), Some(words)),
                ],
                settled: true,
                origin: None,
            };
            let s = selector_for(&t.elements[2], &t, cx);
            assert_eq!((s.id, s.text), (None, None), "{words}");
            assert_eq!(s.index, Some(1), "by its role and place");
            let twice = Tree {
                elements: vec![el(1, None, words, Some("Pay"), None), el(2, None, words, Some("Pay"), None)],
                settled: true,
                origin: None,
            };
            let s = selector_for(&twice.elements[1], &twice, cx);
            assert_eq!((s.role, s.index), (None, Some(1)), "a role is the app's word too");
        }
    }

    #[test]
    fn a_secret_is_masked_before_its_line_is_cut_or_escaped() {
        let long = format!("{} hunter2\"x and more", "word ".repeat(15));
        let t = Tree { elements: vec![el(1, None, "text", Some(&long), None)], settled: true, origin: None };
        let mask = |s: &str| s.replace("hunter2\"x", "***");
        let lines = render_masked("app", &t, &mut Refs::default(), None, None, Some(&mask));
        assert!(!lines[0].contains("hunt") && lines[0].contains("***"), "{}", lines[0]);
    }
}
