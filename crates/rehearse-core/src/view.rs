//! What a session shows an agent: the tree as short lines, each element
//! named by a ref (`e12`), and, when a step used a ref, the selector a flow
//! should use for that element instead.

use std::collections::BTreeMap;

use rehearse_flow::{SYSTEM, Selector, Text, TextMatch};
use rehearse_protocol::{Element, NodeId, Tree};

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
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 80 { format!("{}…", one.chars().take(79).collect::<String>()) } else { one }
}

/// The tree as lines, indented by depth among the elements shown, each with its ref.
pub fn render(app: &str, tree: &Tree, refs: &mut Refs, texts: Option<&Texts>, locale: Option<&str>) -> Vec<String> {
    let mut depth: BTreeMap<NodeId, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for e in &tree.elements {
        let parent_depth = e.parent.and_then(|p| depth.get(&p).copied());
        if worth_showing(e) {
            let d = parent_depth.map_or(0, |d| d + 1);
            depth.insert(e.node, d);
            let key = texts.and_then(|t| e.label.as_deref().and_then(|l| t.key_for(l, locale)));
            out.push(format!("{}{}", "  ".repeat(d), line(&refs.name(app, e), e, key.as_deref())));
        } else if let Some(d) = parent_depth {
            // Left out: its children sit one below its shown parent, as if they were that parent's own.
            depth.insert(e.node, d);
        }
    }
    out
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
pub fn selector_for(e: &Element, tree: &Tree, cx: MatchCx<'_>) -> Selector {
    let mut tries: Vec<Selector> = Vec::new();
    if let Some(id) = &e.id {
        tries.push(Selector { id: Some(Text(id.clone())), ..Selector::default() });
    }
    let label = e.label.as_deref().filter(|l| !l.trim().is_empty());
    if let (Some(t), Some(l)) = (cx.texts, label) {
        if let Some(k) = t.key_for(l, cx.locale) {
            tries.push(Selector { t: Some(Text(k)), ..Selector::default() });
        }
    }
    if let Some(l) = label {
        let first = l.lines().next().unwrap_or(l).trim().to_string();
        tries.push(Selector { text: Some(TextMatch(Text(first.clone()))), ..Selector::default() });
        tries.push(Selector {
            text: Some(TextMatch(Text(first))),
            role: e.role.clone().map(Text),
            ..Selector::default()
        });
    }
    if let Some(r) = &e.role {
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
}
