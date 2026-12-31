use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use rehearse_protocol::{Ability, Action, DriverEvent, ErrorCode, Hello, NodeId, Tree};
use tokio::sync::broadcast;

/// A driver's failure, with the code the results carry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct DriverError {
    pub code: ErrorCode,
    pub message: String,
}

impl DriverError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    /// What a `chooseFile` step's tap opened no chooser says.
    pub fn no_chooser() -> Self {
        Self::new(
            ErrorCode::Unsupported,
            format!(
                "a tap on it opened no file chooser within {}s: name the file field, or the button or label a \
                 person taps to choose a file",
                CHOOSER.as_secs()
            ),
        )
    }
}

/// A picture of the screen, and how many of its pixels go to one of the screen's, each way: the
/// elements' rectangles are in the screen's, so they are this many times larger in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    /// A PNG.
    pub png: Vec<u8>,
    pub scale: f64,
}

/// How long after its tap a `chooseFile` step waits for a chooser to open.
pub const CHOOSER: Duration = Duration::from_secs(3);

/// A tap that may open a file chooser.
pub type Opening<'a> = Pin<Box<dyn Future<Output = Result<(), DriverError>> + Send + 'a>>;

/// What touches an app: one per connected app.
///
/// A driver is thin: it reports the tree and does what it is told. Matching
/// selectors, waiting and resolving translation keys are the core's.
#[async_trait]
pub trait Driver: Send + Sync + fmt::Debug {
    /// What it said in `hello`.
    fn hello(&self) -> &Hello;
    async fn tree(&self) -> Result<Tree, DriverError>;
    async fn act(&self, action: Action) -> Result<(), DriverError>;
    /// Waits until the screen is still, or the budget ends; says which.
    async fn settle(&self, budget: Duration) -> Result<bool, DriverError>;
    /// A PNG.
    async fn screenshot(&self) -> Result<Vec<u8>, DriverError>;
    /// The screen drawn `scale` times finer than its own pixels, for a picture shown enlarged. A
    /// driver that only has the screen's pixels gives those, and says so in the picture's `scale`.
    async fn screenshot_at(&self, _scale: f64) -> Result<Shot, DriverError> {
        Ok(Shot { png: self.screenshot().await?, scale: 1.0 })
    }
    /// Scrolls to an element as a tap on it does, where a tap does so by itself (what is further down a
    /// page): whether that moved it. For a picture of what a step is about to touch.
    async fn reveal(&self, _node: NodeId) -> Result<bool, DriverError> {
        Ok(false)
    }
    async fn set_network(&self, online: bool) -> Result<(), DriverError>;
    async fn ping(&self) -> Result<(), DriverError>;
    /// The clipboard's text, if any. A driver without the ability can't say.
    async fn clipboard(&self) -> Result<Option<String>, DriverError> {
        Err(DriverError::new(rehearse_protocol::ErrorCode::Unsupported, "this driver can't read the clipboard"))
    }
    /// Chooses files for the file field that a tap on this node opens a chooser for (`chooseFile`).
    /// Not one of the protocol's actions: the files are this machine's, which an app elsewhere can't read.
    async fn choose_files(&self, _node: NodeId, _files: &[PathBuf]) -> Result<(), DriverError> {
        Err(DriverError::new(rehearse_protocol::ErrorCode::Unsupported, "this driver can't choose files"))
    }
    /// Does `opening`, a tap on `at`, and holds back a file chooser that opens within `wait` of it: whether
    /// one did. It stays open, as it would for a person, until `answer_chooser`. With no `at`, another
    /// driver makes the tap: an app's own taps what only it can see, and this one sees the app from outside.
    /// One that can't tell does it, and says that none opened.
    async fn hold_chooser(
        &self,
        _at: Option<NodeId>,
        _wait: Duration,
        opening: Opening<'_>,
    ) -> Result<bool, DriverError> {
        opening.await.map(|()| false)
    }
    /// Gives the chooser held back its files; with none, closes it as a person who cancels does.
    async fn answer_chooser(&self, _files: &[PathBuf]) -> Result<(), DriverError> {
        Err(DriverError::new(rehearse_protocol::ErrorCode::Unsupported, "this driver can't choose files"))
    }
    /// Another driver is about to act inside the app, for a person: what shows the app allows some things
    /// only just after one did (a browser: a new tab, a file, the full screen), and is told so.
    async fn person_acts(&self) -> Result<(), DriverError> {
        Ok(())
    }
    /// What the driver says without being asked: tree changes, logs, errors.
    fn events(&self) -> broadcast::Receiver<DriverEvent>;
    /// Whether the connection is still there.
    fn is_connected(&self) -> bool;
    /// Whether part of it is still starting (the outside driver of an app's
    /// platform views): a wait on the screen doesn't count that time.
    fn starting(&self) -> bool {
        false
    }

    fn abilities(&self) -> BTreeSet<Ability> {
        self.hello().abilities.iter().copied().collect()
    }
    fn can(&self, ability: Ability) -> bool {
        self.hello().abilities.contains(&ability)
    }
    fn does(&self, action: &str) -> bool {
        self.hello().actions.iter().any(|a| a == action)
    }
}

/// Where apps dial: an address on this machine, and the run's token.
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The token is a secret: never in a log.
        f.debug_struct("Endpoint").field("url", &self.url).field("token", &"***").finish()
    }
}

/// Where drivers inside apps connect to the core.
#[async_trait]
pub trait Hub: Send + Sync + fmt::Debug {
    fn endpoint(&self) -> Endpoint;
    /// The driver of the app that connected under this name, once it has
    /// connected and said hello. Fails with `not_connected` at the timeout.
    async fn wait_for(&self, name: &str, timeout: Duration) -> Result<Arc<dyn Driver>, DriverError>;
    /// Forgets a name, so the app can connect again (after a restart).
    async fn forget(&self, name: &str);
}
