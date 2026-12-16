#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A host serving a session of the fake app, reached through its real socket.

use std::sync::Arc;
use std::time::Duration;

use rehearse_core::{Bus, Engine, FlowSource, RunOptions};
use rehearse_flow::{Flow, Workspace};
use rehearse_host::{Endpoint, Reply, Request, SessionFile, call_with, serve};
use rehearse_ports::fake::{ContractApp, FakeDevice, FakeDriver, FakeHub};

const LIMIT: Duration = Duration::from_secs(10);

async fn start(id: &str) -> (Arc<FakeDevice>, rehearse_core::Session, Endpoint) {
    let hub = FakeHub::new();
    let device = Arc::new(FakeDevice::new("windows", hub.clone(), |_| Some(FakeDriver::new(ContractApp::new()))));
    let engine = Engine::new(hub, vec![device.clone()]);
    let flow = Flow::from_yaml("name: Contract\napp: { windows: app.exe }\nsteps:\n  - wait: 1ms\n").unwrap();
    let opts = RunOptions::new(Workspace::default(), std::env::temp_dir());
    let s =
        engine.start_session(FlowSource { file: "flow.yaml".into(), flow }, opts, Bus::new(Vec::new())).await.unwrap();
    let unique = format!("{id}-{}", std::process::id());
    (device, s, Endpoint::for_session(&unique))
}

async fn ask(e: &Endpoint, r: Request) -> Reply {
    call_with(e, &r, LIMIT).await.unwrap()
}

#[tokio::test]
async fn a_host_takes_requests_until_it_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let (device, session, endpoint) = start("t1").await;
    let file = SessionFile {
        id: "t1".into(),
        pid: std::process::id(),
        endpoint: endpoint.name().into(),
        apps: vec!["app".into()],
        platform: "windows".into(),
        flow: "flow.yaml".into(),
        results: dir.path().into(),
        ended: false,
        workspace: None,
    };
    file.write(dir.path()).unwrap();
    let path = dir.path().join(SessionFile::NAME);
    let host = tokio::spawn({
        let (e, p) = (endpoint.clone(), path.clone());
        async move { serve(session, e, &p, Duration::from_secs(600)).await }
    });
    // Until it is listening, connecting fails: wait for it.
    let mut tries = 0;
    while call_with(&endpoint, &Request::Info, LIMIT).await.is_err() {
        tries += 1;
        assert!(tries < 100, "the host never listened");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let found = rehearse_host::find(dir.path().parent().unwrap()).await;
    assert!(found.iter().any(|s| s.id == "t1"), "a live session is found in its run folder: {found:?}");

    let Reply::Tree(lines) = ask(&endpoint, Request::Tree { app: None }).await else { panic!() };
    let pin = lines.iter().find(|l| l.contains("id=pin")).unwrap().split_whitespace().next().unwrap().to_string();
    let Reply::Step(r) =
        ask(&endpoint, Request::Step { step: format!("setText: {{ ref: {pin}, to: \"1234\" }}"), app: None }).await
    else {
        panic!()
    };
    assert_eq!(r["status"], "passed", "{r}");
    let Reply::Step(r) = ask(&endpoint, Request::Step { step: "tap: { id: signIn }".into(), app: None }).await else {
        panic!()
    };
    assert!(r["changes"].as_array().unwrap().iter().any(|c| c.as_str().unwrap().contains("Welcome back")), "{r}");
    let Reply::Failed(f) = ask(&endpoint, Request::Step { step: "tapp: {}".into(), app: None }).await else { panic!() };
    assert!(f.message.contains("Did you mean `tap`"), "{f:?}");
    let png = dir.path().join("shot.png");
    let Reply::Saved(_) =
        ask(&endpoint, Request::Screenshot { app: None, device: false, out: png.to_string_lossy().into() }).await
    else {
        panic!()
    };
    assert!(png.is_file());
    let Reply::Flow(yaml) = ask(&endpoint, Request::Steps).await else { panic!() };
    assert!(yaml.contains("id: pin"), "{yaml}");

    assert_eq!(ask(&endpoint, Request::Stop).await, Reply::Stopped);
    host.await.unwrap().unwrap();
    assert_eq!(device.log(), ["clear app.exe", "launch app", "stop app"]);
    assert!(SessionFile::read(&path).unwrap().ended, "the file says the session ended");
    assert!(call_with(&endpoint, &Request::Info, Duration::from_secs(2)).await.is_err(), "nobody listens any more");
}

#[tokio::test]
async fn a_host_nobody_speaks_to_stops_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (device, session, endpoint) = start("t2").await;
    let path = dir.path().join(SessionFile::NAME);
    serve(session, endpoint, &path, Duration::from_millis(300)).await.unwrap();
    assert_eq!(device.log(), ["clear app.exe", "launch app", "stop app"]);
}

#[tokio::test]
async fn where_agents_may_not_act_the_socket_only_shows() {
    let dir = tempfile::tempdir().unwrap();
    let hub = FakeHub::new();
    let device = Arc::new(FakeDevice::new("windows", hub.clone(), |_| Some(FakeDriver::new(ContractApp::new()))));
    let flow = Flow::from_yaml("name: Contract\napp: { windows: app.exe }\nsteps:\n  - wait: 1ms\n").unwrap();
    let ws = Workspace::from_yaml("environments: { prod: { agents: false } }").unwrap().in_environment("prod").unwrap();
    let session = Engine::new(hub, vec![device])
        .start_session(
            FlowSource { file: "flow.yaml".into(), flow },
            RunOptions::new(ws, dir.path().into()),
            Bus::new(Vec::new()),
        )
        .await
        .unwrap();
    let endpoint = Endpoint::for_session(&format!("t3-{}", std::process::id()));
    let host = tokio::spawn({
        let (e, p) = (endpoint.clone(), dir.path().join(SessionFile::NAME));
        async move { serve(session, e, &p, Duration::from_secs(60)).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let Reply::Failed(f) = ask(&endpoint, Request::Step { step: "tap: { id: signIn }".into(), app: None }).await else {
        panic!("taken")
    };
    assert!(f.message.contains("prod has `agents: false`"), "{f:?}");
    let Reply::Tree(lines) = ask(&endpoint, Request::Tree { app: None }).await else { panic!() };
    assert!(lines.iter().any(|l| l.contains("id=signIn")));
    ask(&endpoint, Request::Stop).await;
    host.await.unwrap().unwrap();
}
