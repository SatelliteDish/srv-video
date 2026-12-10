//! The public file routes (videos, thumbnails, feed pictures), with HTTP range support so
//! players can seek, and on-demand HLS for other resolutions.
use actix_web::{
    HttpRequest, HttpResponse, Result, error,
    http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, ETAG, IF_NONE_MATCH, IF_RANGE, LAST_MODIFIED, RANGE, RETRY_AFTER},
    web,
};
use chrono::{DateTime, Utc};
use futures::TryStreamExt as _;
use slog::{Logger, error, o};
use serde::Deserialize;
use srv_core::{
    Error,
    host::{
        StoredFile,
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
use tap::TapFallible as _;
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt as _, AsyncSeekExt as _},
    sync::Semaphore,
    time::timeout,
};
use tokio_util::io::ReaderStream;

use crate::{
    AppState,
    api::Viewer,
    with_host,
    worker::{RemoveOnDrop, run_ffmpeg},
};

/// HTTP-date, as `Last-Modified` and `If-Range` use it.
const HTTP_DATE: &str = "%a, %d %b %Y %H:%M:%S GMT";

/// Checks the feed's access rules for a file: streams are for members of members-only feeds,
/// thumbnails and pictures only of fully private ones.
fn check(host: &srv_core::host::Host, state: &AppState, viewer: &Viewer, feed: &str, action: Action) -> srv_core::Result<()> {
    let feed = feed_store::require(host, feed)?;
    access::require(host, &feed, viewer.fingerprint(&state.auth, &feed.slug).as_deref(), action)
}

pub async fn stream(state: web::Data<AppState>, viewer: Viewer, id: web::Path<String>, req: HttpRequest) -> Result<HttpResponse> {
    let log = state.log.new(o!("route" => format!("/stream/{id}")));
    let st = state.clone();
    let file = with_host(&state, move |host| {
        check(host, &st, &viewer, &video::require(host, &id)?.feed, Action::Watch)?;
        video::video_file(host, &id)
    })
    .await?;
    serve(log, file.ok_or_else(|| error::ErrorNotFound("No such video"))?, &req).await
}

#[derive(Deserialize)]
pub struct PlaylistQuery {
    /// `<WIDTH>x<HEIGHT>`. Without it, the playlist lists every resolution.
    d: Option<String>,
    /// An access token, which the playlist passes on: players send no headers.
    access: Option<String>,
}

/// With transcoding off, a host offers no scaled video, cached or not.
fn require_scaling(state: &AppState) -> Result<()> {
    if state.config.transcode.enabled { Ok(()) } else { Err(error::ErrorNotFound("This host doesn't scale video")) }
}

pub async fn hls_playlist(
    state: web::Data<AppState>,
    viewer: Viewer,
    id: web::Path<String>,
    query: web::Query<PlaylistQuery>,
) -> Result<HttpResponse> {
    require_scaling(&state)?;
    let PlaylistQuery { d, access } = query.into_inner();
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
                transcode::media_playlist(rung, duration_ms, token.as_deref())
            }
        })
    })
    .await?;
    let mut response = HttpResponse::Ok();
    if access.is_some() {
        // Holds someone's access token: never cache it in between.
        response.insert_header((CACHE_CONTROL, "private, no-store"));
    }
    Ok(response.content_type(HLS_MIME).body(playlist))
}

