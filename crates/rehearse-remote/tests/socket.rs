#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The hub and the remote driver against the fake app, over a real socket.

use std::time::Duration;

use rehearse_fake_app::{Ended, Options, serve};
use rehearse_ports::Hub;
use rehearse_ports::fake::ContractApp;
use rehearse_ports::suite::driver_contract;
use rehearse_protocol::{Action, DriverEvent, ErrorCode};
use rehearse_remote::RemoteHub;

const WAIT: Duration = Duration::from_secs(10);

async fn connect(hub: &RemoteHub, name: &str, options: Options) -> tokio::task::JoinHandle<Result<Ended, String>> {
    let e = hub.endpoint();
    let name = name.to_string();
    tokio::spawn(async move { serve(&e.url, &e.token, &name, ContractApp::new(), options).await })
}

#[tokio::test]
async fn the_remote_driver_passes_the_contract() {
    let hub = RemoteHub::bind().await.unwrap();
    let _app = connect(&hub, "till", Options::default()).await;
    let d = hub.wait_for("till", WAIT).await.unwrap();
    assert_eq!(d.hello().driver, "rehearse-fake-app");
    driver_contract(d.as_ref()).await.unwrap();
}

#[tokio::test]
async fn a_finer_picture_says_how_much_finer_and_an_older_drivers_is_the_screens() {
    let hub = RemoteHub::bind().await.unwrap();
    let _new = connect(&hub, "new", Options { finer: true, ..Default::default() }).await;
    let _old = connect(&hub, "old", Options::default()).await;
    let shot = hub.wait_for("new", WAIT).await.unwrap().screenshot_at(2.0).await.unwrap();
    assert_eq!(shot.scale, 2.0);
    assert!(shot.png.starts_with(b"\x89PNG"));
    let shot = hub.wait_for("old", WAIT).await.unwrap().screenshot_at(2.0).await.unwrap();
    assert_eq!(shot.scale, 1.0, "it drew the screen as it is, whatever was asked");
}

#[tokio::test]
async fn it_listens_on_this_machine_only() {
    let hub = RemoteHub::bind().await.unwrap();
    assert!(hub.endpoint().url.starts_with("ws://127.0.0.1:"), "{}", hub.endpoint().url);
    assert!(!format!("{:?}", hub.endpoint()).contains(&hub.endpoint().token), "the token stays out of logs");
}

#[tokio::test]
async fn a_wrong_token_is_refused() {
    let hub = RemoteHub::bind().await.unwrap();
    let e = hub.endpoint();
    let r = serve(&e.url, "not-the-token", "till", ContractApp::new(), Options::default()).await;
    assert!(r.unwrap_err().contains("401"), "refused as unauthorized");
    assert!(hub.wait_for("till", Duration::from_millis(300)).await.is_err());
}

#[tokio::test]
async fn a_second_app_of_the_same_name_is_refused() {
    let hub = RemoteHub::bind().await.unwrap();
    let _first = connect(&hub, "till", Options::default()).await;
    hub.wait_for("till", WAIT).await.unwrap();
    let e = hub.endpoint();
    let r = serve(&e.url, &e.token, "till", ContractApp::new(), Options::default()).await;
    assert!(r.unwrap_err().contains("409"));
}

#[tokio::test]
async fn another_protocol_version_is_named() {
    let hub = RemoteHub::bind().await.unwrap();
    let _app = connect(&hub, "till", Options { protocols: vec!["rehearse/9".into()], ..Default::default() }).await;
    let e = hub.wait_for("till", WAIT).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported, "refused, not timed out");
    assert!(e.message.contains("speaks rehearse/9, and this runner speaks rehearse/1"), "{}", e.message);
}

