//! JSON Schemas for flows, steps files and the workspace, for editors and
//! agents. Written here, beside the parsers they describe; the tests hold
//! them to the parsers (every verb has one, every example flow passes).

use serde_json::{Value, json};

use crate::{Captions, GuideLook, StepKind, Workspace};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// A length of time: `500ms`, `10s`, `2m`.
fn dur() -> Value {
    json!({ "type": "string", "pattern": "^[0-9]+(\\.[0-9]+)?(ms|s|m|h)$", "description": "A length of time: 500ms, 10s, 2m" })
}

fn strings() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

fn direction() -> Value {
    json!({ "enum": ["up", "down", "left", "right"] })
}

/// A point: `"50%,50%"`, or pixels `"120,300"`.
fn point() -> Value {
    json!({ "type": "string", "description": "A point: \"50%,50%\", or pixels \"120,300\"" })
}

/// A place: `"52.37,4.89"`, or `{ latitude, longitude }`.
fn place() -> Value {
    json!({ "oneOf": [
        { "type": "string", "pattern": "^ *-?[0-9]+(\\.[0-9]+)? *, *-?[0-9]+(\\.[0-9]+)? *$", "description": "\"latitude,longitude\" in degrees" },
        {
            "type": "object",
            "properties": { "latitude": { "type": "number", "minimum": -90, "maximum": 90 }, "longitude": { "type": "number", "minimum": -180, "maximum": 180 } },
            "required": ["latitude", "longitude"],
            "additionalProperties": false
        }
    ] })
}

/// A program and its arguments, with no shell; or one list per OS.
fn command() -> Value {
    json!({ "oneOf": [
        strings(),
        { "type": "object", "properties": { "windows": strings(), "unix": strings() }, "additionalProperties": false }
    ] })
}

/// The selector's keys and their types, as `Selector::KEYS` lists them.
fn selector_properties() -> serde_json::Map<String, Value> {
    let s = |d: &str| text(d);
    let b = |d: &str| json!({ "type": "boolean", "description": d });
    let nested = json!({ "$ref": "#/$defs/selector" });
    let mut p = serde_json::Map::new();
    p.insert("id".into(), s("The identifier the app gave the element: Semantics(identifier: …)"));
    p.insert("t".into(), s("A translation key: the words it gives in the app's language"));
    p.insert("text".into(), s("The element's words, whole or one line; /a regular expression/ between slashes"));
    p.insert("role".into(), json!({ "enum": ["button", "textField", "checkbox", "radio", "switch", "slider", "link", "image", "header", "list", "text", "group"] }));
    p.insert("value".into(), s("The element's value: a field's text"));
    p.insert("enabled".into(), b("Its state"));
    p.insert("checked".into(), b("Its state"));
    p.insert("focused".into(), b("Its state"));
    p.insert("selected".into(), b("Its state"));
    for k in ["below", "above", "leftOf", "rightOf", "inside", "contains"] {
        p.insert(k.into(), nested.clone());
    }
    for k in ["width", "height", "tolerance"] {
        p.insert(k.into(), json!({ "type": "number" }));
    }
    p.insert(
        "index".into(),
        json!({ "type": "integer", "minimum": 0, "description": "Which one, from 0, when several match" }),
    );
    p.insert("ref".into(), s("In a session only: an element a tree listed (e12)"));
    p
}

