//! JavaScript, for `${…}`, `script`, `eval` and `check`: QuickJS, with a time
//! limit (an interrupt) and a memory limit. A script has the flow's variables,
//! `output`, `json`, `console.log` and `http`, and nothing else: no files, no
//! processes, no network but through `http`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rquickjs::{Context, Ctx, Function, Runtime};
use serde_json::{Map, Value};

/// How much memory a flow's scripts may hold.
const MEMORY: usize = 256 * 1024 * 1024;

/// What scripts are given besides the variables, written in JavaScript over two native functions.
const PRELUDE: &str = r#"
var console = { log: function () {
  var parts = [];
  for (var i = 0; i < arguments.length; i++) {
    var a = arguments[i];
    parts.push(typeof a === 'string' ? a : JSON.stringify(a));
  }
  __log(parts.join(' '));
} };
function json(text) { return JSON.parse(text); }
// A function left in `output` is kept as its source, and made again for the next step's scripts:
// only one this engine kept, marked with its own secret, never one in data from elsewhere (an
// answer's body) that only looks like one.
function __keep(v) {
  return JSON.stringify(v, function (k, x) { return typeof x === 'function' ? { __function: String(x), __kept: __mark } : x; });
}
function __revive(v) {
  if (!v || typeof v !== 'object') return v;
  var keys = Object.keys(v);
  if (keys.length === 2 && v.__kept === __mark && typeof v.__function === 'string') {
    var src = v.__function;
    try { return (0, eval)('(' + src + '\n)'); } catch (e) {}
    // A method's own shape: `rp(n) { … }`.
    try { var o = (0, eval)('({' + src + '\n})'); var f = o[Object.keys(o)[0]]; if (typeof f === 'function') return f; } catch (e) {}
    return undefined;
  }
  for (var i = 0; i < keys.length; i++) v[keys[i]] = __revive(v[keys[i]]);
  return v;
}
var http = {
  request: function (url, o) {
    o = o || {};
    var mode = o.multipart ? 'multipart' : (typeof o.body === 'string' ? 'text' : 'json');
    var body = o.multipart ? JSON.stringify(o.multipart)
      : (o.body === undefined || o.body === null ? null : (mode === 'text' ? o.body : JSON.stringify(o.body)));
    var a = JSON.parse(__http(String(o.method || 'GET'), String(url), JSON.stringify(o.headers || {}), body, mode));
    if (a.error) throw new Error(a.error);
    return a;
  },
  get: function (url, o) { return http.request(url, Object.assign({}, o, { method: 'GET' })); },
  delete: function (url, o) { return http.request(url, Object.assign({}, o, { method: 'DELETE' })); },
  post: function (url, body, o) { return http.request(url, Object.assign({}, o, { method: 'POST', body: body })); },
  put: function (url, body, o) { return http.request(url, Object.assign({}, o, { method: 'PUT', body: body })); },
  patch: function (url, body, o) { return http.request(url, Object.assign({}, o, { method: 'PATCH', body: body })); }
};
"#;

/// Which hosts a script's `http` may reach: any, or only these (and this machine).
pub type Hosts = Option<Arc<Vec<String>>>;

/// What a script's `http` may reach (`hosts`) and read files from (`root`,
/// for multipart bodies; none, no files).
#[derive(Debug, Clone, Default)]
pub struct Reach {
    pub hosts: Hosts,
    pub root: Option<Arc<std::path::PathBuf>>,
}

/// One part of a multipart body.
enum Part {
    Field(String, String),
    File { field: String, name: String, bytes: Vec<u8>, mime: String },
}

/// The parts `{ field: "text", photo: { file: "photos/a.jpg", type: "image/jpeg" } }`
/// stands for. A file is read from under `root`, and only from there.
fn multipart_parts(json: &str, root: Option<&std::path::Path>) -> Result<Vec<Part>, String> {
    let map: Map<String, Value> =
        serde_json::from_str(json).map_err(|_| "`multipart` is an object of fields".to_string())?;
    let mut parts = Vec::new();
    for (field, v) in map {
        match v {
            Value::Object(o) if o.contains_key("file") => {
                let rel = o.get("file").and_then(Value::as_str).unwrap_or_default();
                let root = root.ok_or("this script may read no files")?;
                let path = inside(root, rel).ok_or_else(|| {
                    format!("`{rel}`: a file is named from the workspace's folder, and stays inside it")
                })?;
                let bytes = std::fs::read(&path).map_err(|e| format!("`{rel}`: {e}"))?;
                let name = o
                    .get("name")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                let mime = o.get("type").and_then(Value::as_str).unwrap_or("application/octet-stream").to_string();
                parts.push(Part::File { field, name, bytes, mime });
            }
            other => parts.push(Part::Field(field, crate::vars::to_text(&other))),
        }
    }
    Ok(parts)
}

