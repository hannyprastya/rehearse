//! A web app, in a browser on this machine: its build served from a folder
//! on a port of this machine's loopback, and opened in Chrome (or Edge,
//! Chromium) with a profile of its own, the run's settings after the `#` in the
//! page's address for the driver to read. The browser is given that address by way
//! of a page in a file only this user can read: in its arguments, the token would
//! show in the machine's list of processes, to every user.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use rehearse_flow::AppSpec;
use rehearse_ports::{Device, DeviceError, DeviceStep, Launch, Running};
use rehearse_protocol::launch;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::DesktopRunning;

/// The browser web apps open in, when this machine has one.
pub fn find_browser() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("REHEARSE_BROWSER").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                candidates.push(base.join("Google/Chrome/Application/chrome.exe"));
                candidates.push(base.join("Chromium/Application/chrome.exe"));
                candidates.push(base.join("Microsoft/Edge/Application/msedge.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        candidates.push("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into());
        candidates.push("/Applications/Chromium.app/Contents/MacOS/Chromium".into());
        candidates.push("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge".into());
    } else {
        for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"] {
            if let Ok(p) = rehearse_process::resolve(name, Path::new(".")) {
                candidates.push(p);
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// The longest a browser may take to start, and then to show the app's page.
const START_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// A browser, for web apps.
#[derive(Debug)]
pub struct Web {
    browser: PathBuf,
    /// The outside drivers of the browsers started, each by its process: what resizes a page and takes it to a link.
    open: Mutex<Vec<(Option<u32>, std::sync::Weak<crate::browser::BrowserDriver>)>>,
    /// The browsers of pages with a driver inside, each by its process, newest last: what reads their platform views.
    inside: Mutex<Vec<(Option<u32>, std::sync::Weak<Inside>)>>,
}

/// A browser whose page has its own driver. Its DevTools connection is kept,
/// unused, until the page shows a platform view (an element of the page that
/// Flutter can't see into): then the browser's outside driver reads it.
#[derive(Debug)]
struct Inside {
    devtools: Mutex<Option<rehearse_process::Devtools>>,
    driver: tokio::sync::Mutex<Option<Arc<crate::browser::BrowserDriver>>>,
}

impl Inside {
    /// The browser's outside driver, attached the first time it is asked for: what the page's platform
    /// views show, in the screen's pixels, as the page's own driver gives its tree.
    async fn driver(&self) -> Result<Arc<dyn rehearse_ports::Driver>, DeviceError> {
        let mut driver = self.driver.lock().await;
        if let Some(d) = driver.as_ref() {
            return Ok(d.clone());
        }
        let devtools = crate::lock(&self.devtools)
            .take()
            .ok_or_else(|| DeviceError("the browser's connection was lost".into()))?;
        let cdp = crate::cdp::Cdp::attach(devtools, START_LIMIT).await.map_err(DeviceError)?;
        let d = Arc::new(crate::browser::BrowserDriver::new(cdp).await.map_err(DeviceError)?.in_screen_pixels());
        *driver = Some(d.clone());
        Ok(d)
    }
}

impl Web {
    pub fn new(browser: PathBuf) -> Self {
        Self { browser, open: Mutex::default(), inside: Mutex::default() }
    }

    /// The outside driver of an app's page, found by its browser's process: two apps may be
    /// described alike, so what the flow says of one can't tell whose page it is.
    fn page_of(&self, running: &dyn Running) -> Option<Arc<crate::browser::BrowserDriver>> {
        crate::lock(&self.open).iter().find(|(pid, _)| *pid == running.pid()).and_then(|(_, d)| d.upgrade())
    }

    /// The browsers of pages with a driver inside that still run, newest last.
    fn insides(&self) -> Vec<(Option<u32>, Arc<Inside>)> {
        crate::lock(&self.inside).iter().filter_map(|(pid, i)| Some((*pid, i.upgrade()?))).collect()
    }

    /// The profile an app's browser keeps: a new one each launch, so a flow
    /// starts as a first visit; one that lasts for `keepState`. Under this user's own state
    /// folder, in a folder only they may open: in the machine's shared temporary folder another
    /// user could make the folder first, and so own the profile a browser is then started with.
    fn profile(&self, name: &str, keep: bool) -> PathBuf {
        let root = rehearse_process::state_dir().with_file_name("browsers");
        let mut made = std::fs::DirBuilder::new();
        made.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
        // A folder that can't be made is told of when the profile is prepared in it.
        let _ = made.create(&root);
        // An app's name is a flow's to choose: as one part of a path, it names nothing above this folder.
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        if keep {
            return root.join(format!("kept-{name}"));
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        root.join(format!("{name}-{stamp}"))
    }
}

/// The page to open: the app's address, the run's settings added after its `#`.
/// Not in its query: that goes to the server, and to its logs. A fragment the
/// address has already is kept, before the settings, and the driver puts it back.
pub fn page_address(base: &str, l: &Launch) -> String {
    let enc = |s: &str| percent(s, b"");
    let mut query = vec![
        format!("{}={}", launch::URL, enc(&l.endpoint.url)),
        format!("{}={}", launch::TOKEN, enc(&l.endpoint.token)),
        format!("{}={}", launch::NAME, enc(&l.name)),
    ];
    if let Some(locale) = &l.locale {
        query.push(format!("REHEARSE_LOCALE={}", enc(locale)));
    }
    let sep = if base.contains('#') { '&' } else { '#' };
    format!("{base}{sep}{}", query.join("&"))
}

/// `text` percent-encoded, letters, digits, `-_.~` and `also` kept as they are.
fn percent(text: &str, also: &[u8]) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b if also.contains(&b) => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The file in a profile that leads the browser to the page.
const OPENING: &str = "rehearse-opening.html";

/// Writes the page that leads at once to `address`, in the profile, which only
/// this user may open, and returns its `file:` address: what the browser is given.
fn opening_page(profile: &Path, address: &str) -> std::io::Result<String> {
    let path = profile.join(OPENING);
    // Made new, so with the permissions below, never a kept file's.
    let _ = std::fs::remove_file(&path);
    let attr = address.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Opening</title><meta http-equiv=\"refresh\" content=\"0;url={attr}\">"
    );
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    std::io::Write::write_all(&mut open.open(&path)?, page.as_bytes())?;
    Ok(file_address(&path))
}

/// A path as a `file:` address: `file:///C:/Users/…` on Windows, `file:///home/…` elsewhere.
fn file_address(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).replace('\\', "/");
    let encoded = percent(&text, b"/:");
    if encoded.starts_with('/') { format!("file://{encoded}") } else { format!("file:///{encoded}") }
}

/// The origin of an address: `http://127.0.0.1:5000`.
pub fn origin_of(address: &str) -> String {
    let (scheme, rest) = address.split_once("://").unwrap_or(("http", address));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{host}")
}

/// Grants the app's origin what a person would allow by hand, in a new
/// profile's preferences: reading and writing the clipboard. A profile kept
/// from before keeps what it has.
fn grant(profile: &Path, origin: &str) -> std::io::Result<()> {
    let prefs = profile.join("Default").join("Preferences");
    if prefs.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(prefs.parent().unwrap_or(profile))?;
    let origin = origin.replace(['"', '\\'], "");
    let text = format!(
        r#"{{"profile":{{"content_settings":{{"exceptions":{{"clipboard":{{"{origin},*":{{"setting":1}}}}}}}}}}}}"#
    );
    std::fs::write(prefs, text)
}

/// The content type a file is served with: a browser refuses a `.wasm` or a
/// module served as anything else.
pub fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "css" => "text/css",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// The file a request's path names under `root`, if it names one there.
pub fn file_for(root: &Path, request_path: &str) -> Option<PathBuf> {
    let path = request_path.split(['?', '#']).next().unwrap_or("/");
    let mut out = root.to_path_buf();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        if part == "." || part == ".." || part.contains(['\\', ':']) {
            return None;
        }
        out.push(part);
    }
    if out.is_dir() {
        out.push("index.html");
    }
    out.is_file().then_some(out)
}

