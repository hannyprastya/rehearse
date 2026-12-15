use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Component, Path, PathBuf};

use rehearse_ports::{Event, Sink};

/// `events.jsonl`: each event as a line, flushed as it happens, so a run
/// can be followed while it goes.
#[derive(Debug)]
pub struct JsonlSink {
    out: BufWriter<File>,
}

impl JsonlSink {
    pub fn create(path: &Path) -> std::io::Result<Self> {
        Ok(Self { out: BufWriter::new(File::create(path)?) })
    }
}

impl Sink for JsonlSink {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        serde_json::to_writer(&mut self.out, e)?;
        self.out.write_all(b"\n")?;
        self.out.flush()
    }
}

/// A relative path of plain parts, joined to `root`: never above it, never absolute.
pub fn safe_relative(root: &Path, relative: &str) -> Option<PathBuf> {
    let p = Path::new(relative);
    // A drive (`C:`) or a backslash means nothing special on Unix, but would on
    // Windows: refused everywhere, so a flow is as safe on one OS as another.
    let plain = !relative.is_empty()
        && !relative.contains([':', '\\'])
        && p.components().all(|c| matches!(c, Component::Normal(_)));
    plain.then(|| root.join(p))
}

/// Writes the files steps made (screenshots, trees, bundles) under the run's folder.
#[derive(Debug)]
pub struct ArtifactSink {
    root: PathBuf,
}

impl ArtifactSink {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf() }
    }
}

impl Sink for ArtifactSink {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        let Event::Artifact { artifact, .. } = e else { return Ok(()) };
        let path = safe_relative(&self.root, &artifact.path).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("refused to write outside the results: {}", artifact.path),
            )
        })?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, artifact.bytes.as_slice())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use rehearse_ports::events::{Artifact, ArtifactKind};

    use super::*;

    fn art(path: &str) -> Event {
        Event::Artifact {
            flow: 1,
            step: None,
            artifact: Artifact { path: path.into(), kind: ArtifactKind::Log, bytes: Arc::new(b"x".to_vec()) },
        }
    }

    #[test]
    fn files_land_inside_the_run_folder_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ArtifactSink::new(dir.path());
        s.event(&art("01-a/failures/001/log.txt")).unwrap();
        assert!(dir.path().join("01-a/failures/001/log.txt").is_file());
        for bad in ["../x", "/etc/x", "a/../../x", "C:/x", "", "./x", r"a\..\..\x", "c:x"] {
            assert!(s.event(&art(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn events_are_written_a_line_each() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let mut s = JsonlSink::create(&path).unwrap();
        s.event(&Event::RunFinished { passed: 1, failed: 0, duration_ms: 5, flaky: 0 }).unwrap();
        s.event(&Event::RunFinished { passed: 1, failed: 0, duration_ms: 6, flaky: 0 }).unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let e: Event = serde_json::from_str(lines[0]).unwrap();
        assert!(matches!(e, Event::RunFinished { duration_ms: 5, .. }));
    }
}
