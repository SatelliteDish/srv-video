//! The public file routes (videos, thumbnails, feed pictures), with HTTP range support so
//! players can seek, and on-demand HLS for other resolutions.
use axum::{
    body::Body,
    extract::{Path as UrlPath, Query, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_NONE_MATCH, IF_RANGE, LAST_MODIFIED, LOCATION, RANGE, RETRY_AFTER}},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use tracing::error;
use serde::Deserialize;
use srv_core::{
    Error,
    host::{
        StoredFile,
        blob::Place,
        access::{self, Action},
        feed_store, transcode, video,
    },
    protocol::HLS_MIME,
};
use std::{
    collections::HashMap,
    ffi::OsString,
    io::SeekFrom,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt as _, AsyncSeekExt as _},
    sync::Semaphore,
    time::timeout,
};
use tokio_util::io::ReaderStream;

use crate::{
    Engine,
    api::Viewer,
    error::HttpError,
    with_host,
    worker::{FfmpegLimits, RemoveOnDrop, run_ffmpeg},
};

/// The least a link to a file in object storage lasts for.
const MIN_LINK_LIFETIME: Duration = Duration::from_secs(6 * 60 * 60);

/// HTTP-date, as `Last-Modified` and `If-Range` use it.
const HTTP_DATE: &str = "%a, %d %b %Y %H:%M:%S GMT";

/// Checks the feed's access rules for a file: streams are for members of members-only feeds,
/// thumbnails and pictures only of fully private ones.
fn check(host: &srv_core::host::Host, state: &Engine, viewer: &Viewer, feed: &str, action: Action) -> srv_core::Result<()> {
    let feed = feed_store::require(host, feed)?;
    access::require(host, &feed, viewer.fingerprint(&state.auth, &feed.slug).as_deref(), action)
}

#[derive(Deserialize)]
pub struct StreamQuery {
    /// With any value, the video's sent for saving rather than watching. Browsers only let the
    /// server decide that, for a link from another site.
    download: Option<String>,
}