/// A selector's keys with a step's own arguments beside them.
fn selector_and(args: Value, required: &[&str]) -> Value {
    let mut props = selector_properties();
    if let Value::Object(a) = args {
        props.extend(a);
    }
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

/// A verb that takes nothing: `- stop:` or `- stop: {}`.
fn nothing() -> Value {
    json!({ "oneOf": [{ "type": "null" }, { "type": "object", "maxProperties": 0 }] })
}

fn steps_ref() -> Value {
    json!({ "type": "array", "items": { "$ref": "#/$defs/step" } })
}

fn permission() -> Value {
    json!({ "enum": ["allow", "deny", "ask"] })
}

fn http_methods(mut rest: serde_json::Map<String, Value>) -> Value {
    for m in crate::steps::METHODS {
        rest.insert((*m).into(), text("The address"));
    }
    json!({
        "type": "object",
        "properties": rest,
        "minProperties": 1,
        "additionalProperties": false
    })
}

/// The schema of a verb's value, for every verb there is.
pub fn verb_schema(verb: &str) -> Option<Value> {
    let condition = json!({ "$ref": "#/$defs/condition" });
    Some(match verb {
        "tap" | "doubleTap" => selector_and(json!({ "point": point() }), &[]),
        "longPress" => selector_and(json!({ "point": point(), "duration": dur() }), &[]),
        "swipe" => json!({ "oneOf": [direction(), {
            "type": "object",
            "properties": { "direction": direction(), "start": point(), "end": point(), "from": { "$ref": "#/$defs/selector" }, "duration": dur() },
            "additionalProperties": false
        }] }),
        "scroll" => {
            json!({ "oneOf": [direction(), selector_and(json!({ "direction": direction(), "until": { "$ref": "#/$defs/selector" } }), &[])] })
        }
        "setText" => selector_and(json!({ "to": text("The text the field ends with") }), &["to"]),
        "chooseFile" => {
            let file = || text("A file, named from the workspace's folder");
            let files = json!({ "oneOf": [file(), { "type": "array", "items": file(), "minItems": 1 }] });
            selector_and(json!({ "file": files }), &["file"])
        }
        "type" => text("Text typed into the field that has the focus"),
        "erase" => json!({ "oneOf": [{ "type": "null" }, { "type": "integer", "minimum": 1, "maximum": 10000 }] }),
        "key" => text("A key or a chord: enter, tab, escape, ctrl+s; in a system step also back, home, lock…"),
        "see" | "notSee" => selector_and(json!({}), &[]),
        "read" => selector_and(json!({ "as": text("The variable it goes into") }), &["as"]),
        "screenshot" => json!({ "oneOf": [text("The picture's name, in the results"), {
            "type": "object",
            "properties": { "name": text("The picture's name"), "of": { "$ref": "#/$defs/selector" } },
            "required": ["name"],
            "additionalProperties": false
        }] }),
        "matchScreenshot" => {
            json!({ "oneOf": [text("The kept picture's name: screenshots/<name>.png beside the flow"), {
            "type": "object",
            "properties": {
                "name": text("The kept picture's name"),
                "of": { "$ref": "#/$defs/selector" },
                "tolerance": { "type": "number", "minimum": 0, "maximum": 100, "description": "The percentage of pixels that may differ" }
            },
            "required": ["name"],
            "additionalProperties": false
        }] })
        }
        "wait" => dur(),
        "network" => json!({ "enum": ["offline", "online"] }),
        "run" => json!({ "oneOf": [command(), {
            "type": "object",
            "properties": { "command": command(), "cwd": text("Its folder"), "as": text("The variable its output goes into") },
            "required": ["command"],
            "additionalProperties": false
        }] }),
        "repeat" => json!({
            "type": "object",
            "properties": { "times": { "type": "integer", "minimum": 1 }, "while": condition, "steps": steps_ref() },
            "required": ["steps"],
            "additionalProperties": false
        }),
        "retry" => json!({
            "type": "object",
            "properties": { "times": { "type": "integer", "minimum": 1, "maximum": 10 }, "steps": steps_ref(), "file": text("A steps file") },
            "required": ["times"],
            "additionalProperties": false
        }),
        "flow" => json!({ "oneOf": [text("A steps file"), {
            "type": "object",
            "properties": { "file": text("A steps file"), "steps": steps_ref(), "vars": { "type": "object" } },
            "additionalProperties": false
        }] }),
        "http" => {
            let expect = json!({
                "type": "object",
                "properties": {
                    "status": { "type": "integer" },
                    "path": text("A JSONPath (RFC 9535) into the answer"),
                    "equals": {},
                    "matches": text("A regular expression the value matches, whole"),
                    "count": { "type": "integer", "minimum": 0 },
                    "exists": { "type": "boolean" }
                },
                "additionalProperties": false
            });
            let mut rest = serde_json::Map::new();
            rest.insert("headers".into(), json!({ "type": "object", "additionalProperties": { "type": "string" } }));
            rest.insert("body".into(), json!({}));
            rest.insert("account".into(), text("An account under `accounts:`"));
            rest.insert("within".into(), dur());
            rest.insert("timeout".into(), dur());
            rest.insert("expect".into(), json!({ "type": "array", "items": expect }));
            rest.insert("save".into(), json!({ "type": "object", "additionalProperties": { "type": "string" } }));
            http_methods(rest)
        }
        "script" => json!({ "oneOf": [text("A JavaScript file"), {
            "type": "object",
            "properties": { "file": text("A JavaScript file"), "vars": { "type": "object" } },
            "required": ["file"],
            "additionalProperties": false
        }] }),
        "eval" => text("A JavaScript expression run for what it does to `output`: ${output.total = 2}"),
        "check" => text("A JavaScript expression that must be true: ${output.total == 2}"),
        "launch" => json!({ "oneOf": [{ "type": "null" }, {
            "type": "object",
            "properties": { "clearState": { "type": "boolean" }, "args": strings() },
            "additionalProperties": false
        }] }),
        "stop" | "kill" | "clearState" | "back" => nothing(),
        "openLink" => json!({ "oneOf": [text("A link: myapp://orders/42"), {
            "type": "object", "properties": { "link": text("A link") }, "required": ["link"], "additionalProperties": false
        }] }),
        "permissions" => json!({ "type": "object", "additionalProperties": permission(), "minProperties": 1 }),
        "location" => place(),
        "travel" => json!({
            "type": "object",
            "properties": { "route": { "type": "array", "items": place(), "minItems": 2 }, "duration": dur() },
            "required": ["route"],
            "additionalProperties": false
        }),
        "orientation" => json!({ "enum": ["portrait", "landscape"] }),
        "darkMode" => json!({ "type": "boolean" }),
        "window" => json!({
            "type": "object",
            "properties": {
                "width": { "type": "integer", "minimum": 100, "maximum": 10000 },
                "height": { "type": "integer", "minimum": 100, "maximum": 10000 }
            },
            "required": ["width", "height"],
            "additionalProperties": false
        }),
        "addMedia" => {
            json!({ "oneOf": [text("A picture or video file"), { "type": "array", "items": text("A file"), "minItems": 1 }] })
        }
        "clipboard" => json!({ "oneOf": [
            text("Text put on the clipboard"),
            { "type": "number" },
            { "type": "object", "properties": { "as": text("The variable the clipboard's text goes into") }, "required": ["as"], "additionalProperties": false }
        ] }),
        "ai" => json!({ "oneOf": [
            { "type": "object", "properties": { "see": text("What should be true of the screen, as a person would say it") }, "required": ["see"], "additionalProperties": false },
            { "type": "object", "properties": { "noDefects": { "const": true, "description": "Nothing cut off, overlapping, unreadable or untranslated" } }, "required": ["noDefects"], "additionalProperties": false },
            { "type": "object", "properties": { "read": text("What to read off the screen"), "as": text("The variable it goes into") }, "required": ["read", "as"], "additionalProperties": false }
        ] }),
        "hideKeyboard" | "paste" => nothing(),
        "system" => json!({ "oneOf": [
            { "const": "pin" },
            { "type": "object", "properties": { "dismiss": { "enum": crate::steps::Dialog::NAMES } }, "required": ["dismiss"], "additionalProperties": false },
            { "type": "object", "properties": { "pin": text("A PIN to type") }, "required": ["pin"], "additionalProperties": false },
            { "$ref": "#/$defs/systemStep" }
        ] }),
        _ => return None,
    })
}

/// Words, words per language, or a key from the app's translation files; and what else the key takes.
fn say_or(about: &str, more: Vec<Value>) -> Value {
    let mut of = vec![
        text(about),
        json!({ "type": "object", "properties": { "t": text("A key from the app's translation files") }, "required": ["t"], "additionalProperties": false }),
        per_language("Words per language: { en: …, de: … }"),
    ];
    of.extend(more);
    json!({ "oneOf": of })
}

/// A text for each language, by its code (`de`, `pt-BR`): no other key a map may have looks like one.
fn per_language(about: &str) -> Value {
    json!({ "type": "object", "propertyNames": { "pattern": "^[A-Za-z]{2,3}([-_]|$)" }, "additionalProperties": { "type": "string" }, "minProperties": 1, "description": about })
}

/// What is heard in place of a guide's own words.
fn speak(about: &str) -> Value {
    let recording = json!({
        "type": "object",
        "properties": {
            "file": { "oneOf": [
                text("A sound file from the workspace's folder: MP3, M4A, WAV, OGG or FLAC"),
                per_language("A file per language: { en: …, de: … }")
            ] },
            "words": say("What it says, for the subtitles, where that is not what the guide shows")
        },
        "required": ["file"],
        "additionalProperties": false,
        "description": "A recording of your own"
    });
    say_or(about, vec![json!({ "const": false }), recording])
}

fn share(about: &str) -> Value {
    json!({ "type": "number", "minimum": 0, "maximum": 1, "description": about })
}

fn say(about: &str) -> Value {
    say_or(about, Vec::new())
}

fn blur(about: &str) -> Value {
    json!({ "type": "array", "items": { "$ref": "#/$defs/selector" }, "minItems": 1, "description": about })
}

/// How a guide shows a step.
fn show() -> Value {
    json!({
        "type": "object",
        "description": "How a guide shows the step",
        "properties": {
            "zoom": { "oneOf": [{ "type": "number", "minimum": 1, "maximum": 3 }, { "const": false }], "description": "How close a video looks at the element: 1 to 3, or false for the whole screen" },
            "hold": dur(),
            "callout": say("Words beside the element, in a video"),
            "dim": { "type": "boolean", "description": "Darken all but the element, in a video" },
            "blur": blur("What the step's pictures don't show"),
            "speak": speak("What a video says in place of `say`")
        },
        "minProperties": 1,
        "additionalProperties": false
    })
}

/// A step: one verb, and the keys beside it.
fn step_schema() -> Value {
    let modifiers = json!({
        "on": text("Which app, when the flow has several"),
        "timeout": dur(),
        "settle": dur(),
        "when": { "$ref": "#/$defs/condition" },
        "label": text("Its name in the report"),
        "say": say("What a guide says for the step: Markdown, ${label} the words of the element it touches"),
        "show": { "$ref": "#/$defs/show" },
        "optional": { "type": "boolean" }
    });
    let alternatives: Vec<Value> = StepKind::VERBS
        .iter()
        .filter_map(|verb| {
            let mut props = modifiers.as_object().cloned().unwrap_or_default();
            props.insert((*verb).into(), verb_schema(verb)?);
            Some(json!({ "type": "object", "properties": props, "required": [verb], "additionalProperties": false }))
        })
        .collect();
    json!({ "oneOf": alternatives })
}

/// What a `system:` step may hold: one of its verbs, with no keys beside it.
fn system_step_schema() -> Value {
    let alternatives: Vec<Value> = crate::steps::System::VERBS
        .iter()
        .filter_map(|verb| {
            let mut props = serde_json::Map::new();
            props.insert((*verb).into(), verb_schema(verb)?);
            Some(json!({ "type": "object", "properties": props, "required": [verb], "additionalProperties": false }))
        })
        .collect();
    json!({ "oneOf": alternatives })
}

fn defs() -> Value {
    let condition = json!({ "oneOf": [
        text("A JavaScript expression: ${attempts < 3}"),
        {
            "type": "object",
            "properties": {
                "see": { "$ref": "#/$defs/selector" },
                "notSee": { "$ref": "#/$defs/selector" },
                "platform": { "enum": Workspace::PLATFORMS },
                "true": text("A JavaScript expression")
            },
            "additionalProperties": false
        }
    ] });
    let android = json!({
        "type": "object",
        "properties": { "apk": text("The APK, built from lib/main_rehearse.dart"), "package": text("Its package name") },
        "required": ["apk", "package"],
        "additionalProperties": false
    });
    let ios = json!({
        "type": "object",
        "properties": {
            "app": text("The .app folder, built for the simulator from lib/main_rehearse.dart"),
            "bundle": text("Its bundle identifier"),
            "device": text("The .app folder built for real iPhones (build/ios/iphoneos/Runner.app), signed by Xcode for the one on this Mac's cable")
        },
        "required": ["app", "bundle"],
        "additionalProperties": false
    });
    let app = json!({
        "type": "object",
        "properties": {
            "windows": text("The executable"),
            "macos": text("The executable"),
            "linux": text("The executable"),
            "android": android,
            "ios": ios,
            "web": text("A web build: the folder `flutter build web` made (or any site's, with `driver: outside`), or the address it is served at"),
            "args": strings(),
            "texts": text("The app's translation files, as a pattern: lib/l10n/*.arb"),
            "data": { "type": "object", "additionalProperties": strings() },
            "device": text("A device under `devices:`"),
            "user": text("Whose phone it is on, where one Android device stands for several people's: an Android user by name (`staff`), made for the flow when there is none. Without it, the device's first user's"),
            "keepState": { "type": "boolean" },
            "permissions": { "type": "object", "additionalProperties": permission() },
            "driver": { "enum": ["rehearse", "outside"], "description": "Its own rehearse_driver (the default), or the platform's outside driver, for an app without it: any web page, a Windows, macOS, Android or iOS app" }
        },
        "additionalProperties": false
    });
    let setup = json!({
        "type": "object",
        "properties": {
            "run": command(),
            "start": command(),
            "cwd": text("Its folder"),
            "ready": {
                "type": "object",
                "properties": { "http": text("An address that answers when it is ready"), "port": { "type": "integer" }, "line": text("A line it prints when ready"), "timeout": dur() },
                "additionalProperties": false
            }
        },
        "additionalProperties": false
    });
    let account = http_methods({
        let mut rest = serde_json::Map::new();
        rest.insert("headers".into(), json!({ "type": "object", "additionalProperties": { "type": "string" } }));
        rest.insert("body".into(), json!({}));
        rest.insert("token".into(), text("A JSONPath to the token in the sign-in answer"));
        rest.insert("header".into(), text("The header the token goes in, as it is"));
        rest
    });
    json!({
        "selector": { "type": "object", "properties": selector_properties(), "additionalProperties": false },
        "condition": condition,
        "step": step_schema(),
        "systemStep": system_step_schema(),
        "app": app,
        "appOrName": { "oneOf": [text("An app under the workspace's `apps:`"), { "$ref": "#/$defs/app" }] },
        "setup": setup,
        "account": account,
        "dur": dur(),
        "guide": guide(),
        "show": show()
    })
}

/// A flow file.
pub fn flow() -> Value {
    json!({
        "$schema": DRAFT,
        "$id": "https://github.com/hannyprastya/rehearse/schema/flow.schema.json",
        "title": "Rehearse flow",
        "type": "object",
        "properties": {
            "name": text("What the flow does"),
            "tags": strings(),
            "properties": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Facts about the flow, written into junit.xml" },
            "video": { "type": "boolean", "description": "A video of the screen for the whole flow, in the results" },
            "guide": { "$ref": "#/$defs/guide" },
            "app": { "$ref": "#/$defs/appOrName" },
            "apps": { "type": "object", "additionalProperties": { "$ref": "#/$defs/appOrName" } },
            "devices": { "type": "object", "additionalProperties": {
                "type": "object",
                "properties": { "pin": { "type": "string", "pattern": "^[0-9]{4,16}$" }, "platform": { "enum": Workspace::PLATFORMS } },
                "additionalProperties": false
            } },
            "setup": { "type": "array", "items": { "$ref": "#/$defs/setup" } },
            "vars": { "type": "object" },
            "accounts": { "type": "object", "additionalProperties": { "$ref": "#/$defs/account" } },
            "reverse": { "type": "array", "items": { "type": "integer" } },
            "steps": { "type": "array", "items": { "$ref": "#/$defs/step" }, "minItems": 1 },
            "teardown": { "type": "array", "items": { "$ref": "#/$defs/step" } }
        },
        "required": ["name", "steps"],
        "additionalProperties": false,
        "$defs": defs()
    })
}

/// A steps file: steps flows call with `flow:`.
pub fn steps_file() -> Value {
    json!({
        "$schema": DRAFT,
        "$id": "https://github.com/hannyprastya/rehearse/schema/steps.schema.json",
        "title": "Rehearse steps file",
        "type": "object",
        "properties": {
            "name": text("What the steps do"),
            "vars": { "type": "object", "description": "Defaults, for variables with no value yet" },
            "steps": { "type": "array", "items": { "$ref": "#/$defs/step" }, "minItems": 1 }
        },
        "required": ["steps"],
        "additionalProperties": false,
        "$defs": defs()
    })
}

/// The workspace file, `rehearse.yaml`.
pub fn workspace() -> Value {
    let timeouts = json!({
        "type": "object",
        "properties": { "step": dur(), "settle": dur(), "launch": dur(), "ready": dur(), "command": dur(), "script": dur() },
        "additionalProperties": false
    });
    json!({
        "$schema": DRAFT,
        "$id": "https://github.com/hannyprastya/rehearse/schema/workspace.schema.json",
        "title": "Rehearse workspace (rehearse.yaml)",
        "type": "object",
        "properties": {
            "name": text("The suite's name, in junit.xml"),
            "flows": strings(),
            "apps": { "type": "object", "additionalProperties": { "$ref": "#/$defs/app" } },
            "setup": { "type": "array", "items": { "$ref": "#/$defs/setup" } },
            "reverse": { "type": "array", "items": { "type": "integer" } },
            "order": strings(),
            "accounts": { "type": "object", "additionalProperties": { "$ref": "#/$defs/account" } },
            "vars": { "type": "object" },
            "env": strings(),
            "secrets": strings(),
            "output": text("Where results go"),
            "timeouts": timeouts,
            "guide": { "$ref": "#/$defs/guide" },
            "ai": {
                "type": "object",
                "description": "The model `ai:` steps ask; the screen's picture and tree go to it",
                "properties": {
                    "provider": { "enum": crate::AiSpec::PROVIDERS },
                    "model": text("The model: claude-opus-5-5 when none, for anthropic; openai's and google's must be named"),
                    "keyEnv": text("The environment variable the key is read from: ANTHROPIC_API_KEY, OPENAI_API_KEY or GEMINI_API_KEY when none; an openai server on this machine needs none"),
                    "url": text("The API's address: for openai, the base its paths start from, /v1 included (http://localhost:11434/v1); for google, the version's (https://generativelanguage.googleapis.com/v1beta)")
                },
                "additionalProperties": false
            },
            "screenshots": { "enum": ["all", "failures", "none"] },
            "continueOnFailure": { "type": "boolean" },
            "retries": { "type": "integer", "minimum": 0, "description": "How many more times a flow that failed runs, from a fresh start; one that passes then is marked flaky. 0 when not given" },
            "failOnAppError": { "type": "boolean" },
            "tags": tag_filter(),
            "environment": text("The environment used when none is asked for"),
            "environments": { "type": "object", "propertyNames": { "pattern": "^[A-Za-z0-9_][A-Za-z0-9_-]*$" }, "additionalProperties": environment_body(), "description": "Where the flows run, and what differs there; one may have a file of its own instead, rehearse.<name>.yaml" },
            "platform": { "enum": Workspace::PLATFORMS },
            "plans": {
                "type": "object",
                "description": "Named sets of flows, each with what it runs with: rehearse test --plan <name>",
                "propertyNames": { "pattern": "^[A-Za-z0-9_][A-Za-z0-9_-]*$" },
                "additionalProperties": plan()
            }
        },
        "additionalProperties": false,
        "$defs": defs()
    })
}

/// One plan: which flows, and what they run with.
fn plan() -> Value {
    json!({
        "type": "object",
        "required": ["flows"],
        "properties": {
            "flows": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Files, folders or globs, from the workspace's folder" },
            "tags": tag_filter(),
            "environment": text("The environment it runs in, unless one is asked for"),
            "platform": { "enum": Workspace::PLATFORMS },
            "devices": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Which real device each name in its flows' devices: is, as --device says: phone: emulator-5554" },
            "vars": { "type": "object", "description": "Over the workspace's and the environment's" },
            "order": strings(),
            "retries": { "type": "integer", "minimum": 0, "description": "In place of the workspace's retries" }
        },
        "additionalProperties": false
    })
}

/// Which flows run, by their tags.
fn tag_filter() -> Value {
    json!({
        "type": "object",
        "description": "Which flows run, by their tags",
        "properties": { "include": strings(), "exclude": strings() },
        "additionalProperties": false
    })
}

/// What differs in one environment.
fn environment_body() -> Value {
    json!({
        "type": "object",
        "properties": {
            "vars": { "type": "object", "description": "Over the workspace's own, by name" },
            "tags": tag_filter(),
            "agents": { "type": "boolean", "description": "Whether an agent may take steps here; true when not given" }
        },
        "additionalProperties": false
    })
}

/// An environment's own file, `rehearse.<name>.yaml`.
pub fn environment() -> Value {
    let mut s = environment_body();
    s["$schema"] = DRAFT.into();
    s["$id"] = "https://github.com/hannyprastya/rehearse/schema/environment.schema.json".into();
    s["title"] = "Rehearse environment (rehearse.<name>.yaml)".into();
    s
}

/// A flow's `guide:`, or the workspace's: a title and an opening, and how its video looks.
fn guide() -> Value {
    let colour = "^#[0-9a-fA-F]{6}$";
    json!({
        "type": "object",
        "properties": {
            "title": text("The guide's heading; the flow's name when none"),
            "intro": text("Markdown before the first step"),
            "blur": blur("What none of its pictures shows, on any screen"),
            "style": text("The video's design: guide (calm, the default), promo (lively), or a folder of the workspace with a style.css"),
            "frame": { "enum": ["auto", "phone", "browser", "window", "none"], "description": "Around the screen in a video" },
            "pointer": { "enum": ["auto", "finger", "cursor", "none"], "description": "What touches, in a video" },
            "theme": { "enum": ["light", "dark"], "description": "The style's own when none" },
            "accent": { "type": "string", "pattern": colour, "description": "The highlight's and the captions' colour" },
            "background": text("Behind the screen: a colour such as #101426, or a picture from the workspace's folder"),
            "font": text("A font family for the words"),
            "captions": captions(),
            "size": { "enum": GuideLook::SIZES.map(|(name, _)| name), "description": "The video's; 1080p when none" },
            "fps": { "enum": [30, 60], "description": "Frames a second; 30 when none" },
            "pace": { "type": "number", "minimum": 1, "maximum": 30, "description": "Seconds a step holds; by its words when none" },
            "titleCard": { "type": "boolean", "description": "The title card before the steps" },
            "endCard": { "type": "boolean", "description": "The end card after them" },
            "done": { "oneOf": [
                text("The end card's words; Done in English when none"),
                { "type": "object", "additionalProperties": { "type": "string" }, "description": "Words per language: { en: …, de: … }" }
            ] },
            "logo": text("A picture for the title card, from the workspace's folder"),
            "music": music(),
            "voice": voice(),
            "speak": speak("What a video says over its title card, in place of the title and the intro")
        },
        "additionalProperties": false
    })
}

/// Where a guide video's words are, and how they are set.
fn captions() -> Value {
    let (least, most) = Captions::SIZES;
    let at = json!({ "enum": Captions::PLACES, "description": "Where the words are: beside a phone and below the rest, when auto" });
    json!({ "oneOf": [at.clone(), {
        "type": "object",
        "properties": {
            "at": at,
            "style": { "enum": Captions::STYLES, "description": "bar (a dark bar), title (no box), lower (to the left, under the app's edge) or card (a light card); the video's style has its own when none" },
            "size": { "type": "number", "minimum": least, "maximum": most, "description": "1 is the style's own" },
            "count": { "type": "boolean", "description": "The step's number, of how many" }
        },
        "additionalProperties": false
    }] })
}

/// Music under a guide's video.
fn music() -> Value {
    json!({ "oneOf": [{ "const": false }, {
        "type": "object",
        "properties": {
            "file": text("A sound file from the workspace's folder: MP3, M4A, WAV, OGG or FLAC"),
            "volume": share("0.25 when none; lower by itself while a voice speaks")
        },
        "required": ["file"],
        "additionalProperties": false
    }], "description": "Music under the video" })
}

/// Who speaks a guide's words.
fn voice() -> Value {
    let settings = json!({
        "type": "object",
        "properties": {
            "stability": share("0 (varied) to 1 (even)"),
            "similarity": share("How close to the voice it was made from"),
            "style": share("How much of the voice's own style"),
            "speed": { "type": "number", "minimum": 0.5, "maximum": 2, "description": "1 is the voice's own; 0.7 to 1.2 at ElevenLabs" },
            "pitch": { "type": "number", "minimum": -20, "maximum": 20, "description": "In semitones, Google's voices alone; 0 is the voice's own" }
        },
        "additionalProperties": false,
        "description": "All but speed and pitch are ElevenLabs' alone"
    });
    json!({ "oneOf": [{ "const": false }, {
        "type": "object",
        "properties": {
            "provider": { "enum": crate::VoiceSpec::PROVIDERS, "description": "elevenlabs when none; google: Google Cloud's text to speech; system: a voice this machine has, nothing sent; openai: a server that speaks OpenAI's speech API, at url" },
            "voice": { "oneOf": [
                text("The voice's name (Google's whole: de-DE-Neural2-F), or its id at ElevenLabs; the machine's own for the language when none"),
                { "type": "object", "additionalProperties": { "type": "string" }, "description": "A voice per language: { en: …, de: … }" }
            ] },
            "model": text("eleven_multilingual_v2 when none, at ElevenLabs; at Google only for the voices of a model"),
            "keyEnv": text("The environment variable the key is read from: ELEVENLABS_API_KEY, GOOGLE_API_KEY or OPENAI_API_KEY when none"),
            "url": text("The API's address: one of ElevenLabs' or Google's regions, or a server's, /v1 included"),
            "settings": settings
        },
        "anyOf": [
            { "required": ["voice"] },
            { "properties": { "provider": { "const": "system" } }, "required": ["provider"] }
        ],
        "additionalProperties": false
    }], "description": "Who speaks a video's words, which go to this provider" })
}
