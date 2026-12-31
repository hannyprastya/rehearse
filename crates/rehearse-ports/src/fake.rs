//! Fakes of each contract, for testing the core with no app, and the
//! contract app: a small app that every driver's tests can stand up.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use rehearse_flow::{AppSpec, DeviceSpec};
use rehearse_protocol::{
    Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, LogLevel, NodeId, PROTOCOL, Point, Rect, Size,
    States, Tree,
};
use tokio::sync::{Notify, broadcast};

use crate::{Device, DeviceError, DeviceStep, Driver, DriverError, Endpoint, Hub, Launch, Running};

/// The smallest valid PNG: one transparent pixel.
pub const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0b, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x00, 0x02, 0x00, 0x00, 0x05, 0x00, 0x01, 0x7a, 0x5e, 0xab, 0x3f, 0x00,
    0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An app a fake driver serves: a tree, and what actions do to it.
pub trait FakeApp: Send + std::fmt::Debug {
    fn tree(&self) -> Vec<Element>;
    fn act(&mut self, action: &Action) -> Result<(), DriverError>;
    /// Lines the app prints after an action.
    fn take_logs(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn set_network(&mut self, _online: bool) {}
    /// A driver waits for the screen to be still: whether it gets there.
    fn comes_to_rest(&mut self) -> bool {
        true
    }
}

/// The contract app. A sign-in screen (a PIN field, a sign-in button, a
/// checkbox); signing in leads to a home screen with a greeting, a list of
/// 30 items of which 8 show at a time, a sync button and a sign-out button.
#[derive(Debug, Clone)]
pub struct ContractApp {
    screen: Screen,
    pin: String,
    remember: bool,
    focused: Option<NodeId>,
    scroll: usize,
    online: bool,
    synced: Option<bool>,
    logs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    SignIn,
    Home,
}

/// The contract app's nodes.
pub mod nodes {
    use rehearse_protocol::NodeId;
    pub const FORM: NodeId = NodeId(1);
    pub const PIN: NodeId = NodeId(2);
    pub const SIGN_IN: NodeId = NodeId(3);
    pub const REMEMBER: NodeId = NodeId(4);
    pub const HOME: NodeId = NodeId(10);
    pub const GREETING: NodeId = NodeId(11);
    pub const LIST: NodeId = NodeId(12);
    pub const SYNC: NodeId = NodeId(13);
    pub const SYNC_STATE: NodeId = NodeId(14);
    pub const SIGN_OUT: NodeId = NodeId(15);
    /// Item `i` (from 1) is node `ITEM_BASE + i`.
    pub const ITEM_BASE: u64 = 100;
}

/// The PIN that signs in.
pub const CONTRACT_PIN: &str = "1234";

impl Default for ContractApp {
    fn default() -> Self {
        Self::new()
    }
}

fn el(node: NodeId, parent: Option<NodeId>, rect: (f64, f64, f64, f64)) -> Element {
    Element { node, parent, rect: Rect { x: rect.0, y: rect.1, width: rect.2, height: rect.3 }, ..Default::default() }
}

impl ContractApp {
    pub const ITEMS: usize = 30;
    pub const VISIBLE: usize = 8;

    pub fn new() -> Self {
        Self {
            screen: Screen::SignIn,
            pin: String::new(),
            remember: false,
            focused: None,
            scroll: 0,
            online: true,
            synced: None,
            logs: Vec::new(),
        }
    }

    fn sign_in(&mut self) {
        if self.pin == CONTRACT_PIN {
            self.screen = Screen::Home;
            self.focused = None;
            self.logs.push("signed in".into());
        } else {
            self.logs.push(format!("wrong PIN: {} digits", self.pin.len()));
        }
    }

    fn tap_node(&mut self, node: NodeId) -> Result<(), DriverError> {
        use nodes::*;
        let present = self.tree().iter().any(|e| e.node == node);
        if !present {
            return Err(DriverError::new(ErrorCode::StaleRef, format!("node {} is no longer on screen", node.0)));
        }
        match node {
            PIN => self.focused = Some(PIN),
            SIGN_IN => self.sign_in(),
            REMEMBER => self.remember = !self.remember,
            SYNC => {
                self.synced = Some(self.online);
                self.logs.push(if self.online { "synced".into() } else { "sync failed: offline".into() });
            }
            SIGN_OUT => *self = ContractApp { online: self.online, ..ContractApp::new() },
            _ => {}
        }
        Ok(())
    }