pub async fn stream(
    State(state): State<Engine>,
    viewer: Viewer,
    method: Method,
    UrlPath(id): UrlPath<String>,
    Query(StreamQuery { download }): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Response, HttpError> {
    let st = state.clone();
    let file = with_host(&state, move |host| {
        let video = video::require(host, &id)?;
        check(host, &st, &viewer, &video.feed, Action::Watch)?;
        let lifetime = link_lifetime(video.duration_ms);
        Ok(video::video_file(host, &id)?.map(|file| {
            let disposition = download.map(|_| disposition(&video.meta.title, &file.key));
            let found = match &disposition {
                Some(disposition) if method != Method::HEAD => (host.blobs.locate_download(&file.key, &file.mime, disposition, lifetime), file.mime),
                _ => located(host, &method, file, lifetime),
            };
            (found, disposition)
        }))
    })
    .await?;
    let ((place, mime), disposition) = file.ok_or_else(|| HttpError::not_found("No such video"))?;
    let mut response = deliver(place, mime, &headers).await?;
    if let Some(value) = disposition.and_then(|d| HeaderValue::try_from(d).ok()) {
        response.headers_mut().insert(CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

/// The longest a saved video's name can be, before its extension.
const MAX_NAME_CHARS: usize = 100;

/// A `Content-Disposition` that saves a video under its title, with the extension of the file it's
/// kept in. Titles are whatever someone typed, so what a path, a header or a reader could take the
/// wrong way is replaced.
fn disposition(title: &str, key: &str) -> String {
    let unsafe_char = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c) || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let name: String = title.chars().map(|c| if unsafe_char(c) { '_' } else { c }).take(MAX_NAME_CHARS).collect();
    let name = match name.trim_matches(|c: char| c == '.' || c.is_whitespace()) {
        "" => "video",
        name => name,
    };
    let extension = Path::new(key).extension().and_then(|e| e.to_str()).unwrap_or("mp4");
    let name = format!("{name}.{extension}");
    // The plain name is for what doesn't know the second form, which is UTF-8 (RFC 6266).
    let plain: String = name.chars().map(|c| if c.is_ascii() && c != '%' { c } else { '_' }).collect();
    let encoded: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

#[derive(Deserialize)]
pub struct PlaylistQuery {
    /// `<WIDTH>x<HEIGHT>`. Without it, the playlist lists every resolution.
    d: Option<String>,
    /// An access token, which the playlist passes on: players send no headers.
    access: Option<String>,
}

/// With transcoding off, a host offers no scaled video, cached or not.
fn require_scaling(state: &Engine) -> Result<(), HttpError> {
    if state.config.transcode.enabled { Ok(()) } else { Err(HttpError::not_found("This host doesn't scale video")) }
}

pub async fn hls_playlist(
    State(state): State<Engine>,
    viewer: Viewer,
    UrlPath(id): UrlPath<String>,
    Query(PlaylistQuery { d, access }): Query<PlaylistQuery>,
) -> Result<Response, HttpError> {
    require_scaling(&state)?;
    let st = state.clone();
    let token = access.clone();
    let playlist = with_host(&state, move |host| {
        let video = video::require(host, &id)?;
        check(host, &st, &viewer, &video.feed, Action::Watch)?;
        let ladder = video.scalable_to();
        let (Some(dimensions), Some(duration_ms), false) = (video.dimensions, video.duration_ms, ladder.is_empty()) else {
            return Err(Error::NotFound(format!("scaled versions of video \"{id}\"")));
        };
        Ok(match d {
            None => transcode::multivariant_playlist(dimensions, token.as_deref()),
            Some(d) => {
                let requested = transcode::parse_dimensions(&d)
                    .ok_or_else(|| Error::Invalid("\"d\" should look like 1280x720".into()))?;
                let rung = transcode::snap(requested, &ladder).expect("the ladder isn't empty");
                let links = host.blobs.folder_links(&transcode::cache_folder(&id), transcode::SEGMENT_MIME, link_lifetime(Some(duration_ms)));
                if let Some(links) = links {
                    // Straight to where segments are kept, so playing a video needs nothing from here.
                    transcode::media_playlist_with(duration_ms, |n| links(&format!("{rung}/{n}.ts")))
                } else {
                    transcode::media_playlist(rung, duration_ms, token.as_deref())
                }
            }
        })
    })
    .await?;
    let mut response = ([(CONTENT_TYPE, HLS_MIME)], playlist).into_response();
    if access.is_some() || state.config.s3.is_some() {
        // Holds someone's access token: never cache it in between.
        response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    }
    Ok(response)
}

pub async fn hls_segment(
    State(state): State<Engine>,
    viewer: Viewer,
    method: Method,
    UrlPath((id, rung, file)): UrlPath<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, HttpError> {
    require_scaling(&state)?;
    // Only real segments of real resolutions exist, so anything else is simply not there.
    let number = |text: &str| text.parse::<u64>().map_err(|_| HttpError::not_found(format!("segment {file} at {rung}")));
    let (rung, n) = (number(&rung)?, number(file.strip_suffix(".ts").unwrap_or_default())?);
    let route = format!("/stream/{id}/hls/{rung}/{n}.ts");
    let st = state.clone();
    let plan = with_host(&state, move |host| {
        let video = video::require(host, &id)?;
        check(host, &st, &viewer, &video.feed, Action::Watch)?;
        let missing = || Error::NotFound(format!("segment {n} at {rung} of video \"{id}\""));
        let (Some(dimensions), Some(duration_ms)) = (video.dimensions, video.duration_ms) else {
            return Err(missing());
        };
        let count = transcode::segment_count(duration_ms);
        if !video.scalable_to().contains(&rung) || n >= count {
            return Err(missing());
        }
        let file = video::video_file(host, &id)?.ok_or_else(missing)?;
        let Some(master) = host.blobs.local_path(&file.key) else {
            // All made in advance, so it's only a matter of finding it.
            let segment = StoredFile { key: transcode::segment_key(&id, rung, n), mime: transcode::SEGMENT_MIME.into() };
            return Ok(Err(located(host, &method, segment, link_lifetime(Some(duration_ms))).0));
        };
        let output = transcode::segment_path(host.data_dir(), &id, rung, n);
        let partial = partial_path(&output);
        Ok(Ok((output, transcode::segment_args(&master, dimensions, rung, n, count, &partial))))
    })
    .await?;
    let (output, ffmpeg_args) = match plan {
        Ok(plan) => plan,
        Err(place) => return deliver(place, transcode::SEGMENT_MIME.into(), &headers).await,
    };

    if let Err(e) = state.segments.ensure(&state.config.transcode.ffmpeg(), &output, ffmpeg_args, segment_limits(&state)).await {
        if !matches!(e, SegmentError::Busy) {
            error!("Could not encode {route}: {e}");
        }
        return Ok(e.into_response());
    }
    serve(output, transcode::SEGMENT_MIME.into(), &headers).await
}

fn segment_limits(state: &Engine) -> FfmpegLimits {
    let config = &state.config.transcode;
    FfmpegLimits { time: Duration::from_secs(config.max_segment_secs), memory_mib: config.max_ffmpeg_memory_mib }
}

/// Where a segment is written until it's complete.
fn partial_path(output: &Path) -> PathBuf {
    output.with_extension("ts.part")
}

/// How long a request waits for its turn to encode before being told to come back.
const SLOT_WAIT: Duration = Duration::from_secs(30);

/// Encodes segments on demand. Anyone can ask for them on a public feed, so this caps how many
/// run at once, and requests for the same segment share one encode.
pub struct SegmentEncoder {
    slots: Semaphore,
    /// One lock per segment being encoded. Weak, so entries die with their last request.
    in_flight: Mutex<HashMap<PathBuf, Weak<tokio::sync::Mutex<()>>>>,
    slot_wait: Duration,
}

#[derive(Debug)]
pub enum SegmentError {
    Busy,
    Failed(String),
}

impl std::fmt::Display for SegmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Busy => f.write_str("too many segments being encoded"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl IntoResponse for SegmentError {
    fn into_response(self) -> Response {
        match self {
            Self::Busy => {
                let mut response = HttpError::unavailable("This host is busy").into_response();
                response.headers_mut().insert(RETRY_AFTER, HeaderValue::from_static("5"));
                response
            }
            // The details are in the log, and may contain file paths.
            Self::Failed(_) => HttpError::internal("Could not encode this video").into_response(),
        }
    }
}

impl SegmentEncoder {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            slots: Semaphore::new(max_concurrent.max(1)),
            in_flight: Mutex::default(),
            slot_wait: SLOT_WAIT,
        }
    }

    fn lock_for(&self, output: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let mut in_flight = self.in_flight.lock().expect("never held across a panic");
        in_flight.retain(|_, lock| lock.strong_count() > 0);
        match in_flight.get(output).and_then(Weak::upgrade) {
            Some(lock) => lock,
            None => {
                let lock = Arc::default();
                in_flight.insert(output.to_path_buf(), Arc::downgrade(&lock));
                lock
            }
        }
    }

    /// Makes sure the segment at `output` exists, running ffmpeg with `args` if it doesn't.
    /// `args` write to its [`partial_path`], so a cached segment is always complete. Dropping
    /// this future, as happens when a viewer goes away, stops the encode.
    async fn ensure(&self, ffmpeg: &Path, output: &Path, args: Vec<OsString>, limits: FfmpegLimits) -> Result<(), SegmentError> {
        let exists = || async { fs::try_exists(output).await.unwrap_or(false) };
        if exists().await {
            return Ok(());
        }
        let lock = self.lock_for(output);
        let _encoding_this_segment = lock.lock().await;
        if exists().await {
            return Ok(());
        }

        let _slot = timeout(self.slot_wait, self.slots.acquire())
            .await
            .map_err(|_| SegmentError::Busy)?
            .expect("the semaphore is never closed");

        let failed = |e: String| SegmentError::Failed(e);
        let dir = output.parent().expect("segments are in a directory");
        fs::create_dir_all(dir).await.map_err(|e| failed(e.to_string()))?;
        let partial = RemoveOnDrop(partial_path(output));
        run_ffmpeg(ffmpeg, args, limits).await.map_err(failed)?;
        fs::rename(&partial.0, output).await.map_err(|e| failed(e.to_string()))?;
        Ok(())
    }
}

pub async fn thumbnail(State(state): State<Engine>, viewer: Viewer, method: Method, UrlPath(id): UrlPath<String>, headers: HeaderMap) -> Result<Response, HttpError> {
    let st = state.clone();
    let file = with_host(&state, move |host| {
        check(host, &st, &viewer, &video::require(host, &id)?.feed, Action::See)?;
        Ok(video::thumbnail_file(host, &id)?.map(|file| located(host, &method, file, MIN_LINK_LIFETIME)))
    })
    .await?;
    let (place, mime) = file.ok_or_else(|| HttpError::not_found("No such thumbnail"))?;
    deliver(place, mime, &headers).await
}

pub async fn feed_image(State(state): State<Engine>, viewer: Viewer, method: Method, UrlPath(slug): UrlPath<String>, headers: HeaderMap) -> Result<Response, HttpError> {
    let st = state.clone();
    let file = with_host(&state, move |host| {
        check(host, &st, &viewer, &slug, Action::See)?;
        Ok(feed_store::image_file(host, &slug)?.map(|file| located(host, &method, file, MIN_LINK_LIFETIME)))
    })
    .await?;
    let (place, mime) = file.ok_or_else(|| HttpError::not_found("No uploaded image"))?;
    deliver(place, mime, &headers).await
}

/// How long a link to a file should last, as a player only fetches a playlist once. A video has
/// to be able to finish, even if it's paused along the way.
fn link_lifetime(duration_ms: Option<u64>) -> Duration {
    Duration::from_millis(duration_ms.unwrap_or(0) * 2).max(MIN_LINK_LIFETIME)
}

/// Where a file is, and what type it is.
fn located(host: &srv_core::host::Host, method: &Method, file: StoredFile, lifetime: Duration) -> (Place, String) {
    let place = if *method == Method::HEAD {
        host.blobs.locate_for_head(&file.key, &file.mime, lifetime)
    } else {
        host.blobs.locate(&file.key, &file.mime, lifetime)
    };
    (place, file.mime)
}

/// Sends a file, or the client to wherever it is.
async fn deliver(place: Place, mime: String, headers: &HeaderMap) -> Result<Response, HttpError> {
    match place {
        Place::File(path) => serve(path, mime, headers).await,
        // Goes on being asked for by players as they seek, and each one is checked against the
        // feed's rules, so nothing in between can keep this.
        Place::Url(url) => Ok((StatusCode::FOUND, [(LOCATION, url), (CACHE_CONTROL, "private, no-store".to_string())]).into_response()),
    }
}

async fn serve(path: PathBuf, mime: String, headers: &HeaderMap) -> Result<Response, HttpError> {
    let mut file = File::open(&path).await.map_err(|e| {
        error!("File registered but can't be opened at {}: {e}", path.display());
        HttpError::not_found("That file is missing")
    })?;
    let internal = |e: std::io::Error| {
        error!("Could not read {}: {e}", path.display());
        HttpError::internal("Internal server error")
    };
    let metadata = file.metadata().await.map_err(internal)?;
    let len = metadata.len();
    let modified: DateTime<Utc> = metadata.modified().map_err(internal)?.into();
    let last_modified = modified.format(HTTP_DATE).to_string();
    let etag = format!("\"{len:x}-{:x}\"", modified.timestamp_nanos_opt().unwrap_or_default());

    if headers.get(IF_NONE_MATCH).and_then(|h| h.to_str().ok()).is_some_and(|tags| none_match_hits(tags, &etag)) {
        return Ok((StatusCode::NOT_MODIFIED, [(ETAG, etag), (LAST_MODIFIED, last_modified)]).into_response());
    }
    let range_header = headers.get(RANGE).and_then(|h| h.to_str().ok());
    // If-Range: only honour the range if the client's copy is still current.
    let if_range_ok = headers
        .get(IF_RANGE)
        .and_then(|h| h.to_str().ok())
        .is_none_or(|validator| validator == etag || validator == last_modified);

    let range = match range_header.filter(|_| if_range_ok).map(|h| parse_range(h, len)) {
        Some(Ok(range)) => Some(range),
        None | Some(Err(RangeError::Unsupported)) => None, // serve the whole file
        Some(Err(RangeError::Malformed)) => return Err(HttpError::bad_request("Malformed Range header")),
        Some(Err(RangeError::Unsatisfiable)) => {
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(CONTENT_RANGE, format!("bytes */{len}"))]).into_response());
        }
    };

    let (start, count) = range.as_ref().map_or((0, len), |r| (*r.start(), r.end() - r.start() + 1));
    file.seek(SeekFrom::Start(start)).await.map_err(internal)?;
    let body = Body::from_stream(ReaderStream::new(file.take(count)));

    let mut response = Response::builder()
        .status(if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes")
        .header(ETAG, etag)
        .header(LAST_MODIFIED, last_modified)
        .header(CONTENT_LENGTH, count);
    if let Some(range) = &range {
        response = response.header(CONTENT_RANGE, format!("bytes {}-{}/{len}", range.start(), range.end()));
    }
    response.body(body).map_err(|e| HttpError::internal(e.to_string()))
}

/// Whether an `If-None-Match` header lists `etag`. Weak tags count: this only decides whether to
/// send the file again.
fn none_match_hits(tags: &str, etag: &str) -> bool {
    tags.split(',').map(str::trim).any(|tag| tag == "*" || tag.trim_start_matches("W/") == etag)
}

#[derive(Debug, PartialEq)]
enum RangeError {
    /// A unit other than bytes, or several ranges: ignore it and serve the whole file.
    Unsupported,
    Malformed,
    Unsatisfiable,
}

/// Parses a `Range` header against a file of `len` bytes into an inclusive byte range.
fn parse_range(header: &str, len: u64) -> Result<RangeInclusive<u64>, RangeError> {
    let spec = header.trim().strip_prefix("bytes=").ok_or(RangeError::Unsupported)?;
    if spec.contains(',') {
        return Err(RangeError::Unsupported);
    }
    let (start, end) = spec.split_once('-').ok_or(RangeError::Malformed)?;
    let parse = |s: &str| s.trim().parse::<u64>().map_err(|_| RangeError::Malformed);

    let (start, end) = match (start.trim(), end.trim()) {
        ("", "") => return Err(RangeError::Malformed),
        // `-N`: the last N bytes.
        ("", suffix) => {
            let n = parse(suffix)?;
            if n == 0 || len == 0 {
                return Err(RangeError::Unsatisfiable);
            }
            (len.saturating_sub(n), len - 1)
        }
        (start, "") => (parse(start)?, len.saturating_sub(1)),
        (start, end) => (parse(start)?, parse(end)?.min(len.saturating_sub(1))),
    };

    if start >= len {
        return Err(RangeError::Unsatisfiable);
    }
    if end < start {
        return Err(RangeError::Malformed);
    }
    Ok(start..=end)
}

// With a shell standing in for ffmpeg. What they check doesn't depend on the platform.
#[cfg(all(test, unix))]
mod encoder_tests {
    use super::*;

    /// "ffmpeg" here is a shell, so tests can say what an encode does.
    async fn encode(encoder: &SegmentEncoder, output: &Path, script: String) -> Result<(), SegmentError> {
        encoder.ensure(Path::new("/bin/sh"), output, vec!["-c".into(), script.into()], FfmpegLimits { time: Duration::from_secs(60), memory_mib: 1024 }).await
    }

    fn write_partial(output: &Path) -> String {
        format!("echo ts > '{}'", partial_path(output).display())
    }

    #[tokio::test]
    async fn requests_for_one_segment_share_an_encode() {
        let dir = tempfile::tempdir().unwrap();
        let (output, runs) = (dir.path().join("0.ts"), dir.path().join("runs"));
        let encoder = SegmentEncoder::new(2);
        let script = format!("echo run >> '{}'; sleep 0.2; {}", runs.display(), write_partial(&output));

        let (a, b) = futures::join!(encode(&encoder, &output, script.clone()), encode(&encoder, &output, script.clone()));
        a.unwrap();
        b.unwrap();
        encode(&encoder, &output, script).await.unwrap(); // and later ones use the cache
        assert_eq!(std::fs::read_to_string(runs).unwrap().lines().count(), 1);
        assert!(!partial_path(&output).exists());
    }

    #[tokio::test]
    async fn caps_encodes_running_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (lock, overlaps) = (dir.path().join("lock"), dir.path().join("overlaps"));
        let encoder = SegmentEncoder::new(1);
        let outputs: Vec<_> = (0..3).map(|n| dir.path().join(format!("{n}.ts"))).collect();
        // `mkdir` fails if another encode is still running.
        let script = |output: &Path| {
            format!(
                "mkdir '{lock}' || echo overlap >> '{overlaps}'; sleep 0.1; rmdir '{lock}'; {}",
                write_partial(output),
                lock = lock.display(),
                overlaps = overlaps.display(),
            )
        };
        let (a, b, c) = futures::join!(
            encode(&encoder, &outputs[0], script(&outputs[0])),
            encode(&encoder, &outputs[1], script(&outputs[1])),
            encode(&encoder, &outputs[2], script(&outputs[2])),
        );
        (a.unwrap(), b.unwrap(), c.unwrap());
        assert!(!overlaps.exists());
    }

    #[tokio::test]
    async fn tells_requests_to_come_back_when_full() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("0.ts");
        let mut encoder = SegmentEncoder::new(1);
        encoder.slot_wait = Duration::from_millis(10);
        let _taken = encoder.slots.acquire().await.unwrap();
        let result = encode(&encoder, &output, write_partial(&output)).await;
        assert!(matches!(result, Err(SegmentError::Busy)));
        assert_eq!(result.unwrap_err().into_response().status(), 503);
    }

    #[tokio::test]
    async fn failed_encodes_leave_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("0.ts");
        let encoder = SegmentEncoder::new(1);
        let script = format!("{}; echo nope >&2; exit 1", write_partial(&output));
        let result = encode(&encoder, &output, script).await;
        assert!(matches!(&result, Err(SegmentError::Failed(reason)) if reason.contains("nope")), "{result:?}");
        assert!(!output.exists() && !partial_path(&output).exists());
    }

    #[tokio::test]
    async fn abandoned_encodes_stop_and_clean_up() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("0.ts");
        let encoder = SegmentEncoder::new(1);
        let script = format!("{}; sleep 30", write_partial(&output));
        assert!(timeout(Duration::from_millis(300), encode(&encoder, &output, script)).await.is_err());
        assert!(!output.exists() && !partial_path(&output).exists());
        // The slot came back.
        encode(&encoder, &output, write_partial(&output)).await.unwrap();
        assert!(output.exists());
    }
}

