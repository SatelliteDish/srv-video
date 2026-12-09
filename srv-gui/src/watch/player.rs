//! The video player: the picture, which toggles play when clicked, plus a control bar (play,
//! a progress bar that follows playback, times, volume, quality, download).
use iced::{
    Alignment::Center,
    ContentFit, Element,
    Length::{Fill, Fixed},
    Task, mouse,
    widget::{button, column, container, mouse_area, pick_list, row, slider, text, tooltip},
};
use iced_video_player::{Video, VideoPlayer};
use srv_core::feed::{VideoSource, reference::is_web_url};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::{icon, ui};

/// Sound settings, which carry over from one video to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Audio {
    /// From 0 to 1.
    pub volume: f64,
    pub muted: bool,
}

impl Default for Audio {
    fn default() -> Self {
        Self { volume: 1.0, muted: false }
    }
}

impl Audio {
    /// Moving the slider up is asking to hear it, so it unmutes.
    fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.volume > 0.0 {
            self.muted = false;
        }
    }

    fn toggle_mute(&mut self) {
        if self.silent() {
            self.muted = false;
            if self.volume == 0.0 {
                self.volume = UNMUTE_VOLUME;
            }
        } else {
            self.muted = true;
        }
    }

    fn silent(&self) -> bool {
        self.muted || self.volume == 0.0
    }

    fn apply(&self, video: &mut Video) {
        video.set_volume(self.volume);
        video.set_muted(self.muted);
    }
}

const DOWNLOAD_BUTTON_WIDTH: f32 = 52.0;
/// What unmuting goes back to when the slider was all the way down.
const UNMUTE_VOLUME: f64 = 0.5;

/// A version of the video that can be picked.
#[derive(Debug, Clone, PartialEq)]
pub struct Quality {
    label: String,
    url: String,
}

impl std::fmt::Display for Quality {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn short_side((width, height): (u64, u64)) -> u64 {
    width.min(height)
}

/// What can be picked for a post with these sources, given the sizes its dynamic source
/// offers: the full video, then anything smaller. A scaled copy of the same size would only
/// look worse.
fn qualities(sources: &[VideoSource], resolutions: &[(u64, u64)]) -> Vec<Quality> {
    let Some(original) = sources.first() else { return Vec::new() };
    let label = original.dimensions.map_or("Original".to_string(), |d| format!("{}p (original)", short_side(d)));
    let mut out = vec![Quality { label, url: original.url.clone() }];
    if let Some(dynamic) = sources.iter().find(|s| s.is_dynamic()) {
        let limit = original.dimensions.map_or(u64::MAX, short_side);
        out.extend(resolutions.iter().filter(|size| short_side(**size) < limit).map(|&(width, height)| Quality {
            label: format!("{}p", short_side((width, height))),
            url: dynamic.at_dimensions(width, height),
        }));
    }
    out
}

/// What the download button shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DownloadButton {
    /// This video can't be downloaded, or is already playing from a download.
    Hidden,
    Ready,
    /// How far along it is, from 0 to 1, if known.
    Running(Option<f32>),
    Done,
}

/// A video opened in the background, on its way to the player. Only taken once.
#[derive(Clone)]
pub struct Opened(Arc<Mutex<Option<Video>>>);

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Opened")
    }
}

pub struct Player {
    video: Video,
    /// Seconds. Follows playback, except while the user drags the slider.
    position: f64,
    dragging: bool,
    ended: bool,
    error: Option<String>,
    audio: Audio,
    /// Empty until the host says what it offers, and for downloads.
    qualities: Vec<Quality>,
    quality: Option<Quality>,
    /// Being opened. The current one keeps playing until it's ready.
    switching: Option<Quality>,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player").field("position", &self.position).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    TogglePlay,
    Seek(f64),
    SeekRelease,
    NewFrame,
    Ended,
    Error(String),
    ToggleMute,
    SetVolume(f64),
    PickQuality(Quality),
    QualityOpened(Quality, Result<Opened, String>),
    /// Handled by the page: starts, stops or shows this video's download.
    Download,
    /// Handled by the page, as it changes the whole window.
    ToggleFullscreen,
}

