//! Studio: a page in the browser for writing flows by hand, served by the
//! process that holds the session.
//!
//! It is a client like the others. Each click is a flow step sent to the
//! session, and what it saves is a flow file. What it needs of the machine
//! (the workspace's files, its devices, past runs) the binary hands it as a [`Bench`].
//!
//! A browser needs a port, and any page open in it can send requests to one,
//! so `http.rs` lets in only Studio's own page: it must hold the run's token,
//! name this address as its `Host`, and come from this `Origin`.

mod again;
mod agent;
mod api;
mod feed;
mod guides;
mod http;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use rehearse_core::Session;
use rehearse_flow::AiSpec;
use rehearse_ports::Sink;
use rehearse_ports::events::Failure;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};

use feed::Feed;
pub use guides::{FinishedGuide, LookAsked, Looked, LookedStep};

/// What Studio needs from the binary, which alone knows the workspace's
/// folder, the devices and the results.
#[async_trait]
pub trait Bench: Send + Sync {
    /// The workspace's flows, by their paths from its folder, with `/` between parts.
    fn flows(&self) -> Vec<String>;
    /// A flow file's text; `None` when there is no such file. An error for any path
    /// that is not a flow file's, or leads out of the workspace.
    fn read(&self, path: &str) -> Result<Option<String>, String>;
    /// Writes a flow file, under the same rules.
    fn write(&self, path: &str, text: &str) -> Result<(), String>;
    /// The steps files there are, which flows call with `flow:`.
    fn shared(&self) -> Vec<String>;
    /// Gives a flow file another place, under the same rules, over no other.
    fn rename(&self, from: &str, to: &str) -> Result<(), String>;
    /// Deletes a flow file.
    fn delete(&self, path: &str) -> Result<(), String>;
    /// Keeps a secret for the sessions and runs of this Studio, as `--var` would: in memory, and masked.
    fn keep(&self, name: &str, value: &str);
    /// Runs flows from a fresh start, as `rehearse test` does, with `feed` hearing too,
    /// until they are done or `cancel` turns true: those named, or a plan's, as `--plan` runs it.
    /// `choices` are what `rehearse test`'s and `rehearse guide`'s options would say.
    async fn run(
        &self,
        what: &ToRun,
        choices: &Choices,
        feed: Box<dyn Sink>,
        cancel: watch::Receiver<bool>,
    ) -> Result<Ran, String>;
    /// The workspace's plans, as they are written now.
    fn plans(&self) -> Vec<PlanChoice>;
    /// What is wrong with a flow.
    fn check(&self, text: &str) -> Vec<Problem>;
    /// Whether an app started from one flow's text serves the other's as well (see
    /// `Flow::same_setup`); `None` when either can't be read.
    fn same_setup(&self, _one: &str, _other: &str) -> Option<bool> {
        None
    }
    /// Why `Run flow` would not run a flow in the environment chosen, by its tags, when it would not.
    fn leaves_out(&self, text: &str) -> Option<String>;
    /// The workspace's environments, as they are written now, and the one chosen.
    fn environments(&self) -> Environments;
    /// Sessions start in this one from now on.
    fn choose_environment(&self, name: &str) -> Result<(), String>;
    /// The files the workspace is written in: its own first, there or not yet, then its environments'.
    fn workspace_files(&self) -> Vec<String>;
    /// One of those files' text; `None` when there is none yet. An error for any other name than
    /// the workspace's and those its environments' files can have.
    fn workspace(&self, file: &str) -> Result<Option<String>, String>;
    /// What is wrong with such a file's text.
    fn check_workspace(&self, file: &str, text: &str) -> Vec<Problem>;
    /// What `rehearse check` finds in every flow, steps file and plan of the workspace, each
    /// problem with its file and line where it has them.
    fn check_all(&self) -> Vec<Found> {
        Vec::new()
    }
    /// The files a run reads, for running it again when one is saved: its flows, the steps
    /// files they call, the workspace's file. None when they can't be told.
    fn used_files(&self, _what: &ToRun) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
    /// The names the workspace's flows and plans give devices (`devices: { phone: … }`): what
    /// a run can be told the real device of.
    fn device_names(&self) -> Vec<String> {
        Vec::new()
    }
    /// Writes one, and goes by it from then on. Refuses a text that can't be read.
    fn write_workspace(&self, file: &str, text: &str) -> Result<(), String>;
    /// Starts a session from a flow's text as it stands in the editor, saved or not,
    /// with `feed` hearing its events beside the results.
    async fn open(&self, path: &str, text: &str, feed: Box<dyn Sink>) -> Result<Opened, Failure>;
    /// The last runs, in short.
    fn past_runs(&self) -> Value;
    /// One of them in full.
    fn past_run(&self, run: &str) -> Option<Value>;
    /// A file a past run wrote; `None` for anything else.
    fn past_file(&self, run: &str, path: &str) -> Option<PathBuf>;
    /// The steps that pass in one run and fail in another.
    fn flaky_steps(&self) -> Value;
    /// The model the workspace names.
    fn ai(&self) -> Option<AiSpec>;
    /// Opens, in this machine's own app for it, a file a past run wrote (its folder, when `path`
    /// is empty) or, with no run, a guide's page by its path in the guides folder. Nothing else.
    fn show(&self, _run: Option<&str>, _path: &str) -> Result<(), String> {
        Err("nothing can be opened here".into())
    }
    /// Prints a past run's `report.html` to `report.pdf` beside it, and gives that name.
    async fn report_pdf(&self, _run: &str) -> Result<String, String> {
        Err("no PDF can be printed here".into())
    }
    /// The video guides there are, finished.
    fn guides(&self) -> Vec<FinishedGuide> {
        Vec::new()
    }
    /// Draws a finished guide's page as the YAML asked with says, saved or not: only to be seen,
    /// with nothing in the workspace changed. It replaces the one drawn before.
    fn look(&self, _asked: &LookAsked) -> Result<Looked, String> {
        Err("no guide can be drawn here".into())
    }
    /// A file of the page that [`Bench::look`] drew as `n`; `None` for anything else.
    fn look_file(&self, _n: usize, _path: &str) -> Option<PathBuf> {
        None
    }
    /// Draws a finished guide's video again, as `rehearse guide --render` does, telling `say` each
    /// line of it, and whether it tells of something that went wrong.
    async fn draw(&self, _guide: &str, _say: Box<dyn FnMut(String, bool) + Send>) -> Result<(), String> {
        Err("no video can be drawn here".into())
    }
    /// The devices attached, and the emulators there are to start.
    async fn devices(&self) -> Devices {
        Devices::default()
    }
    /// Boots an emulator (the one named, else the first), waits until it is ready, and gives its serial;
    /// as `how` says, as `rehearse devices start` takes it.
    async fn start_device(&self, _name: Option<&str>, _how: StartOptions) -> Result<String, String> {
        Err("no emulator can be started here".into())
    }
    /// Puts back what runs that were killed left on devices, as `rehearse devices restore` does.
    async fn restore_devices(&self) -> Vec<String> {
        Vec::new()
    }
}