    fn node_at(&self, p: Point) -> Option<NodeId> {
        // The last element in tree order is drawn on top.
        self.tree()
            .iter()
            .rev()
            .find(|e| {
                !e.hidden
                    && !e.actions.is_empty()
                    && p.x >= e.rect.x
                    && p.x < e.rect.right()
                    && p.y >= e.rect.y
                    && p.y < e.rect.bottom()
            })
            .map(|e| e.node)
    }

    fn target(&self, node: Option<NodeId>, point: Option<Point>) -> Result<Option<NodeId>, DriverError> {
        match (node, point) {
            (Some(n), _) => Ok(Some(n)),
            (None, Some(p)) => Ok(self.node_at(p)),
            (None, None) => Err(DriverError::new(ErrorCode::Internal, "an action needs a node or a point")),
        }
    }
}

impl FakeApp for ContractApp {
    fn tree(&self) -> Vec<Element> {
        use nodes::*;
        match self.screen {
            Screen::SignIn => vec![
                Element { role: Some("group".into()), ..el(FORM, None, (0.0, 0.0, 400.0, 600.0)) },
                Element {
                    id: Some("pin".into()),
                    role: Some("textField".into()),
                    label: Some("PIN".into()),
                    value: Some(self.pin.clone()),
                    hint: Some("4 digits".into()),
                    states: States {
                        enabled: Some(true),
                        focused: Some(self.focused == Some(PIN)),
                        ..Default::default()
                    },
                    actions: vec!["tap".into(), "setText".into()],
                    ..el(PIN, Some(FORM), (20.0, 100.0, 360.0, 48.0))
                },
                Element {
                    id: Some("signIn".into()),
                    role: Some("button".into()),
                    label: Some("Sign in".into()),
                    states: States { enabled: Some(true), ..Default::default() },
                    actions: vec!["tap".into()],
                    ..el(SIGN_IN, Some(FORM), (20.0, 180.0, 360.0, 48.0))
                },
                Element {
                    role: Some("checkbox".into()),
                    label: Some("Remember me".into()),
                    states: States { enabled: Some(true), checked: Some(self.remember), ..Default::default() },
                    actions: vec!["tap".into()],
                    ..el(REMEMBER, Some(FORM), (20.0, 250.0, 200.0, 32.0))
                },
            ],
            Screen::Home => {
                let mut v = vec![
                    Element { role: Some("group".into()), ..el(HOME, None, (0.0, 0.0, 400.0, 600.0)) },
                    Element {
                        id: Some("greeting".into()),
                        label: Some("Signed in\nWelcome back".into()),
                        ..el(GREETING, Some(HOME), (20.0, 20.0, 360.0, 40.0))
                    },
                    Element {
                        id: Some("items".into()),
                        role: Some("list".into()),
                        actions: vec!["scroll".into()],
                        ..el(LIST, Some(HOME), (0.0, 80.0, 400.0, 400.0))
                    },
                ];
                for i in 1..=Self::ITEMS {
                    let row = i as f64 - 1.0 - self.scroll as f64;
                    let hidden = row < 0.0 || row >= Self::VISIBLE as f64;
                    v.push(Element {
                        role: Some("button".into()),
                        label: Some(format!("Item {i}")),
                        hidden,
                        actions: vec!["tap".into()],
                        ..el(NodeId(ITEM_BASE + i as u64), Some(LIST), (0.0, 80.0 + row * 50.0, 400.0, 50.0))
                    });
                }
                v.push(Element {
                    id: Some("sync".into()),
                    role: Some("button".into()),
                    label: Some("Sync".into()),
                    actions: vec!["tap".into()],
                    ..el(SYNC, Some(HOME), (20.0, 500.0, 170.0, 48.0))
                });
                if let Some(ok) = self.synced {
                    v.push(Element {
                        id: Some("syncState".into()),
                        label: Some(if ok { "Synced" } else { "Offline" }.into()),
                        ..el(SYNC_STATE, Some(HOME), (20.0, 560.0, 170.0, 30.0))
                    });
                }
                v.push(Element {
                    id: Some("signOut".into()),
                    role: Some("button".into()),
                    label: Some("Sign out".into()),
                    actions: vec!["tap".into()],
                    ..el(SIGN_OUT, Some(HOME), (210.0, 500.0, 170.0, 48.0))
                });
                v
            }
        }
    }

