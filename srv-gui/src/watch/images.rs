//! Images feeds link to (video thumbnails, feed pictures), downloaded once per session.
use iced::{Task, widget::image::Handle};
use srv_core::watch::fetch::fetch_image;
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct Images {
    entries: HashMap<String, Entry>,
}

#[derive(Debug)]
enum Entry {
    Loading,
    Ready(Handle),
    /// Missing, too large, or not an image: shown as a placeholder, not retried.
    Failed,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(String, Option<Handle>),
}

impl Images {
    /// Starts downloading any of `urls` not already loaded or loading.
    pub fn request(&mut self, urls: impl IntoIterator<Item = String>) -> Task<Message> {
        let mut tasks = Vec::new();
        for url in urls {
            if self.entries.contains_key(&url) {
                continue;
            }
            self.entries.insert(url.clone(), Entry::Loading);
            tasks.push(Task::perform(
                async move {
                    let handle = fetch_image(&url).await.ok().map(Handle::from_bytes);
                    (url, handle)
                },
                |(url, handle)| Message::Loaded(url, handle),
            ));
        }
        Task::batch(tasks)
    }

    pub fn update(&mut self, msg: Message) {
        let Message::Loaded(url, handle) = msg;
        self.entries.insert(url, handle.map_or(Entry::Failed, Entry::Ready));
    }

    pub fn get(&self, url: &str) -> Option<&Handle> {
        match self.entries.get(url) {
            Some(Entry::Ready(handle)) => Some(handle),
            _ => None,
        }
    }
}
