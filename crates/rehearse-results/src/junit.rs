use rehearse_ports::events::FlowStatus;

use crate::fold::RunDoc;

pub(crate) fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control characters, even escaped.
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\r' | '\t') => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// One `<testsuite>` for the run, one `<testcase>` per flow.
pub(crate) fn render(doc: &RunDoc) -> String {
    let failures = doc
        .flows
        .iter()
        .filter(|f| matches!(f.status, Some(FlowStatus::Failed | FlowStatus::Crashed | FlowStatus::Hung)))
        .count();
    let errors = doc.flows.iter().filter(|f| matches!(f.status, Some(FlowStatus::Error) | None)).count();
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    s.push_str(&format!(
        "<testsuites>\n  <testsuite name=\"{}\" tests=\"{}\" failures=\"{failures}\" errors=\"{errors}\" time=\"{:.3}\" timestamp=\"{}\">\n",
        xml(doc.suite.as_deref().unwrap_or("rehearse")),
        doc.flows.len(),
        doc.duration_ms as f64 / 1000.0,
        xml(&doc.time)
    ));
    for f in &doc.flows {
        s.push_str(&format!(
            "    <testcase name=\"{}\" classname=\"{}\" time=\"{:.3}\">\n",
            xml(&f.name),
            xml(&f.file),
            f.duration_ms as f64 / 1000.0
        ));
        // The environment and the plan beside the flow's own facts, unless it has one of that name.
        let here = doc.environment.iter().map(|e| ("environment", e.as_str()));
        let here = here.chain(doc.plan.iter().map(|p| ("plan", p.as_str())));
        let own = f.properties.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        let facts: Vec<(&str, &str)> = here.filter(|(k, _)| !f.properties.contains_key(*k)).chain(own).collect();
        if !facts.is_empty() {
            s.push_str("      <properties>\n");
            for (k, v) in facts {
                s.push_str(&format!("        <property name=\"{}\" value=\"{}\"/>\n", xml(k), xml(v)));
            }
            s.push_str("      </properties>\n");
        }
        if let Some(fl) = &f.failure {
            let tag = if f.status == Some(FlowStatus::Error) { "error" } else { "failure" };
            let mut body = fl.message.clone();
            for n in &fl.nearest {
                body.push_str(&format!("\n  nearest: {n}"));
            }
            s.push_str(&format!(
                "      <{tag} type=\"{}\" message=\"{}\">{}</{tag}>\n",
                fl.code,
                xml(&fl.message),
                xml(&body)
            ));
        }
        // The tries before, as Maven Surefire writes reruns, which CI tools read: `flakyFailure`
        // where the flow passed in the end, `rerunFailure` where it failed every time.
        let rerun = if f.status == Some(FlowStatus::Passed) { "flaky" } else { "rerun" };
        for t in &f.tries {
            if let Some(fl) = &t.failure {
                // A try that never got to its steps is an error, as for a test.
                let kind = if t.status == Some(FlowStatus::Error) { "Error" } else { "Failure" };
                let rerun = format!("{rerun}{kind}");
                s.push_str(&format!(
                    "      <{rerun} type=\"{}\" message=\"{}\">{}</{rerun}>\n",
                    fl.code,
                    xml(&fl.message),
                    xml(&fl.message)
                ));
            }
        }
        let logs: Vec<String> =
            f.logs.iter().cloned().chain(f.steps.iter().flat_map(|st| st.logs.iter().cloned())).collect();
        if !logs.is_empty() {
            s.push_str(&format!("      <system-out>{}</system-out>\n", xml(&logs.join("\n"))));
        }
        s.push_str("    </testcase>\n");
    }
    s.push_str("  </testsuite>\n</testsuites>\n");
    s
}
