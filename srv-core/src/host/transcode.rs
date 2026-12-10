//! Video conversion with ffmpeg: what to run and what the results look like.
//!
//! There are two jobs. Every upload becomes a *master*: H.264 and AAC in an MP4 with its index
//! up front, which plays nearly everywhere and is what `/stream/{id}` serves. Other resolutions
//! are made on demand as HLS: a playlist is written from the master's duration, and each
//! segment is encoded the first time someone asks for it, then cached.
//!
//! ffmpeg is an optional dependency run as a subprocess. Uploads are untrusted, so every
//! invocation only allows reading local files.
use serde::Deserialize;
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

use super::config::TranscodeConfig;
use crate::{Error, Result};

/// Resolutions offered, by their short side so portrait video works the same way.
pub const LADDER: [u64; 3] = [480, 720, 1080];
/// Length of each HLS segment.
pub const SEGMENT_MS: u64 = 6_000;
/// A remainder shorter than this joins the segment before it, rather than being its own.
const MIN_LAST_SEGMENT_MS: u64 = 500;
/// Added to every segment's timestamps. Encoders shift the very first frames forward when
/// they'd land before zero, so without this segment 0 wouldn't line up with segment 1.
const TIMESTAMP_OFFSET_S: u64 = 1;

const CACHE_DIR: &str = "cache/hls";
pub const SEGMENT_MIME: &str = "video/mp2t";

// ---- Inspecting files ----

/// What ffprobe says about a video file. Dimensions are as displayed, with rotation applied.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MediaInfo {
    pub width: u64,
    pub height: u64,
    pub duration_ms: u64,
    pub video_codec: String,
    pub pixel_format: String,
    pub audio_codec: Option<String>,
    /// ffprobe's comma-separated demuxer names, like `mov,mp4,m4a,3gp,3g2,mj2`.
    pub container: String,
}

#[derive(Deserialize)]
struct ProbeOutput {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    pix_fmt: Option<String>,
    width: Option<u64>,
    height: Option<u64>,
    #[serde(default)]
    side_data_list: Vec<ProbeSideData>,
    #[serde(default)]
    disposition: ProbeDisposition,
}

#[derive(Deserialize)]
struct ProbeSideData {
    rotation: Option<f64>,
}

#[derive(Deserialize, Default)]
struct ProbeDisposition {
    /// Cover art, which ffprobe lists as a video stream.
    #[serde(default)]
    attached_pic: u8,
}

#[derive(Deserialize)]
struct ProbeFormat {
    format_name: Option<String>,
    duration: Option<String>,
}