/// Serves `root` on a free port of this machine's loopback, until the task is aborted.
async fn serve(root: PathBuf) -> std::io::Result<(u16, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let root = root.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut first = head.lines().next().unwrap_or("").split_whitespace();
                let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or("/"));
                let reply = match (method, file_for(&root, path)) {
                    ("GET" | "HEAD", Some(file)) => match tokio::fs::read(&file).await {
                        Ok(body) => (200, content_type(&file), body),
                        Err(_) => (500, "text/plain", b"can't read the file".to_vec()),
                    },
                    ("GET" | "HEAD", None) => (404, "text/plain", b"not found".to_vec()),
                    _ => (405, "text/plain", b"only GET".to_vec()),
                };
                let (status, kind, body) = reply;
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    405 => "Method Not Allowed",
                    _ => "Internal Server Error",
                };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                if method != "HEAD" {
                    let _ = stream.write_all(&body).await;
                }
            });
        }
    });
    Ok((port, task))
}

/// A web app open in its browser: the browser's process, and the server of its build.
#[derive(Debug)]
struct WebRunning {
    browser: DesktopRunning,
    server: Option<tokio::task::JoinHandle<()>>,
    /// A profile made for this launch alone, removed when it stops.
    profile: Option<PathBuf>,
    /// The browser's outside driver, for an app with `driver: outside`.
    driver: Option<Arc<dyn rehearse_ports::Driver>>,
    /// The page that opened the app, with the run's token in it: removed when it stops, kept profile or not.
    opening: Option<PathBuf>,
    /// For a page with its own driver: the browser's connection, kept while the page runs.
    inside: Option<Arc<Inside>>,
}

