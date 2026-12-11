//! The srv video host as a native addon, so Node apps can mount it as a library. `index.js` is what
//! people use: this is a small pull API underneath it, deliberately knowing nothing about JavaScript's
//! streams. napi-rs's built-in conversions to those lose cancellation during a pending read, which
//! matters when a viewer leaves: see `research/NodeBridgeSpike.md`.
use axum::{Router, body::Body};
use bytes::Bytes;
use http_body_util::BodyExt as _;
use napi::bindgen_prelude::*;
use napi_derive::napi;
use srv_core::host::{
    HostConfig,
    config::{CdnConfig, S3Config, TranscodeConfig},
};
use srv_server::Engine;
use std::{
    io,
    sync::{Arc, Mutex, Once},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;

type BodyItem = std::result::Result<Bytes, io::Error>;

/// How many chunks of a request body to hold while the server catches up. `index.js` splits chunks
/// at 1 MiB, so this bounds the memory an upload can use.
const REQUEST_QUEUE_CHUNKS: usize = 4;
const WORKER_THREADS: usize = 4;

static RUNTIME: Once = Once::new();

#[napi_derive::module_init]
fn init() {
    // Once for every worker thread that loads this. They share one runtime.
    RUNTIME.call_once(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .thread_name("srv")
            .enable_all()
            .build()
            .expect("the system can start threads");
        create_custom_tokio_runtime(runtime);
    });
}

fn invalid(message: impl ToString) -> Error {
    Error::new(Status::InvalidArg, message.to_string())
}

#[napi(object)]
pub struct CdnOptions {
    pub url: String,
    pub key_id: String,
    pub private_key: String,
}

#[napi(object)]
pub struct S3Options {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub access_key: Option<String>,
    pub secret_key: Option<String>,
    pub session_token: Option<String>,
    pub path_style: Option<bool>,
    pub cdn: Option<CdnOptions>,
}

#[napi(object)]
pub struct EngineConfig {
    pub public_url: String,
    pub data_dir: String,
    pub admins: Option<Vec<String>>,
    pub secret: Option<String>,
    pub database_url: Option<String>,
    pub s3: Option<S3Options>,
    pub max_upload_bytes: Option<f64>,
    pub transcoding: Option<bool>,
    pub convert_elsewhere: Option<bool>,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub worker: Option<bool>,
}

impl From<EngineConfig> for HostConfig {
    fn from(options: EngineConfig) -> Self {
        let mut config = HostConfig::new(options.public_url, options.data_dir);
        config.admins = options.admins.unwrap_or_default();
        config.secret = options.secret;
        config.database_url = options.database_url;
        if let Some(bytes) = options.max_upload_bytes {
            config.max_upload_bytes = bytes as u64;
        }
        config.transcode = TranscodeConfig {
            enabled: options.transcoding.unwrap_or(true),
            elsewhere: options.convert_elsewhere.unwrap_or(false),
            ffmpeg_bin: options.ffmpeg_path.map(Into::into),
            ffprobe_bin: options.ffprobe_path.map(Into::into),
            ..Default::default()
        };
        config.s3 = options.s3.map(|s3| S3Config {
            bucket: s3.bucket,
            region: s3.region,
            endpoint: s3.endpoint,
            access_key: s3.access_key,
            secret_key: s3.secret_key,
            session_token: s3.session_token,
            path_style: s3.path_style,
            cdn: s3.cdn.map(|cdn| CdnConfig { url: cdn.url, key_id: cdn.key_id, private_key: cdn.private_key }),
        });
        config
    }
}

#[napi(object)]
pub struct NativeHead {
    pub status: u32,
    pub headers: Vec<Vec<String>>,
}

/// A running host. It stays until [`close`](Self::close) is called, as what's in progress holds the
/// process open.
#[napi]
pub struct NativeEngine {
    router: Router,
    /// Parent of every exchange's token, so closing can reach them all with nothing kept per request.
    stopping: Mutex<CancellationToken>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[napi]
impl NativeEngine {
    #[napi(constructor)]
    pub fn new(config: EngineConfig) -> Result<Self> {
        let wants_worker = config.worker.unwrap_or(true);
        let engine = Engine::new(config.into()).map_err(invalid)?;
        let router = engine.router();
        let worker = wants_worker.then(|| spawn(async move { engine.spawn_worker().await.unwrap_or_default() }));
        Ok(Self { router, stopping: Mutex::default(), worker: Mutex::new(worker) })
    }

