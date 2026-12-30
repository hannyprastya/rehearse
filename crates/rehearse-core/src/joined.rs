//! An app's tree joined with what its platform views show (a web view, a
//! map): what Flutter can't see inside them, the device's outside driver
//! does. The elements inside a platform view's rectangle join the app's
//! tree under it, so the same selectors find them; acting on one goes to the
//! outside driver. The outside driver is started only once the app shows a
//! platform view, aside: until it answers the tree is the app's alone, and a
//! step waiting on the screen doesn't count the time (iOS's runner takes
//! seconds to start).
//!
//! The outside driver measures the screen and the app's driver its own view,
//! both in the screen's pixels: where the view starts away from the screen's
//! corner (an Android app in split screen), the app's tree says where, and
//! what is inside is moved into the view's place, as is the picture of it.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use rehearse_ports::{Device, Driver, DriverError, Shot};
use rehearse_protocol::{Ability, Action, DriverEvent, Hello, NodeId, Point, Rect, Tree};
use tokio::sync::broadcast;

use crate::picture::Picture;

/// Where the outside driver's nodes start, so they never meet the app's.
pub(crate) const OUTSIDE: u64 = 1 << 40;

/// The role the Flutter driver gives a platform view.
const PLATFORM_VIEW: &str = "platformView";

pub(crate) struct Joined {
    app: Arc<dyn Driver>,
    device: Arc<dyn Device>,
    /// The app's process, by which the device knows whose platform views these are.
    pid: Option<u32>,
    outside: Arc<std::sync::Mutex<Option<Arc<dyn Driver>>>>,
    /// The outside driver is being started.
    starting: Arc<AtomicBool>,
    /// The last element acted on was inside a platform view: typing and keys go there too.
    inside: AtomicBool,
    /// Where the app's platform views showed in its last tree, what a picture
    /// of the app lacks, and where its view starts on the screen.
    views: std::sync::Mutex<(Vec<Rect>, Option<Point>)>,
}

impl std::fmt::Debug for Joined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Joined").field("app", &self.app).finish()
    }
}

fn contains(r: &Rect, x: f64, y: f64) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height
}

impl Joined {
    pub(crate) fn new(app: Arc<dyn Driver>, device: Arc<dyn Device>, pid: Option<u32>) -> Self {
        Self {
            app,
            device,
            pid,
            outside: Arc::default(),
            starting: Arc::default(),
            inside: AtomicBool::new(false),
            views: std::sync::Mutex::default(),
        }
    }

    /// The outside driver, once it has started; asked for, it starts aside.
    fn outside(&self) -> Option<Arc<dyn Driver>> {
        let o = self.outside.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if o.is_none() && !self.starting.swap(true, Ordering::SeqCst) {
            let (device, pid) = (self.device.clone(), self.pid);
            let (outside, starting) = (self.outside.clone(), self.starting.clone());
            tokio::spawn(async move {
                // One that fails is asked for again by the next tree.
                let d = device.outside_of(pid).await.ok();
                *outside.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = d;
                starting.store(false, Ordering::SeqCst);
            });
        }
        o
    }

    /// The outside driver, waited for.
    async fn started(&self) -> Result<Arc<dyn Driver>, DriverError> {
        let ready = self.outside.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(d) = ready {
            return Ok(d);
        }
        let d = self
            .device
            .outside_of(self.pid)
            .await
            .map_err(|e| DriverError::new(rehearse_protocol::ErrorCode::Unsupported, e.0))?;
        *self.outside.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(d.clone());
        Ok(d)
    }

    /// The driver for a node, and the node as that driver numbers it.
    async fn route(&self, node: NodeId) -> Result<(Arc<dyn Driver>, NodeId), DriverError> {
        if node.0 < OUTSIDE {
            self.inside.store(false, Ordering::SeqCst);
            return Ok((self.app.clone(), node));
        }
        let o = self.outside().ok_or_else(|| {
            DriverError::new(rehearse_protocol::ErrorCode::StaleRef, "the platform view's contents are gone")
        })?;
        self.inside.store(true, Ordering::SeqCst);
        Ok((o, NodeId(node.0 - OUTSIDE)))
    }

