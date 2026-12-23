//! `report.html`: one page, no scripts, nothing loaded from elsewhere. All
//! the text in it may come from the app, so all of it is escaped.

use rehearse_ports::events::{FlowStatus, StepStatus};

use crate::fold::RunDoc;
use crate::junit::xml as esc;

/// The tab's icon: `assets/logo/mark.svg`, base64 so the page holds no
/// `http://` (the SVG's namespace) and needs nothing beside it.
const FAVICON: &str = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCA2NCA2NCIgd2lkdGg9IjY0IiBoZWlnaHQ9IjY0IiByb2xlPSJpbWciPjx0aXRsZT5SZWhlYXJzZTwvdGl0bGU+PHJlY3Qgd2lkdGg9IjY0IiBoZWlnaHQ9IjY0IiByeD0iMTQiIGZpbGw9IiMwMzA2MWYiLz48cGF0aCBmaWxsPSIjZmZmZmZmIiBkPSJNMjMuMzUgMTdMNDYuNDIgMTdMNTEuODEgMjdMMjguNzMgMjdaTTQwLjI3IDI3TDUxLjgxIDI3TDQ2LjQyIDM3TDM0Ljg4IDM3Wk0zNC44OCAzN0w0Ni40MiAzN0w1MS44MSA0N0w0MC4yNyA0N1pNMTcuNTggMjdMMjkuMTIgMjdMMjMuNzMgMzdMMTIuMTkgMzdaTTIzLjM1IDM3TDM0Ljg4IDM3TDI5LjUgNDdMMTcuOTYgNDdaIi8+PC9zdmc+Cg==";

const STYLE: &str = "body{font:14px/1.45 system-ui,sans-serif;margin:2rem;color:#1d1d1f}h1{font-size:1.4rem}h2{font-size:1.1rem;margin-top:2rem}\
table{border-collapse:collapse;width:100%}td,th{text-align:left;padding:.35rem .5rem;border-bottom:1px solid #e5e5e5;vertical-align:top}\
.passed{color:#1a7f37}.failed,.crashed,.hung,.error{color:#c62828}.warned,.skipped{color:#8a6d00}code{font-size:.9em}\
pre{white-space:pre-wrap;background:#f6f6f6;padding:.5rem;margin:.25rem 0}img{max-width:240px;border:1px solid #ddd}video{max-width:360px;display:block;margin:.5rem 0}\
@page{margin:12mm}@media print{body{margin:0}img,video,tr{break-inside:avoid}}";

fn flow_class(s: Option<FlowStatus>) -> &'static str {
    match s {
        Some(FlowStatus::Passed) => "passed",
        Some(FlowStatus::Failed) => "failed",
        Some(FlowStatus::Crashed) => "crashed",
        Some(FlowStatus::Hung) => "hung",
        Some(FlowStatus::Error) | None => "error",
    }
}

fn step_class(s: Option<StepStatus>) -> &'static str {
    match s {
        Some(StepStatus::Passed) => "passed",
        Some(StepStatus::Failed) | None => "failed",
        Some(StepStatus::Warned) => "warned",
        Some(StepStatus::Skipped) => "skipped",
    }
}

