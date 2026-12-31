#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The schemas, held to the parsers: every verb has one, and what the
//! example app's flows hold passes; what the parser refuses, they refuse.

use std::path::{Path, PathBuf};

use rehearse_flow::{StepKind, schema};
use serde_json::Value;

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/flutter_driver/example")
}

fn yaml(text: &str) -> Value {
    serde_yaml_ng::from_str(text).unwrap()
}

fn errors(schema: &Value, doc: &Value) -> Vec<String> {
    let v = jsonschema::validator_for(schema).unwrap();
    v.iter_errors(doc).map(|e| format!("{e} at {}", e.instance_path())).collect()
}

fn yaml_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            yaml_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "yaml") {
            out.push(p);
        }
    }
}

#[test]
fn every_verb_has_a_schema() {
    for verb in StepKind::VERBS {
        assert!(schema::verb_schema(verb).is_some(), "`{verb}` has no schema");
    }
}

#[test]
fn the_example_apps_files_pass() {
    let mut files = Vec::new();
    yaml_files(&example().join("flows"), &mut files);
    assert!(files.len() >= 10, "{files:?}");
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let doc = yaml(&text);
        let s =
            if rehearse_flow::steps::StepsFile::is_steps_file(&text) { schema::steps_file() } else { schema::flow() };
        let e = errors(&s, &doc);
        assert!(e.is_empty(), "{}: {e:#?}", f.display());
    }
    let ws = yaml(&std::fs::read_to_string(example().join("rehearse.yaml")).unwrap());
    assert!(errors(&schema::workspace(), &ws).is_empty());
}

#[test]
fn the_example_products_files_pass() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for product in ["shop", "team"] {
        let dir = examples.join(product);
        let ws = yaml(&std::fs::read_to_string(dir.join("rehearse.yaml")).unwrap());
        let e = errors(&schema::workspace(), &ws);
        assert!(e.is_empty(), "{product}/rehearse.yaml: {e:#?}");
        let mut files = Vec::new();
        yaml_files(&dir.join("flows"), &mut files);
        assert!(!files.is_empty(), "{product} has flows");
        for f in &files {
            let e = errors(&schema::flow(), &yaml(&std::fs::read_to_string(f).unwrap()));
            assert!(e.is_empty(), "{}: {e:#?}", f.display());
        }
    }
}