    /// The driver that takes what has no element: where the last element acted on was.
    async fn focused(&self) -> Arc<dyn Driver> {
        if self.inside.load(Ordering::SeqCst) {
            if let Some(o) = self.outside() {
                return o;
            }
        }
        self.app.clone()
    }
}

/// The app's tree with the elements inside its platform views joined under
/// them, moved from the screen's place into the app's view's.
pub(crate) fn join(mut app: Tree, outside: Tree) -> Tree {
    let (dx, dy) = app.origin.map_or((0.0, 0.0), |o| (o.x, o.y));
    let views: Vec<(NodeId, Rect)> = app
        .elements
        .iter()
        .filter(|e| e.role.as_deref() == Some(PLATFORM_VIEW) && !e.hidden)
        .map(|e| (e.node, e.rect))
        .collect();
    let mut joined: HashSet<u64> = HashSet::new();
    for mut e in outside.elements {
        e.rect.x -= dx;
        e.rect.y -= dy;
        let (cx, cy) = (e.rect.x + e.rect.width / 2.0, e.rect.y + e.rect.height / 2.0);
        let Some((view, r)) = views.iter().find(|(_, r)| contains(r, cx, cy)) else { continue };
        // The view itself, and what holds it, are already the app's element.
        if e.rect.width * e.rect.height >= r.width * r.height * 0.95 {
            continue;
        }
        let parent = match e.parent {
            Some(p) if joined.contains(&p.0) => NodeId(p.0 + OUTSIDE),
            _ => *view,
        };
        joined.insert(e.node.0);
        e.node = NodeId(e.node.0 + OUTSIDE);
        e.parent = Some(parent);
        app.elements.push(e);
    }
    app
}

#[async_trait]
impl Driver for Joined {
    fn hello(&self) -> &Hello {
        self.app.hello()
    }