    fn act(&mut self, action: &Action) -> Result<(), DriverError> {
        match action {
            Action::Tap { node, point } | Action::DoubleTap { node, point } | Action::LongPress { node, point, .. } => {
                match self.target(*node, *point)? {
                    Some(n) => self.tap_node(n),
                    None => Ok(()), // a tap on nothing does nothing, as on a real screen
                }
            }
            Action::SetText { node, text } => {
                if *node != nodes::PIN || self.screen != Screen::SignIn {
                    return Err(DriverError::new(
                        ErrorCode::StaleRef,
                        format!("node {} is not a text field on screen", node.0),
                    ));
                }
                self.focused = Some(nodes::PIN);
                self.pin = text.clone();
                Ok(())
            }
            Action::Type { text } => {
                if self.focused == Some(nodes::PIN) {
                    self.pin.push_str(text);
                }
                Ok(())
            }
            Action::Erase { count } => {
                if self.focused == Some(nodes::PIN) {
                    for _ in 0..*count {
                        self.pin.pop();
                    }
                }
                Ok(())
            }
            Action::Key { key } => {
                if key == "enter" && self.focused == Some(nodes::PIN) {
                    self.sign_in();
                }
                Ok(())
            }
            Action::Scroll { direction, .. } => {
                if self.screen == Screen::Home {
                    let max = Self::ITEMS - Self::VISIBLE;
                    match direction {
                        Direction::Down => self.scroll = (self.scroll + 4).min(max),
                        Direction::Up => self.scroll = self.scroll.saturating_sub(4),
                        _ => {}
                    }
                }
                Ok(())
            }
            Action::HideKeyboard => {
                self.focused = None;
                Ok(())
            }
            // The driver keeps the clipboard: it is the device's, not the app's.
            // A paste reaches the app as the text typed (see FakeDriver::act).
            Action::SetClipboard { .. } | Action::Paste => Ok(()),
            Action::Swipe { from, to, .. } => {
                if self.screen == Screen::Home {
                    let max = Self::ITEMS - Self::VISIBLE;
                    if to.y < from.y {
                        self.scroll = (self.scroll + 4).min(max);
                    } else if to.y > from.y {
                        self.scroll = self.scroll.saturating_sub(4);
                    }
                }
                Ok(())
            }
        }
    }

    fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    fn set_network(&mut self, online: bool) {
        self.online = online;
    }
}

/// The `hello` a fake driver gives.
pub fn fake_hello(platform: &str) -> Hello {
    Hello {
        driver: "fake".into(),
        version: "0.0.0".into(),
        protocols: vec![PROTOCOL.into()],
        platform: platform.into(),
        locale: Some("en".into()),
        screen: Size { width: 400.0, height: 600.0, scale: 1.0 },
        abilities: vec![
            Ability::Tree,
            Ability::Act,
            Ability::Settle,
            Ability::Screenshot,
            Ability::Network,
            Ability::Logs,
            Ability::Clipboard,
        ],
        actions: [
            "tap",
            "doubleTap",
            "longPress",
            "setText",
            "chooseFile",
            "type",
            "erase",
            "scroll",
            "swipe",
            "key",
            "hideKeyboard",
            "setClipboard",
            "paste",
        ]
        .map(String::from)
        .to_vec(),
    }
}

/// How a fake driver misbehaves, when a test asks it to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Faults {
    /// The screen never stops moving.
    pub never_settles: bool,
    /// The app has gone: every call fails as crashed.
    pub crashed: bool,
    /// The app stopped answering: every call waits forever.
    pub hung: bool,
    /// Every call takes this long before it answers.
    pub slow: Option<Duration>,
    /// No field has the focus for this many of the actions that need one.
    pub unfocused: u32,
}

/// A driver over a [`FakeApp`], in this process.
#[derive(Debug)]
pub struct FakeDriver {
    hello: Hello,
    app: Mutex<Box<dyn FakeApp>>,
    events: broadcast::Sender<DriverEvent>,
    actions: Mutex<Vec<Action>>,
    faults: Mutex<Faults>,
    connected: AtomicBool,
    /// The files each `choose_files` and `answer_chooser` was given.
    chosen: Mutex<Vec<Vec<std::path::PathBuf>>>,
    /// Every tap it is asked to watch opens a file chooser.
    opens_chooser: AtomicBool,
    /// How many taps it was asked to watch for one.
    watched: AtomicUsize,
    /// How often it was told of a person.
    persons: AtomicUsize,
    /// The device's clipboard, as `setClipboard` left it.
    clipboard: Mutex<Option<String>>,
    /// The picture `screenshot` gives, when a test sets one; else a 1x1 PNG.
    screen: Mutex<Option<Vec<u8>>>,
    finer: Mutex<Option<crate::Shot>>,
    /// How much further down everything is until an element is brought into view.
    below: Mutex<f64>,
}