/// A link to a file in the run's folder, made safe as a relative URL.
fn href(path: &str) -> String {
    path.split('/')
        .map(|part| {
            part.bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn render(doc: &RunDoc) -> String {
    let mut s = String::new();
    s.push_str("<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    s.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'\">");
    s.push_str(&format!("<link rel=\"icon\" type=\"image/svg+xml\" href=\"{FAVICON}\">"));
    s.push_str(&format!(
        "<title>Rehearse: {} passed, {} failed</title><style>{STYLE}</style></head><body>",
        doc.passed, doc.failed
    ));
    s.push_str(&format!(
        "<h1>{}{} passed{}, {} failed</h1><p>Run {} on {}{}, {}. Rehearse {}. Random data from seed <code>{}</code>: <code>--seed {}</code> makes it again.</p>",
        doc.plan.as_deref().map(|p| format!("Plan {}: ", esc(p))).unwrap_or_default(),
        doc.passed,
        if doc.flaky > 0 { format!(" ({} flaky)", doc.flaky) } else { String::new() },
        doc.failed,
        esc(&doc.run),
        esc(&doc.platform),
        doc.environment.as_deref().map(|e| format!(", in {}", esc(e))).unwrap_or_default(),
        esc(&doc.time),
        esc(&doc.rehearse),
        doc.seed,
        doc.seed
    ));
    for f in &doc.flows {
        let class = flow_class(f.status);
        s.push_str(&format!(
            "<h2 class=\"{class}\">{} &middot; {class}{}</h2><p><code>{}</code> &middot; {:.1}s</p>",
            esc(&f.name),
            if f.flaky { format!(" on try {}, flaky", f.tries.len() + 1) } else { String::new() },
            esc(&f.file),
            f.duration_ms as f64 / 1000.0
        ));
        if let Some(fl) = &f.failure {
            s.push_str(&format!("<pre class=\"{class}\">{}: {}</pre>", fl.code, esc(&fl.message)));
            for n in fl.said.iter().map(|l| format!("it said: {l}")) {
                s.push_str(&format!("<div>{}</div>", esc(&n)));
            }
        }
        for v in &f.videos {
            s.push_str(&format!("<video controls preload=\"metadata\" src=\"{}\"></video>", href(v)));
        }
        // The tries before, each folded away: what failed then, with its screens.
        for (n, t) in f.tries.iter().enumerate() {
            let tclass = flow_class(t.status);
            let why = t.failure.as_ref().map(|fl| format!(": {}: {}", fl.code, esc(&fl.message))).unwrap_or_default();
            s.push_str(&format!(
                "<details><summary class=\"{tclass}\">Try {} &middot; {tclass}{why} &middot; {:.1}s</summary>{}</details>",
                n + 1,
                t.duration_ms as f64 / 1000.0,
                steps_table(&t.steps)
            ));
        }
        s.push_str(&steps_table(&f.steps));
        if !f.logs.is_empty() {
            s.push_str(&format!("<pre>{}</pre>", esc(&f.logs.join("\n"))));
        }
    }
    s.push_str("</body></html>\n");
    s
}

/// A flow's steps, or a try's, as a table.
fn steps_table(steps: &[crate::StepDoc]) -> String {
    let mut s = String::from("<table><tr><th>#</th><th>Step</th><th>Status</th><th>Detail</th><th>Screen</th></tr>");
    for st in steps {
        let num: Vec<String> = st.step.iter().map(ToString::to_string).collect();
        let class = step_class(st.status);
        let mut detail = String::new();
        if let Some(e) = &st.element {
            detail.push_str(&format!("<div>{}</div>", esc(e)));
        }
        if st.unsettled {
            detail.push_str("<div class=\"warned\">the screen was still moving</div>");
        }
        if let Some(fl) = &st.failure {
            detail.push_str(&format!("<pre>{}: {}</pre>", fl.code, esc(&fl.message)));
            for n in fl.notes() {
                detail.push_str(&format!("<div>{}</div>", esc(&n)));
            }
        }
        for file in &st.files {
            detail.push_str(&format!("<div><a href=\"{}\">{}</a></div>", href(file), esc(file)));
        }
        if !st.logs.is_empty() {
            detail.push_str(&format!("<pre>{}</pre>", esc(&st.logs.join("\n"))));
        }
        let shot = st
            .screenshot
            .as_ref()
            .map(|p| format!("<a href=\"{0}\"><img src=\"{0}\" alt=\"\"></a>", href(p)))
            .unwrap_or_default();
        s.push_str(&format!(
            "<tr><td>{}</td><td><code>{}</code>{}</td><td class=\"{class}\">{class}</td><td>{detail}</td><td>{shot}</td></tr>",
            num.join("."),
            esc(&st.text),
            st.app.as_ref().map(|a| format!(" <small>on {}</small>", esc(a))).unwrap_or_default()
        ));
    }
    s.push_str("</table>");
    s.push_str("</table>");
    s
}
