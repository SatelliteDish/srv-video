//! Spike: hosting an axum Router in-process in Node via napi-rs.
//!
//! Two bridges are exposed so they can be measured against each other:
//!   * `NativeExchange` : hand-rolled pull bridge (JS builds the WHATWG stream in lib.js).
//!   * `fetchBuiltin`   : napi-rs' own ReadableStream <-> Rust Stream conversions.
mod routes;

use std::io;
use std::sync::{Arc, Mutex, Once};

use axum::{Router, body::Body};
use bytes::Bytes;
use futures::StreamExt;
use http_body_util::BodyExt;
use napi::bindgen_prelude::*;
use napi_derive::napi;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

pub use routes::{event, stats_snapshot};

type BodyItem = std::result::Result<Bytes, io::Error>;

/// Bounded queue between JS writes and the axum handler (in chunks, JS splits at 1 MiB).
const REQUEST_QUEUE_CHUNKS: usize = 4;

static INIT: Once = Once::new();

#[napi_derive::module_init]
fn init() {
    // Runs once per env that loads the addon (main thread + each worker).
    INIT.call_once(|| {
        if std::env::var("SRV_SPIKE_RT").as_deref() != Ok("default") {
            let workers = std::env::var("SRV_SPIKE_WORKERS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4);
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(workers)
                .thread_name("srv-rt")
                .enable_all()
                .build()
                .expect("tokio runtime");
            napi::bindgen_prelude::create_custom_tokio_runtime(rt);
        }
    });
}

fn router() -> &'static Router {
    static R: std::sync::OnceLock<Router> = std::sync::OnceLock::new();
    R.get_or_init(routes::router)
}

fn build_request(
    method: &str,
    url: &str,
    headers: &[Vec<String>],
    body: Body,
) -> Result<axum::http::Request<Body>> {
    let mut b = axum::http::Request::builder().method(method).uri(url);
    for kv in headers {
        if let [k, v] = kv.as_slice() {
            b = b.header(k.as_str(), v.as_str());
        }
    }
    b.body(body)
        .map_err(|e| Error::new(Status::InvalidArg, e.to_string()))
}

fn head_of(resp: &axum::response::Response) -> NativeHead {
    NativeHead {
        status: resp.status().as_u16() as u32,
        headers: resp
            .headers()
            .iter()
            .map(|(k, v)| {
                vec![
                    k.as_str().to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                ]
            })
            .collect(),
    }
}

#[napi(object)]
pub struct NativeHead {
    pub status: u32,
    pub headers: Vec<Vec<String>>,
}

// ---------------------------------------------------------------------------
// Bridge A: hand-rolled pull bridge
// ---------------------------------------------------------------------------

#[napi]
pub struct NativeExchange {
    tx: Mutex<Option<mpsc::Sender<BodyItem>>>,
    resp: tokio::sync::Mutex<Option<oneshot::Receiver<axum::response::Response>>>,
    body: Arc<tokio::sync::Mutex<Option<Body>>>,
    cancel: CancellationToken,
}

/// Parent of every exchange's token, so a host can tear everything down at shutdown without any
/// per-request bookkeeping in JS. (Process-wide here; a real addon would keep one per Node env.)
static ROOT: Mutex<Option<CancellationToken>> = Mutex::new(None);

fn child_token() -> CancellationToken {
    ROOT.lock()
        .unwrap()
        .get_or_insert_with(CancellationToken::new)
        .child_token()
}

/// Cancels every open exchange. Pending reads settle, so they stop holding the event loop open.
#[napi]
pub fn cancel_all() {
    if let Some(root) = ROOT.lock().unwrap().take() {
        root.cancel();
    }
}