impl FakeDriver {
    pub fn new(app: impl FakeApp + 'static) -> Arc<Self> {
        Self::with_hello(app, fake_hello("windows"))
    }

    pub fn with_hello(app: impl FakeApp + 'static, hello: Hello) -> Arc<Self> {
        let (events, _) = broadcast::channel(256);
        Arc::new(Self {
            hello,
            app: Mutex::new(Box::new(app)),
            events,
            actions: Mutex::new(Vec::new()),
            faults: Mutex::new(Faults::default()),
            connected: AtomicBool::new(true),
            chosen: Mutex::new(Vec::new()),
            opens_chooser: AtomicBool::new(false),
            watched: AtomicUsize::new(0),
            persons: AtomicUsize::new(0),
            clipboard: Mutex::new(None),
            screen: Mutex::new(None),
            finer: Mutex::new(None),
            below: Mutex::new(0.0),
        })
    }

    /// The picture `screenshot` gives from now on.
    pub fn set_screen(&self, png: Vec<u8>) {
        *lock(&self.screen) = Some(png);
    }

    /// The picture `screenshot_at` gives from now on when one finer than the screen is asked for.
    pub fn set_finer(&self, png: Vec<u8>, scale: f64) {
        *lock(&self.finer) = Some(crate::Shot { png, scale });
    }

    /// The actions done so far.
    pub fn actions(&self) -> Vec<Action> {
        lock(&self.actions).clone()
    }

    /// A page scrolled away: everything is `by` further down until an element is brought into view.
    pub fn set_below(&self, by: f64) {
        *lock(&self.below) = by;
    }

    /// Whether the taps it watches open a file chooser from now on.
    pub fn set_opens_chooser(&self, opens: bool) {
        self.opens_chooser.store(opens, Ordering::SeqCst);
    }

    /// How many taps it was asked to watch for a chooser.
    pub fn watched(&self) -> usize {
        self.watched.load(Ordering::SeqCst)
    }

    /// How often it was told that a person acts in the app.
    pub fn persons(&self) -> usize {
        self.persons.load(Ordering::SeqCst)
    }

    /// The files chosen so far, a list for each time; an empty one for a chooser closed with none.
    pub fn chosen(&self) -> Vec<Vec<std::path::PathBuf>> {
        lock(&self.chosen).clone()
    }

    pub fn set_faults(&self, faults: Faults) {
        *lock(&self.faults) = faults;
        if faults.crashed {
            self.connected.store(false, Ordering::SeqCst);
        }
    }

    /// Something the app printed.
    pub fn print(&self, message: &str) {
        let _ = self.events.send(DriverEvent::Log { level: LogLevel::Info, message: message.into() });
    }

    async fn check(&self) -> Result<(), DriverError> {
        let f = *lock(&self.faults);
        if f.crashed {
            return Err(DriverError::new(ErrorCode::AppCrashed, "the app's connection closed"));
        }
        if f.hung {
            std::future::pending::<()>().await;
        }
        if let Some(d) = f.slow {
            tokio::time::sleep(d).await;
        }
        Ok(())
    }
}

#[async_trait]
impl Driver for FakeDriver {
    fn hello(&self) -> &Hello {
        &self.hello
    }

    async fn tree(&self) -> Result<Tree, DriverError> {
        self.check().await?;
        let settled = !lock(&self.faults).never_settles;
        let mut elements = lock(&self.app).tree();
        elements.iter_mut().for_each(|e| e.rect.y += *lock(&self.below));
        Ok(Tree { elements, settled, origin: None })
    }

