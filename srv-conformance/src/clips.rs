//! Real videos to upload, made with ffmpeg.
use anyhow::{Context as _, Result, ensure};
use std::{path::Path, process::Command};

use crate::scenarios::media::CLIP_SECRET;

/// An 8 second 720p clip, tagged with metadata that shouldn't survive conversion. H.264 and AAC,
/// so hosts only need to rewrap it, which keeps a run of the suite quick.
pub fn h264() -> Result<Vec<u8>> {
    make("clip.mp4", &["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"])
}

/// The same in codecs that hosts have to convert.
pub fn webm() -> Result<Vec<u8>> {
    make("clip.webm", &["-c:v", "libvpx-vp9", "-cpu-used", "8", "-deadline", "realtime", "-c:a", "libopus"])
}

fn make(name: &str, codecs: &[&str]) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(name);
    run(&path, codecs)?;
    Ok(std::fs::read(path)?)
}

fn run(path: &Path, codecs: &[&str]) -> Result<()> {
    let metadata = format!("title={}", String::from_utf8_lossy(CLIP_SECRET));
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-v", "error"])
        .args(["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=15:d=8"])
        .args(["-f", "lavfi", "-i", "sine=f=440:d=8"])
        .args(["-metadata", &metadata])
        .args(codecs)
        .arg(path)
        .status()
        .context("couldn't run ffmpeg, which is needed to make test clips (or pass --clip, or test with --no-transcoding)")?;
    ensure!(status.success(), "ffmpeg couldn't make a test clip");
    Ok(())
}