impl Player {
    /// Starts playing a video from a feed. Feeds are untrusted, so only web addresses are
    /// played, never local files. Fails if GStreamer can't open it.
    // TODO: open off the UI thread; GStreamer can take a moment to start a network stream.
    pub fn new(url: &str, audio: Audio) -> Result<Self, String> {
        if !is_web_url(url) {
            return Err(format!("This video's address isn't a web address ({url})"));
        }
        let url = url::Url::parse(url).map_err(|e| format!("The video's address is invalid ({e})"))?;
        Self::open(&url, audio)
    }

    /// Starts playing a downloaded file.
    pub fn local(path: &Path, audio: Audio) -> Result<Self, String> {
        let url = url::Url::from_file_path(path).map_err(|()| format!("Can't play {}", path.display()))?;
        Self::open(&url, audio)
    }

    fn open(url: &url::Url, audio: Audio) -> Result<Self, String> {
        let mut video = Video::new(url).map_err(|e| format!("This video can't be played here ({e})"))?;
        audio.apply(&mut video);
        Ok(Self { video, position: 0.0, dragging: false, ended: false, error: None, audio, qualities: Vec::new(), quality: None, switching: None })
    }

    pub fn audio(&self) -> Audio {
        self.audio
    }

    /// Fills the quality picker. `resolutions` is what the post's host says it offers.
    pub fn set_qualities(&mut self, sources: &[VideoSource], resolutions: &[(u64, u64)]) {
        self.qualities = qualities(sources, resolutions);
        self.quality = self.qualities.first().cloned();
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::TogglePlay => {
                if self.ended {
                    self.ended = false;
                    self.position = 0.0;
                    if let Err(e) = self.video.seek(Duration::ZERO, false) {
                        self.error = Some(format!("Could not restart: {e}"));
                    }
                    self.video.set_paused(false);
                } else {
                    self.video.set_paused(!self.video.paused());
                }
            }
            Message::Seek(position) => {
                self.dragging = true;
                self.position = position;
            }
            Message::SeekRelease => {
                self.dragging = false;
                self.ended = false;
                if let Err(e) = self.video.seek(Duration::from_secs_f64(self.position), false) {
                    self.error = Some(format!("Could not seek: {e}"));
                }
            }
            Message::NewFrame => {
                if !self.dragging {
                    self.position = self.video.position().as_secs_f64();
                }
            }
            Message::Ended => {
                self.ended = true;
                self.position = self.video.duration().as_secs_f64();
            }
            Message::Error(e) => self.error = Some(e),
            Message::ToggleMute => {
                self.audio.toggle_mute();
                self.audio.apply(&mut self.video);
            }
            Message::SetVolume(volume) => {
                self.audio.set_volume(volume);
                self.audio.apply(&mut self.video);
            }
            Message::PickQuality(quality) => {
                if self.quality.as_ref() == Some(&quality) {
                    self.switching = None;
                    return Task::none();
                }
                self.switching = Some(quality.clone());
                return open_in_background(quality);
            }
            Message::QualityOpened(quality, result) => {
                // The user may have picked something else by now, or gone to another video.
                if self.switching.as_ref() != Some(&quality) {
                    return Task::none();
                }
                self.switching = None;
                let opened = result.and_then(|opened| {
                    opened.0.lock().ok().and_then(|mut video| video.take()).ok_or_else(|| "it was already used".to_string())
                });
                match opened {
                    Ok(video) => self.switch_to(video, quality),
                    Err(e) => self.error = Some(format!("Could not switch to {quality}: {e}")),
                }
            }
            // The page handles these before they get here.
            Message::Download | Message::ToggleFullscreen => {}
        }
        Task::none()
    }

    /// Carries on from the same place, in the same state, in `video`.
    fn switch_to(&mut self, mut video: Video, quality: Quality) {
        let paused = self.video.paused() || self.ended;
        self.audio.apply(&mut video);
        if let Err(e) = video.seek(Duration::from_secs_f64(self.position), true) {
            self.error = Some(format!("Could not switch to {quality}: {e}"));
            return;
        }
        video.set_paused(paused);
        self.video = video;
        self.ended = false;
        self.error = None;
        self.quality = Some(quality);
    }

    pub fn view(&self, download: DownloadButton, fullscreen: bool) -> Element<'_, Message> {
        let picture = VideoPlayer::new(&self.video)
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Contain)
            .on_new_frame(Message::NewFrame)
            .on_end_of_stream(Message::Ended)
            .on_error(|e| Message::Error(e.to_string()));
        let picture = mouse_area(container(picture).width(Fill).height(Fill).style(container::dark))
            .on_press(Message::TogglePlay)
            .interaction(mouse::Interaction::Pointer);

        // Fullscreen, the picture reaches the screen's edges, but the controls shouldn't.
        let side = if fullscreen { 12 } else { 0 };
        let mut player = column![picture, container(self.controls(download, fullscreen)).padding([0, side])];
        if let Some(e) = &self.error {
            player = player.push(ui::notice(icon::alert(), e.as_str()));
        }
        player.spacing(6).into()
    }

    fn controls(&self, download: DownloadButton, fullscreen: bool) -> Element<'_, Message> {
        let play_icon = if self.ended {
            icon::replay()
        } else if self.video.paused() {
            icon::play()
        } else {
            icon::pause()
        };
        let mute_icon = if self.audio.silent() { icon::muted() } else { icon::volume() };
        let duration = self.video.duration().as_secs_f64();

        let mut controls = row![
            button(ui::glyph(play_icon).size(20)).width(Fixed(44.0)).on_press(Message::TogglePlay),
            text(ui::clock(self.position)).font(iced::Font::MONOSPACE).size(13),
            slider(0.0..=duration.max(0.1), self.position.min(duration), Message::Seek)
                .step(0.1)
                .on_release(Message::SeekRelease),
            text(ui::clock(duration)).font(iced::Font::MONOSPACE).size(13),
            button(ui::glyph(mute_icon)).style(button::text).on_press(Message::ToggleMute),
            slider(0.0..=1.0, if self.audio.muted { 0.0 } else { self.audio.volume }, Message::SetVolume)
                .step(0.01)
                .width(Fixed(90.0)),
        ]
        .spacing(10)
        .height(Fixed(48.0))
        .align_y(Center);

        if self.qualities.len() > 1 {
            let shown = self.switching.as_ref().or(self.quality.as_ref()).cloned();
            controls = controls.push(pick_list(self.qualities.as_slice(), shown, Message::PickQuality).text_size(13).padding([6, 8]));
        }
        if let Some(button) = download_button(download) {
            controls = controls.push(button);
        }
        controls.push(fullscreen_button(fullscreen)).into()
    }
}

