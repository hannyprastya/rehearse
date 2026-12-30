//! Studio's HTTP: who is let in, the page's files, and the headers that keep
//! the page to itself.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use super::{Studio, api, guides};

/// The page, built from `studio/` by `cargo xtask studio` and committed, so building Rehearse needs no Node.
const INDEX: &str = include_str!("../../../../studio/dist/index.html");
const SCRIPT: &str = include_str!("../../../../studio/dist/studio.js");
const STYLE: &str = include_str!("../../../../studio/dist/studio.css");
/// What the server puts a fresh nonce in place of, for the styles the editor makes as it runs.
const NONCE: &str = "__REHEARSE_NONCE__";

/// A flow's text fits in this many times over.
const BODY_LIMIT: usize = 4 * 1024 * 1024;

pub(super) type Reply = Response<Either<Full<Bytes>, Stream>>;

/// A response written as it happens.
#[derive(Debug)]
pub(super) struct Stream(pub mpsc::Receiver<Bytes>);

impl Body for Stream {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

pub(super) async fn connection(studio: Arc<Studio>, conn: TcpStream) {
    let service = service_fn(move |req| {
        let studio = studio.clone();
        async move { Ok::<_, Infallible>(answer(studio, req).await) }
    });
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(10))
        .serve_connection(TokioIo::new(conn), service)
        .await;
}

async fn answer(studio: Arc<Studio>, req: Request<Incoming>) -> Reply {
    let mut reply = match let_in(&studio, req.method(), req.uri().path(), req.headers()) {
        Err((status, why)) => problem(status, why),
        Ok(()) if req.uri().path().starts_with("/api/") => api::route(studio, req).await,
        Ok(()) if req.uri().path().starts_with(guides::PLACE) => guides::page(&studio, req.uri().path()),
        Ok(()) => page(&studio, req.method(), req.uri().path()),
    };
    let h = reply.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
        (HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    h.entry(HeaderName::from_static("cross-origin-resource-policy")).or_insert(HeaderValue::from_static("same-origin"));
    if !h.contains_key(header::CONTENT_SECURITY_POLICY) {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
        );
    }
    reply
}

/// Whether a request is Studio's own page's.
///
/// - `Host` must be this address: a name an attacker points here (DNS rebinding) is refused.
/// - `Origin`, which a browser sets and a page can't, must be this page's. A browser leaves it out of
///   a page's plain `GET`s to its own server, so only there may it be missing.
/// - An API request must hold the token, in a header: no page can send that to another's
///   server without asking first, and nothing here answers yes.
fn let_in(studio: &Studio, method: &Method, path: &str, headers: &HeaderMap) -> Result<(), (StatusCode, &'static str)> {
    let one = |name: HeaderName| {
        let mut all = headers.get_all(name).iter();
        match (all.next(), all.next()) {
            (None, _) => Ok(None),
            (Some(v), None) => v.to_str().map(Some).map_err(|_| ()),
            _ => Err(()),
        }
    };
    if one(header::HOST) != Ok(Some(studio.host.as_str())) {
        return Err((StatusCode::MISDIRECTED_REQUEST, "this is not the address Studio is at"));
    }
    if let Some(rest) = path.strip_prefix(guides::PLACE) {
        // A guide's page has no origin to name, and is only read: who has its key was given it by Studio's own page.
        let key = rest.split('/').next().unwrap_or_default();
        let ours = method == Method::GET && bool::from(key.as_bytes().ct_eq(studio.look_key.as_bytes()));
        return if ours { Ok(()) } else { Err((StatusCode::NOT_FOUND, "no such page")) };
    }
    let foreign = Err((StatusCode::FORBIDDEN, "only Studio's own page may ask"));
    let safe = method == Method::GET || method == Method::HEAD;
    match one(header::ORIGIN) {
        Ok(None) if safe || !path.starts_with("/api/") => {}
        Ok(Some(o)) if o.strip_prefix("http://") == Some(studio.host.as_str()) => {}
        _ => return foreign,
    }
    if !path.starts_with("/api/") {
        return Ok(());
    }
    match one(HeaderName::from_static("sec-fetch-site")) {
        Ok(None | Some("same-origin")) => {}
        _ => return foreign,
    }
    let given = one(HeaderName::from_static("x-rehearse-token")).ok().flatten().unwrap_or_default();
    if !bool::from(given.as_bytes().ct_eq(studio.token.as_bytes())) {
        return Err((StatusCode::UNAUTHORIZED, "open Studio with the link `rehearse studio` printed"));
    }
    Ok(())
}

