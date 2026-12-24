//! Browser sign-in for Microsoft and Modrinth accounts through a loopback
//! redirect, as RFC 8252 recommends for native apps.

pub mod seal;

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context as _, Result};
use hyper::body::Incoming;
use hyper_util::rt::{TokioIo, TokioTimer};
use theseus::prelude::tcp_listen_any_loopback;
use tokio::net::TcpListener;

/// How long a sign-in waits for the browser before giving up.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

const MAX_PARAM_LEN: usize = 4096;

/// What the browser brought back to the loopback address.
pub enum Reply {
    Code(String),
    /// The provider redirected with an OAuth error, such as `access_denied`.
    Error { error: String, description: Option<String> },
}

/// A local listener the sign-in page redirects to.
pub struct Loopback {
    listener: TcpListener,
    addr: SocketAddr,
}

impl Loopback {
    pub async fn bind() -> Result<Self> {
        let listener = tcp_listen_any_loopback().await.context("failed to bind the sign-in reply socket")?;
        let addr = listener.local_addr().context("failed to read the sign-in reply socket address")?;
        Ok(Self { listener, addr })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Serves redirects until one carries `binding` set to `expected`, the
    /// `state` or `nonce` this sign-in sent, so a stale tab cannot finish it.
    pub async fn wait(self, binding: &str, expected: &str) -> Result<Reply> {
        let reply = Mutex::new(None);
        loop {
            let socket = match self.listener.accept().await {
                Ok((socket, _)) => socket,
                Err(error) => {
                    tracing::warn!("Failed to accept a sign-in reply: {error}");
                    continue;
                }
            };
            let served = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .header_read_timeout(Duration::from_secs(5))
                .timer(TokioTimer::new())
                .serve_connection(
                    TokioIo::new(socket),
                    hyper::service::service_fn(|req| handle(req, &reply, binding, expected)),
                )
                .await;
            if let Err(error) = served {
                tracing::warn!("Failed to serve a sign-in reply: {error}");
            }
            if let Some(reply) = reply.lock().unwrap().take() {
                return Ok(reply);
            }
        }
    }
}

async fn handle(
    req: hyper::Request<Incoming>,
    out: &Mutex<Option<Reply>>,
    binding: &str,
    expected: &str,
) -> Result<hyper::Response<String>, Infallible> {
    let mut params = std::collections::HashMap::new();
    for (key, value) in url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes()) {
        if value.len() <= MAX_PARAM_LEN {
            params.insert(key.into_owned(), value.into_owned());
        }
    }

    let bound = params.get(binding).is_some_and(|value| value == expected);
    let reply = match (bound, params.remove("code"), params.remove("error")) {
        (true, Some(code), _) if !code.is_empty() => Some(Reply::Code(code)),
        (true, _, Some(error)) => Some(Reply::Error { error, description: params.remove("error_description") }),
        _ => None,
    };

    let (status, title, message) = match &reply {
        Some(Reply::Code(_)) => (200, fl!("monolith-oauth-signed-in"), fl!("monolith-oauth-youre-signed-in-to-monolith-you")),
        Some(Reply::Error { .. }) => (400, fl!("monolith-oauth-sign-in-failed"), fl!("monolith-oauth-sign-in-didnt-complete-return-to")),
        None => (400, fl!("monolith-oauth-sign-in-failed"), fl!("monolith-oauth-this-sign-in-link-is-no")),
    };
    if reply.is_some() {
        *out.lock().unwrap() = reply;
    }

    Ok(hyper::Response::builder()
        .status(status)
        .header("Content-Type", "text/html;charset=utf-8")
        .body(page(&title, &message))
        .expect("static response is valid"))
}

fn page(title: &str, message: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>{title} · Monolith</title>
<style>body{{margin:0;height:100vh;display:flex;align-items:center;justify-content:center;background:#16181c;color:#b0bac5;font-family:Inter,system-ui,sans-serif}}
main{{background:#27292e;border-radius:16px;padding:24px 32px;max-width:420px}}h1{{margin:0 0 8px;font-size:20px;color:#fff}}p{{margin:0;line-height:1.5}}</style>
</head><body><main><h1>{title}</h1><p>{message}</p></main><script>window.close()</script></body></html>"#
    )
}
