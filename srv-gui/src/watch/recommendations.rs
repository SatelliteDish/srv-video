//! "Up next": the recommendations under a video's details (see
//! `srv_core::watch::recommend`). Pages load on demand, and the feeds the next page needs are
//! fetched in the background after each one.
use iced::{
    Alignment::Center,
    ContentFit, Element,
    Length::{Fill, Fixed},
    Task,
    futures::lock::Mutex,
    widget::{button, column, container, grid, image, row, text},
};
use srv_core::watch::recommend::{Recommendation, Recommender};
use std::sync::Arc;

use super::{Message as WatchMessage, images::Images};
use crate::{icon, ui};

/// Cards flow into as many columns as fit, at about this width.
const CARD_WIDTH: f32 = 330.0;
const THUMB_W: f32 = 128.0;
const THUMB_H: f32 = 72.0;

#[derive(Debug)]
pub struct State {
    /// Tells this video's responses apart from a previous one's.
    id: u64,
    recommender: Arc<Mutex<Recommender>>,
    pub items: Vec<Recommendation>,
    loading: bool,
    done: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded { id: u64, page: Vec<Recommendation>, done: bool },
    Preloaded,
    LoadMore,
}

impl State {
    /// Starts recommending for a video, loading the first page.
    pub fn new(recommender: Recommender, id: u64) -> (Self, Task<Message>) {
        let mut state = Self { id, recommender: Arc::new(Mutex::new(recommender)), items: Vec::new(), loading: false, done: false };
        let task = state.load();
        (state, task)
    }

    fn load(&mut self) -> Task<Message> {
        if self.loading || self.done {
            return Task::none();
        }
        self.loading = true;
        let (id, recommender) = (self.id, self.recommender.clone());
        Task::perform(
            async move {
                let mut r = recommender.lock().await;
                let page = r.next_page().await;
                (page, r.is_done())
            },
            move |(page, done)| Message::Loaded { id, page, done },
        )
    }

    /// Handles a message. Returns the new items' thumbnails, to start loading them.
    pub fn update(&mut self, msg: Message) -> (Task<Message>, Vec<String>) {
        match msg {
            Message::Loaded { id, page, done } if id == self.id => {
                self.loading = false;
                self.done = done || page.is_empty();
                let thumbnails = page.iter().filter_map(|r| r.post.meta.thumbnail.clone()).collect();
                self.items.extend(page);
                // Get the next page's feeds while this one's being looked at.
                let recommender = self.recommender.clone();
                let preload = if self.done {
                    Task::none()
                } else {
                    Task::perform(async move { recommender.lock().await.preload().await }, |()| Message::Preloaded)
                };
                (preload, thumbnails)
            }
            Message::Loaded { .. } | Message::Preloaded => (Task::none(), Vec::new()),
            Message::LoadMore => (self.load(), Vec::new()),
        }
    }

    /// The section: a header that collapses it, then the cards and "Load more".
    pub fn view<'a>(&'a self, images: &'a Images, open: bool) -> Element<'a, WatchMessage> {
        let glyph = if open { icon::chevron_down() } else { icon::chevron_right() };
        let mut label = row![ui::glyph(glyph), text("Up next").size(18)].spacing(8).align_y(Center);
        if !open && !self.items.is_empty() {
            label = label.push(ui::subtle(format!("{} videos", self.items.len())));
        }
        let header = button(label).style(button::text).padding([4, 0]).on_press(WatchMessage::ToggleRecommendations);
        if !open {
            return header.into();
        }

        let cards = self.items.iter().enumerate().map(|(i, r)| card(r, i, images));
        let footer: Element<'a, WatchMessage> = if self.loading {
            ui::subtle("Finding videos…").into()
        } else if self.done {
            ui::subtle(if self.items.is_empty() {
                "Nothing to suggest yet. Follow feeds, or ask creators to link related feeds and videos."
            } else {
                "That's everything for now"
            })
            .into()
        } else {
            button(text("Load more")).style(button::secondary).on_press(WatchMessage::Recommendations(Message::LoadMore)).into()
        };
        column![header, grid(cards).fluid(CARD_WIDTH).spacing(8).height(Fixed(THUMB_H + 8.0)), container(footer).center_x(Fill)]
            .spacing(ui::SPACING)
            .into()
    }
}

fn card<'a>(r: &'a Recommendation, index: usize, images: &'a Images) -> Element<'a, WatchMessage> {
    let thumbnail: Element<'a, WatchMessage> = match r.post.meta.thumbnail.as_deref().and_then(|url| images.get(url)) {
        Some(handle) => image(handle.clone()).width(Fixed(THUMB_W)).height(Fixed(THUMB_H)).content_fit(ContentFit::Cover).into(),
        None => container(ui::glyph(icon::film()).color(ui::GRAY)).center(Fixed(THUMB_H)).width(Fixed(THUMB_W)).style(container::rounded_box).into(),
    };
    let mut info = column![text(ui::truncate(&r.post.meta.title, 60)).size(14), ui::subtle(ui::truncate(&r.feed.title, 40))].spacing(2);
    if r.feed.access.members_only() {
        info = info.push(row![ui::glyph(icon::lock()).size(11).color(ui::AMBER), ui::subtle("Members only")].spacing(4).align_y(Center));
    }
    button(row![thumbnail, info.width(Fill)].spacing(8))
        .style(button::text)
        .padding(4)
        .on_press(WatchMessage::OpenRecommendation(index))
        .into()
}
