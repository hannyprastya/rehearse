#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::sync::Arc;

use rehearse_ports::events::{Artifact, ArtifactKind, Failure, FlowStatus, StepStatus};
use rehearse_ports::{Event, Sink};
use rehearse_protocol::{ErrorCode, LogLevel};
use rehearse_results::{ArtifactSink, JsonlSink, ReportSink, RunDoc};

fn events() -> Vec<Event> {
    vec![
        Event::RunStarted {
            version: "rehearse-results/1".into(),
            rehearse: "0.0.1".into(),
            run: "r1".into(),
            time: "2026-12-12T10:00:00Z".into(),
            platform: "windows".into(),
            seed: 42,
            suite: Some("Shop & team".into()),
            environment: Some("stg".into()),
            plan: Some("smoke".into()),
        },
        Event::FlowStarted {
            flow: 1,
            name: "Sale <script>alert(1)</script>".into(),
            file: "flows/sale.yaml".into(),
            time: "t".into(),
            properties: [("ticket".to_string(), "PAY-12 <x>".to_string())].into(),
            attempt: 1,
        },
        Event::AppConnected {
            flow: 1,
            app: "till".into(),
            driver: "rehearse_driver".into(),
            driver_version: "0.0.1".into(),
            platform: "windows".into(),
            locale: Some("en".into()),
        },
        Event::StepStarted {
            flow: 1,
            step: vec![1],
            verb: "tap".into(),
            text: "tap {\"id\":\"pay\"}".into(),
            app: Some("till".into()),
        },
        Event::Log {
            flow: 1,
            step: Some(vec![1]),
            app: Some("till".into()),
            level: LogLevel::Info,
            message: "sale 41 <queued>".into(),
        },
        Event::Artifact {
            flow: 1,
            step: Some(vec![1]),
            artifact: Artifact {
                path: "01-sale/steps/001.png".into(),
                kind: ArtifactKind::Screenshot,
                bytes: Arc::new(rehearse_ports::fake::PNG_1X1.to_vec()),
            },
        },
        Event::StepFinished {
            flow: 1,
            step: vec![1],
            verb: "tap".into(),
            status: StepStatus::Passed,
            duration_ms: 120,
            unsettled: false,
            element: Some("button \"Pay\" id=pay".into()),
            failure: None,
        },
        Event::StepStarted {
            flow: 1,
            step: vec![2],
            verb: "see".into(),
            text: "see {\"text\":\"Paid\"}".into(),
            app: Some("till".into()),
        },
        Event::Artifact {
            flow: 1,
            step: Some(vec![2]),
            artifact: Artifact {
                path: "01-sale/failures/002/log.txt".into(),
                kind: ArtifactKind::Log,
                bytes: Arc::new(Vec::new()),
            },
        },
        Event::StepFinished {
            flow: 1,
            step: vec![2],
            verb: "see".into(),
            status: StepStatus::Failed,
            duration_ms: 10000,
            unsettled: true,
            element: None,
            failure: Some(Failure {
                code: ErrorCode::NoMatch,
                message: "nothing matches `text=\"Paid\"` after 10s".into(),
                nearest: vec!["\"Pay\" & more".into()],
                said: Vec::new(),
            }),
        },
        Event::FlowFinished {
            flow: 1,
            status: FlowStatus::Failed,
            duration_ms: 10200,
            failure: Some(Failure {
                code: ErrorCode::NoMatch,
                message: "nothing matches `text=\"Paid\"` after 10s".into(),
                nearest: vec!["\"Pay\" & more".into()],
                said: Vec::new(),
            }),
        },
        Event::FlowStarted {
            flow: 2,
            name: "Sign in".into(),
            file: "flows/sign-in.yaml".into(),
            time: "t".into(),
            properties: Default::default(),
            attempt: 1,
        },
        Event::FlowFinished {
            flow: 2,
            status: FlowStatus::Error,
            duration_ms: 30000,
            failure: Some(Failure {
                code: ErrorCode::NotConnected,
                message: "did not connect".into(),
                nearest: vec![],
                said: Vec::new(),
            }),
        },
        Event::RunFinished { passed: 0, failed: 2, duration_ms: 40200, flaky: 0 },
    ]
}