fn download_button<'a>(download: DownloadButton) -> Option<Element<'a, Message>> {
    let (face, hint): (Element<'a, Message>, _) = match download {
        DownloadButton::Hidden => return None,
        DownloadButton::Ready => (ui::glyph(icon::download()).into(), "Download"),
        DownloadButton::Running(Some(done)) => (text(format!("{:.0}%", done * 100.0)).size(13).font(iced::Font::MONOSPACE).into(), "Downloading: click to cancel"),
        DownloadButton::Running(None) => (ui::glyph(icon::x()).into(), "Downloading: click to cancel"),
        DownloadButton::Done => (ui::glyph(icon::check()).color(ui::GREEN).into(), "Downloaded: click to see your downloads"),
    };
    // A fixed width, so the controls beside it don't shift as the percentage grows.
    let press = button(container(face).center_x(Fill)).width(Fixed(DOWNLOAD_BUTTON_WIDTH)).style(button::text).on_press(Message::Download);
    let hint = container(text(hint).size(13)).padding(6).style(container::rounded_box);
    Some(tooltip(press, hint, tooltip::Position::Top).into())
}

fn fullscreen_button<'a>(fullscreen: bool) -> Element<'a, Message> {
    let (glyph, hint) = if fullscreen { (icon::minimize(), "Exit fullscreen (Esc)") } else { (icon::maximize(), "Fullscreen") };
    let press = button(ui::glyph(glyph)).style(button::text).on_press(Message::ToggleFullscreen);
    let hint = container(text(hint).size(13)).padding(6).style(container::rounded_box);
    tooltip(press, hint, tooltip::Position::Top).into()
}

