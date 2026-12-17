//! Where a host listens, by OS: a named pipe that refuses remote clients on
//! Windows; elsewhere a Unix socket in a folder only its user may open.

use std::pin::Pin;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::Request;
use crate::wire::Reply;

/// A connection, either way.
pub trait Conn: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Conn for T {}

/// A host's address on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    name: String,
}

impl Endpoint {
    /// The address for a session's id.
    pub fn for_session(id: &str) -> Self {
        #[cfg(windows)]
        let name = format!(r"\\.\pipe\rehearse-{id}");
        #[cfg(not(windows))]
        let name = std::env::temp_dir().join(format!("rehearse-{id}")).join("socket").to_string_lossy().into_owned();
        Endpoint { name }
    }

    pub fn from_name(name: &str) -> Self {
        Endpoint { name: name.to_string() }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn listen(&self) -> std::io::Result<Listener> {
        Listener::bind(&self.name)
    }

    async fn connect(&self) -> std::io::Result<Pin<Box<dyn Conn>>> {
        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ClientOptions;
            // All of the host's instances busy: try again shortly.
            const PIPE_BUSY: i32 = 231;
            for _ in 0..50 {
                match ClientOptions::new().open(&self.name) {
                    Ok(c) => return Ok(Box::pin(c)),
                    Err(e) if e.raw_os_error() == Some(PIPE_BUSY) => {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(std::io::Error::other("the session's host is busy"))
        }
        #[cfg(not(windows))]
        {
            Ok(Box::pin(tokio::net::UnixStream::connect(&self.name).await?))
        }
    }
}

pub(crate) struct Listener {
    #[cfg(windows)]
    name: String,
    #[cfg(windows)]
    next: tokio::net::windows::named_pipe::NamedPipeServer,
    #[cfg(not(windows))]
    inner: tokio::net::UnixListener,
}

impl Listener {
    #[cfg(windows)]
    fn bind(name: &str) -> std::io::Result<Self> {
        use tokio::net::windows::named_pipe::ServerOptions;
        // Only this user may open it, on every instance: Windows' default lets Everyone read.
        let next = rehearse_process::private_pipe(
            ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true),
            name,
        )?;
        Ok(Listener { name: name.to_string(), next })
    }

    #[cfg(not(windows))]
    fn bind(name: &str) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let path = std::path::Path::new(name);
        if let Some(dir) = path.parent() {
            // Made with its permissions, not given them after: only this user may enter.
            std::fs::DirBuilder::new().mode(0o700).create(dir)?;
        }
        Ok(Listener { inner: tokio::net::UnixListener::bind(path)? })
    }

    pub(crate) async fn accept(&mut self) -> std::io::Result<Pin<Box<dyn Conn>>> {
        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ServerOptions;
            self.next.connect().await?;
            let fresh = rehearse_process::private_pipe(ServerOptions::new().reject_remote_clients(true), &self.name)?;
            let connected = std::mem::replace(&mut self.next, fresh);
            Ok(Box::pin(connected))
        }
        #[cfg(not(windows))]
        {
            let (s, _) = self.inner.accept().await?;
            Ok(Box::pin(s))
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        #[cfg(not(windows))]
        if let Ok(addr) = self.inner.local_addr() {
            if let Some(p) = addr.as_pathname() {
                let _ = std::fs::remove_file(p);
                if let Some(dir) = p.parent() {
                    let _ = std::fs::remove_dir(dir);
                }
            }
        }
    }
}

/// Sends a request to a host and reads its answer.
pub async fn call_with(endpoint: &Endpoint, req: &Request, limit: Duration) -> Result<Reply, String> {
    let work = async {
        let mut conn = endpoint.connect().await.map_err(|e| format!("can't reach the session's host: {e}"))?;
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        conn.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        conn.flush().await.map_err(|e| e.to_string())?;
        let mut answer = String::new();
        BufReader::new(conn).read_line(&mut answer).await.map_err(|e| e.to_string())?;
        if answer.trim().is_empty() {
            return Err("the session's host closed the connection without an answer".to_string());
        }
        serde_json::from_str::<Reply>(&answer).map_err(|e| format!("an answer the client can't read: {e}"))
    };
    tokio::time::timeout(limit, work)
        .await
        .map_err(|_| format!("no answer from the session's host in {}s", limit.as_secs()))?
}

#[cfg(all(test, windows))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn whom(l: &Listener) -> Vec<String> {
        let mut w = rehearse_process::pipe_trustees(&l.next).unwrap();
        w.sort();
        w
    }

    #[tokio::test]
    async fn the_hosts_pipe_grants_nothing_to_others_on_any_instance() {
        let mut want = vec![rehearse_process::current_user_sid().unwrap(), "S-1-5-18".to_string()];
        want.sort();
        let endpoint = Endpoint::for_session(&format!("acl-{}", std::process::id()));
        let mut l = endpoint.listen().unwrap();
        assert_eq!(whom(&l), want, "the first instance");
        let client = tokio::spawn({
            let endpoint = endpoint.clone();
            async move { endpoint.connect().await.map(|_| ()) }
        });
        let _served = l.accept().await.unwrap();
        client.await.unwrap().unwrap();
        assert_eq!(whom(&l), want, "the instance made for the next client");
    }
}