/// Whether both programs can be run.
pub fn available(config: &TranscodeConfig) -> bool {
    [config.ffmpeg(), config.ffprobe()].iter().all(|bin| {
        Command::new(bin)
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// What's accepted as a video, whatever a file then claims to be: what the upload check lets in. Files
/// are checked before this, but it's ffmpeg's choice of format that decides what it will go and read,
/// and a playlist can point at other files.
const INPUT_FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm";

/// Whether ffmpeg should be kept from seeing an environment variable, as it reads untrusted files.
/// These hold the likes of database and storage passwords.
pub fn is_secret_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    ["SRV_", "AWS_", "PG", "DATABASE_"].iter().any(|prefix| name.starts_with(prefix))
}

/// Inspects a file. A file ffprobe can't read, or that has no video, is [`Error::Invalid`].
pub fn probe(config: &TranscodeConfig, path: &Path) -> Result<MediaInfo> {
    let output = Command::new(config.ffprobe())
        .env_clear()
        .envs(env::vars_os().filter(|(name, _)| !is_secret_name(name)))
        .args(["-v", "error", "-protocol_whitelist", "file", "-format_whitelist", INPUT_FORMATS, "-print_format", "json", "-show_format", "-show_streams", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(unreadable());
    }
    parse_probe(&output.stdout)
}

fn unreadable() -> Error {
    Error::Invalid("this file can't be read as a video: it may be damaged or use an unknown format".into())
}

fn parse_probe(json: &[u8]) -> Result<MediaInfo> {
    let probe: ProbeOutput = serde_json::from_slice(json)?;
    let is = |stream: &&ProbeStream, kind: &str| stream.codec_type.as_deref() == Some(kind);
    let video = probe.streams.iter().find(|s| is(s, "video") && s.disposition.attached_pic == 0).ok_or_else(unreadable)?;
    let audio = probe.streams.iter().find(|s| is(s, "audio"));
    let format = probe.format.ok_or_else(unreadable)?;

    let (Some(width), Some(height)) = (video.width, video.height) else {
        return Err(unreadable());
    };
    let duration = format.duration.and_then(|d| d.parse::<f64>().ok()).filter(|d| *d > 0.0).ok_or_else(unreadable)?;
    let rotation = video.side_data_list.iter().find_map(|d| d.rotation).unwrap_or(0.0);
    let sideways = (rotation.abs() as u64) % 180 == 90;
    let (width, height) = if sideways { (height, width) } else { (width, height) };

    Ok(MediaInfo {
        width,
        height,
        duration_ms: (duration * 1000.0).round() as u64,
        video_codec: video.codec_name.clone().unwrap_or_default(),
        pixel_format: video.pix_fmt.clone().unwrap_or_default(),
        audio_codec: audio.and_then(|a| a.codec_name.clone()),
        container: format.format_name.unwrap_or_default(),
    })
}

// ---- The master copy ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MasterPlan {
    /// Already the right codecs: only rewrite the container, which is fast and lossless.
    Remux,
    Encode,
}

pub fn plan_master(info: &MediaInfo) -> MasterPlan {
    let video_ok = info.video_codec == "h264" && info.pixel_format == "yuv420p";
    let audio_ok = info.audio_codec.as_deref().is_none_or(|codec| codec == "aac");
    let container_ok = info.container.split(',').any(|name| name == "mp4");
    if video_ok && audio_ok && container_ok { MasterPlan::Remux } else { MasterPlan::Encode }
}

fn args(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

fn input_args(seek_s: Option<u64>, input: &Path) -> Vec<OsString> {
    let mut out = args(&["-nostdin", "-y", "-v", "error", "-protocol_whitelist", "file", "-format_whitelist", INPUT_FORMATS]);
    if let Some(seek) = seek_s {
        out.extend(args(&["-ss", &seek.to_string()]));
    }
    out.extend(args(&["-i"]));
    out.push(input.into());
    out
}

/// The ffmpeg arguments that turn `input` into a master at `output`. Drops metadata, which on
/// phone videos can include where it was filmed. Rotation isn't metadata, and survives this.
pub fn master_args(plan: MasterPlan, input: &Path, output: &Path) -> Vec<OsString> {
    let mut out = input_args(None, input);
    out.extend(args(&["-map", "0:V:0", "-map", "0:a:0?", "-map_metadata", "-1", "-map_chapters", "-1"]));
    match plan {
        MasterPlan::Remux => out.extend(args(&["-c", "copy"])),
        MasterPlan::Encode => out.extend(args(&[
            // yuv420p needs even dimensions.
            "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v", "libx264", "-preset", "medium", "-crf", "20", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "192k", "-ac", "2",
        ])),
    }
    out.extend(args(&["-movflags", "+faststart", "-f", "mp4"]));
    out.push(output.into());
    out
}

// ---- HLS ----

/// The resolutions a video can be scaled to. It's never scaled up.
pub fn ladder(dimensions: (u64, u64)) -> Vec<u64> {
    let short_side = dimensions.0.min(dimensions.1);
    LADDER.into_iter().filter(|rung| *rung <= short_side).collect()
}

/// The size of a video scaled to `rung`, keeping its shape.
pub fn rung_dimensions((width, height): (u64, u64), rung: u64) -> (u64, u64) {
    // Rounded to even, like ffmpeg's `scale=-2`.
    let scale = |long: u64, short: u64| ((long * rung + short) / (2 * short)) * 2;
    if width >= height { (scale(width, height), rung) } else { (rung, scale(height, width)) }
}

/// Parses `<WIDTH>x<HEIGHT>`, the `d` query parameter.
pub fn parse_dimensions(d: &str) -> Option<(u64, u64)> {
    let (width, height) = d.split_once('x')?;
    let (width, height): (u64, u64) = (width.parse().ok()?, height.parse().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// The largest of `ladder` that fits in the requested size, or the smallest if none do.
pub fn snap(requested: (u64, u64), ladder: &[u64]) -> Option<u64> {
    let short_side = requested.0.min(requested.1);
    ladder.iter().copied().rfind(|rung| *rung <= short_side).or_else(|| ladder.first().copied())
}

/// How many segments a video has, with a too-short remainder folded into the last one.
pub fn segment_count(duration_ms: u64) -> u64 {
    (duration_ms.saturating_add(SEGMENT_MS - MIN_LAST_SEGMENT_MS) / SEGMENT_MS).max(1)
}

/// A token as it can safely be written into a playlist. Anything else (it came straight from
/// a query string) is dropped: a real access token never needs escaping.
fn safe_token(token: Option<&str>) -> Option<&str> {
    token.filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')))
}

/// Rough peak bitrate of a rung, as playlists must declare one.
fn bandwidth(rung: u64) -> u64 {
    match rung {
        ..=480 => 1_400_000,
        ..=720 => 2_800_000,
        _ => 5_000_000,
    }
}

/// The playlist of every resolution, which lets a player choose between them. URIs are
/// relative to `/stream/{id}/hls`.
pub fn multivariant_playlist(dimensions: (u64, u64), token: Option<&str>) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:3\n");
    for rung in ladder(dimensions) {
        let (width, height) = rung_dimensions(dimensions, rung);
        out.push_str(&format!("#EXT-X-STREAM-INF:BANDWIDTH={},RESOLUTION={width}x{height}\n", bandwidth(rung)));
        out.push_str(&format!("hls?d={width}x{height}"));
        if let Some(token) = safe_token(token) {
            out.push_str(&format!("&access={token}"));
        }
        out.push('\n');
    }
    out
}

/// The playlist of one resolution's segments. URIs are relative to `/stream/{id}/hls`.
pub fn media_playlist(rung: u64, duration_ms: u64, token: Option<&str>) -> String {
    media_playlist_with(duration_ms, |n| match safe_token(token) {
        Some(token) => format!("hls/{rung}/{n}.ts?access={token}"),
        None => format!("hls/{rung}/{n}.ts"),
    })
}

/// The playlist of one resolution's segments, linked to as `link` says.
pub fn media_playlist_with(duration_ms: u64, link: impl Fn(u64) -> String) -> String {
    let count = segment_count(duration_ms);
    let mut out = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n",
        SEGMENT_MS / 1000
    );
    for n in 0..count {
        let length = if n + 1 == count { duration_ms - n * SEGMENT_MS } else { SEGMENT_MS };
        out.push_str(&format!("#EXTINF:{:.3},\n{}\n", length as f64 / 1000.0, link(n)));
    }
    out.push_str("#EXT-X-ENDLIST\n");
    out
}

/// The ffmpeg arguments that write segment `n` of `count` to `output`. Scales along the short
/// side of `dimensions`, which are the master's as displayed.
pub fn segment_args(master: &Path, dimensions: (u64, u64), rung: u64, n: u64, count: u64, output: &Path) -> Vec<OsString> {
    let start = n * SEGMENT_MS / 1000;
    let mut out = input_args(Some(start), master);
    if n + 1 < count {
        out.extend(args(&["-t", &(SEGMENT_MS / 1000).to_string()]));
    }
    let scale = if dimensions.0 >= dimensions.1 { format!("scale=-2:{rung}") } else { format!("scale={rung}:-2") };
    out.extend(args(&[
        "-map", "0:V:0", "-map", "0:a:0?", "-map_metadata", "-1", "-map_chapters", "-1",
        "-vf", &scale,
        "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-b:a", "128k", "-ac", "2",
        "-output_ts_offset", &(start + TIMESTAMP_OFFSET_S).to_string(),
        "-muxdelay", "0", "-muxpreload", "0",
        "-f", "mpegts",
    ]));
    out.push(output.into());
    out
}

// ---- The segment cache ----

/// Where a video's segments are kept: the key of the folder, in a host's files.
pub fn cache_folder(id: &str) -> String {
    format!("{CACHE_DIR}/{id}")
}

/// The key of a segment, for a host that makes them all in advance.
pub fn segment_key(id: &str, rung: u64, n: u64) -> String {
    format!("{}/{rung}/{n}.ts", cache_folder(id))
}

/// Where a video's cached segments live.
pub fn cache_dir(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(CACHE_DIR).join(id)
}

pub fn segment_path(data_dir: &Path, id: &str, rung: u64, n: u64) -> PathBuf {
    cache_dir(data_dir, id).join(rung.to_string()).join(format!("{n}.ts"))
}

/// Deletes the oldest cached segments until the cache is at most `max_bytes`. Returns how many
/// bytes were freed. Segments can always be made again, so failures here only waste space.
pub fn evict_cache(data_dir: &Path, max_bytes: u64) -> u64 {
    fn walk(dir: &Path, out: &mut Vec<(SystemTime, u64, PathBuf)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if let Ok(meta) = entry.metadata() {
                out.push((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len(), path));
            }
        }
    }
    let mut files = Vec::new();
    walk(&data_dir.join(CACHE_DIR), &mut files);
    files.sort();

    let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
    let mut freed = 0;
    for (_, len, path) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= len;
            freed += len;
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    #[test]
    fn ffmpeg_doesnt_get_secrets() {
        for secret in ["SRV_SECRET", "SRV_DATABASE_URL", "AWS_SECRET_ACCESS_KEY", "PGPASSWORD", "DATABASE_URL", "aws_session_token"] {
            assert!(is_secret_name(std::ffi::OsStr::new(secret)), "{secret}");
        }
        for fine in ["PATH", "HOME", "LD_LIBRARY_PATH", "SystemRoot"] {
            assert!(!is_secret_name(std::ffi::OsStr::new(fine)), "{fine}");
        }
    }

    /// A playlist is how a file gets ffmpeg to read other files, whatever else it's limited to.
    #[test]
    fn only_video_formats_are_read() {
        let config = TranscodeConfig::default();
        if !available(&config) {
            eprintln!("skipping: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        for (name, extra) in [("a.mp4", &[][..]), ("a.mov", &[][..]), ("a.mkv", &[][..]), ("a.webm", &["-c:v", "libvpx"][..])] {
            let path = dir.path().join(name);
            let status = Command::new(config.ffmpeg())
                .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=1:size=64x64:rate=5"])
                .args(extra)
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success(), "couldn't make {name}");
            assert!(probe(&config, &path).is_ok(), "{name} should be accepted");
        }
        // ffmpeg finds the format from what's in the file. A concat list is read without the limit,
        // and newer versions refuse this playlist anyway, but older ones don't.
        let concat = dir.path().join("evil.mkv");
        fs::write(&concat, "ffconcat version 1.0\nfile 'a.mp4'\n").unwrap();
        assert!(probe(&config, &concat).is_err(), "a concat list was read");
        let playlist = dir.path().join("evil.mp4");
        fs::write(&playlist, "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\na.mp4\n#EXT-X-ENDLIST\n").unwrap();
        assert!(probe(&config, &playlist).is_err(), "a playlist was read");
    }

    use super::*;

    fn info(video: &str, pixels: &str, audio: Option<&str>, container: &str) -> MediaInfo {
        MediaInfo {
            width: 1920,
            height: 1080,
            duration_ms: 1000,
            video_codec: video.into(),
            pixel_format: pixels.into(),
            audio_codec: audio.map(Into::into),
            container: container.into(),
        }
    }
    const MP4: &str = "mov,mp4,m4a,3gp,3g2,mj2";

    #[test]
    fn remuxes_only_what_already_fits() {
        for ready in [info("h264", "yuv420p", Some("aac"), MP4), info("h264", "yuv420p", None, MP4)] {
            assert_eq!(plan_master(&ready), MasterPlan::Remux);
        }
        for other in [
            info("vp9", "yuv420p", Some("opus"), "matroska,webm"),
            info("h264", "yuv420p", Some("aac"), "matroska,webm"),
            info("h264", "yuv420p10le", Some("aac"), MP4),
            info("h264", "yuv420p", Some("mp3"), MP4),
            info("hevc", "yuv420p", Some("aac"), MP4),
        ] {
            assert_eq!(plan_master(&other), MasterPlan::Encode, "{other:?}");
        }
    }

    #[test]
    fn parses_probe_output() {
        let json = br#"{
            "streams": [
                {"codec_type":"video","codec_name":"mjpeg","width":10,"height":10,"disposition":{"attached_pic":1}},
                {"codec_type":"video","codec_name":"h264","pix_fmt":"yuv420p","width":1920,"height":1080,
                 "side_data_list":[{"side_data_type":"Display Matrix","rotation":-90}],"disposition":{"attached_pic":0}},
                {"codec_type":"audio","codec_name":"aac"}
            ],
            "format": {"format_name":"mov,mp4","duration":"12.3456"}
        }"#;
        let info = parse_probe(json).unwrap();
        assert_eq!((info.width, info.height), (1080, 1920)); // rotated
        assert_eq!(info.duration_ms, 12346);
        assert_eq!(info.video_codec, "h264"); // not the cover art
        assert_eq!(info.audio_codec.as_deref(), Some("aac"));
    }

    #[test]
    fn rejects_files_with_no_video_or_duration() {
        let audio_only = br#"{"streams":[{"codec_type":"audio","codec_name":"aac"}],"format":{"duration":"1.0"}}"#;
        assert!(matches!(parse_probe(audio_only), Err(Error::Invalid(_))));
        let no_duration = br#"{"streams":[{"codec_type":"video","width":1,"height":1}],"format":{}}"#;
        assert!(matches!(parse_probe(no_duration), Err(Error::Invalid(_))));
    }

    #[test]
    fn ladder_never_scales_up() {
        assert_eq!(ladder((3840, 2160)), [480, 720, 1080]);
        assert_eq!(ladder((1920, 1080)), [480, 720, 1080]);
        assert_eq!(ladder((1280, 720)), [480, 720]);
        assert_eq!(ladder((1080, 1920)), [480, 720, 1080]); // portrait goes by its short side
        assert_eq!(ladder((640, 360)), Vec::<u64>::new());
    }

    #[test]
    fn rungs_keep_the_shape() {
        assert_eq!(rung_dimensions((1920, 1080), 720), (1280, 720));
        assert_eq!(rung_dimensions((1080, 1920), 720), (720, 1280));
        assert_eq!(rung_dimensions((1920, 1080), 480), (854, 480));
    }

    #[test]
    fn snaps_requests_to_the_ladder() {
        let rungs = [480, 720, 1080];
        assert_eq!(snap((1280, 720), &rungs), Some(720));
        assert_eq!(snap((1000, 700), &rungs), Some(480));
        assert_eq!(snap((7680, 4320), &rungs), Some(1080));
        assert_eq!(snap((16, 16), &rungs), Some(480));
        assert_eq!(snap((720, 1280), &rungs), Some(720));
        assert_eq!(snap((1280, 720), &[]), None);
    }

    #[test]
    fn parses_only_well_formed_dimensions() {
        assert_eq!(parse_dimensions("1280x720"), Some((1280, 720)));
        for bad in ["", "1280", "x720", "1280x", "0x720", "-1x720", "axb", "1280x720x3", "99999999999999999999x1"] {
            assert_eq!(parse_dimensions(bad), None, "{bad}");
        }
    }

    #[test]
    fn folds_tiny_remainders_into_the_last_segment() {
        assert_eq!(segment_count(1), 1);
        assert_eq!(segment_count(6_000), 1);
        assert_eq!(segment_count(6_499), 1);
        assert_eq!(segment_count(6_500), 2);
        assert_eq!(segment_count(12_000), 2);
        assert_eq!(segment_count(20_000), 4);
    }

    #[test]
    fn media_playlist_covers_the_whole_duration() {
        assert_eq!(
            media_playlist(720, 15_000, None),
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXTINF:6.000,\nhls/720/0.ts\n#EXTINF:6.000,\nhls/720/1.ts\n#EXTINF:3.000,\nhls/720/2.ts\n#EXT-X-ENDLIST\n"
        );
    }

    #[test]
    fn playlists_carry_the_access_token() {
        assert!(media_playlist(720, 6_000, Some("a.b-c_d")).contains("hls/720/0.ts?access=a.b-c_d\n"));
        let multi = multivariant_playlist((1280, 720), Some("tok"));
        assert!(multi.contains("RESOLUTION=854x480\nhls?d=854x480&access=tok\n"), "{multi}");
        assert!(multi.contains("RESOLUTION=1280x720\nhls?d=1280x720&access=tok\n"), "{multi}");
        assert!(!multi.contains("1080"));
    }

    #[test]
    fn playlists_refuse_tokens_that_could_inject_lines() {
        for bad in ["x\n#EXT-X-ENDLIST", "a&b=c", "a b", ""] {
            assert!(!media_playlist(720, 6_000, Some(bad)).contains("access"), "{bad:?}");
        }
    }

    #[test]
    fn only_the_last_segment_runs_to_the_end() {
        let has_limit = |n, count| segment_args(Path::new("m"), (1920, 1080), 720, n, count, Path::new("o")).iter().any(|a| a == "-t");
        assert!(has_limit(0, 2));
        assert!(!has_limit(1, 2));
    }

    #[test]
    fn scales_along_the_short_side() {
        let filter = |dimensions| {
            let args = segment_args(Path::new("m"), dimensions, 720, 0, 1, Path::new("o"));
            let at = args.iter().position(|a| a == "-vf").unwrap();
            args[at + 1].clone()
        };
        assert_eq!(filter((1920, 1080)), "scale=-2:720");
        assert_eq!(filter((1080, 1920)), "scale=720:-2");
    }

    #[test]
    fn every_command_only_reads_local_files() {
        let (input, output) = (Path::new("i"), Path::new("o"));
        for args in [master_args(MasterPlan::Encode, input, output), master_args(MasterPlan::Remux, input, output), segment_args(input, (1920, 1080), 720, 0, 1, output)] {
            let whitelist = args.iter().position(|a| a == "-protocol_whitelist").unwrap();
            let source = args.iter().position(|a| a == "-i").unwrap();
            assert_eq!(args[whitelist + 1], "file");
            assert!(whitelist < source);
        }
    }

    #[test]
    fn eviction_removes_the_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = |n| segment_path(dir.path(), "vid", 720, n);
        fs::create_dir_all(path(0).parent().unwrap()).unwrap();
        for n in 0..3u64 {
            fs::write(path(n), [0; 100]).unwrap();
            let age = SystemTime::now() - std::time::Duration::from_secs(1000 - n);
            fs::File::options().write(true).open(path(n)).unwrap().set_modified(age).unwrap();
        }
        assert_eq!(evict_cache(dir.path(), 300), 0);
        assert_eq!(evict_cache(dir.path(), 150), 200);
        assert!(!path(0).exists() && !path(1).exists() && path(2).exists());
    }
}
