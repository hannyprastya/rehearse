#![allow(clippy::unwrap_used, dead_code)]
//! A server of our own, that answers as a speech service would.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone)]
pub struct Got {
    pub head: String,
    pub body: Value,
}

pub struct Server {
    pub url: String,
    pub got: Arc<Mutex<Vec<Got>>>,
    /// The most requests it had at one time.
    pub most: Arc<AtomicUsize>,
}

/// Serves `answer(n, body)`, `n` the request's number from 0.
pub async fn server(answer: impl Fn(usize, &Value) -> (u16, Vec<u8>) + Send + Sync + 'static) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (got, most, now) =
        (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (all, peak, answer) = (got.clone(), most.clone(), Arc::new(answer));
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (all, peak, now, answer) = (all.clone(), peak.clone(), now.clone(), answer.clone());
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let (head, body) = loop {
                    let mut part = [0; 4096];
                    let n = socket.read(&mut part).await.unwrap();
                    bytes.extend_from_slice(&part[..n]);
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let long =
                        head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(String::from));
                    if body.len() >= long.unwrap().parse().unwrap() {
                        break (head.to_string(), serde_json::from_str::<Value>(body).unwrap());
                    }
                };
                peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                let n = {
                    let mut all = all.lock().unwrap();
                    all.push(Got { head, body: body.clone() });
                    all.len() - 1
                };
                tokio::time::sleep(Duration::from_millis(30)).await;
                let (status, reply) = answer(n, &body);
                now.fetch_sub(1, Ordering::SeqCst);
                let head =
                    format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", reply.len());
                let _ = socket.write_all(&[head.as_bytes(), &reply].concat()).await;
            });
        }
    });
    Server { url, got, most }
}

pub fn lines(of: &[Option<&str>]) -> Vec<Option<String>> {
    of.iter().map(|l| l.map(String::from)).collect()
}