#[async_trait]
impl Running for WebRunning {
    fn pid(&self) -> Option<u32> {
        self.browser.pid
    }

    async fn exited(&self) -> Option<String> {
        self.browser.exited().await.map(|why| format!("the browser closed ({why})"))
    }

    async fn stop(&self) -> Result<(), DeviceError> {
        let r = self.browser.stop().await;
        if let Some(s) = &self.server {
            s.abort();
        }
        if let Some(p) = &self.opening {
            let _ = std::fs::remove_file(p);
        }
        if let Some(p) = &self.profile {
            // The browser may hold its files a moment after it ends.
            for _ in 0..10 {
                if std::fs::remove_dir_all(p).is_ok() || !p.exists() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
        r
    }

    fn take_output(&self) -> Vec<String> {
        // What the browser itself prints (its updater, its graphics, the address of its
        // DevTools) is no word of the app's: the page's console comes through the driver.
        // Read all the same, so its pipe never fills.
        let _ = self.browser.take_output();
        Vec::new()
    }

    /// What the browser printed, how far the page came, and what it wrote to its console.
    async fn last_words(&self) -> Vec<String> {
        let mut said: Vec<String> =
            self.browser.take_output().into_iter().map(|l| format!("the browser printed: {l}")).collect();
        let Some(devtools) = self.inside.as_ref().and_then(|i| crate::lock(&i.devtools).take()) else { return said };
        let limit = std::time::Duration::from_secs(4);
        match tokio::time::timeout(limit, crate::cdp::Cdp::attach(devtools, limit)).await {
            Ok(Ok(cdp)) => said.extend(crate::browser::how_far(&cdp).await),
            Ok(Err(e)) => said.push(format!("the browser: {e}")),
            Err(_) => said.push(format!("the browser does not answer within {}s", limit.as_secs())),
        }
        said
    }

    fn driver(&self) -> Option<Arc<dyn rehearse_ports::Driver>> {
        self.driver.clone()
    }
}

#[async_trait]
impl Device for Web {
    fn platform(&self) -> &str {
        "web"
    }

    fn can_run(&self, app: &AppSpec) -> bool {
        app.web.is_some()
    }

    /// Nothing to clear: each launch opens a profile of its own, a first visit
    /// (`keepState` keeps one profile instead).
    async fn clear_state(&self, _app: &AppSpec, _base: &Path) -> Result<(), DeviceError> {
        Ok(())
    }

    /// The outside driver of the newest page with its own driver.
    async fn system_driver(&self) -> Result<Arc<dyn rehearse_ports::Driver>, DeviceError> {
        let newest = self.insides().pop();
        let (_, inside) =
            newest.ok_or_else(|| DeviceError("no page with its own driver is open in a browser".into()))?;
        inside.driver().await
    }

    /// The outside driver of the app's own browser, and never another's: two apps may look alike.
    async fn outside_of(&self, pid: Option<u32>) -> Result<Arc<dyn rehearse_ports::Driver>, DeviceError> {
        let own = self.insides().into_iter().find(|(p, _)| *p == pid);
        let (_, inside) = own.ok_or_else(|| DeviceError("the app has no page with its own driver open".into()))?;
        inside.driver().await
    }

    fn device_steps(&self) -> &[DeviceStep] {
        &[DeviceStep::Window]
    }

    /// Goes to the link in the app's own page, as a person typing it in the address bar:
    /// an address, or one relative to the page's (`/orders/42`).
    async fn open_link(&self, _app: &AppSpec, running: Option<&dyn Running>, link: &str) -> Result<(), DeviceError> {
        let running =
            running.ok_or_else(|| DeviceError("the app has no page open: start it with a `launch` step".into()))?;
        let driver = self
            .page_of(running)
            .ok_or_else(|| DeviceError("on the web only an app with `driver: outside` can be given a link".into()))?;
        driver.navigate(link).await.map_err(DeviceError)
    }

    async fn resize(&self, _app: &AppSpec, running: &dyn Running, width: u32, height: u32) -> Result<(), DeviceError> {
        let driver = self.page_of(running).ok_or_else(|| {
            DeviceError("on the web only an app with `driver: outside` can be shown in another size".into())
        })?;
        driver.resize(width, height).await.map_err(DeviceError)
    }

    async fn launch(&self, app: &AppSpec, l: &Launch) -> Result<Box<dyn Running>, DeviceError> {
        let build = app.web.as_deref().ok_or_else(|| DeviceError("the app has no web build".into()))?;
        let (base, server) = if build.starts_with("http://") || build.starts_with("https://") {
            (build.to_string(), None)
        } else {
            let root = if Path::new(build).is_absolute() { PathBuf::from(build) } else { l.base.join(build) };
            if !root.join("index.html").is_file() {
                return Err(DeviceError(format!(
                    "the app's web build is not at {}: build it with `flutter build web --target lib/main_rehearse.dart`",
                    root.display()
                )));
            }
            let (port, task) = serve(root).await.map_err(|e| DeviceError(format!("serving the web build: {e}")))?;
            (format!("http://127.0.0.1:{port}/"), Some(task))
        };
        let outside = app.driver == rehearse_flow::AppDriver::Outside;
        // A page with no driver inside reads none of the run's settings: its own address, as it is.
        let page = if outside { base.clone() } else { page_address(&base, l) };
        let profile = self.profile(&l.name, app.keep_state);
        grant(&profile, &origin_of(&base)).map_err(|e| DeviceError(format!("preparing the browser's profile: {e}")))?;
        // The settings reach the browser in a file only this user can read, never in its arguments.
        let target = if outside {
            page
        } else {
            opening_page(&profile, &page)
                .map_err(|e| DeviceError(format!("writing the page that opens the app: {e}")))?
        };
        let mut args = vec![
            format!("--user-data-dir={}", profile.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-extensions".into(),
            "--disable-features=Translate,PasswordManagerOnboarding".into(),
            "--window-size=1280,900".into(),
            // A window behind another still draws, and its timers still run: else a
            // Flutter frame waiting on the browser never comes, and nothing settles.
            "--disable-backgrounding-occluded-windows".into(),
            "--disable-renderer-backgrounding".into(),
            "--disable-background-timer-throttling".into(),
        ];
        // Headless unless a person asks to watch: a window loses the focus to
        // whatever is clicked meanwhile, and a field without it takes no typing.
        if std::env::var_os("REHEARSE_HEADED").is_none() {
            args.push("--headless=new".into());
        }
        args.push(format!("--app={target}"));
        let mut command = rehearse_process::command(&self.browser, &args, &std::env::temp_dir());
        let started = |e: std::io::Error| DeviceError(format!("{} could not start: {e}", self.browser.display()));
        // The browser's DevTools protocol, over two pipes the browser inherits (on a port of the
        // loopback, any process on the machine could attach): the outside driver's, or, for a
        // page with its own driver, kept for its platform views.
        let (mut child, devtools) = rehearse_process::spawn_browser(&mut command).map_err(started)?;
        let (devtools, inside) = if outside {
            (Some(devtools), None)
        } else {
            let inside = Arc::new(Inside { devtools: Mutex::new(Some(devtools)), driver: Default::default() });
            let mut all = crate::lock(&self.inside);
            all.retain(|(_, i)| i.strong_count() > 0);
            all.push((child.id(), Arc::downgrade(&inside)));
            (None, Some(inside))
        };
        let output: Arc<Mutex<VecDeque<String>>> = Default::default();
        crate::read_output(&mut child, &output);
        let browser = DesktopRunning { pid: child.id(), child: Mutex::new(Some(child)), output };
        let mut running = WebRunning {
            browser,
            server,
            profile: (!app.keep_state).then_some(profile.clone()),
            driver: None,
            opening: (!outside).then(|| profile.join(OPENING)),
            inside,
        };
        if let Some(devtools) = devtools {
            let connected = async {
                let cdp = crate::cdp::Cdp::attach(devtools, START_LIMIT).await?;
                let driver = crate::browser::BrowserDriver::new(cdp).await?;
                driver.page_shows(START_LIMIT).await;
                Ok::<_, String>(driver)
            }
            .await;
            match connected {
                Ok(d) => {
                    d.opened_at(&base);
                    let d = Arc::new(d);
                    let mut open = crate::lock(&self.open);
                    open.retain(|(_, d)| d.strong_count() > 0);
                    open.push((running.browser.pid, Arc::downgrade(&d)));
                    running.driver = Some(d);
                }
                Err(e) => {
                    let _ = running.stop().await;
                    return Err(DeviceError(format!("the browser's outside driver: {e}")));
                }
            }
        }
        Ok(Box::new(running))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_a_file_under_the_build_and_nothing_outside_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("assets")).unwrap();
        std::fs::write(dir.path().join("index.html"), "x").unwrap();
        std::fs::write(dir.path().join("assets/a.wasm"), "x").unwrap();
        assert_eq!(file_for(dir.path(), "/").unwrap(), dir.path().join("index.html"));
        assert_eq!(file_for(dir.path(), "/?REHEARSE_URL=x").unwrap(), dir.path().join("index.html"));
        assert_eq!(file_for(dir.path(), "/assets/a.wasm").unwrap(), dir.path().join("assets/a.wasm"));
        assert_eq!(file_for(dir.path(), "/../secret"), None);
        assert_eq!(file_for(dir.path(), "/assets/..\\..\\x"), None);
        assert_eq!(file_for(dir.path(), "/sync"), None, "missing: a 404");
        assert_eq!(content_type(Path::new("a.wasm")), "application/wasm");
    }

    #[test]
    fn the_runs_settings_go_in_the_page_address() {
        let endpoint = rehearse_ports::Endpoint { url: "ws://127.0.0.1:4100/".into(), token: "t0 k&".into() };
        let l = Launch {
            name: "till".into(),
            endpoint,
            args: vec![],
            base: PathBuf::new(),
            locale: Some("de-DE".into()),
            link: None,
        };
        assert_eq!(
            page_address("http://127.0.0.1:5000/", &l),
            "http://127.0.0.1:5000/#REHEARSE_URL=ws%3A%2F%2F127.0.0.1%3A4100%2F&REHEARSE_TOKEN=t0%20k%26&REHEARSE_NAME=till&REHEARSE_LOCALE=de-DE"
        );
        assert!(page_address("https://app.example/?x=1", &l).starts_with("https://app.example/?x=1#REHEARSE_URL="));
        assert!(
            page_address("https://app.example/#/sign-in", &l)
                .starts_with("https://app.example/#/sign-in&REHEARSE_URL=")
        );
    }

    #[test]
    fn the_browser_is_given_a_private_file_and_never_the_token() {
        let profile = tempfile::tempdir().unwrap();
        let endpoint = rehearse_ports::Endpoint { url: "ws://127.0.0.1:4100/".into(), token: "s3cret-token".into() };
        let l = Launch { name: "till".into(), endpoint, args: vec![], base: PathBuf::new(), locale: None, link: None };
        let page = page_address("http://127.0.0.1:5000/", &l);
        let given = opening_page(profile.path(), &page).unwrap();
        assert!(given.starts_with("file:///") && given.ends_with(OPENING), "{given}");
        assert!(!given.contains("s3cret-token"), "the token is in what the browser is given: {given}");
        let written = std::fs::read_to_string(profile.path().join(OPENING)).unwrap();
        assert!(written.contains(&page.replace('&', "&amp;")), "the file leads to the page: {written}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(profile.path().join(OPENING)).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only its user may read it");
        }
        // A second launch in a kept profile writes it anew.
        opening_page(profile.path(), "http://127.0.0.1:1/").unwrap();
    }

    /// A server that gives each request a page with a button, after `wait`; its address.
    fn slow_server(wait: std::time::Duration) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                std::thread::spawn(move || {
                    let mut stream = stream.unwrap();
                    let _ = stream.read(&mut [0; 4096]);
                    std::thread::sleep(wait);
                    let page = "<!doctype html><button data-testid=\"here\">Here</button>";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                        page.len()
                    );
                });
            }
        });
        address
    }

    /// The browser starts on an empty page: an app counts as launched once the browser shows its page, so
    /// that a flow's first step looks at the app, with its whole time before it (#213).
    #[tokio::test]
    #[ignore = "needs Chrome or Edge: cargo xtask driver"]
    async fn browser_a_page_is_launched_once_it_shows() {
        let Some(browser) = find_browser() else {
            eprintln!("note: no Chrome, Edge or Chromium here, so a slow page was not opened");
            return;
        };
        let web = Some(slow_server(std::time::Duration::from_millis(1500)));
        let app = AppSpec { web, driver: rehearse_flow::AppDriver::Outside, ..AppSpec::default() };
        let l = Launch {
            name: "slow".into(),
            endpoint: rehearse_ports::Endpoint { url: "ws://127.0.0.1:1".into(), token: "none".into() },
            args: vec![],
            base: std::env::temp_dir(),
            locale: None,
            link: None,
        };
        let running = Web::new(browser).launch(&app, &l).await.unwrap();
        let tree = running.driver().unwrap().tree().await.unwrap();
        running.stop().await.unwrap();
        assert!(tree.elements.iter().any(|e| e.id.as_deref() == Some("here")), "{tree:?}");
    }

    #[test]
    fn a_path_becomes_a_file_address() {
        if cfg!(windows) {
            assert_eq!(file_address(Path::new(r"C:\Users\A B\state\x.html")), "file:///C:/Users/A%20B/state/x.html");
            assert_eq!(file_address(Path::new(r"\\?\C:\x.html")), "file:///C:/x.html");
        } else {
            assert_eq!(file_address(Path::new("/home/a b/x.html")), "file:///home/a%20b/x.html");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod grants {
    use super::*;

    #[test]
    fn the_clipboard_allowed_for_the_apps_origin() {
        assert_eq!(origin_of("http://127.0.0.1:5000/?x=1"), "http://127.0.0.1:5000");
        assert_eq!(origin_of("https://app.example/path"), "https://app.example");
        let dir = tempfile::tempdir().unwrap();
        grant(dir.path(), "http://127.0.0.1:5000").unwrap();
        let prefs = std::fs::read_to_string(dir.path().join("Default/Preferences")).unwrap();
        assert_eq!(
            prefs,
            r#"{"profile":{"content_settings":{"exceptions":{"clipboard":{"http://127.0.0.1:5000,*":{"setting":1}}}}}}"#
        );
    }
}
