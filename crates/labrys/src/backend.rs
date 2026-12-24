//! Runs theseus on its own Tokio runtime and hands results back to GPUI.

use std::future::Future;
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use http_client::{AsyncBody, HttpClient, Response, Url, http};

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn init_runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("theseus")
            .build()
            .expect("failed to start the Tokio runtime")
    })
}

pub fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get().expect("Tokio runtime is not initialized")
}

/// Runs `fut` on the theseus runtime. Await the returned future from any executor,
/// such as inside `cx.spawn`.
pub fn run<T, F>(fut: F) -> impl Future<Output = Result<T>> + use<T, F>
where
    T: Send + 'static,
    F: Future<Output = Result<T>> + Send + 'static,
{
    let handle = runtime().spawn(fut);
    async move { handle.await.context("backend task panicked")? }
}

/// GPUI's image loader fetches remote images through this client.
pub struct ReqwestHttpClient {
    client: reqwest::Client,
    user_agent: http::HeaderValue,
}

impl ReqwestHttpClient {
    pub fn new() -> Arc<Self> {
        let user_agent = crate::USER_AGENT;
        Arc::new(Self {
            client: reqwest::Client::builder()
                .user_agent(user_agent)
                .build()
                .expect("failed to build the HTTP client"),
            user_agent: http::HeaderValue::from_static(user_agent),
        })
    }
}

impl HttpClient for ReqwestHttpClient {
    fn user_agent(&self) -> Option<&http::HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        req: http::Request<AsyncBody>,
    ) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let (parts, _body) = req.into_parts();
        let request = self
            .client
            .request(parts.method, parts.uri.to_string())
            .headers(parts.headers);
        run(async move {
            let response = request.send().await?;
            let mut builder = Response::builder().status(response.status());
            for (name, value) in response.headers() {
                builder = builder.header(name, value);
            }
            let bytes = response.bytes().await?;
            Ok(builder.body(AsyncBody::from(bytes))?)
        })
        .boxed()
    }
}