/// `relative` under `root`, if it names a path there: not absolute, no `..`,
/// no drive or backslash.
fn inside(root: &std::path::Path, relative: &str) -> Option<std::path::PathBuf> {
    if relative.is_empty() || relative.contains([':', '\\']) || relative.starts_with('/') {
        return None;
    }
    let p = std::path::Path::new(relative);
    if p.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return None;
    }
    Some(root.join(p))
}

/// A flow's script engine. Clones share it.
#[derive(Clone)]
pub struct Js {
    rt: Runtime,
    /// The mark on the functions this engine keeps in `output`, which no data from elsewhere has.
    mark: Arc<String>,
}

/// `random`: made-up data from the flow's seed (`__seed`, set for each
/// evaluation), so a run's seed makes the same data again. Mulberry32.
const RANDOM: &str = r#"
var random = (function () {
  var state = null;
  function next() {
    if (state === null) state = (typeof __seed === 'number' ? __seed : 1) >>> 0;
    state = (state + 0x6D2B79F5) >>> 0;
    var t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }
  function int(min, max) { return min + Math.floor(next() * (max - min + 1)); }
  function pick(list) { return list[int(0, list.length - 1)]; }
  function chars(n, from) { var s = ''; for (var i = 0; i < n; i++) s += from.charAt(int(0, from.length - 1)); return s; }
  var first = ['Asha', 'Ben', 'Carla', 'Dmitri', 'Elif', 'Femi', 'Grace', 'Hiro', 'Ines', 'Jonas', 'Kemal', 'Lena',
    'Mateo', 'Nadia', 'Omar', 'Priya', 'Quinn', 'Rosa', 'Sven', 'Tomoko', 'Uma', 'Victor', 'Wen', 'Yara', 'Zane'];
  var last = ['Adeyemi', 'Berg', 'Costa', 'Dubois', 'Eriksen', 'Fischer', 'Garcia', 'Haddad', 'Ito', 'Jensen', 'Kowalski',
    'Lindqvist', 'Moreau', 'Nakamura', 'Okafor', 'Patel', 'Rossi', 'Santos', 'Tanaka', 'Van Dijk', 'Weber', 'Yilmaz'];
  var words = ['amber', 'basil', 'cedar', 'delta', 'ember', 'fable', 'grove', 'harbor', 'island', 'juniper', 'kettle',
    'lantern', 'meadow', 'nectar', 'orchard', 'pebble', 'quartz', 'river', 'saffron', 'timber', 'umber', 'velvet'];
  var digits = '0123456789', letters = 'abcdefghijklmnopqrstuvwxyz';
  return {
    /** A number from 0 up to 1, as Math.random. */
    fraction: next,
    /** A whole number from min to max, both included. */
    int: int,
    /** n digits, as text (the first never 0): random.number(8) is "40213377". */
    number: function (n) { n = n || 6; return chars(1, '123456789') + chars(n - 1, digits); },
    /** n lower-case letters. */
    text: function (n) { return chars(n || 8, letters); },
    /** One of a list. */
    pick: pick,
    firstName: function () { return pick(first); },
    lastName: function () { return pick(last); },
    name: function () { return pick(first) + ' ' + pick(last); },
    /** An address at example.com, which no one receives mail at. */
    email: function () { return pick(first).toLowerCase() + '.' + chars(6, letters + digits) + '@example.com'; },
    /** A number in the range kept for fiction: +1 202 555 01xx. */
    phone: function () { return '+120255501' + chars(2, digits); },
    word: function () { return pick(words); },
    words: function (n) { var w = []; for (var i = 0; i < (n || 3); i++) w.push(pick(words)); return w.join(' '); },
    bool: function () { return next() < 0.5; },
    uuid: function () {
      var h = chars(32, '0123456789abcdef');
      return h.slice(0, 8) + '-' + h.slice(8, 12) + '-4' + h.slice(13, 16) + '-' + '89ab'.charAt(int(0, 3)) + h.slice(17, 20) + '-' + h.slice(20);
    }
  };
})();
"#;

impl std::fmt::Debug for Js {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Js")
    }
}