#[tokio::test]
async fn logs_and_changes_arrive_as_events() {
    let hub = RemoteHub::bind().await.unwrap();
    let _app = connect(&hub, "till", Options::default()).await;
    let d = hub.wait_for("till", WAIT).await.unwrap();
    let mut events = d.events();
    let tree = d.tree().await.unwrap();
    let pin = tree.elements.iter().find(|e| e.id.as_deref() == Some("pin")).unwrap().node;
    let sign_in = tree.elements.iter().find(|e| e.id.as_deref() == Some("signIn")).unwrap().node;
    d.act(Action::SetText { node: pin, text: "0000".into() }).await.unwrap();
    d.act(Action::Tap { node: Some(sign_in), point: None }).await.unwrap();
    let mut seen = Vec::new();
    while let Ok(Ok(e)) = tokio::time::timeout(Duration::from_secs(2), events.recv()).await {
        seen.push(e);
        if seen.iter().any(|e| matches!(e, DriverEvent::Log { .. })) {
            break;
        }
    }
    assert!(seen.contains(&DriverEvent::Changed));
    assert!(
        seen.iter().any(|e| matches!(e, DriverEvent::Log { message, .. } if message == "wrong PIN: 4 digits")),
        "{seen:?}"
    );
}

#[tokio::test]
async fn a_crash_fails_every_waiting_call() {
    let hub = RemoteHub::bind().await.unwrap();
    let app = connect(&hub, "till", Options { crash_on: Some("signIn".into()), ..Default::default() }).await;
    let d = hub.wait_for("till", WAIT).await.unwrap();
    let tree = d.tree().await.unwrap();
    let sign_in = tree.elements.iter().find(|e| e.id.as_deref() == Some("signIn")).unwrap().node;
    let r = d.act(Action::Tap { node: Some(sign_in), point: None }).await;
    assert_eq!(r.unwrap_err().code, ErrorCode::AppCrashed);
    assert_eq!(app.await.unwrap().unwrap(), Ended::Crashed);
    assert!(!d.is_connected());
    assert_eq!(d.ping().await.unwrap_err().code, ErrorCode::AppCrashed);
}

#[tokio::test]
async fn a_hung_app_leaves_the_call_waiting_for_the_runner_to_time() {
    let hub = RemoteHub::bind().await.unwrap();
    let _app = connect(&hub, "till", Options { hang_on: Some("signIn".into()), ..Default::default() }).await;
    let d = hub.wait_for("till", WAIT).await.unwrap();
    let tree = d.tree().await.unwrap();
    let sign_in = tree.elements.iter().find(|e| e.id.as_deref() == Some("signIn")).unwrap().node;
    let r =
        tokio::time::timeout(Duration::from_millis(500), d.act(Action::Tap { node: Some(sign_in), point: None })).await;
    assert!(r.is_err(), "the driver itself never times out: the runner does");
    assert!(d.is_connected());
}

#[tokio::test]
async fn forgetting_an_app_closes_it_and_frees_its_name() {
    let hub = RemoteHub::bind().await.unwrap();
    let app = connect(&hub, "till", Options::default()).await;
    hub.wait_for("till", WAIT).await.unwrap();
    hub.forget("till").await;
    assert_eq!(app.await.unwrap().unwrap(), Ended::Closed);
    let _again = connect(&hub, "till", Options::default()).await;
    hub.wait_for("till", WAIT).await.unwrap();
}

#[tokio::test]
async fn an_app_that_never_dials_times_out() {
    let hub = RemoteHub::bind().await.unwrap();
    let e = hub.wait_for("nobody", Duration::from_millis(200)).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::NotConnected);
}

#[tokio::test]
async fn a_page_from_another_machine_is_refused() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let hub = RemoteHub::bind().await.unwrap();
    let e = hub.endpoint();
    let address = format!("{}?token={}&name=web", e.url, e.token);
    let mut req = address.as_str().into_client_request().unwrap();
    req.headers_mut().insert("origin", "https://evil.example".parse().unwrap());
    let err = tokio_tungstenite::connect_async(req).await.unwrap_err().to_string();
    assert!(err.contains("403"), "{err}");
    let mut req = address.as_str().into_client_request().unwrap();
    req.headers_mut().insert("origin", "http://localhost:5000".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_ok(), "a page on this machine may connect");
}
