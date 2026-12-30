use std::sync::Arc;

use rehearse_ports::events::ArtifactKind;
use rehearse_ports::{Event, Sink};
use serde_json::Value;

/// Carries events to every sink, in order. Secrets are masked here, once,
/// before any sink sees an event, so no sink can forget to.
#[derive(Debug, Default)]
pub struct Bus {
    sinks: Vec<Box<dyn Sink>>,
    secrets: Vec<String>,
    errors: Vec<String>,
}

pub const MASK: &str = "***";

impl Bus {
    pub fn new(sinks: Vec<Box<dyn Sink>>) -> Self {
        Self { sinks, secrets: Vec::new(), errors: Vec::new() }
    }

    /// Another subscriber, from now on. It sees events masked, as the others do.
    pub fn add_sink(&mut self, sink: Box<dyn Sink>) {
        self.sinks.push(sink);
    }

    /// Values to show as `***` from now on, as written and in the forms an app
    /// prints them in: percent-encoded, JSON-escaped, base64.
    pub fn add_secret(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        let mut all = vec![value.to_owned()];
        all.extend(forms(value));
        self.add_all(all);
    }

    /// A user and a secret as a `Basic` header carries them: `user:value` in base64.
    pub fn add_credentials(&mut self, user: &str, value: &str) {
        self.add_all(base64_forms(&format!("{user}:{value}")));
    }

    fn add_all(&mut self, values: Vec<String>) {
        let before = self.secrets.len();
        for v in values {
            if !self.secrets.contains(&v) {
                self.secrets.push(v);
            }
        }
        if self.secrets.len() != before {
            // Longest first, so a secret that contains another is masked whole.
            self.secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        }
    }

    /// The values masked so far, with their encoded forms, longest first: a picture covers them too.
    pub fn secrets(&self) -> &[String] {
        &self.secrets
    }

    pub fn emit(&mut self, event: Event) {
        let event = self.mask(event);
        for s in &mut self.sinks {
            if let Err(e) = s.event(&event) {
                self.errors.push(format!("{s:?}: {e}"));
            }
        }
    }

    /// Ends every sink. Returns what went wrong writing results, if anything.
    pub fn finish(&mut self) -> Vec<String> {
        for s in &mut self.sinks {
            if let Err(e) = s.finish() {
                self.errors.push(format!("{s:?}: {e}"));
            }
        }
        std::mem::take(&mut self.errors)
    }

    pub fn mask_text(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for s in &self.secrets {
            if out.contains(s.as_str()) {
                out = out.replace(s.as_str(), MASK);
            }
        }
        out
    }

    fn mask(&self, event: Event) -> Event {
        if self.secrets.is_empty() {
            return event;
        }
        // Text artifacts are masked too; a picture can't be.
        let bytes = match &event {
            Event::Artifact { artifact, .. } => Some(match artifact.kind {
                // Pictures and videos are not text: a secret in them is covered when they are made.
                ArtifactKind::Screenshot | ArtifactKind::Video | ArtifactKind::Guide => artifact.bytes.clone(),
                _ => Arc::new(self.mask_text(&String::from_utf8_lossy(&artifact.bytes)).into_bytes()),
            }),
            _ => None,
        };
        // A look's files are where they are, whatever is in their paths' names.
        let looks = match &event {
            Event::GuideStarted { look, .. } => Some(look.clone()),
            _ => None,
        };
        let Ok(mut value) = serde_json::to_value(&event) else { return event };
        self.mask_value(&mut value);
        let Ok(mut masked) = serde_json::from_value::<Event>(value) else { return event };
        if let (Event::Artifact { artifact, .. }, Some(b)) = (&mut masked, bytes) {
            artifact.bytes = b;
        }
        if let (Event::GuideStarted { look, .. }, Some(l)) = (&mut masked, looks) {
            *look = l;
        }
        masked
    }

    pub(crate) fn mask_value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.mask_text(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.mask_value(x)),
            Value::Object(o) => o.values_mut().for_each(|x| self.mask_value(x)),
            _ => {}
        }
    }
}

/// An encoding this short would mask ordinary words, so it is left alone.
const SHORTEST_FORM: usize = 3;

/// The forms a secret takes when an app puts it in an address, a form, JSON or a header,
/// each differing from it. A best effort: what an app does to a value can't all be foreseen.
fn forms(value: &str) -> Vec<String> {
    let mut out = vec![percent(value, "%20"), percent(value, "+")];
    let json = serde_json::to_string(value).unwrap_or_default();
    let json = json.get(1..json.len().saturating_sub(1)).unwrap_or_default().to_owned();
    out.push(ascii_json(&json));
    out.push(json);
    out.extend(base64_forms(value));
    // Put into a `/regex/` selector, escaped; and so as a selector's description quotes it.
    let escaped = regex::escape(value);
    let quoted = serde_json::to_string(&escaped).unwrap_or_default();
    out.push(quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or_default().to_owned());
    out.push(escaped);
    out.retain(|f| f != value && f.len() >= SHORTEST_FORM);
    out
}