    async fn reveal(&self, _node: rehearse_protocol::NodeId) -> Result<bool, DriverError> {
        self.check().await?;
        Ok(std::mem::take(&mut *lock(&self.below)) != 0.0)
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        self.check().await?;
        lock(&self.actions).push(action.clone());
        if let Action::SetClipboard { text } = &action {
            *lock(&self.clipboard) = Some(text.clone());
        }
        if matches!(action, Action::Type { .. } | Action::Erase { .. } | Action::Paste) {
            let left = &mut lock(&self.faults).unfocused;
            if *left > 0 {
                *left -= 1;
                return Err(DriverError::new(ErrorCode::NoMatch, "no text field has the focus"));
            }
        }
        // A paste is the clipboard typed into the focused field.
        let action = match action {
            Action::Paste => Action::Type { text: lock(&self.clipboard).clone().unwrap_or_default() },
            other => other,
        };
        let logs = {
            let mut app = lock(&self.app);
            app.act(&action)?;
            app.take_logs()
        };
        for l in logs {
            self.print(&l);
        }
        let _ = self.events.send(DriverEvent::Changed);
        Ok(())
    }

    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        self.check().await?;
        if lock(&self.faults).never_settles {
            tokio::time::sleep(budget).await;
            return Ok(false);
        }
        if !lock(&self.app).comes_to_rest() {
            tokio::time::sleep(budget).await;
            return Ok(false);
        }
        Ok(true)
    }

    async fn choose_files(
        &self,
        _node: rehearse_protocol::NodeId,
        files: &[std::path::PathBuf],
    ) -> Result<(), DriverError> {
        self.check().await?;
        lock(&self.chosen).push(files.to_vec());
        Ok(())
    }

    async fn hold_chooser(
        &self,
        _at: Option<rehearse_protocol::NodeId>,
        _wait: Duration,
        opening: crate::Opening<'_>,
    ) -> Result<bool, DriverError> {
        self.watched.fetch_add(1, Ordering::SeqCst);
        opening.await?;
        Ok(self.opens_chooser.load(Ordering::SeqCst))
    }

    async fn answer_chooser(&self, files: &[std::path::PathBuf]) -> Result<(), DriverError> {
        self.check().await?;
        lock(&self.chosen).push(files.to_vec());
        Ok(())
    }

    async fn person_acts(&self) -> Result<(), DriverError> {
        self.persons.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
        self.check().await?;
        Ok(lock(&self.screen).clone().unwrap_or_else(|| PNG_1X1.to_vec()))
    }

    async fn screenshot_at(&self, scale: f64) -> Result<crate::Shot, DriverError> {
        let finer = lock(&self.finer).clone().filter(|_| scale > 1.0);
        match finer {
            Some(shot) => self.check().await.map(|()| shot),
            None => Ok(crate::Shot { png: self.screenshot().await?, scale: 1.0 }),
        }
    }

    async fn set_network(&self, online: bool) -> Result<(), DriverError> {
        self.check().await?;
        lock(&self.app).set_network(online);
        Ok(())
    }

    async fn ping(&self) -> Result<(), DriverError> {
        self.check().await
    }

    async fn clipboard(&self) -> Result<Option<String>, DriverError> {
        self.check().await?;
        Ok(lock(&self.clipboard).clone())
    }

    fn events(&self) -> broadcast::Receiver<DriverEvent> {
        self.events.subscribe()
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
}

/// A hub whose apps connect when a [`FakeDevice`] launches them.
#[derive(Debug, Default)]
pub struct FakeHub {
    drivers: Mutex<HashMap<String, Arc<dyn Driver>>>,
    arrived: Notify,
}

impl FakeHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn connect(&self, name: &str, driver: Arc<dyn Driver>) {
        lock(&self.drivers).insert(name.into(), driver);
        self.arrived.notify_waiters();
    }
}

#[async_trait]
impl Hub for FakeHub {
    fn endpoint(&self) -> Endpoint {
        Endpoint { url: "ws://127.0.0.1:1/fake".into(), token: "fake-token".into() }
    }

    async fn wait_for(&self, name: &str, timeout: Duration) -> Result<Arc<dyn Driver>, DriverError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.arrived.notified();
            if let Some(d) = lock(&self.drivers).get(name) {
                return Ok(d.clone());
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Err(DriverError::new(ErrorCode::NotConnected, format!("app `{name}` did not connect")));
            }
        }
    }

    async fn forget(&self, name: &str) {
        lock(&self.drivers).remove(name);
    }
}

type Factory = Box<dyn Fn(&str) -> Option<Arc<FakeDriver>> + Send + Sync>;