#[napi]
pub fn start_exchange(
    method: String,
    url: String,
    headers: Vec<Vec<String>>,
    has_body: bool,
) -> Result<NativeExchange> {
    let (tx, body) = if has_body {
        let (tx, mut rx) = mpsc::channel::<BodyItem>(REQUEST_QUEUE_CHUNKS);
        let stream = futures::stream::poll_fn(move |cx| rx.poll_recv(cx));
        (Some(tx), Body::from_stream(stream))
    } else {
        (None, Body::empty())
    };
    let req = build_request(&method, &url, &headers, body)?;
    let (resp_tx, resp_rx) = oneshot::channel();
    let cancel = child_token();
    let token = cancel.clone();
    let body_slot = Arc::new(tokio::sync::Mutex::new(None));
    let slot = body_slot.clone();
    napi::bindgen_prelude::spawn(async move {
        tokio::select! {
            biased;
            _ = token.cancelled() => {
                event("handler.cancelled");
                return;
            }
            res = router().clone().oneshot(req) => {
                let _ = resp_tx.send(res.expect("Router is infallible"));
            }
        }
        // Stays parked for the life of the body. This is what lets cancel_all() reach a body with
        // no read in flight. Ends when the exchange finishes, is cancelled, or is finalized.
        token.cancelled().await;
        slot.lock().await.take();
    });
    Ok(NativeExchange {
        tx: Mutex::new(tx),
        resp: tokio::sync::Mutex::new(Some(resp_rx)),
        body: body_slot,
        cancel,
    })
}

#[napi]
impl NativeExchange {
    /// Copies `chunk` into Rust if the bounded queue has room.
    /// 1 = accepted, 0 = queue full (await `writable()`), -1 = handler stopped reading.
    #[napi]
    pub fn try_write(&self, chunk: &[u8]) -> i32 {
        let guard = self.tx.lock().unwrap();
        let Some(tx) = guard.as_ref() else { return -1 };
        match tx.try_reserve() {
            Ok(permit) => {
                permit.send(Ok(Bytes::copy_from_slice(chunk)));
                1
            }
            Err(mpsc::error::TrySendError::Full(())) => 0,
            Err(mpsc::error::TrySendError::Closed(())) => -1,
        }
    }

    /// Resolves true once there is room, false when the handler dropped its body.
    #[napi]
    pub async fn writable(&self) -> bool {
        let tx = self.tx.lock().unwrap().clone();
        let Some(tx) = tx else { return false };
        tokio::select! {
            _ = self.cancel.cancelled() => false,
            r = tx.reserve() => r.is_ok(),
        }
    }

    /// Clean end of the request body.
    #[napi]
    pub fn finish_body(&self) {
        self.tx.lock().unwrap().take();
    }

    /// Abnormal end of the request body: the handler sees a body error, not EOF.
    #[napi]
    pub fn abort_body(&self, message: String) {
        if let Some(tx) = self.tx.lock().unwrap().take() {
            napi::bindgen_prelude::spawn(async move {
                let _ = tx.send(Err(io::Error::other(message))).await;
            });
        }
    }

    #[napi]
    pub async fn response(&self) -> Result<NativeHead> {
        let rx = self.resp.lock().await.take();
        let rx = rx.ok_or_else(|| Error::from_reason("response() called twice"))?;
        let resp = rx
            .await
            .map_err(|_| Error::from_reason("exchange cancelled"))?;
        let head = head_of(&resp);
        *self.body.lock().await = Some(resp.into_body());
        if self.cancel.is_cancelled() {
            self.body.lock().await.take();
        }
        Ok(head)
    }

    /// Pulls exactly one frame. Nothing is polled unless JS asked, so this is the whole
    /// response backpressure mechanism.
    #[napi]
    pub async fn read(&self) -> Result<Option<Buffer>> {
        let mut guard = self.body.lock().await;
        let Some(body) = guard.as_mut() else {
            return Ok(None);
        };
        loop {
            tokio::select! {
                biased;
                _ = self.cancel.cancelled() => {
                    *guard = None;
                    return Ok(None);
                }
                frame = body.frame() => match frame {
                    None => {
                        *guard = None;
                        self.cancel.cancel(); // finished: release the parked task now
                        return Ok(None);
                    }
                    Some(Err(e)) => {
                        *guard = None;
                        self.cancel.cancel();
                        return Err(Error::from_reason(e.to_string()));
                    }
                    Some(Ok(f)) => {
                        if let Ok(data) = f.into_data() {
                            if !data.is_empty() {
                                // Zero copy when `Bytes` was built from a unique Vec.
                                return Ok(Some(Vec::<u8>::from(data).into()));
                            }
                        }
                    }
                },
            }
        }
    }

