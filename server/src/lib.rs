//! The srv server, as a library: every route a host serves, and the background work behind them.
//!
//! An [`Engine`] gives a [`Router`], which is a standard Tower service, so it can run on its own,
//! be nested inside another Axum app under a path, or be adapted to anything else that speaks HTTP.
//!
//! ```no_run
//! # async fn run(config: srv_core::host::HostConfig) -> Result<(), Box<dyn std::error::Error>> {
//! let engine = srv_server::Engine::new(config)?;
//! engine.spawn_worker();
//! let listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
//! axum::serve(listener, engine.router()).await?;
//! # Ok(())
//! # }
//! ```
use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderValue, header::{CACHE_CONTROL, CONTENT_TYPE}},
    response::{IntoResponse, Response},
    routing::get,
};
use srv_core::{
    host::{
        Host, HostConfig,
        access::{self, Action},
        feed_store,
    },
    protocol::{FEED_IMAGE_ROUTE, FEED_MIME, FEED_ROUTE, HLS_ROUTE, HLS_SEGMENT_ROUTE, STREAM_ROUTE, THUMBNAIL_ROUTE},
};
use std::{ops::Deref, sync::Arc, time::Instant};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio_util::sync::CancellationToken;

mod api;
pub mod conversion;
mod cors;
mod error;
mod stream;
mod worker;

pub use api::server::VERSION;
use error::HttpError;

/// Something to do when a video starts waiting to be converted, if that happens somewhere else.
pub type OnVideoWaiting = Arc<dyn Fn(String) -> futures::future::BoxFuture<'static, ()> + Send + Sync>;

/// How to set up an [`Engine`], beyond its [`HostConfig`].
#[derive(Default)]
pub struct EngineOptions {
    /// See [`Engine::standalone`].
    pub shutdown: Option<CancellationToken>,
    /// Instead of [`Engine::spawn_worker`], for when conversions run somewhere else. Set
    /// `transcode.elsewhere` too.
    pub on_video_waiting: Option<OnVideoWaiting>,
    /// How to connect to the database in `database_url`.
    #[cfg(feature = "postgres")]
    pub database: srv_core::host::sql::PoolOptions,
}

/// A host's server, cheap to clone. Every clone is the same server.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

#[doc(hidden)]
pub struct Inner {
    config: HostConfig,
    auth: api::AuthState,
    started: Instant,
    /// Set if this is a program of its own. Cancelled to ask it to stop.
    shutdown: Option<CancellationToken>,
    on_video_waiting: Option<OnVideoWaiting>,
    segments: stream::SegmentEncoder,
    /// Connections to the database, if it's somewhere else.
    #[cfg(feature = "postgres")]
    database: Option<Arc<srv_core::host::sql::Pool>>,
}

impl Deref for Engine {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Engine {
    /// A server for the host `config` describes. Sets up its data directory if that's new.
    pub fn new(config: HostConfig) -> srv_core::Result<Self> {
        Self::with_options(config, EngineOptions::default())
    }

    /// Like [`new`](Self::new), for a program that's only this server, listening on its configured
    /// port. Admins can ask it to stop over the API, which cancels `shutdown` for the program to act
    /// on, and clients on the same machine can log in over loopback.
    pub fn standalone(config: HostConfig, shutdown: CancellationToken) -> srv_core::Result<Self> {
        Self::with_options(config, EngineOptions { shutdown: Some(shutdown), ..Default::default() })
    }

    pub fn with_options(config: HostConfig, options: EngineOptions) -> srv_core::Result<Self> {
        #[cfg(feature = "postgres")]
        let database = config.database_url.as_deref().map(|url| srv_core::host::sql::Pool::connect(url, options.database.clone())).transpose()?;
        Ok(Self(Arc::new(Inner {
            #[cfg(feature = "postgres")]
            database,
            auth: api::AuthState::load_or_create(&config)?,
            segments: stream::SegmentEncoder::new(config.transcode.max_concurrent_segments),
            config,
            started: Instant::now(),
            shutdown: options.shutdown,
            on_video_waiting: options.on_video_waiting,
        })))
    }