/// What a run is asked for beside its flows: `rehearse test`'s options, and `rehearse guide`'s.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Choices {
    /// `--var name=value`, a line each: variables for this run, over the workspace's.
    pub vars: Vec<String>,
    /// `--platform`: where the flows run, when more than one place could.
    pub platform: Option<String>,
    /// `--device name=serial`, a line each: which real device a flow's named one is.
    pub devices: Vec<String>,
    /// `--video`.
    pub video: bool,
    /// `--no-ai`.
    pub no_ai: bool,
    /// `--screenshots`: all, failures or none.
    pub screenshots: Option<String>,
    /// `--retries`.
    pub retries: Option<u32>,
    pub include_tags: Vec<String>,
    pub exclude_tags: Vec<String>,
    /// `--seed`, as text: a page's numbers can't hold every seed.
    pub seed: Option<String>,
    /// The seed of this past run, by its folder: to make its data again.
    pub seed_of: Option<String>,
    /// A guide is written, as `rehearse guide` writes it.
    pub guide: Option<GuideChoice>,
}

/// `rehearse guide`'s options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct GuideChoice {
    /// md, html, video or pdf.
    pub format: String,
    pub all_steps: bool,
    pub crop: bool,
    pub locale: Option<String>,
}

/// The devices there are.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    /// A line each: `android: emulator-5554`.
    pub attached: Vec<String>,
    /// The Android emulators (AVDs) there are to start.
    pub emulators: Vec<String>,
    /// Why there are none to start, when that is known.
    pub problem: Option<String>,
    /// What runs that were killed left on devices, a line each.
    pub left: Vec<String>,
}

/// What a run of several flows came to.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    /// Its folder in the results.
    pub run: String,
    pub passed: usize,
    pub failed: usize,
    /// Of those passed, how many failed first and passed when run again.
    #[serde(default)]
    pub flaky: usize,
    /// What its flows' tags left out, a line each.
    pub left_out: Vec<String>,
    /// The guides it wrote, and the videos and PDFs made from them, by their paths in the guides folder.
    pub guides: Vec<String>,
    /// What came of making them, a line each.
    pub said: Vec<String>,
}