/// What a script gave.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    /// The expression's value, or a program's last.
    pub value: Value,
    /// `output` as the script left it.
    pub output: Value,
    /// What it printed with `console.log`.
    pub logs: Vec<String>,
}

impl Js {
    pub fn new() -> Result<Self, String> {
        let rt = Runtime::new().map_err(|e| format!("no script engine: {e}"))?;
        rt.set_memory_limit(MEMORY);
        rt.set_max_stack_size(1024 * 1024);
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| format!("no randomness for the script engine: {e}"))?;
        let mark = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Js { rt, mark: Arc::new(mark) })
    }

    /// Runs `code` (an expression, or with `program` a whole script) with
    /// these globals, for at most `limit`.
    pub fn run(
        &self,
        code: &str,
        globals: &Map<String, Value>,
        limit: Duration,
        program: bool,
        hosts: Hosts,
    ) -> Result<Outcome, String> {
        self.run_with(code, globals, limit, program, Reach { hosts, root: None })
    }

    /// The same, with what a script's `http` may reach and read.
    pub fn run_with(
        &self,
        code: &str,
        globals: &Map<String, Value>,
        limit: Duration,
        program: bool,
        reach: Reach,
    ) -> Result<Outcome, String> {
        let ctx = Context::full(&self.rt).map_err(|e| format!("no script context: {e}"))?;
        let deadline = Instant::now() + limit;
        self.rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let result = ctx.with(|ctx| -> Result<Outcome, String> {
            let g = ctx.globals();
            let logged = logs.clone();
            let log = Function::new(ctx.clone(), move |line: String| {
                if let Ok(mut l) = logged.lock() {
                    l.push(line);
                }
            })
            .map_err(|e| e.to_string())?;
            g.set("__log", log).map_err(|e| e.to_string())?;
            let http = Function::new(
                ctx.clone(),
                move |method: String, url: String, headers: String, body: Option<String>, mode: String| {
                    request(&method, &url, &headers, body, &mode, &reach)
                },
            )
            .map_err(|e| e.to_string())?;
            g.set("__http", http).map_err(|e| e.to_string())?;
            g.set("__mark", self.mark.as_str()).map_err(|e| e.to_string())?;
            ctx.eval::<(), _>(PRELUDE).map_err(|e| caught(&ctx, e))?;
            ctx.eval::<(), _>(RANDOM).map_err(|e| caught(&ctx, e))?;
            for (name, value) in globals {
                let mut v = ctx.json_parse(value.to_string()).map_err(|e| caught(&ctx, e))?;
                if name == "output" {
                    let revive: Function = g.get("__revive").map_err(|e| e.to_string())?;
                    v = revive.call((v,)).map_err(|e| caught(&ctx, e))?;
                }
                g.set(name.as_str(), v).map_err(|e| e.to_string())?;
            }
            if !globals.contains_key("output") {
                let v = ctx.json_parse("{}").map_err(|e| caught(&ctx, e))?;
                g.set("output", v).map_err(|e| e.to_string())?;
            }
            let source = if program { code.to_string() } else { format!("({code}\n)") };
            let value: rquickjs::Value = ctx.eval(source).map_err(|e| caught(&ctx, e))?;
            let output: rquickjs::Value = g.get("output").map_err(|e| e.to_string())?;
            let keep: Function = g.get("__keep").map_err(|e| e.to_string())?;
            let kept: Option<String> = keep.call((output,)).map_err(|e| caught(&ctx, e))?;
            let output = kept.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
            Ok(Outcome { value: to_json(&ctx, value), output, logs: Vec::new() })
        });
        self.rt.set_interrupt_handler(None);
        let mut out = result.map_err(|e| {
            if Instant::now() > deadline {
                format!("the script ran past its limit of {}s", limit.as_secs_f32())
            } else {
                e
            }
        })?;
        out.logs = logs.lock().map(|l| l.clone()).unwrap_or_default();
        Ok(out)
    }
}

