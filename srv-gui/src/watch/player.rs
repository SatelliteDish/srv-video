//! The video player: the picture plus a control bar (play/pause, a progress bar that follows
//! playback, times, mute).
use iced::{
    Alignment::Center,
    ContentFit, Element,
    Length::{Fill, Fixed},
    widget::{button, column, container, row, slider, text},
};
use iced_video_player::{Video, VideoPlayer};
use std::time::Duration;

use crate::{icon, ui};

pub struct Player {
    video: Video,
    /// Seconds. Follows playback, except while the user drags the slider.
    position: f64,
    dragging: bool,
    ended: bool,
    error: Option<String>,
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
}

impl Player {
    /// Starts playing `url`. Fails if it isn't a valid URL or GStreamer can't open it.
    // TODO: open off the UI thread; GStreamer can take a moment to start a network stream.
    pub fn new(url: &str) -> Result<Self, String> {
        let url = url::Url::parse(url).map_err(|e| format!("The video's address is invalid ({e})"))?;
        let video = Video::new(&url).map_err(|e| format!("This video can't be played here ({e})"))?;
        Ok(Self { video, position: 0.0, dragging: false, ended: false, error: None })
    }

    pub fn update(&mut self, msg: Message) {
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
            Message::ToggleMute => self.video.set_muted(!self.video.muted()),
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let picture = VideoPlayer::new(&self.video)
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Contain)
            .on_new_frame(Message::NewFrame)
            .on_end_of_stream(Message::Ended)
            .on_error(|e| Message::Error(e.to_string()));

        let mut player = column![container(picture).width(Fill).height(Fill).style(container::dark), self.controls()];
        if let Some(e) = &self.error {
            player = player.push(ui::notice(icon::alert(), e.as_str()));
        }
        player.spacing(6).into()
    }

    fn controls(&self) -> Element<'_, Message> {
        let play_icon = if self.ended {
            icon::replay()
        } else if self.video.paused() {
            icon::play()
        } else {
            icon::pause()
        };
        let mute_icon = if self.video.muted() { icon::muted() } else { icon::volume() };
        let duration = self.video.duration().as_secs_f64();

        row![
            button(ui::glyph(play_icon).size(20)).width(Fixed(44.0)).on_press(Message::TogglePlay),
            text(ui::clock(self.position)).font(iced::Font::MONOSPACE).size(13),
            slider(0.0..=duration.max(0.1), self.position.min(duration), Message::Seek)
                .step(0.1)
                .on_release(Message::SeekRelease),
            text(ui::clock(duration)).font(iced::Font::MONOSPACE).size(13),
            button(ui::glyph(mute_icon)).style(button::text).on_press(Message::ToggleMute),
        ]
        .spacing(10)
        .height(Fixed(48.0))
        .align_y(Center)
        .into()
    }
}