/// What a run of several flows runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToRun {
    /// These flows, by their paths; with none, every one.
    Flows(Vec<String>),
    /// One of the workspace's plans, by its name.
    Plan(String),
}

/// One of the workspace's plans.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanChoice {
    pub name: String,
    /// The flows its button would run, by their paths: those its tags, and its environment's, let run.
    pub flows: Vec<String>,
    /// What those tags leave out, a line each.
    pub left_out: Vec<String>,
    /// The environment it runs in, when it names one.
    pub environment: Option<String>,
    /// What is wrong with it, when it can't run.
    pub problem: Option<String>,
}

/// The environments there are to choose from.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Environments {
    pub all: Vec<Choice>,
    /// The one sessions start in; none when there are several and none was chosen.
    pub chosen: Option<String>,
}

/// One of them.
#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    pub name: String,
    /// Whether an agent may take steps there.
    pub agents: bool,
    /// The file of its own it has, when it is not in the workspace's.
    pub file: Option<String>,
}

/// A session started, and where its results go.
#[derive(Debug)]
pub struct Opened {
    pub session: Session,
    pub results: PathBuf,
}

/// Something wrong with a flow, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// Counted from 1, when known.
    pub line: Option<usize>,
    /// Which of the flow's steps, from 0, when that is known and the line is not.
    pub step: Option<usize>,
    pub message: String,
}

impl Problem {
    /// One with no place of its own.
    pub fn of(message: String) -> Problem {
        Problem { line: None, step: None, message }
    }
}

/// A problem Check all finds: the file it is in (none for the workspace's own), the plan it
/// is of, its line when known, and what `rehearse check` says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub path: Option<String>,
    pub plan: Option<String>,
    /// Counted from 1, when known.
    pub line: Option<usize>,
    pub message: String,
}

/// How an emulator starts, as `rehearse devices start` takes it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartOptions {
    /// `--read-only`: nothing kept, so its image isn't changed and copies can run side by side.
    pub read_only: bool,
    /// `--headless`: no window.
    pub headless: bool,
    /// `--create`: make one from the newest system image installed, when there is none.
    pub create: bool,
}

/// What the session is doing.
#[derive(Debug, Clone, Default)]
enum State {
    #[default]
    None,
    Starting {
        flow: String,
    },
    Running {
        flow: String,
        session: Session,
    },
    Failed {
        flow: String,
        failure: Failure,
    },
    /// It ran, and something else ended it (`rehearse test`, `rehearse session stop`).
    Ended {
        flow: String,
    },
}

struct Studio {
    bench: Arc<dyn Bench>,
    state: std::sync::Mutex<State>,
    /// Held while a session is being started or stopped, so two requests can't do it at once.
    changing: Mutex<()>,
    feed: Feed,
    agent: agent::Agent,
    /// Flows being run, and what stops them.
    running: std::sync::Mutex<Option<watch::Sender<bool>>>,
    /// Run again on save: whether, and what.
    again: std::sync::Mutex<again::Again>,
    /// The guide whose video is being drawn, and what stops that.
    drawing: std::sync::Mutex<Option<guides::Drawing>>,
    token: String,
    /// In the addresses of a guide's page and its pictures: that page runs apart from Studio's,
    /// and is not given the token.
    look_key: String,
    /// `127.0.0.1:<port>`, as the page's requests name it.
    host: String,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio").field("host", &self.host).finish_non_exhaustive()
    }
}

/// A session Studio holds is ended by the person, not for want of requests.
const NO_IDLE: Duration = Duration::from_secs(365 * 24 * 60 * 60);

impl Studio {
    fn state(&self) -> State {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn set(&self, state: State) {
        *self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = state;
        self.feed.session_changed();
    }

    /// The session running now.
    fn session(&self) -> Result<Session, Failure> {
        match self.state() {
            State::Running { session, .. } if session.is_alive() => Ok(session),
            _ => Err(crate::fail(rehearse_protocol::ErrorCode::NotConnected, "no session is running")),
        }
    }

    fn runs(&self) -> bool {
        self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    /// Stops the flows being run, after the step they are at.
    fn stop_run(&self) {
        if let Some(stop) = &*self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            let _ = stop.send(true);
        }
    }

    /// Runs flows, as one after another from a fresh start: the session holding the
    /// same apps ends first. What comes of it goes to the feed.
    fn run(self: &Arc<Self>, what: ToRun, choices: Choices) -> Result<(), &'static str> {
        let cancel = {
            let mut running = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if running.is_some() {
                return Err("flows are being run already");
            }
            let (stop, cancel) = watch::channel(false);
            *running = Some(stop);
            cancel
        };
        self.remember_run(&what, &choices);
        let studio = self.clone();
        tokio::spawn(async move {
            let _one = studio.changing.lock().await;
            studio.end().await;
            studio.feed.run(serde_json::json!({ "state": "started" }));
            let ran = studio.bench.run(&what, &choices, studio.feed.run_sink(), cancel).await;
            *studio.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            studio.feed.run(match ran {
                Ok(r) => serde_json::json!({ "state": "done", "ran": r }),
                Err(e) => serde_json::json!({ "state": "failed", "message": e }),
            });
        });
        Ok(())
    }