    async fn tree(&self) -> Result<Tree, DriverError> {
        let tree = self.app.tree().await?;
        let views: Vec<Rect> = tree
            .elements
            .iter()
            .filter(|e| e.role.as_deref() == Some(PLATFORM_VIEW) && !e.hidden)
            .map(|e| e.rect)
            .collect();
        let none = views.is_empty();
        *self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (views, tree.origin);
        if none {
            return Ok(tree);
        }
        let Some(o) = self.outside() else { return Ok(tree) };
        match o.tree().await {
            Ok(inside) => Ok(join(tree, inside)),
            Err(_) => Ok(tree),
        }
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        match action {
            Action::Tap { node: Some(n), point } => {
                let (d, n) = self.route(n).await?;
                d.act(Action::Tap { node: Some(n), point }).await
            }
            Action::DoubleTap { node: Some(n), point } => {
                let (d, n) = self.route(n).await?;
                d.act(Action::DoubleTap { node: Some(n), point }).await
            }
            Action::LongPress { node: Some(n), point, duration_ms } => {
                let (d, n) = self.route(n).await?;
                d.act(Action::LongPress { node: Some(n), point, duration_ms }).await
            }
            Action::SetText { node, text } => {
                let (d, n) = self.route(node).await?;
                d.act(Action::SetText { node: n, text }).await
            }
            Action::Scroll { node: Some(n), direction } => {
                let (d, n) = self.route(n).await?;
                d.act(Action::Scroll { node: Some(n), direction }).await
            }
            a @ (Action::Type { .. } | Action::Erase { .. } | Action::Key { .. }) => self.focused().await.act(a).await,
            // The app makes the swipe, also one from an element inside a platform view: by its points,
            // since that node isn't one of the app's.
            Action::Swipe { node: Some(n), from, to, duration_ms } if n.0 >= OUTSIDE => {
                self.app.act(Action::Swipe { node: None, from, to, duration_ms }).await
            }
            other => self.app.act(other).await,
        }
    }

    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        self.app.settle(budget).await
    }

    async fn reveal(&self, node: NodeId) -> Result<bool, DriverError> {
        let (d, n) = self.route(node).await?;
        d.reveal(n).await
    }

    /// A platform view's own field is the outside driver's to tap. Anything else is the app's, whose
    /// driver taps it, while the outside one waits for the chooser that opens: only that one can answer it.
    async fn choose_files(&self, node: NodeId, files: &[PathBuf]) -> Result<(), DriverError> {
        let (d, n) = self.route(node).await?;
        if node.0 >= OUTSIDE {
            return d.choose_files(n, files).await;
        }
        let tap = d.act(Action::Tap { node: Some(n), point: None });
        self.started().await?.answer_chooser(files, tap).await
    }

    /// The app's picture, and where its platform views are, the device's own
    /// picture of them: the app's driver draws only what the app draws, and a
    /// view's page or map is the platform's.
    async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
        let shot = self.app.screenshot().await?;
        let (views, origin) = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if views.is_empty() {
            return Ok(shot);
        }
        let Some(o) = self.outside() else { return Ok(shot) };
        let Ok(theirs) = o.screenshot().await else { return Ok(shot) };
        let (Ok(mut picture), Ok(theirs)) = (Picture::from_png(&shot), Picture::from_png(&theirs)) else {
            return Ok(shot);
        };
        let at = origin.map_or((0, 0), |o| (o.x.round() as i64, o.y.round() as i64));
        for r in &views {
            picture.paste_from(&theirs, *r, at);
        }
        Ok(picture.to_png().unwrap_or(shot))
    }

    /// Finer where the app's driver drew all of it: a platform view's part comes in the screen's own pixels.
    async fn screenshot_at(&self, scale: f64) -> Result<Shot, DriverError> {
        let none = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.is_empty();
        if none { self.app.screenshot_at(scale).await } else { Ok(Shot { png: self.screenshot().await?, scale: 1.0 }) }
    }

    async fn set_network(&self, online: bool) -> Result<(), DriverError> {
        self.app.set_network(online).await
    }

    async fn ping(&self) -> Result<(), DriverError> {
        self.app.ping().await
    }

    async fn clipboard(&self) -> Result<Option<String>, DriverError> {
        self.app.clipboard().await
    }

    fn events(&self) -> broadcast::Receiver<DriverEvent> {
        self.app.events()
    }

    fn is_connected(&self) -> bool {
        self.app.is_connected()
    }

    fn starting(&self) -> bool {
        self.starting.load(Ordering::SeqCst)
    }

    fn abilities(&self) -> BTreeSet<Ability> {
        self.app.abilities()
    }

    /// What the app's driver does, and on the web files for the choosers it opens, by the browser.
    fn does(&self, action: &str) -> bool {
        self.app.does(action) || (action == "chooseFile" && self.device.platform() == "web")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rehearse_protocol::Element;

    fn el(node: u64, parent: Option<u64>, role: &str, rect: (f64, f64, f64, f64)) -> Element {
        Element {
            node: NodeId(node),
            parent: parent.map(NodeId),
            role: Some(role.into()),
            rect: Rect { x: rect.0, y: rect.1, width: rect.2, height: rect.3 },
            ..Default::default()
        }
    }

    #[test]
    fn whats_inside_a_platform_view_joins_the_tree_under_it() {
        let app = Tree {
            elements: vec![
                el(1, None, "group", (0.0, 0.0, 1000.0, 2000.0)),
                el(5, Some(1), PLATFORM_VIEW, (0.0, 500.0, 1000.0, 1000.0)),
            ],
            settled: true,
            origin: None,
        };
        let outside = Tree {
            elements: vec![
                el(1, None, "group", (0.0, 0.0, 1000.0, 2000.0)), // the screen: outside the view
                el(2, Some(1), "group", (0.0, 500.0, 1000.0, 1000.0)), // the web view itself
                el(3, Some(2), "button", (100.0, 600.0, 200.0, 80.0)), // inside it
                el(4, Some(3), "text", (110.0, 610.0, 100.0, 40.0)), // inside that
                el(5, Some(1), "button", (100.0, 1800.0, 200.0, 80.0)), // below the view: the app's own
            ],
            settled: false,
            origin: None,
        };
        let t = join(app, outside);
        let added: Vec<(u64, Option<u64>)> =
            t.elements[2..].iter().map(|e| (e.node.0 - OUTSIDE, e.parent.map(|p| p.0))).collect();
        assert_eq!(added, [(3, Some(5)), (4, Some(3 + OUTSIDE))], "under the view, and under each other");
    }

    /// The app's own driver taps what opens the chooser, the app's button being one only it can see;
    /// the browser's gives the chooser its files.
    #[tokio::test]
    async fn an_apps_chooser_is_opened_by_its_own_driver_and_given_its_files_by_the_outside_one() {
        use rehearse_ports::fake::{ContractApp, FakeDevice, FakeDriver, FakeHub, nodes};
        let (app, outside) = (FakeDriver::new(ContractApp::new()), FakeDriver::new(ContractApp::new()));
        let device = FakeDevice::new("web", FakeHub::new(), |_| None).with_system(outside.clone());
        let joined = Joined::new(app.clone(), Arc::new(device), None);
        let files = [PathBuf::from("a.csv")];
        joined.choose_files(nodes::SIGN_IN, &files).await.unwrap();
        assert_eq!(app.actions(), [Action::Tap { node: Some(nodes::SIGN_IN), point: None }]);
        assert_eq!(outside.chosen(), [files.to_vec()]);
        assert!(app.chosen().is_empty() && outside.actions().is_empty());
        // What is inside a platform view is the browser's to tap too.
        joined.choose_files(NodeId(OUTSIDE + nodes::SIGN_IN.0), &files).await.unwrap();
        assert_eq!((app.actions().len(), outside.chosen().len()), (1, 2));
        // An element that is gone is told as for a tap, so the step looks for it again.
        let e = joined.choose_files(NodeId(999), &files).await.unwrap_err();
        assert_eq!(e.code, rehearse_protocol::ErrorCode::StaleRef, "{e}");
        assert_eq!(outside.chosen().len(), 2, "nothing opened, so nothing was given");
    }

    #[tokio::test]
    async fn an_app_with_nothing_outside_it_to_give_files_says_why() {
        use rehearse_ports::fake::{ContractApp, FakeDevice, FakeDriver, FakeHub, nodes};
        let app = FakeDriver::new(ContractApp::new());
        let joined = Joined::new(app.clone(), Arc::new(FakeDevice::new("web", FakeHub::new(), |_| None)), None);
        let e = joined.choose_files(nodes::SIGN_IN, &[PathBuf::from("a.csv")]).await.unwrap_err();
        assert!(e.message.contains("no outside driver"), "{e}");
        assert!(app.actions().is_empty(), "a chooser no one can answer isn't opened");
    }

    #[test]
    fn a_view_away_from_the_screens_corner_takes_what_is_in_its_place() {
        // The app is the lower half of a 1000 by 2000 screen, as in split screen.
        let app = Tree {
            elements: vec![
                el(1, None, "group", (0.0, 0.0, 1000.0, 1000.0)),
                el(5, Some(1), PLATFORM_VIEW, (0.0, 200.0, 1000.0, 600.0)),
            ],
            settled: true,
            origin: Some(Point { x: 0.0, y: 1000.0 }),
        };
        let outside = Tree {
            elements: vec![
                el(2, None, "button", (100.0, 300.0, 200.0, 80.0)), // in the other app, above
                el(3, None, "button", (100.0, 1300.0, 200.0, 80.0)), // inside the view
            ],
            settled: false,
            origin: None,
        };
        let t = join(app, outside);
        let added: Vec<(u64, f64)> = t.elements[2..].iter().map(|e| (e.node.0 - OUTSIDE, e.rect.y)).collect();
        assert_eq!(added, [(3, 300.0)], "in the view's pixels, and only what is in it");
    }
}