#[cfg(test)]
mod tests {
    use super::{RangeError::*, disposition, parse_range, none_match_hits};

    #[test]
    fn downloads_are_named_after_the_video() {
        assert_eq!(disposition("A clip", "videos/a.mp4"), "attachment; filename=\"A clip.mp4\"; filename*=UTF-8''A%20clip.mp4");
        assert_eq!(disposition("Café 50%", "videos/a.webm"), "attachment; filename=\"Caf_ 50_.webm\"; filename*=UTF-8''Caf%C3%A9%2050%25.webm");
    }

    #[test]
    fn a_title_cant_choose_where_a_download_goes_or_add_headers() {
        for title in ["../../etc/passwd", "a\\b", "a\"; filename=\"b.exe", "a\r\nSet-Cookie: x", "clip\u{202e}4pm.exe"] {
            let value = disposition(title, "videos/a.mp4");
            let name = value.strip_prefix("attachment; filename=\"").unwrap().split_once("\"; filename*=UTF-8''").unwrap().0;
            assert!(name.ends_with(".mp4") && !name.starts_with('.'), "{value}");
            assert!(!name.contains(['/', '\\', '"', '\r', '\n']), "{value}");
            assert!(!value.contains("%E2%80%AE") && !value.contains("%2F"), "{value}");
            assert!(axum::http::HeaderValue::try_from(value).is_ok());
        }
        for title in ["", " ", "..."] {
            assert!(disposition(title, "videos/a.mp4").starts_with("attachment; filename=\"video.mp4\""), "{title:?}");
        }
        assert!(disposition(&"é".repeat(5000), "videos/a.mp4").len() < 1000);
    }

