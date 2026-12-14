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

    /// Values to show as `***` from now on.
    pub fn add_secret(&mut self, value: &str) {
        if !value.is_empty() && !self.secrets.iter().any(|s| s == value) {
            self.secrets.push(value.to_owned());
            // Longest first, so a secret that contains another is masked whole.
            self.secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        }
    }

    /// The values masked so far, longest first: a picture covers them too.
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
        let Ok(mut value) = serde_json::to_value(&event) else { return event };
        self.mask_value(&mut value);
        let Ok(mut masked) = serde_json::from_value::<Event>(value) else { return event };
        if let (Event::Artifact { artifact, .. }, Some(b)) = (&mut masked, bytes) {
            artifact.bytes = b;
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
}