fn write_all(dir: &std::path::Path) {
    let mut sinks: Vec<Box<dyn Sink>> = vec![
        Box::new(JsonlSink::create(&dir.join("events.jsonl")).unwrap()),
        Box::new(ArtifactSink::new(dir)),
        Box::new(ReportSink::new(dir)),
    ];
    for e in events() {
        for s in &mut sinks {
            s.event(&e).unwrap();
        }
    }
    for s in &mut sinks {
        s.finish().unwrap();
    }
}

#[test]
fn run_json_folds_the_events() {
    let dir = tempfile::tempdir().unwrap();
    write_all(dir.path());
    let doc: RunDoc = serde_json::from_slice(&std::fs::read(dir.path().join("run.json")).unwrap()).unwrap();
    assert_eq!(doc.version, "rehearse-results/1");
    assert_eq!((doc.passed, doc.failed), (0, 2));
    assert_eq!(doc.plan.as_deref(), Some("smoke"));
    let f = &doc.flows[0];
    assert_eq!(f.status, Some(FlowStatus::Failed));
    assert_eq!(f.apps.len(), 1);
    assert_eq!(f.steps.len(), 2);
    assert_eq!(f.steps[0].screenshot.as_deref(), Some("01-sale/steps/001.png"));
    assert_eq!(f.steps[0].logs, ["till [info] sale 41 <queued>"]);
    assert_eq!(f.steps[1].files, ["01-sale/failures/002/log.txt"]);
    assert!(f.steps[1].unsettled);
    assert!(dir.path().join("01-sale/steps/001.png").is_file());
}

#[test]
fn events_jsonl_and_run_json_agree() {
    let dir = tempfile::tempdir().unwrap();
    write_all(dir.path());
    let text = std::fs::read_to_string(dir.path().join("events.jsonl")).unwrap();
    let mut report = rehearse_results::Report::default();
    for line in text.lines() {
        report.add(&serde_json::from_str(line).unwrap());
    }
    let doc: RunDoc = serde_json::from_slice(&std::fs::read(dir.path().join("run.json")).unwrap()).unwrap();
    assert_eq!(report.doc, doc, "run.json is exactly the events, folded");
}

#[test]
fn junit_counts_and_escapes() {
    let dir = tempfile::tempdir().unwrap();
    write_all(dir.path());
    let x = std::fs::read_to_string(dir.path().join("junit.xml")).unwrap();
    assert!(x.contains("tests=\"2\" failures=\"1\" errors=\"1\""), "{x}");
    assert!(x.contains("<failure type=\"no_match\""));
    assert!(x.contains("<error type=\"not_connected\""));
    assert!(x.contains("Sale &lt;script&gt;"));
    assert!(!x.contains("<script>"));
    assert!(x.contains("nearest: &quot;Pay&quot; &amp; more"));
    // The suite's name, and a flow's properties, escaped.
    assert!(x.contains("<testsuite name=\"Shop &amp; team\""), "{x}");
    assert!(x.contains("<property name=\"ticket\" value=\"PAY-12 &lt;x&gt;\"/>"), "{x}");
    assert_eq!(x.matches("name=\"ticket\"").count(), 1, "only the flow that has it: {x}");
    assert_eq!(x.matches("<property name=\"environment\" value=\"stg\"/>").count(), 2, "where each ran: {x}");
    assert_eq!(x.matches("<property name=\"plan\" value=\"smoke\"/>").count(), 2, "the plan each ran in: {x}");
}