/// A device whose launches connect fake drivers to a [`FakeHub`].
pub struct FakeDevice {
    platform: String,
    hub: Arc<FakeHub>,
    factory: Factory,
    /// What it was asked to do, in order: `clear <app>`, `launch <name> <args…>`, `stop <name>`,
    /// `open [ports]`, `close [ports]`.
    pub log: Arc<Mutex<Vec<String>>>,
    /// Running apps, by name, so a test can make one exit.
    pub running: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// Its outside driver, when a test gives it one.
    system: Option<Arc<FakeDriver>>,
    /// How long that driver takes to start, and how often it did.
    system_takes: Duration,
    system_starts: Arc<AtomicUsize>,
    /// The device steps it does, when a test gives them.
    steps: Vec<DeviceStep>,
    /// Whether it records its screen, when a test says so.
    records: bool,
    /// What it says the system shows in front of the apps, when a test sets it.
    pub dialog: Arc<Mutex<Option<String>>>,
    /// Its serial, when a test gives it one.
    serial: Option<String>,
    /// Whether the variable for its kind names it, when a test says that is set.
    chosen: Option<bool>,
    /// A screen lock was set, so `restore` has something to put back.
    locked: AtomicBool,
    /// How long after a change of its permissions an app ends, when a test says it does.
    permissions_end: Option<Duration>,
    /// The driver of each app it launched.
    launched: Mutex<HashMap<String, Arc<FakeDriver>>>,
    /// What each app it launches prints as it starts, when a test says.
    prints: Vec<String>,
    /// Why none of its apps starts, when a test says.
    fails: Option<String>,
    /// How often its connection dropped, as a test counts it.
    drops: Arc<AtomicU64>,
}

impl std::fmt::Debug for FakeDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeDevice").field("platform", &self.platform).finish()
    }
}

impl FakeDevice {
    /// `factory` gives the driver for an app's name; `None` means the app
    /// starts but never connects.
    pub fn new(
        platform: &str,
        hub: Arc<FakeHub>,
        factory: impl Fn(&str) -> Option<Arc<FakeDriver>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            platform: platform.into(),
            hub,
            factory: Box::new(factory),
            log: Default::default(),
            running: Default::default(),
            system: None,
            system_takes: Duration::ZERO,
            system_starts: Arc::default(),
            serial: None,
            chosen: None,
            dialog: Default::default(),
            steps: Vec::new(),
            records: false,
            locked: AtomicBool::new(false),
            permissions_end: None,
            launched: Default::default(),
            prints: Vec::new(),
            fails: None,
            drops: Default::default(),
        }
    }

    /// Its connection drops whenever a test adds to `drops`.
    pub fn dropping(mut self, drops: Arc<AtomicU64>) -> Self {
        self.drops = drops;
        self
    }

    /// Makes each app it launches print these lines as it starts.
    pub fn printing(mut self, lines: &[&str]) -> Self {
        self.prints = lines.iter().map(ToString::to_string).collect();
        self
    }

    /// Makes every launch fail in these words, `$TOKEN` in them the run's.
    pub fn failing(mut self, words: &str) -> Self {
        self.fails = Some(words.to_string());
        self
    }

    /// Ends its apps when their permissions change, as phones do: they stop answering at once, and
    /// are gone after a while.
    pub fn ending_on_permissions(mut self, after: Duration) -> Self {
        self.permissions_end = Some(after);
        self
    }

    /// Makes it record its screen: a recording gives one video, `fake-mp4`.
    pub fn recording(mut self) -> Self {
        self.records = true;
        self
    }

    /// Gives it device steps to do, each logged: `location 52.37,4.89`,
    /// `orientation landscape`, `dark on`, `resize 800x600`, `media receipt.jpg`.
    pub fn with_steps(mut self, steps: &[DeviceStep]) -> Self {
        self.steps = steps.to_vec();
        self
    }

    /// Gives it a serial, as an attached phone has.
    pub fn with_serial(mut self, serial: &str) -> Self {
        self.serial = Some(serial.into());
        self
    }

    /// The variable for its kind is set, and names this one or another.
    pub fn with_chosen(mut self, chosen: bool) -> Self {
        self.chosen = Some(chosen);
        self
    }

    /// Gives it an outside driver, for `system:` steps.
    pub fn with_system(mut self, driver: Arc<FakeDriver>) -> Self {
        self.system = Some(driver);
        self
    }

    /// Its outside driver takes this long to start.
    pub fn with_slow_system(mut self, takes: Duration) -> Self {
        self.system_takes = takes;
        self
    }

    /// How often its outside driver has started, counted as it does.
    pub fn system_starts(&self) -> Arc<AtomicUsize> {
        self.system_starts.clone()
    }

    pub fn log(&self) -> Vec<String> {
        lock(&self.log).clone()
    }

    /// Makes a running app's process end, as a crash would.
    pub fn exit(&self, name: &str) {
        if let Some(flag) = lock(&self.running).get(name) {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

#[derive(Debug)]
struct FakeRunning {
    name: String,
    exited: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<String>>>,
    /// For an app with `driver: outside`: its driver comes with it, and none dials in.
    driver: Option<Arc<dyn Driver>>,
    printed: Mutex<Vec<String>>,
}

#[async_trait]
impl Running for FakeRunning {
    fn take_output(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.printed))
    }
    fn pid(&self) -> Option<u32> {
        None
    }
    fn driver(&self) -> Option<Arc<dyn Driver>> {
        self.driver.clone()
    }
    async fn exited(&self) -> Option<String> {
        self.exited.load(Ordering::SeqCst).then(|| "exited".to_string())
    }
    async fn stop(&self) -> Result<(), DeviceError> {
        if !self.exited.swap(true, Ordering::SeqCst) {
            lock(&self.log).push(format!("stop {}", self.name));
        }
        Ok(())
    }
}

