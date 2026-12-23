/// Why a flow could not be read, and where.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}{message}", location(.line, .column))]
pub struct FlowError {
    /// 1-based, when known.
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

fn location(line: &Option<usize>, column: &Option<usize>) -> String {
    match (line, column) {
        (Some(l), Some(c)) => format!("line {l}, column {c}: "),
        (Some(l), None) => format!("line {l}: "),
        _ => String::new(),
    }
}

impl FlowError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { line: None, column: None, message: message.into() }
    }

    /// One in a step of a flow that reads well as YAML, with the line that step starts on.
    pub(crate) fn in_step(text: &str, at: (&str, usize), message: String) -> Self {
        let place = crate::place::of_step(text, at.0, at.1);
        Self { line: place.map(|p| p.0), column: place.map(|p| p.1), message }
    }

    pub(crate) fn from_yaml(e: &serde_yaml_ng::Error) -> Self {
        let (line, column) = match e.location() {
            Some(l) => (Some(l.line()), Some(l.column())),
            None => (None, None),
        };
        // serde_yaml puts the location at the end of its own message too; keep ours.
        let mut message = e.to_string();
        if let Some(i) = message.rfind(" at line ") {
            message.truncate(i);
        }
        Self { line, column, message }
    }
}