fn page(studio: &Studio, method: &Method, path: &str) -> Reply {
    if method != Method::GET {
        return problem(StatusCode::METHOD_NOT_ALLOWED, "only GET");
    }
    match path {
        "/" => {
            let mut bytes = [0u8; 16];
            if getrandom::fill(&mut bytes).is_err() {
                return problem(StatusCode::INTERNAL_SERVER_ERROR, "no randomness");
            }
            let nonce: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let mut r = bytes_of("text/html; charset=utf-8", INDEX.replace(NONCE, &nonce).into());
            // Scripts only from the file beside the page: text from an app can never become one.
            let policy = format!(
                "default-src 'none'; script-src 'self'; style-src 'self' 'nonce-{nonce}'; img-src data: blob:; media-src blob:; \
                 connect-src 'self'; frame-src http://{}{}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
                studio.host,
                guides::PLACE
            );
            if let Ok(v) = HeaderValue::from_str(&policy) {
                r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
            }
            r
        }
        "/studio.js" => bytes_of("text/javascript; charset=utf-8", Bytes::from_static(SCRIPT.as_bytes())),
        "/studio.css" => bytes_of("text/css; charset=utf-8", Bytes::from_static(STYLE.as_bytes())),
        _ => problem(StatusCode::NOT_FOUND, "no such page"),
    }
}

pub(super) fn bytes_of(kind: &'static str, body: Bytes) -> Reply {
    let mut r = Response::new(Either::Left(Full::new(body)));
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    r
}

pub(super) fn json_of(status: StatusCode, v: &Value) -> Reply {
    let mut r = bytes_of("application/json", v.to_string().into());
    *r.status_mut() = status;
    r
}

/// Why a request was not done, as every one of them says it.
pub(super) fn problem(status: StatusCode, message: &str) -> Reply {
    json_of(status, &json!({ "message": message }))
}

/// A request's JSON.
pub(super) async fn body<T: DeserializeOwned>(req: Request<Incoming>) -> Result<T, Reply> {
    let read = Limited::new(req.into_body(), BODY_LIMIT).collect().await;
    let bytes = read.map_err(|e| problem(StatusCode::PAYLOAD_TOO_LARGE, &e.to_string()))?.to_bytes();
    serde_json::from_slice(&bytes).map_err(|e| problem(StatusCode::BAD_REQUEST, &format!("not what was expected: {e}")))
}

/// A value in a request's query, decoded.
pub(super) fn query(req: &Request<Incoming>, key: &str) -> Option<String> {
    req.uri().query()?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| decoded(v)).flatten()
    })
}

/// `%2F` and the like as what they stand for; `None` when that is not text.
pub(super) fn decoded(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let mut digit = || char::from(bytes.next()?).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            }
            b'+' => b' ',
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_querys_value_is_decoded() {
        assert_eq!(decoded("flows%2Fa%20b%C3%A9.yaml").as_deref(), Some("flows/a bé.yaml"));
        assert_eq!(decoded("%zz"), None);
        assert_eq!(decoded("%f"), None);
    }

    #[test]
    fn the_page_names_where_its_nonce_goes_and_loads_nothing_from_outside() {
        assert!(INDEX.contains(NONCE));
        assert!(!INDEX.contains("http"), "{INDEX}");
        assert!(!STYLE.contains("url(http") && !STYLE.contains("@import"));
    }
}
