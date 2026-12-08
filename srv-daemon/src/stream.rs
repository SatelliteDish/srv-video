//! The public file routes (videos, thumbnails, feed pictures), with HTTP range support so
//! players can seek.
use actix_web::{
    HttpRequest, HttpResponse, Result, error,
    http::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, IF_RANGE, LAST_MODIFIED, RANGE},
    web,
};
use chrono::{DateTime, Utc};
use futures::TryStreamExt as _;
use slog::{Logger, error, o};
use srv_core::host::{
    StoredFile,
    access::{self, Action},
    feed_store, video,
};
use std::{io::SeekFrom, ops::RangeInclusive};
use tap::TapFallible as _;
use tokio::{
    fs::File,
    io::{AsyncReadExt as _, AsyncSeekExt as _},
};
use tokio_util::io::ReaderStream;

use crate::{AppState, api::Viewer, with_host};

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

    let headers = req.headers();
    let range_header = headers.get(RANGE).and_then(|h| h.to_str().ok());
    // If-Range: only honour the range if the client's copy is still current.
    let if_range_ok = headers
        .get(IF_RANGE)
        .and_then(|h| h.to_str().ok())
        .is_none_or(|date| date == last_modified);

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
        .insert_header((LAST_MODIFIED, last_modified));

    let (start, count) = range.map_or((0, len), |r| (*r.start(), r.end() - r.start() + 1));
    let mut file = file;
    file.seek(SeekFrom::Start(start)).await.map_err(error::ErrorInternalServerError)?;
    let body = ReaderStream::new(file.take(count)).map_err(error::ErrorInternalServerError);

    Ok(response.insert_header((CONTENT_LENGTH, count)).streaming(body))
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
mod tests {
    use super::{RangeError::*, parse_range};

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