#[test]
fn the_html_report_runs_nothing_from_the_app() {
    let dir = tempfile::tempdir().unwrap();
    write_all(dir.path());
    let h = std::fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert!(h.contains("<h1>Plan smoke: "), "the plan's name heads it");
    assert!(!h.contains("<script"), "no script, the app's text included");
    assert!(h.contains("Sale &lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(h.contains("Content-Security-Policy"));
    assert!(h.contains("default-src 'none'"));
    assert!(
        h.contains("<link rel=\"icon\" type=\"image/svg+xml\" href=\"data:image/svg+xml;base64,"),
        "Rehearse's mark on the tab"
    );
    assert!(h.contains("<img src=\"01-sale/steps/001.png\""));
    assert!(h.contains("sale 41 &lt;queued&gt;"));
    assert!(!h.contains("http://") && !h.contains("https://"), "nothing loaded from elsewhere");
}

/// A flow that failed on its first try and passed on its second.
fn flaky_events() -> Vec<Event> {
    let started = |attempt| Event::FlowStarted {
        flow: 1,
        name: "Sync".into(),
        file: "flows/sync.yaml".into(),
        time: "t".into(),
        properties: Default::default(),
        attempt,
    };
    let step = |status, failure: Option<Failure>| {
        vec![
            Event::StepStarted {
                flow: 1,
                step: vec![1],
                verb: "see".into(),
                text: "see: { text: Synced }".into(),
                app: None,
            },
            Event::StepFinished {
                flow: 1,
                step: vec![1],
                verb: "see".into(),
                status,
                duration_ms: 10,
                unsettled: false,
                element: None,
                failure,
            },
        ]
    };
    let missed = Failure {
        code: ErrorCode::NoMatch,
        message: "nothing matches `text=\"Synced\"` after 10s".into(),
        nearest: vec![],
        said: Vec::new(),
    };
    let mut ev = vec![Event::RunStarted {
        version: "rehearse-results/1".into(),
        rehearse: "0.0.1".into(),
        run: "r2".into(),
        time: "t".into(),
        platform: "web".into(),
        seed: 1,
        suite: None,
        environment: None,
        plan: None,
    }];
    ev.push(started(1));
    ev.extend(step(StepStatus::Failed, Some(missed.clone())));
    ev.push(Event::FlowFinished { flow: 1, status: FlowStatus::Failed, duration_ms: 10_000, failure: Some(missed) });
    ev.push(started(2));
    ev.extend(step(StepStatus::Passed, None));
    ev.push(Event::FlowFinished { flow: 1, status: FlowStatus::Passed, duration_ms: 900, failure: None });
    ev.push(Event::RunFinished { passed: 1, failed: 0, duration_ms: 11_000, flaky: 1 });
    ev
}

#[test]
fn a_flow_that_passed_on_its_second_try_is_flaky_and_keeps_its_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ReportSink::new(dir.path());
    for e in flaky_events() {
        s.event(&e).unwrap();
    }
    s.finish().unwrap();
    let doc: RunDoc = serde_json::from_slice(&std::fs::read(dir.path().join("run.json")).unwrap()).unwrap();
    assert_eq!((doc.passed, doc.failed, doc.flaky), (1, 0, 1));
    assert_eq!(doc.flows.len(), 1, "one flow, with its tries: {:?}", doc.flows);
    let f = &doc.flows[0];
    assert!(f.flaky);
    assert_eq!(f.tries.len(), 1);
    assert_eq!(f.tries[0].status, Some(FlowStatus::Failed));
    assert_eq!(f.tries[0].steps[0].status, Some(StepStatus::Failed));
    assert_eq!(f.steps[0].status, Some(StepStatus::Passed));

    let x = std::fs::read_to_string(dir.path().join("junit.xml")).unwrap();
    assert!(x.contains("<flakyFailure type=\"no_match\""), "{x}");
    assert!(!x.contains("<failure"), "it passed: {x}");
    let h = std::fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert!(h.contains("1 passed (1 flaky)") && h.contains("on try 2, flaky"), "{h}");
    assert!(h.contains("<details><summary class=\"failed\">Try 1"), "{h}");

    // Past runs say how many were flaky.
    let out = tempfile::tempdir().unwrap();
    let run = out.path().join("2026-12-15_10-00-00");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::copy(dir.path().join("run.json"), run.join("run.json")).unwrap();
    assert_eq!(rehearse_results::past_runs(out.path(), 10)[0].flaky, 1);
}