    /// Ends the session there is, if any, and waits until everything is put back.
    async fn end(&self) {
        self.agent.stop();
        if let State::Running { session, .. } = self.state() {
            self.set(State::None);
            session.stop().await;
        }
    }

    /// Ends the session there is and starts one from this flow.
    async fn start(self: &Arc<Self>, path: String, text: String) -> Result<(), Failure> {
        let _one = self.changing.lock().await;
        self.end().await;
        self.set(State::Starting { flow: path.clone() });
        let started = self.open(&path, &text).await;
        match started {
            Ok(session) => {
                self.set(State::Running { flow: path.clone(), session: session.clone() });
                let studio = self.clone();
                tokio::spawn(async move {
                    session.ended().await;
                    // Still the state's own session: nobody here ended it.
                    let ours = matches!(studio.state(), State::Running { session: s, .. } if !s.is_alive());
                    if ours {
                        studio.set(State::Ended { flow: path });
                    }
                });
                Ok(())
            }
            Err(failure) => {
                self.set(State::Failed { flow: path, failure: failure.clone() });
                Err(failure)
            }
        }
    }

    async fn open(&self, path: &str, text: &str) -> Result<Session, Failure> {
        let opened = self.bench.open(path, text, self.feed.sink()).await?;
        let (session, results) = (opened.session, opened.results);
        // So `rehearse tree` and `do` reach it, and `rehearse test` ends it first, as any session.
        let hosted = match crate::new_id() {
            Ok(id) => crate::host(session.clone(), &id, path.to_string(), &results, None, NO_IDLE).await,
            Err(e) => Err(e),
        };
        if let Err(e) = hosted {
            session.stop().await;
            let why = format!("writing {} in {}: {e}", crate::SessionFile::NAME, results.display());
            return Err(crate::fail(rehearse_protocol::ErrorCode::Internal, why));
        }
        Ok(session)
    }
}

/// Studio's server, listening.
#[derive(Debug)]
pub struct Server {
    listener: TcpListener,
    studio: Arc<Studio>,
}

impl Server {
    /// Listens on a port of this machine's own address, with a token made for this run.
    pub async fn bind(bench: Arc<dyn Bench>) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let secret = || {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes)
                .map_err(|e| std::io::Error::other(format!("no randomness for a token: {e}")))?;
            Ok::<String, std::io::Error>(bytes.iter().map(|b| format!("{b:02x}")).collect())
        };
        let studio = Studio {
            bench,
            state: Default::default(),
            changing: Mutex::new(()),
            feed: Feed::new(),
            agent: agent::Agent::default(),
            running: Default::default(),
            again: Default::default(),
            drawing: Default::default(),
            token: secret()?,
            look_key: secret()?,
            host: listener.local_addr()?.to_string(),
        };
        Ok(Server { listener, studio: Arc::new(studio) })
    }

    /// Where the page is. The token is after the `#`, which a browser never sends or logs.
    pub fn url(&self) -> String {
        format!("http://{}/#token={}", self.studio.host, self.studio.token)
    }

    /// Serves until `stop`, then ends the session and puts everything back.
    /// `flow` is a flow file to start with: its session starts at once.
    pub async fn serve(self, flow: Option<String>, stop: impl Future<Output = ()>) {
        let Server { listener, studio } = self;
        let watching = tokio::spawn(again::watch(studio.clone()));
        if let Some(path) = flow {
            let studio = studio.clone();
            tokio::spawn(async move {
                if let Ok(Some(text)) = studio.bench.read(&path) {
                    // A failure is in the state, which the page shows.
                    let _ = studio.start(path, text).await;
                }
            });
        }
        tokio::pin!(stop);
        loop {
            tokio::select! {
                () = &mut stop => break,
                conn = listener.accept() => {
                    let Ok((conn, _)) = conn else { continue };
                    tokio::spawn(http::connection(studio.clone(), conn));
                }
            }
        }
        watching.abort();
        studio.stop_run();
        studio.stop_drawing();
        // A session still starting is let start, so that ending it puts back what it changed.
        let _one = studio.changing.lock().await;
        studio.end().await;
    }
}