    /// Prompt cancel: wakes an in-flight `read`, or drops an idle body right here.
    #[napi]
    pub fn cancel(&self) {
        self.shutdown();
    }

    fn shutdown(&self) {
        self.cancel.cancel();
        self.tx.lock().unwrap().take();
        if let Ok(mut b) = self.body.try_lock() {
            b.take();
        }
        if let Ok(mut r) = self.resp.try_lock() {
            r.take();
        }
    }
}

impl Drop for NativeExchange {
    fn drop(&mut self) {
        // JS dropped the object without finishing: only reached at GC.
        if !self.cancel.is_cancelled() {
            let live = self.body.try_lock().map(|b| b.is_some()).unwrap_or(true);
            if live {
                event("exchange.finalized_with_live_body");
            }
        }
        self.shutdown();
    }
}

// ---------------------------------------------------------------------------
// Bridge B: napi-rs built-in ReadableStream conversions
// ---------------------------------------------------------------------------

struct CancelOnDrop(napi::bindgen_prelude::ReaderCancelHandle);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        drop(self.0.cancel(None));
    }
}

#[napi(ts_return_type = "Promise<{status:number,headers:string[][],body:ReadableStream<Uint8Array>}>")]
pub fn fetch_builtin<'env>(
    env: &'env Env,
    method: String,
    url: String,
    headers: Vec<Vec<String>>,
    body: Option<ReadableStream<'env, Uint8Array>>,
) -> Result<PromiseRaw<'env, Object<'env>>> {
    let req_body = match body {
        Some(s) => {
            let reader = s.read()?;
            let guard = CancelOnDrop(reader.cancel_handle());
            let stream = reader.map(move |r| {
                let _keep = &guard;
                r.map(|u| Bytes::copy_from_slice(&u))
                    .map_err(|e| io::Error::other(e.to_string()))
            });
            Body::from_stream(stream)
        }
        None => Body::empty(),
    };
    let req = build_request(&method, &url, &headers, req_body)?;
    env.spawn_future_with_callback(
        async move {
            router()
                .clone()
                .oneshot(req)
                .await
                .map_err(|e: std::convert::Infallible| Error::from_reason(e.to_string()))
        },
        |env, resp| {
            let head = head_of(&resp);
            let stream = resp
                .into_body()
                .into_data_stream()
                .map(|r| {
                    r.map(Vec::<u8>::from)
                        .map_err(|e| Error::from_reason(e.to_string()))
                })
                .boxed();
            let rs = ReadableStream::create_with_stream_bytes(env, stream)?;
            let mut o = Object::new(env)?;
            o.set("status", head.status)?;
            o.set("headers", head.headers)?;
            o.set("body", rs)?;
            Ok(o)
        },
    )
}

// ---------------------------------------------------------------------------
// Instrumentation
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct SpikeStats {
    pub generated: f64,
    pub sunk: f64,
    pub live_source: i32,
    pub live_slow: i32,
    pub live_sink: i32,
}

#[napi]
pub fn stats() -> SpikeStats {
    stats_snapshot()
}

#[napi(object)]
pub struct SpikeEvent {
    pub name: String,
    pub t_ms: f64,
}

/// Returns and clears the event log. `t_ms` is on the same clock as Date.now().
#[napi]
pub fn take_events() -> Vec<SpikeEvent> {
    routes::take_events()
        .into_iter()
        .map(|(name, t_ms)| SpikeEvent { name, t_ms })
        .collect()
}