    /// Runs `f` against this host, on the blocking pool. For what's beyond the HTTP routes, such as
    /// hearing back from conversions.
    pub async fn with_host<T, F>(&self, f: F) -> srv_core::Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Host) -> srv_core::Result<T> + Send + 'static,
    {
        let engine = self.clone();
        spawn_blocking(move || f(&engine.open_host()?)).await.map_err(|e| srv_core::Error::Io(std::io::Error::other(e.to_string())))?
    }

    pub fn config(&self) -> &HostConfig {
        &self.config
    }

    fn open_host(&self) -> srv_core::Result<Host> {
        #[cfg(feature = "postgres")]
        if let Some(pool) = &self.database {
            return Host::open_in(self.config.clone(), pool);
        }
        Host::open(self.config.clone())
    }

    /// Every route: the public ones viewers use, plus the management API.
    pub fn router(&self) -> Router {
        // A route can't have anything else in a segment with a parameter, so handlers check the
        // extension themselves.
        let feed_route = FEED_ROUTE.replace("{slug}.xml", "{file}");
        let segment_route = HLS_SEGMENT_ROUTE.replace("{segment}.ts", "{file}");
        // HEAD comes with GET, so players can ask a video's size and type without fetching it.
        Router::new()
            .route(&feed_route, get(feed))
            .route(STREAM_ROUTE, get(stream::stream))
            .route(HLS_ROUTE, get(stream::hls_playlist))
            .route(&segment_route, get(stream::hls_segment))
            .route(THUMBNAIL_ROUTE, get(stream::thumbnail))
            .route(FEED_IMAGE_ROUTE, get(stream::feed_image))
            // Only for these, where `layer` would also cover paths that don't exist.
            .route_layer(axum::middleware::from_fn(cors::reading))
            .merge(api::routes())
            .with_state(self.clone())
    }

    /// Starts converting uploads and clearing out old files in the background, for as long as the
    /// program runs. Needs a Tokio runtime. Without this, uploads wait to be converted.
    pub fn spawn_worker(&self) -> JoinHandle<()> {
        tokio::spawn(worker::run(self.clone()))
    }
}

/// Runs `f` against a freshly opened [`Host`] on the blocking pool (rusqlite is sync).
async fn with_host<T, F>(state: &Engine, f: F) -> Result<T, HttpError>
where
    T: Send + 'static,
    F: FnOnce(&Host) -> srv_core::Result<T> + Send + 'static,
{
    let engine = state.clone();
    let result = spawn_blocking(move || f(&engine.open_host()?)).await.map_err(|_| HttpError::unavailable("Server is overloaded"))?;
    Ok(result?)
}

/// The feed's XML. Members of a members-only feed get access tokens in their video URLs (see
/// `feed_store::render_for`); a fully private feed is only served to them.
async fn feed(State(state): State<Engine>, viewer: api::Viewer, Path(file): Path<String>) -> Result<Response, HttpError> {
    let slug = file.strip_suffix(".xml").ok_or_else(|| HttpError::not_found("No such feed"))?.to_string();
    let st = state.clone();
    let (xml, personal) = with_host(&state, move |host| {
        let info = feed_store::require(host, &slug)?;
        let who = viewer.fingerprint(&st.auth, &slug);
        access::require(host, &info, who.as_deref(), Action::See)?;
        let token = match who {
            Some(fp) if info.access.members_only() && access::is_allowed(host, &info, Some(&fp))? => {
                Some(st.auth.issue_access(&fp, &slug)?)
            }
            _ => None,
        };
        let xml = feed_store::render_for(host, &slug, token.as_deref())?.to_xml()?;
        Ok((xml, token.is_some() || info.access == srv_core::feed::Access::Private))
    })
    .await?;
    let mut response = ([(CONTENT_TYPE, FEED_MIME)], xml).into_response();
    if personal {
        // Holds someone's access tokens, or members-only content: never cache it in between.
        response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    }
    Ok(response)
}