#[test]
fn every_kind_of_step_passes_when_written_as_the_parser_takes_it() {
    let flow = r#"
name: all of it
apps:
  a: { windows: a.exe, android: { apk: a.apk, package: dev.a }, args: ["--x"], texts: "l10n/*.arb", permissions: { camera: allow } }
  b: till
  w: { web: site, driver: outside }
devices: { phone: { pin: "1234" } }
accounts:
  m: { post: "http://h/login", body: { user: m }, token: $.token }
setup:
  - start: [server]
    ready: { http: "http://localhost:8080/health", timeout: 20s }
vars: { n: 2 }
reverse: [9000]
steps:
  - { on: a, tap: { id: x } }
  - { on: a, tap: { point: "50%,50%" } }
  - { on: a, doubleTap: { text: Logo } }
  - { on: a, longPress: { id: row, duration: 1s } }
  - { on: a, swipe: left }
  - { on: a, swipe: { start: "1,1", end: "9,9", duration: 300ms } }
  - { on: a, scroll: { until: { text: Tea } } }
  - { on: a, scroll: up }
  - { on: a, setText: { id: pin, to: "1234" } }
  - { on: w, chooseFile: { id: upload, file: fixtures/a.csv } }
  - { on: w, chooseFile: { text: Import, file: [fixtures/a.csv, "${second}"] } }
  - { on: a, type: hello }
  - { on: a, erase: 4 }
  - { on: a, key: ctrl+s }
  - { on: a, see: { t: home.title, inside: { id: list } } }
  - { on: a, notSee: { text: "/Error.*/" } }
  - { on: a, read: { id: total, as: total } }
  - { on: a, screenshot: home }
  - { wait: 500ms }
  - { on: a, network: offline }
  - { run: [server, sales] }
  - { run: { command: [server, sales], as: sales } }
  - { repeat: { times: 2, steps: [ { on: a, tap: { id: x } } ] } }
  - { retry: { times: 2, file: shared/x.yaml } }
  - { on: a, flow: shared/sign-in.yaml }
  - { flow: { file: shared/sign-in.yaml, vars: { pin: "0000" } } }
  - { http: { get: "http://h/x", account: m, within: 10s, expect: [ { status: 200 }, { path: $.items, count: 2 } ], save: { id: $.id } } }
  - { script: scripts/x.js }
  - { eval: "${output.n = 1}" }
  - { check: "${output.n == 1}" }
  - { on: a, launch: }
  - { on: a, launch: { clearState: true } }
  - { on: a, stop: }
  - { on: a, kill: {} }
  - { on: a, clearState: }
  - { on: a, openLink: "myapp://x" }
  - { on: a, back: }
  - { on: a, permissions: { camera: deny } }
  - { system: pin }
  - { system: { pin: "0000" } }
  - { system: { tap: { id: "android:id/button1" } }, timeout: 5s }
  - { system: { key: lock } }
  - { location: "52.37,4.89" }
  - { travel: { route: ["52.37,4.89", { latitude: 52.38, longitude: 4.9 }], duration: 5s } }
  - { orientation: landscape }
  - { darkMode: true }
  - { on: a, window: { width: 800, height: 600 } }
  - { addMedia: [photos/a.jpg, photos/b.mp4] }
  - { on: a, clipboard: SAVE-10 }
  - { on: a, clipboard: { as: copied } }
  - { on: a, hideKeyboard: }
  - { on: a, paste: }
  - { on: a, see: { id: x }, when: { platform: android }, label: L, optional: true, timeout: 3s, settle: 1s }
  - { on: a, tap: { id: x }, say: { t: guide.pay }, show: { speak: Now pay., callout: { en: Card, de-DE: Karte } } }
  - { on: a, tap: { id: x }, say: Pay., show: { speak: false } }
  - { on: a, tap: { id: x }, say: Pay., show: { speak: { file: audio/pay.wav } } }
  - { on: a, tap: { id: x }, say: Pay., show: { speak: { file: { en: en/pay.wav, de: de/pay.wav }, words: { t: guide.pay } } } }
guide: { speak: { file: audio/hello.wav, words: Hello. } }
"#;
    let e = errors(&schema::flow(), &yaml(flow));
    assert!(e.is_empty(), "{e:#?}");
}

#[test]
fn what_the_parser_refuses_the_schema_refuses() {
    let s = schema::flow();
    let bad = |steps: &str| {
        let text = format!("name: x\napp: {{ windows: a.exe }}\nsteps:\n{steps}");
        assert!(!errors(&s, &yaml(&text)).is_empty(), "the schema let through: {steps}");
        assert!(rehearse_flow::Flow::from_yaml(&text).is_err(), "the parser let through: {steps}");
    };
    bad("  - tapp: { id: x }\n");
    bad("  - setText: { id: pin }\n");
    bad("  - tap: { id: x }\n    see: { id: y }\n");
    bad("  - tap: { idd: x }\n");
    bad("  - chooseFile: { id: upload }\n");
    bad("  - chooseFile: { file: a.csv }\n    see: { id: y }\n");
    bad("  - chooseFile: { id: upload, file: [] }\n");
    bad("  - network: sideways\n");
    bad("  - system: { wait: 1s }\n");
    bad("  - permissions: { camera: maybe }\n");
    bad("  - tap: { id: x }\n    say: Pay.\n    show: { speak: true }\n");
    bad("  - tap: { id: x }\n    say: Pay.\n    show: { speak: { file: a.wav, volume: 1 } }\n");
    assert!(!errors(&schema::workspace(), &yaml("flowz: []")).is_empty());
    for (voice, fine) in [
        ("{ voice: abc }", true),
        ("{ provider: system }", true),
        ("{ provider: openai, url: http://localhost:8880/v1, model: kokoro, voice: af_heart }", true),
        ("{ provider: elevenlabs }", false),
        ("{ provider: other, voice: abc }", false),
    ] {
        let text = format!("guide: {{ voice: {voice} }}");
        assert_eq!(errors(&schema::workspace(), &yaml(&text)).is_empty(), fine, "{voice}");
        assert_eq!(rehearse_flow::Workspace::from_yaml(&text).is_ok(), fine, "{voice}");
    }
}