    /// Starts a request. See `pumpRequestBody` and `responseStream` in `index.js` for how the rest goes.
    #[napi]
    pub fn start_exchange(&self, method: String, url: String, headers: Vec<Vec<String>>, has_body: bool) -> Result<NativeExchange> {
        let (sender, body) = if has_body {
            let (sender, mut receiver) = mpsc::channel::<BodyItem>(REQUEST_QUEUE_CHUNKS);
            (Some(sender), Body::from_stream(futures::stream::poll_fn(move |cx| receiver.poll_recv(cx))))
        } else {
            (None, Body::empty())
        };
        let mut request = axum::http::Request::builder().method(method.as_str()).uri(url);
        for pair in &headers {
            if let [name, value] = pair.as_slice() {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let request = request.body(body).map_err(invalid)?;

        let (respond, response) = oneshot::channel();
        let cancel = self.stopping.lock().expect("never held across a panic").child_token();
        let token = cancel.clone();
        let router = self.router.clone();
        let body_slot = Arc::new(tokio::sync::Mutex::new(None));
        let slot = body_slot.clone();
        spawn(async move {
            tokio::select! {
                biased;
                _ = token.cancelled() => return,
                answer = router.oneshot(request) => {
                    let _ = respond.send(answer.unwrap_or_else(|never| match never {}));
                }
            }
            // Parked for the life of the body, so closing can reach a body with no read in flight.
            token.cancelled().await;
            slot.lock().await.take();
        });
        Ok(NativeExchange { sender: Mutex::new(sender), response: tokio::sync::Mutex::new(Some(response)), body: body_slot, cancel })
    }

    /// Cancels everything in progress, so pending reads stop holding the event loop open, and stops
    /// background work. Requests after this are refused with an error.
    #[napi]
    pub fn close(&self) {
        if let Some(worker) = self.worker.lock().expect("never held across a panic").take() {
            worker.abort();
        }
        self.stopping.lock().expect("never held across a panic").cancel();
    }
}

/// One request, and its response.
#[napi]
pub struct NativeExchange {
    sender: Mutex<Option<mpsc::Sender<BodyItem>>>,
    response: tokio::sync::Mutex<Option<oneshot::Receiver<axum::response::Response>>>,
    body: Arc<tokio::sync::Mutex<Option<Body>>>,
    cancel: CancellationToken,
}

#[napi]
impl NativeExchange {
    /// Copies `chunk` in if there's room. 1 means it's taken, 0 that there's no room (wait with
    /// `writable`), and -1 that the handler has stopped reading.
    #[napi]
    pub fn try_write(&self, chunk: &[u8]) -> i32 {
        let sender = self.sender.lock().expect("never held across a panic");
        let Some(sender) = sender.as_ref() else { return -1 };
        match sender.try_reserve() {
            Ok(permit) => {
                permit.send(Ok(Bytes::copy_from_slice(chunk)));
                1
            }
            Err(mpsc::error::TrySendError::Full(())) => 0,
            Err(mpsc::error::TrySendError::Closed(())) => -1,
        }
    }

    /// Whether there's room, once there is. False if the handler has stopped reading.
    #[napi]
    pub async fn writable(&self) -> bool {
        let sender = self.sender.lock().expect("never held across a panic").clone();
        let Some(sender) = sender else { return false };
        tokio::select! {
            _ = self.cancel.cancelled() => false,
            reserved = sender.reserve() => reserved.is_ok(),
        }
    }

    /// The request's body is complete.
    #[napi]
    pub fn finish_body(&self) {
        self.sender.lock().expect("never held across a panic").take();
    }

    /// The request's body ended early, which the handler sees as an error rather than the end.
    #[napi]
    pub fn abort_body(&self, message: String) {
        if let Some(sender) = self.sender.lock().expect("never held across a panic").take() {
            spawn(async move {
                let _ = sender.send(Err(io::Error::other(message))).await;
            });
        }
    }

    #[napi]
    pub async fn response(&self) -> Result<NativeHead> {
        let receiver = self.response.lock().await.take().ok_or_else(|| Error::from_reason("response() called twice"))?;
        let response = receiver.await.map_err(|_| Error::from_reason("this request was cancelled"))?;
        let head = NativeHead {
            status: response.status().as_u16().into(),
            headers: response
                .headers()
                .iter()
                .map(|(name, value)| vec![name.as_str().to_string(), String::from_utf8_lossy(value.as_bytes()).into_owned()])
                .collect(),
        };
        *self.body.lock().await = Some(response.into_body());
        if self.cancel.is_cancelled() {
            self.body.lock().await.take();
        }
        Ok(head)
    }

    /// The next piece of the response, or null at the end. Nothing's read until this is called, which
    /// is what keeps a slow viewer from filling memory.
    #[napi]
    pub async fn read(&self) -> Result<Option<Buffer>> {
        let mut guard = self.body.lock().await;
        let Some(body) = guard.as_mut() else { return Ok(None) };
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
                        self.cancel.cancel(); // finished, so the parked task can go now
                        return Ok(None);
                    }
                    Some(Err(e)) => {
                        *guard = None;
                        self.cancel.cancel();
                        return Err(Error::from_reason(e.to_string()));
                    }
                    Some(Ok(frame)) => {
                        if let Ok(data) = frame.into_data()
                            && !data.is_empty()
                        {
                            return Ok(Some(Vec::<u8>::from(data).into()));
                        }
                    }
                },
            }
        }
    }

    /// Stops everything to do with this request, waking a read in flight.
    #[napi]
    pub fn cancel(&self) {
        self.shutdown();
    }

    fn shutdown(&self) {
        self.cancel.cancel();
        self.sender.lock().expect("never held across a panic").take();
        if let Ok(mut body) = self.body.try_lock() {
            body.take();
        }
        if let Ok(mut response) = self.response.try_lock() {
            response.take();
        }
    }
}

impl Drop for NativeExchange {
    fn drop(&mut self) {
        self.shutdown();
    }
}