    #[test]
    fn none_match() {
        let etag = "\"a-1\"";
        for hit in ["\"a-1\"", "W/\"a-1\"", "\"b\", \"a-1\"", "*"] {
            assert!(none_match_hits(hit, etag), "{hit}");
        }
        assert!(!none_match_hits("\"b\"", etag));
    }

    #[test]
    fn closed_range() {
        assert_eq!(parse_range("bytes=0-99", 1000), Ok(0..=99));
    }

    #[test]
    fn open_ended_range() {
        assert_eq!(parse_range("bytes=500-", 1000), Ok(500..=999));
    }

    #[test]
    fn suffix_range() {
        assert_eq!(parse_range("bytes=-100", 1000), Ok(900..=999));
        assert_eq!(parse_range("bytes=-5000", 1000), Ok(0..=999));
    }

    #[test]
    fn end_is_clamped_to_file() {
        assert_eq!(parse_range("bytes=900-5000", 1000), Ok(900..=999));
    }

    #[test]
    fn past_eof_is_unsatisfiable() {
        assert_eq!(parse_range("bytes=1000-", 1000), Err(Unsatisfiable));
        assert_eq!(parse_range("bytes=0-", 0), Err(Unsatisfiable));
    }

    #[test]
    fn malformed() {
        for header in ["bytes=", "bytes=-", "bytes=a-b", "bytes=5-1", "bytes=12"] {
            assert_eq!(parse_range(header, 1000), Err(Malformed), "{header}");
        }
    }

    #[test]
    fn unsupported_falls_back_to_full() {
        assert_eq!(parse_range("items=0-1", 1000), Err(Unsupported));
        assert_eq!(parse_range("bytes=0-1,5-6", 1000), Err(Unsupported));
    }
}
