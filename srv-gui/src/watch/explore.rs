//! The sidebar's "Explore": feeds the feeds you follow recommend, then what those recommend,
//! page by page (see `srv_core::watch::recommend::Explorer`).
use iced::{
    Element,
    Length::Fill,
    Task,
    futures::lock::Mutex,
    widget::{button, column, text},
};
use srv_core::watch::recommend::{ExploreFeed, Explorer};
use std::sync::Arc;

use super::Message as WatchMessage;
use crate::ui;

/// Feeds per "Load more".
const PAGE: usize = 8;

#[derive(Debug)]
pub struct State {
    id: u64,
    explorer: Arc<Mutex<Explorer>>,
    pub items: Vec<ExploreFeed>,
    loading: bool,
    done: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded { id: u64, page: Vec<ExploreFeed>, done: bool },
    LoadMore,
}

impl State {
    pub fn new(followed: Vec<String>, id: u64) -> (Self, Task<Message>) {
        let mut state =
            Self { id, explorer: Arc::new(Mutex::new(Explorer::new(followed))), items: Vec::new(), loading: false, done: false };
        let task = state.load();
        (state, task)
    }

    fn load(&mut self) -> Task<Message> {
        if self.loading || self.done {
            return Task::none();
        }
        self.loading = true;
        let (id, explorer) = (self.id, self.explorer.clone());
        Task::perform(
            async move {
                let mut e = explorer.lock().await;
                let page = e.next_page(PAGE).await;
                (page, e.is_done())
            },
            move |(page, done)| Message::Loaded { id, page, done },
        )
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Loaded { id, page, done } if id == self.id => {
                self.loading = false;
                self.done = done || page.is_empty();
                self.items.extend(page);
            }
            Message::Loaded { .. } => {}
            Message::LoadMore => return self.load(),
        }
        Task::none()
    }

    /// The list, for under the section header.
    pub fn view<'a>(&'a self, selected: Option<&str>) -> Element<'a, WatchMessage> {
        let mut list = column![].spacing(6);
        for (i, item) in self.items.iter().enumerate() {
            let reason = match (item.distance, item.recommended_by) {
                (2, 1) => "Recommended by a feed you follow".to_string(),
                (2, n) => format!("Recommended by {n} feeds you follow"),
                _ => "Recommended by feeds in Explore".to_string(),
            };
            let active = selected == Some(item.url.as_str());
            list = list.push(
                button(column![text(ui::truncate(&item.feed.title, 32)), ui::subtle(reason)].spacing(2))
                    .width(Fill)
                    .style(if active { button::primary } else { button::text })
                    .on_press(WatchMessage::OpenExplored(i)),
            );
        }
        list = list.push(if self.loading {
            Element::from(ui::subtle("Looking for feeds…"))
        } else if self.done {
            ui::subtle(if self.items.is_empty() {
                "Feeds that the ones you follow recommend show up here."
            } else {
                "That's everything for now"
            })
            .into()
        } else {
            button(text("Load more").size(14))
                .style(button::secondary)
                .on_press(WatchMessage::Explore(Message::LoadMore))
                .into()
        });
        list.into()
    }
}