/// A JavaScript value as JSON: `undefined` and functions are null.
fn to_json<'js>(ctx: &Ctx<'js>, v: rquickjs::Value<'js>) -> Value {
    match ctx.json_stringify(v) {
        Ok(Some(s)) => s.to_string().ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// What went wrong in a script, as JavaScript says it: `ReferenceError: total is not defined`.
fn caught(ctx: &Ctx<'_>, e: rquickjs::Error) -> String {
    if !matches!(e, rquickjs::Error::Exception) {
        return e.to_string();
    }
    let ex = ctx.catch();
    if let Some(obj) = ex.as_object() {
        let name: Option<String> = obj.get("name").ok();
        let message: Option<String> = obj.get("message").ok();
        if let (Some(n), Some(m)) = (name, message) {
            return format!("{n}: {m}");
        }
    }
    rquickjs::convert::Coerced::<String>::from_js(ctx, ex).map(|c| c.0).unwrap_or_else(|_| "a script error".into())
}

use rquickjs::FromJs;

/// A script's request, made on a thread of its own so the script waits for it
/// whatever runtime it is called from. Answers `{ ok, status, body, headers }`,
/// or `{ error }`, as JSON.
fn request(method: &str, url: &str, headers: &str, body: Option<String>, mode: &str, reach: &Reach) -> String {
    let refuse = |e: String| serde_json::json!({ "error": e }).to_string();
    let form = match (mode, &body) {
        ("multipart", Some(b)) => match multipart_parts(b, reach.root.as_deref().map(|p| p.as_path())) {
            Ok(parts) => Some(parts),
            Err(e) => return refuse(e),
        },
        _ => None,
    };
    let text = mode == "text";
    if let Some(named) = reach.hosts.as_deref() {
        if let Err(e) = host_named(url, named) {
            return refuse(e);
        }
    }
    let headers: Map<String, Value> = serde_json::from_str(headers).unwrap_or_default();
    let (method, url) = (method.to_uppercase(), url.to_string());
    let limited = reach.hosts.is_some();
    let work = std::thread::spawn(move || -> Result<Value, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        rt.block_on(async move {
            let mut client = reqwest::Client::builder();
            if limited {
                client = client.redirect(same_host_redirects());
            }
            let client = client.build().map_err(|e| e.to_string())?;
            let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
            let mut req = client.request(m, &url).timeout(Duration::from_secs(30));
            for (k, v) in &headers {
                req = req.header(k.as_str(), crate::vars::to_text(v));
            }
            if let Some(parts) = form {
                let mut f = reqwest::multipart::Form::new();
                for p in parts {
                    f = match p {
                        Part::Field(name, value) => f.text(name, value),
                        Part::File { field, name, bytes, mime } => {
                            let part = reqwest::multipart::Part::bytes(bytes).file_name(name);
                            f.part(field, part.mime_str(&mime).map_err(|e| e.to_string())?)
                        }
                    };
                }
                req = req.multipart(f);
            } else if let Some(b) = body {
                if !text {
                    req = req.header("content-type", "application/json");
                }
                req = req.body(b);
            }
            let res = req.send().await.map_err(|e| format!("{method} {url}: {e}"))?;
            let status = res.status().as_u16();
            let mut hs = Map::new();
            for (k, v) in res.headers() {
                if let Ok(v) = v.to_str() {
                    hs.insert(k.as_str().to_string(), Value::String(v.to_string()));
                }
            }
            let raw = res.text().await.unwrap_or_default();
            let body = serde_json::from_str::<Value>(&raw).unwrap_or(Value::String(raw));
            Ok(serde_json::json!({ "ok": (200..300).contains(&status), "status": status, "body": body, "headers": hs }))
        })
    });
    match work.join() {
        Ok(Ok(v)) => v.to_string(),
        Ok(Err(e)) => refuse(e),
        Err(_) => refuse("the request failed".into()),
    }
}

/// The host a value names: an address's (`https://api.example.com/v1`), or the value's own
/// when it is a bare host (`api.example.com`, `api.example.com:8443`). None for any other text.
fn host_of(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.contains(char::is_whitespace) {
        return None;
    }
    let host = |s: &str| reqwest::Url::parse(s).ok().and_then(|u| u.host_str().map(str::to_lowercase));
    match value.contains("://") {
        true => host(value),
        false => host(&format!("http://{value}")),
    }
}

