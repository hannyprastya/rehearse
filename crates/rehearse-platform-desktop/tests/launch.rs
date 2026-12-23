#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Starting a real program on this machine: the fake app, which dials the
//! hub as a real app with Rehearse's driver does.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rehearse_flow::AppSpec;
use rehearse_platform_desktop::Desktop;
use rehearse_ports::suite::driver_contract;
use rehearse_ports::{Device, Hub, Launch};
use rehearse_remote::RemoteHub;

/// The fake app's program, built if it isn't yet.
fn fake_app() -> PathBuf {
    let exe = format!("rehearse-fake-app{}", std::env::consts::EXE_SUFFIX);
    // The build profile's folder (target/debug), wherever below it this test sits.
    let me = std::env::current_exe().unwrap();
    let dir =
        me.ancestors().find(|a| a.file_name().is_some_and(|n| n == "debug" || n == "release")).unwrap().to_path_buf();
    let path = dir.join(&exe);
    if !path.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let ok = std::process::Command::new(cargo).args(["build", "-q", "-p", "rehearse-fake-app"]).status().unwrap();
        assert!(ok.success());
    }
    path
}

fn spec(exe: &Path) -> AppSpec {
    let mut a = AppSpec::default();
    let p = exe.to_string_lossy().to_string();
    match rehearse_platform_desktop::platform() {
        "windows" => a.windows = Some(p),
        "macos" => a.macos = Some(p),
        _ => a.linux = Some(p),
    }
    a
}

#[tokio::test]
async fn an_app_started_here_dials_in_and_passes_the_contract() {
    let hub = RemoteHub::bind().await.unwrap();
    let device = Desktop::this_machine();
    let app = spec(&fake_app());
    assert!(device.can_run(&app));
    let launch = Launch {
        name: "till".into(),
        endpoint: hub.endpoint(),
        args: vec![],
        base: std::env::temp_dir(),
        locale: None,
        link: None,
    };
    let running = device.launch(&app, &launch).await.unwrap();
    let d = hub.wait_for("till", Duration::from_secs(20)).await.unwrap();
    assert_eq!(d.hello().driver, "rehearse-fake-app");
    driver_contract(d.as_ref()).await.unwrap();
    assert!(running.exited().await.is_none());
    let printed = running.take_output();
    assert!(printed.iter().any(|l| l.contains("dialling the runner as `till`")), "{printed:?}");
    running.stop().await.unwrap();
    assert!(running.exited().await.is_some());
    running.stop().await.unwrap(); // twice is harmless
}

#[tokio::test]
async fn a_crash_is_seen() {
    let hub = RemoteHub::bind().await.unwrap();
    let device = Desktop::this_machine();
    let app = spec(&fake_app());
    let launch = Launch {
        name: "till".into(),
        endpoint: hub.endpoint(),
        args: vec!["--crash-on=signIn".into()],
        base: std::env::temp_dir(),
        locale: None,
        link: None,
    };
    let running = device.launch(&app, &launch).await.unwrap();
    let d = hub.wait_for("till", Duration::from_secs(20)).await.unwrap();
    let tree = d.tree().await.unwrap();
    let sign_in = tree.elements.iter().find(|e| e.id.as_deref() == Some("signIn")).unwrap().node;
    let _ = d.act(rehearse_protocol::Action::Tap { node: Some(sign_in), point: None }).await;
    for _ in 0..50 {
        if running.exited().await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let how = running.exited().await.unwrap();
    assert!(how.contains('3'), "exit code 3: {how}");
}

#[tokio::test]
async fn a_missing_build_says_how_to_make_it() {
    let hub = RemoteHub::bind().await.unwrap();
    let app = spec(Path::new("build/nope/till.exe"));
    let launch = Launch {
        name: "till".into(),
        endpoint: hub.endpoint(),
        args: vec![],
        base: std::env::temp_dir(),
        locale: None,
        link: None,
    };
    let e = Desktop::this_machine().launch(&app, &launch).await.unwrap_err();
    assert!(e.0.contains("main_rehearse.dart"), "{e}");
}

#[tokio::test]
async fn clearing_state_deletes_the_apps_folder_and_refuses_home() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("appdata").join("till");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("queue.db"), b"x").unwrap();
    let mut app = spec(Path::new("x"));
    app.data.insert(rehearse_platform_desktop::platform().into(), vec![data.to_string_lossy().into()]);
    Desktop::this_machine().clear_state(&app, dir.path().join("ws").as_path()).await.unwrap();
    assert!(!data.exists());
    // Again, now that it is gone: not an error.
    Desktop::this_machine().clear_state(&app, dir.path()).await.unwrap();

    let mut bad = spec(Path::new("x"));
    bad.data.insert(rehearse_platform_desktop::platform().into(), vec!["~".into()]);
    let e = Desktop::this_machine().clear_state(&bad, dir.path()).await.unwrap_err();
    assert!(e.0.contains("won't delete"), "{e}");
}