/// Opens a video off the UI thread, as this waits for the host: a scaled version may need
/// encoding first. It stays silent and paused until [`Player::switch_to`] takes over.
fn open_in_background(quality: Quality) -> Task<Message> {
    let url = quality.url.clone();
    Task::perform(
        ui::blocking(move || {
            if !is_web_url(&url) {
                return Err("it isn't a web address".to_string());
            }
            let url = url::Url::parse(&url).map_err(|e| e.to_string())?;
            let mut video = Video::new(&url).map_err(|e| e.to_string())?;
            video.set_muted(true);
            video.set_paused(true);
            Ok(Opened(Arc::new(Mutex::new(Some(video)))))
        }),
        move |result| Message::QualityOpened(quality.clone(), result),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use srv_core::protocol::HLS_MIME;

    fn sources(dimensions: Option<(u64, u64)>) -> Vec<VideoSource> {
        vec![
            VideoSource { url: "https://x/stream/1?access=t".into(), dimensions, mime: "video/mp4".into() },
            VideoSource { url: "https://x/stream/1/hls?access=t".into(), dimensions: None, mime: HLS_MIME.into() },
        ]
    }

    fn labels(qualities: &[Quality]) -> Vec<String> {
        qualities.iter().map(ToString::to_string).collect()
    }

    const LADDER: [(u64, u64); 3] = [(1920, 1080), (1280, 720), (854, 480)];

    #[test]
    fn offers_the_original_and_anything_smaller() {
        let picks = qualities(&sources(Some((1920, 1080))), &LADDER);
        assert_eq!(labels(&picks), ["1080p (original)", "720p", "480p"]);
        assert_eq!(picks[0].url, "https://x/stream/1?access=t");
        assert_eq!(picks[1].url, "https://x/stream/1/hls?access=t&d=1280x720");
    }

    #[test]
    fn a_larger_original_keeps_every_size() {
        assert_eq!(labels(&qualities(&sources(Some((3840, 2160))), &LADDER)), ["2160p (original)", "1080p", "720p", "480p"]);
    }

    #[test]
    fn portrait_videos_go_by_their_short_side() {
        let picks = qualities(&sources(Some((720, 1280))), &[(720, 1280), (480, 854)]);
        assert_eq!(labels(&picks), ["720p (original)", "480p"]);
        assert_eq!(picks[1].url, "https://x/stream/1/hls?access=t&d=480x854");
    }

    #[test]
    fn without_scaling_theres_only_the_original() {
        let just_one = &sources(Some((1280, 720)))[..1];
        assert_eq!(labels(&qualities(just_one, &LADDER)), ["720p (original)"]);
        assert_eq!(labels(&qualities(&sources(None), &[])), ["Original"]);
        assert!(qualities(&[], &LADDER).is_empty());
    }

    #[test]
    fn the_volume_slider_and_mute_work_together() {
        let mut audio = Audio::default();
        audio.toggle_mute();
        assert!(audio.silent());
        audio.toggle_mute();
        assert_eq!(audio, Audio { volume: 1.0, muted: false });

        audio.toggle_mute();
        audio.set_volume(0.4);
        assert_eq!(audio, Audio { volume: 0.4, muted: false }, "raising it unmutes");

        audio.set_volume(0.0);
        assert!(audio.silent());
        audio.toggle_mute();
        assert_eq!(audio, Audio { volume: UNMUTE_VOLUME, muted: false }, "unmuting from nothing is audible");

        audio.set_volume(7.0);
        assert_eq!(audio.volume, 1.0);
    }
}