/// Redirects followed only while they stay on the host that was asked: one that was
/// let through must not lead a request to one that would not be.
pub(crate) fn same_host_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let from = attempt.previous().last().and_then(|u| u.host_str().map(str::to_lowercase));
        let to = attempt.url().host_str().map(str::to_lowercase);
        if attempt.previous().len() > 10 {
            attempt.error("too many redirects")
        } else if from == to {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

/// Whether a URL's host is this machine or one of those named: the whole host, never a part of one.
pub fn host_named(url: &str, named: &[String]) -> Result<(), String> {
    let host = reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default();
    if matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]") {
        return Ok(());
    }
    if !host.is_empty() && named.iter().any(|n| host_of(n).as_deref() == Some(host.as_str())) {
        return Ok(());
    }
    Err(format!(
        "this session may reach only this machine and the hosts the workspace and the flow name, not `{host}`: \
         name it in rehearse.yaml's `vars:`, or start `rehearse mcp` with --allow-commands"
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn globals(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn expressions_see_the_variables_and_keep_their_types() {
        let js = Js::new().unwrap();
        let g = globals(serde_json::json!({ "items": [1, 2, 3], "name": "Ann" }));
        let o = js.run("items.length > 2", &g, Duration::from_secs(1), false, None).unwrap();
        assert_eq!(o.value, Value::Bool(true));
        let o = js.run("{ who: name, n: items.length }", &g, Duration::from_secs(1), false, None).unwrap();
        assert_eq!(o.value, serde_json::json!({ "who": "Ann", "n": 3 }), "an object literal is an expression");
        let o = js.run("missing || 'guest'", &g, Duration::from_secs(1), false, None);
        assert!(o.unwrap_err().contains("ReferenceError"), "a name nobody set is an error, not undefined");
    }

    #[test]
    fn output_carries_and_console_logs() {
        let js = Js::new().unwrap();
        let g = globals(serde_json::json!({ "output": { "n": 1 } }));
        let o = js
            .run(
                "output.n += 1; console.log('n is', output.n, { a: 1 }); 'done'",
                &g,
                Duration::from_secs(1),
                true,
                None,
            )
            .unwrap();
        assert_eq!(o.output, serde_json::json!({ "n": 2 }));
        assert_eq!(o.value, Value::String("done".into()));
        assert_eq!(o.logs, ["n is 2 {\"a\":1}"]);
        assert_eq!(js.run("json('[1,2]').length", &Map::new(), Duration::from_secs(1), false, None).unwrap().value, 2);
    }

    #[test]
    fn a_script_that_runs_too_long_or_eats_memory_is_stopped() {
        let js = Js::new().unwrap();
        let start = Instant::now();
        let e = js.run("while (true) {}", &Map::new(), Duration::from_millis(300), true, None).unwrap_err();
        assert!(e.contains("past its limit"), "{e}");
        assert!(start.elapsed() < Duration::from_secs(3));
        let e =
            js.run("var a = []; for (;;) a.push('x'.repeat(1e6));", &Map::new(), Duration::from_secs(20), true, None);
        assert!(e.is_err());
        // The engine is still good after both.
        assert_eq!(js.run("1 + 1", &Map::new(), Duration::from_secs(1), false, None).unwrap().value, 2);
    }

    #[test]
    fn a_script_has_no_files_or_processes() {
        let js = Js::new().unwrap();
        for code in ["require('fs')", "process.exit()", "std.loadFile('x')", "os.exec(['ls'])"] {
            assert!(js.run(code, &Map::new(), Duration::from_secs(1), true, None).is_err(), "{code}");
        }
        // No module loader is set, so `import()` gives a promise that can only fail.
        let none = "typeof require + typeof process + typeof std + typeof os + typeof fetch + typeof XMLHttpRequest";
        let o = js.run(none, &Map::new(), Duration::from_secs(1), false, None).unwrap();
        assert_eq!(o.value, Value::String("undefined".repeat(6)));
    }

    #[test]
    fn a_scripts_requests_reach_only_named_hosts_when_told_to() {
        let named = Arc::new(vec!["https://api.example.com".to_string()]);
        let js = Js::new().unwrap();
        let e = js
            .run("http.get('https://elsewhere.invalid/x')", &Map::new(), Duration::from_secs(5), true, Some(named))
            .unwrap_err();
        assert!(e.contains("not `elsewhere.invalid`"), "{e}");
        assert!(host_named("http://localhost:9/x", &[]).is_ok());
        assert!(host_named("https://api.example.com/v1", &["https://api.example.com".into()]).is_ok());
        assert!(host_named("https://API.example.com:8443/v1", &["api.example.com".into()]).is_ok());
        // The whole host, not a part of one a value happens to hold.
        let named = ["https://api.myshop.io/v1".to_string(), "see https://other.example".to_string()];
        for no in ["https://shop.io/", "https://pi.myshop.io/", "https://io/", "https://other.example/"] {
            assert!(host_named(no, &named).is_err(), "{no}");
        }
    }
}
