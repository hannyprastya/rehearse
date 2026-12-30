//! Finished video guides: how one would look with a change not saved yet, and its video drawn again.
//!
//! What shows a look is the guide's own page, which has a script and, in a style of one's own, whatever
//! its maker put there. So it runs apart from Studio's: in a frame that has no origin, with a policy that
//! lets it load its own files and nothing else, at an address with a key of its own. It never has the
//! token, and can't reach the page around it but by a message that says which moment it shows.

use std::sync::{Arc, PoisonError};

use hyper::StatusCode;
use hyper::body::Bytes;
use hyper::header::{self, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::http::{Reply, bytes_of, decoded, problem};
use super::{Bench, Studio};

/// Where such a page and its files are: `/look/<key>/<n>/guide.html`.
pub(super) const PLACE: &str = "/look/";

/// A video guide that is written.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedGuide {
    /// Its folder in the guides folder: `sign-in/en-US`.
    pub path: String,
    pub title: String,
    /// The flow it was made from.
    pub file: String,
    pub locale: String,
    pub seconds: f64,
    /// Whether it has its `guide.mp4`, and not only the page.
    pub video: bool,
}

/// A finished guide, and the YAML to draw it by: each as it is on the disk where none is given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LookAsked {
    pub guide: String,
    /// The text of its flow.
    #[serde(default)]
    pub flow: Option<String>,
    /// The text of the workspace's own file.
    #[serde(default)]
    pub workspace: Option<String>,
}

/// A guide as it would look.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Looked {
    /// Which of the pages drawn this is.
    #[serde(skip)]
    pub n: usize,
    /// The look it comes to, as `guide:` would write it, and what the flow's own and the workspace's say.
    pub look: Value,
    pub own: Value,
    pub ours: Value,
    pub width: u32,
    pub height: u32,
    pub seconds: f64,
    pub steps: Vec<LookedStep>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookedStep {
    pub n: usize,
    pub words: String,
    /// When it starts, and the moment that shows it best, in seconds from the video's start.
    pub start: f64,
    pub at: f64,
    /// It touches an element: there is something to look at closely, or to say words beside.
    pub element: bool,
    /// Which of its flow's steps it is, from 1; none for one inside another step or a steps file, or
    /// where the flow has another step there now.
    pub step: Option<usize>,
    /// The `show:` that step has.
    pub show: Value,
}

/// A video being drawn.
#[derive(Debug)]
pub(super) struct Drawing {
    guide: String,
    task: tokio::task::AbortHandle,
}

impl Studio {
    /// The guides there are, and which of them is being drawn.
    pub(super) fn finished_guides(&self) -> Value {
        let drawing = self.drawing.lock().unwrap_or_else(PoisonError::into_inner);
        json!({ "guides": self.bench.guides(), "drawing": drawing.as_ref().map(|d| &d.guide) })
    }

    /// Draws a guide's page as asked, and says where it is.
    pub(super) async fn look(self: &Arc<Self>, asked: LookAsked) -> Result<Value, String> {
        let bench = self.bench.clone();
        // It reads pictures and writes files, which would hold up the rest.
        let looked = tokio::task::spawn_blocking(move || bench.look(&asked)).await.map_err(|e| e.to_string())??;
        let mut v = serde_json::to_value(&looked).map_err(|e| e.to_string())?;
        v["page"] = format!("{PLACE}{}/{}/guide.html", self.look_key, looked.n).into();
        Ok(v)
    }

    /// Draws a guide's video again. How it goes, and what comes of it, goes to the feed.
    pub(super) fn draw(self: &Arc<Self>, guide: String) -> Result<(), &'static str> {
        // Held until the task is noted, so that one done at once finds itself here.
        let mut drawing = self.drawing.lock().unwrap_or_else(PoisonError::into_inner);
        if drawing.is_some() {
            return Err("a guide's video is being drawn already");
        }
        let (studio, of) = (self.clone(), guide.clone());
        let task = tokio::spawn(async move {
            let (feed, guide) = (studio.feed.clone(), of.clone());
            feed.guide(json!({ "state": "started", "guide": guide }));
            let say = move |line: String, wrong: bool| {
                feed.guide(json!({ "state": "said", "guide": guide, "line": line, "wrong": wrong }));
            };
            let drawn = studio.bench.draw(&of, Box::new(say)).await;
            *studio.drawing.lock().unwrap_or_else(PoisonError::into_inner) = None;
            studio.feed.guide(match drawn {
                Ok(()) => json!({ "state": "done", "guide": of }),
                Err(e) => json!({ "state": "failed", "guide": of, "message": e }),
            });
        });
        *drawing = Some(Drawing { guide, task: task.abort_handle() });
        Ok(())
    }

    /// Stops the drawing there is. The video there was stays.
    pub(super) fn stop_drawing(&self) {
        if let Some(d) = self.drawing.lock().unwrap_or_else(PoisonError::into_inner).take() {
            d.task.abort();
            self.feed.guide(json!({ "state": "stopped", "guide": d.guide }));
        }
    }
}

/// A file of a page [`Studio::look`] drew, by its address, whose key was looked at when it was let in.
pub(super) fn page(studio: &Studio, path: &str) -> Reply {
    let file = path.strip_prefix(PLACE).and_then(|rest| file(&*studio.bench, rest));
    let Some((kind, bytes)) = file else { return problem(StatusCode::NOT_FOUND, "no such file") };
    let mut r = bytes_of(kind, bytes);
    let h = r.headers_mut();
    // Its page has no origin, so nothing is of its own: what it loads has to say that it may.
    h.insert(HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("cross-origin"));
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    let own = format!("http://{}{PLACE}{}/", studio.host, studio.look_key);
    let policy = format!(
        "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' {own}; style-src 'unsafe-inline' {own}; \
         img-src {own} data:; font-src {own} data:; media-src {own}; base-uri 'none'; form-action 'none'; \
         frame-ancestors http://{}",
        studio.host
    );
    if let Ok(v) = HeaderValue::from_str(&policy) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    r
}

fn file(bench: &dyn Bench, rest: &str) -> Option<(&'static str, Bytes)> {
    let mut parts = rest.splitn(3, '/').skip(1);
    let n = parts.next()?.parse().ok()?;
    let path = decoded(parts.next()?)?;
    let kind = match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => return None,
    };
    Some((kind, std::fs::read(bench.look_file(n, &path)?).ok()?.into()))
}