#[async_trait]
impl Device for FakeDevice {
    fn platform(&self) -> &str {
        &self.platform
    }

    fn serial(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    fn chosen_by(&self) -> Option<&str> {
        self.chosen.map(|_| "FAKE_SERIAL")
    }

    fn is_chosen(&self) -> Option<bool> {
        self.chosen
    }

    fn can_run(&self, app: &AppSpec) -> bool {
        app.platforms().contains(&self.platform.as_str())
    }

    async fn clear_state(&self, app: &AppSpec, _base: &std::path::Path) -> Result<(), DeviceError> {
        let build = app.desktop_build(&self.platform).unwrap_or("?");
        lock(&self.log).push(format!("clear {build}"));
        Ok(())
    }

    async fn launch(&self, app: &AppSpec, launch: &Launch) -> Result<Box<dyn Running>, DeviceError> {
        let mut line = format!("launch {}", launch.name);
        for a in &launch.args {
            line.push(' ');
            line.push_str(a);
        }
        if let Some(link) = &launch.link {
            line.push_str(&format!(" from {link}"));
        }
        lock(&self.log).push(line);
        if let Some(words) = &self.fails {
            return Err(DeviceError(words.replace("$TOKEN", &launch.endpoint.token)));
        }
        let exited = Arc::new(AtomicBool::new(false));
        lock(&self.running).insert(launch.name.clone(), exited.clone());
        let mut driver: Option<Arc<dyn Driver>> = None;
        if let Some(d) = (self.factory)(&launch.name) {
            lock(&self.launched).insert(launch.name.clone(), d.clone());
            if app.driver == rehearse_flow::AppDriver::Outside {
                driver = Some(d);
            } else {
                self.hub.connect(&launch.name, d);
            }
        }
        let printed = self.prints.iter().map(|l| l.replace("$TOKEN", &launch.endpoint.token)).collect();
        Ok(Box::new(FakeRunning {
            name: launch.name.clone(),
            exited,
            log: self.log.clone(),
            driver,
            printed: Mutex::new(printed),
        }))
    }

    async fn close_left_alerts(&self) {
        lock(&self.log).push("close alerts".into());
    }

    fn drops(&self) -> u64 {
        self.drops.load(Ordering::SeqCst)
    }

    fn starts_from_links(&self) -> bool {
        self.platform == "android"
    }

    async fn open_ports(&self, ports: &[u16]) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("open {ports:?}"));
        Ok(())
    }

    async fn close_ports(&self, ports: &[u16]) {
        lock(&self.log).push(format!("close {ports:?}"));
    }

    async fn prepare(&self, spec: &DeviceSpec) -> Result<(), DeviceError> {
        if let Some(pin) = &spec.pin {
            lock(&self.log).push(format!("lock {pin}"));
            self.locked.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    async fn prepare_users(&self, names: &[String]) -> Result<(), DeviceError> {
        if self.platform != "android" {
            return Err(DeviceError(format!("a {} device has no users", self.platform)));
        }
        lock(&self.log).push(format!("users {}", names.join(" ")));
        Ok(())
    }

    async fn bring_person(&self, app: &AppSpec) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("person {}", app.user.as_deref().unwrap_or("first")));
        Ok(())
    }

    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError> {
        if !self.system_takes.is_zero() {
            tokio::time::sleep(self.system_takes).await;
        }
        self.system_starts.fetch_add(1, Ordering::SeqCst);
        match &self.system {
            Some(d) => Ok(d.clone()),
            None => Err(DeviceError("this fake device has no outside driver".into())),
        }
    }

    async fn record(&self) -> Result<Box<dyn crate::Recording>, DeviceError> {
        if !self.records {
            return Err(DeviceError("this fake device can't record its screen".into()));
        }
        lock(&self.log).push("record".into());
        Ok(Box::new(FakeRecording))
    }

    fn device_steps(&self) -> &[DeviceStep] {
        &self.steps
    }

    async fn set_location(&self, place: rehearse_flow::steps::Place) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("location {},{}", place.latitude, place.longitude));
        Ok(())
    }

    async fn set_orientation(&self, o: rehearse_flow::steps::Orientation) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("orientation {o:?}").to_lowercase());
        Ok(())
    }

    async fn set_dark_mode(&self, on: bool) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("dark {}", if on { "on" } else { "off" }));
        Ok(())
    }

    async fn dark_mode(&self) -> Option<bool> {
        self.steps.contains(&DeviceStep::DarkMode).then_some(false)
    }

    async fn resize(&self, _app: &AppSpec, _running: &dyn Running, width: u32, height: u32) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("resize {width}x{height}"));
        Ok(())
    }

    async fn add_media(&self, files: &[std::path::PathBuf]) -> Result<(), DeviceError> {
        for f in files {
            lock(&self.log).push(format!("media {}", f.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
        }
        Ok(())
    }

    async fn blocking_dialog(&self) -> Option<String> {
        lock(&self.dialog).clone()
    }

    async fn enter_pin(&self, pin: &str) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("pin {pin}"));
        Ok(())
    }

    async fn restore(&self) {
        if self.locked.swap(false, Ordering::SeqCst) {
            lock(&self.log).push("unlock".into());
        }
    }

    async fn bring_forward(&self, app: &AppSpec) -> Result<(), DeviceError> {
        let build = app.android.as_ref().filter(|_| self.platform == "android").map(|a| a.package.as_str());
        let mut line = format!("front {}", build.or(app.desktop_build(&self.platform)).unwrap_or("?"));
        if let Some(u) = &app.user {
            line.push_str(&format!(" of {u}"));
        }
        lock(&self.log).push(line);
        Ok(())
    }

    async fn open_link(&self, _app: &AppSpec, _running: Option<&dyn Running>, link: &str) -> Result<(), DeviceError> {
        lock(&self.log).push(format!("link {link}"));
        Ok(())
    }

    async fn kill_app(&self, _app: &AppSpec, running: &dyn Running) -> Result<(), DeviceError> {
        lock(&self.log).push("kill".into());
        running.stop().await
    }

    async fn set_permissions(
        &self,
        _app: &AppSpec,
        answers: &std::collections::BTreeMap<String, rehearse_flow::Permission>,
    ) -> Result<(), DeviceError> {
        let line: Vec<String> = answers.iter().map(|(k, v)| format!("{k}={v:?}").to_lowercase()).collect();
        lock(&self.log).push(format!("permissions {}", line.join(" ")));
        if let Some(after) = self.permissions_end {
            let running: Vec<_> = lock(&self.running).values().cloned().collect();
            let drivers: Vec<_> = lock(&self.launched).values().cloned().collect();
            drivers.iter().for_each(|d| d.set_faults(Faults { hung: true, ..Faults::default() }));
            tokio::spawn(async move {
                tokio::time::sleep(after).await;
                running.iter().for_each(|r| r.store(true, Ordering::SeqCst));
                drivers.iter().for_each(|d| d.set_faults(Faults { crashed: true, ..Faults::default() }));
            });
        }
        Ok(())
    }
}

impl FakeDriver {
    /// An uncaught error in the app.
    pub fn error(&self, message: &str) {
        let _ = self.events.send(DriverEvent::Error { message: message.into(), stack: None });
    }
}

/// A fake device's recording: one video, `fake-mp4`.
#[derive(Debug)]
struct FakeRecording;

#[async_trait]
impl crate::Recording for FakeRecording {
    async fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, DeviceError> {
        Ok(vec![b"fake-mp4".to_vec()])
    }
}