pub async fn hls_segment(
    state: web::Data<AppState>,
    viewer: Viewer,
    path: web::Path<(String, u64, u64)>,
    req: HttpRequest,
) -> Result<HttpResponse> {
    require_scaling(&state)?;
    let (id, rung, n) = path.into_inner();
    let log = state.log.new(o!("route" => format!("/stream/{id}/hls/{rung}/{n}.ts")));
    let st = state.clone();
    let (output, ffmpeg_args) = with_host(&state, move |host| {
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
        let master = video::video_file(host, &id)?.ok_or_else(missing)?.path;
        let output = transcode::segment_path(host.data_dir(), &id, rung, n);
        let partial = partial_path(&output);
        Ok((output, transcode::segment_args(&master, dimensions, rung, n, count, &partial)))
    })
    .await?;

    state.segments.ensure(&state.config.transcode.ffmpeg(), &output, ffmpeg_args).await.map_err(|e| {
        if !matches!(e, SegmentError::Busy) {
            error!(log, "Could not encode segment: {e}");
        }
        e.into_actix()
    })?;
    serve(log, StoredFile { path: output, mime: transcode::SEGMENT_MIME.into() }, &req).await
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

impl SegmentError {
    fn into_actix(self) -> actix_web::Error {
        match self {
            Self::Busy => {
                let response = HttpResponse::ServiceUnavailable().insert_header((RETRY_AFTER, "5")).finish();
                error::InternalError::from_response("This host is busy", response).into()
            }
            // The details are in the log, and may contain file paths.
            Self::Failed(_) => error::ErrorInternalServerError("Could not encode this video"),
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
    async fn ensure(&self, ffmpeg: &Path, output: &Path, args: Vec<OsString>) -> Result<(), SegmentError> {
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
        run_ffmpeg(ffmpeg, args).await.map_err(failed)?;
        fs::rename(&partial.0, output).await.map_err(|e| failed(e.to_string()))?;
        Ok(())
    }
}

pub async fn thumbnail(state: web::Data<AppState>, viewer: Viewer, id: web::Path<String>, req: HttpRequest) -> Result<HttpResponse> {
    let log = state.log.new(o!("route" => format!("/thumbnail/{id}")));
    let st = state.clone();
    let file = with_host(&state, move |host| {
        check(host, &st, &viewer, &video::require(host, &id)?.feed, Action::See)?;
        video::thumbnail_file(host, &id)
    })
    .await?;
    serve(log, file.ok_or_else(|| error::ErrorNotFound("No such thumbnail"))?, &req).await
}

pub async fn feed_image(state: web::Data<AppState>, viewer: Viewer, slug: web::Path<String>, req: HttpRequest) -> Result<HttpResponse> {
    let log = state.log.new(o!("route" => format!("/feeds/{slug}/image")));
    let st = state.clone();
    let file = with_host(&state, move |host| {
        check(host, &st, &viewer, &slug, Action::See)?;
        feed_store::image_file(host, &slug)
    })
    .await?;
    serve(log, file.ok_or_else(|| error::ErrorNotFound("No uploaded image"))?, &req).await
}

async fn serve(log: Logger, stored: StoredFile, req: &HttpRequest) -> Result<HttpResponse> {
    let StoredFile { path, mime } = stored;
    let file = File::open(&path).await
        .tap_err(|e| error!(log, "File registered but can't be opened at {}: {e}", path.display()))
        .map_err(error::ErrorNotFound)?;
    let metadata = file.metadata().await.map_err(error::ErrorInternalServerError)?;
    let len = metadata.len();
    let modified: DateTime<Utc> = metadata.modified().map_err(error::ErrorInternalServerError)?.into();
    let last_modified = modified.format(HTTP_DATE).to_string();
    let etag = format!("\"{len:x}-{:x}\"", modified.timestamp_nanos_opt().unwrap_or_default());

    let headers = req.headers();
    if headers.get(IF_NONE_MATCH).and_then(|h| h.to_str().ok()).is_some_and(|tags| none_match_hits(tags, &etag)) {
        return Ok(HttpResponse::NotModified().insert_header((ETAG, etag)).insert_header((LAST_MODIFIED, last_modified)).finish());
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
        Some(Err(RangeError::Malformed)) => return Err(error::ErrorBadRequest("Malformed Range header")),
        Some(Err(RangeError::Unsatisfiable)) => {
            return Ok(HttpResponse::RangeNotSatisfiable()
                .insert_header((CONTENT_RANGE, format!("bytes */{len}")))
                .finish());
        }
    };

    let mut response = match &range {
        Some(range) => {
            let mut res = HttpResponse::PartialContent();
            res.insert_header((CONTENT_RANGE, format!("bytes {}-{}/{len}", range.start(), range.end())));
            res
        }
        None => HttpResponse::Ok(),
    };
    response
        .content_type(mime)
        .insert_header((ACCEPT_RANGES, "bytes"))
        .insert_header((ETAG, etag))
        .insert_header((LAST_MODIFIED, last_modified));

    let (start, count) = range.map_or((0, len), |r| (*r.start(), r.end() - r.start() + 1));
    let mut file = file;
    file.seek(SeekFrom::Start(start)).await.map_err(error::ErrorInternalServerError)?;
    let body = ReaderStream::new(file.take(count)).map_err(error::ErrorInternalServerError);

    Ok(response.insert_header((CONTENT_LENGTH, count)).streaming(body))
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

#[cfg(test)]
mod encoder_tests {
    use super::*;

    /// "ffmpeg" here is a shell, so tests can say what an encode does.
    async fn encode(encoder: &SegmentEncoder, output: &Path, script: String) -> Result<(), SegmentError> {
        encoder.ensure(Path::new("/bin/sh"), output, vec!["-c".into(), script.into()]).await
    }

    fn write_partial(output: &Path) -> String {
        format!("echo ts > '{}'", partial_path(output).display())
    }

    #[actix_web::test]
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

    #[actix_web::test]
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

    #[actix_web::test]
    async fn tells_requests_to_come_back_when_full() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("0.ts");
        let mut encoder = SegmentEncoder::new(1);
        encoder.slot_wait = Duration::from_millis(10);
        let _taken = encoder.slots.acquire().await.unwrap();
        let result = encode(&encoder, &output, write_partial(&output)).await;
        assert!(matches!(result, Err(SegmentError::Busy)));
        assert_eq!(result.unwrap_err().into_actix().as_response_error().status_code(), 503);
    }

    #[actix_web::test]
    async fn failed_encodes_leave_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("0.ts");
        let encoder = SegmentEncoder::new(1);
        let script = format!("{}; echo nope >&2; exit 1", write_partial(&output));
        let result = encode(&encoder, &output, script).await;
        assert!(matches!(&result, Err(SegmentError::Failed(reason)) if reason.contains("nope")), "{result:?}");
        assert!(!output.exists() && !partial_path(&output).exists());
    }

    #[actix_web::test]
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
    use super::{RangeError::*, parse_range, none_match_hits};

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