/// Percent-encoded as `encodeURIComponent` and form bodies do, a space as `space`.
fn percent(value: &str, space: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(char::from(b)),
            b' ' => out.push_str(space),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// JSON text with every character past ASCII as `\uXXXX`, as `ensure_ascii` encoders write it.
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

/// Base64 and base64url, with and without their padding, each long enough to mask.
fn base64_forms(value: &str) -> Vec<String> {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    let mut out: Vec<String> =
        [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD].iter().map(|e| e.encode(value)).collect();
    out.retain(|f| f.len() >= SHORTEST_FORM);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::Mutex;

    use rehearse_ports::events::Artifact;
    use rehearse_protocol::LogLevel;

    use super::*;

    #[derive(Debug, Default, Clone)]
    struct Collect(Arc<Mutex<Vec<Event>>>);
    impl Sink for Collect {
        fn event(&mut self, e: &Event) -> std::io::Result<()> {
            self.0.lock().unwrap().push(e.clone());
            Ok(())
        }
    }

    #[test]
    fn secrets_never_reach_a_sink() {
        let c = Collect::default();
        let mut bus = Bus::new(vec![Box::new(c.clone())]);
        bus.add_secret("hunter2");
        bus.add_secret("hunter2-long");
        bus.emit(Event::Log {
            flow: 1,
            step: None,
            app: None,
            level: LogLevel::Info,
            message: "pw=hunter2-long and hunter2".into(),
        });
        bus.emit(Event::Artifact {
            flow: 1,
            step: None,
            artifact: Artifact {
                path: "t.json".into(),
                kind: ArtifactKind::Tree,
                bytes: Arc::new(b"{\"value\":\"hunter2\"}".to_vec()),
            },
        });
        let seen = c.0.lock().unwrap();
        let Event::Log { message, .. } = &seen[0] else { panic!() };
        assert_eq!(message, "pw=*** and ***");
        let Event::Artifact { artifact, .. } = &seen[1] else { panic!() };
        assert_eq!(String::from_utf8_lossy(&artifact.bytes), "{\"value\":\"***\"}");
    }

    #[test]
    fn a_secret_put_into_a_regex_is_masked_too() {
        let c = Collect::default();
        let mut bus = Bus::new(vec![Box::new(c.clone())]);
        bus.add_secret("p@ss.w(rd)");
        bus.emit(Event::Log {
            flow: 1,
            step: None,
            app: None,
            level: LogLevel::Info,
            message: r#"nothing matches `text="/Code p@ss\\.w\\(rd\\)/"`, nor /p@ss\.w\(rd\)/"#.into(),
        });
        let Event::Log { message, .. } = &c.0.lock().unwrap()[0] else { panic!() };
        assert!(!message.contains("p@ss"), "{message}");
    }

    #[test]
    fn a_screenshot_is_passed_unchanged() {
        let c = Collect::default();
        let mut bus = Bus::new(vec![Box::new(c.clone())]);
        bus.add_secret("PNG");
        let png = Arc::new(rehearse_ports::fake::PNG_1X1.to_vec());
        bus.emit(Event::Artifact {
            flow: 1,
            step: None,
            artifact: Artifact { path: "s.png".into(), kind: ArtifactKind::Screenshot, bytes: png.clone() },
        });
        let Event::Artifact { artifact, .. } = &c.0.lock().unwrap()[0] else { panic!() };
        assert_eq!(artifact.bytes, png);
    }

    #[test]
    fn a_secret_is_masked_encoded_as_an_app_prints_it() {
        use base64::Engine as _;
        use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

        let secret = "p@ss w\"rd?";
        let basic = STANDARD.encode("alice:p@ss w\"rd?");
        let printed = [
            secret.to_string(),
            "p%40ss%20w%22rd%3F".into(),
            "p%40ss+w%22rd%3F".into(),
            "p@ss w\\\"rd?".into(),
            STANDARD.encode(secret),
            URL_SAFE_NO_PAD.encode(secret),
            format!("Basic {basic}"),
        ];

        let c = Collect::default();
        let mut bus = Bus::new(vec![Box::new(c.clone())]);
        bus.add_secret(secret);
        bus.add_credentials("alice", secret);
        bus.emit(Event::Log { flow: 1, step: None, app: None, level: LogLevel::Info, message: printed.join(" | ") });
        let tree = format!(r#"{{"url":"/in?pw={}","value":"{}"}}"#, printed[1], printed[3]);
        bus.emit(Event::Artifact {
            flow: 1,
            step: None,
            artifact: Artifact { path: "t.json".into(), kind: ArtifactKind::Tree, bytes: Arc::new(tree.into_bytes()) },
        });

        let seen = c.0.lock().unwrap();
        let Event::Log { message, .. } = &seen[0] else { panic!() };
        assert_eq!(message, "*** | *** | *** | *** | *** | *** | Basic ***");
        let Event::Artifact { artifact, .. } = &seen[1] else { panic!() };
        assert_eq!(String::from_utf8_lossy(&artifact.bytes), r#"{"url":"/in?pw=***","value":"***"}"#);
    }

    #[test]
    fn past_ascii_a_secret_is_masked_as_bytes_and_as_escapes() {
        let c = Collect::default();
        let mut bus = Bus::new(vec![Box::new(c.clone())]);
        bus.add_secret("pässwort");
        bus.emit(Event::Log {
            flow: 1,
            step: None,
            app: None,
            level: LogLevel::Info,
            message: "pw=p%C3%A4sswort json=p\\u00e4sswort".into(),
        });
        let Event::Log { message, .. } = &c.0.lock().unwrap()[0] else { panic!() };
        assert_eq!(message, "pw=*** json=***");
    }

    #[test]
    fn an_encoding_too_short_is_not_masked() {
        let c = Collect::default();
        let mut bus = Bus::new(vec![Box::new(c.clone())]);
        // `x` is `eA` in base64 without its padding: two letters, which ordinary words hold.
        bus.add_secret("x");
        assert_eq!(bus.secrets(), ["eA==", "x"]);
        bus.add_secret("hunter2");
        bus.emit(Event::Log {
            flow: 1,
            step: None,
            app: None,
            level: LogLevel::Info,
            message: "eA hunter2 aHVudGVyMg==".into(),
        });
        let Event::Log { message, .. } = &c.0.lock().unwrap()[0] else { panic!() };
        assert_eq!(message, "eA *** ***");
    }
}
