//! The New video page: pick a file, describe it, and publish it to the selected feed.
//!
//! The upload runs as an abortable task, so it keeps going while you use other pages or
//! modes, and Cancel (or closing the app) drops the request; the server then discards it.
use iced::{
    Alignment::Center,
    Element,
    Length::{Fill, Fixed},
    Task,
    futures::{SinkExt as _, StreamExt as _, channel::mpsc},
    task,
    widget::{button, column, container, image, progress_bar, row, scrollable, text, text_editor, text_input},
};
use srv_core::api::videos::{VideoInfo, VideoMetadata};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use super::{
    Ctx, Page, check_image,
    links::{self, LinkList},
    pick_file, pick_image,
    videos::split_tags,
};
use crate::{icon, ui};

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv"];

#[derive(Default)]
pub struct State {
    file: Option<PathBuf>,
    file_size: Option<u64>,
    title: String,
    description: text_editor::Content,
    tags: String,
    related: LinkList,
    references: Vec<(String, String)>,
    thumbnail: Option<PathBuf>,
    upload: Option<Upload>,
    notice: Option<Result<String, String>>,
}

struct Upload {
    feed_title: String,
    done: u64,
    total: u64,
    _handle: task::Handle,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadPage").field("file", &self.file).field("uploading", &self.upload.is_some()).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    PickFile,
    FilePicked(Option<PathBuf>),
    Title(String),
    Description(text_editor::Action),
    Tags(String),
    Related(links::Message),
    AddReference,
    ReferenceTitle(usize, String),
    ReferenceUrl(usize, String),
    RemoveReference(usize),
    PickThumbnail,
    ThumbnailPicked(Option<PathBuf>),
    ClearThumbnail,
    Publish,
    Progress(u64, u64),
    Finished(Result<Box<VideoInfo>, String>),
    Cancel,
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Upload(msg)
}

/// "my_cat-video.mp4" → "my cat video"
fn title_from(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().replace(['_', '-', '.'], " ").trim().to_string()).unwrap_or_default()
}

impl State {
    pub fn is_uploading(&self) -> bool {
        self.upload.is_some()
    }

    /// Dropping the handle aborts the task, which drops the request.
    pub fn cancel(&mut self) {
        self.upload = None;
    }

    fn metadata(&self) -> VideoMetadata {
        let mut references: HashMap<String, Vec<String>> = HashMap::new();
        for (title, url) in &self.references {
            if !url.trim().is_empty() {
                let title = if title.trim().is_empty() { "Links" } else { title.trim() };
                references.entry(title.to_string()).or_default().push(url.trim().to_string());
            }
        }
        let description = self.description.text();
        VideoMetadata {
            title: self.title.trim().to_string(),
            description: Some(description.trim().to_string()).filter(|d| !d.is_empty()),
            tags: split_tags(&self.tags),
            related: self.related.links.clone(),
            references,
            thumbnail: None,
        }
    }

    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> Task<super::Message> {
        match msg {
            Message::PickFile => {
                return Task::perform(pick_file("Choose a video", "Videos", VIDEO_EXTENSIONS), |p| wrap(Message::FilePicked(p)));
            }
            Message::FilePicked(Some(path)) => {
                if self.title.trim().is_empty() {
                    self.title = title_from(&path);
                }
                self.file_size = std::fs::metadata(&path).ok().map(|m| m.len());
                self.file = Some(path);
                self.notice = None;
            }
            Message::FilePicked(None) | Message::ThumbnailPicked(None) => {}
            Message::Title(v) => self.title = v,
            Message::Description(action) => self.description.perform(action),
            Message::Tags(v) => self.tags = v,
            Message::Related(msg) => return self.related.update(msg, links::Kind::Videos).map(|m| wrap(Message::Related(m))),
            Message::AddReference => self.references.push(Default::default()),
            Message::ReferenceTitle(i, v) => {
                if let Some(r) = self.references.get_mut(i) {
                    r.0 = v;
                }
            }
            Message::ReferenceUrl(i, v) => {
                if let Some(r) = self.references.get_mut(i) {
                    r.1 = v;
                }
            }
            Message::RemoveReference(i) => {
                if i < self.references.len() {
                    self.references.remove(i);
                }
            }
            Message::PickThumbnail => {
                return Task::perform(pick_image("Choose a thumbnail"), |p| wrap(Message::ThumbnailPicked(p)));
            }
            Message::ThumbnailPicked(Some(path)) => match check_image(&path, "thumbnail") {
                Ok(()) => self.thumbnail = Some(path),
                Err(e) => self.notice = Some(Err(e)),
            },
            Message::ClearThumbnail => self.thumbnail = None,
            Message::Publish => return self.publish(ctx),
            Message::Progress(done, total) => {
                if let Some(upload) = &mut self.upload {
                    upload.done = done;
                    upload.total = total;
                }
            }
            Message::Finished(result) => {
                let Some(upload) = self.upload.take() else { return Task::none() };
                match result {
                    Ok(video) => {
                        let title = video.meta.title.clone();
                        *self = Self::default();
                        self.notice = Some(Ok(format!("Published \"{title}\" to {}", upload.feed_title)));
                        return Task::done(super::Message::Videos(super::videos::Message::Reload));
                    }
                    Err(e) => self.notice = Some(Err(format!("Upload failed: {e}"))),
                }
            }
            Message::Cancel => {
                self.cancel();
                self.notice = Some(Ok("Upload cancelled".into()));
            }
        }
        Task::none()
    }

    fn publish(&mut self, ctx: &Ctx) -> Task<super::Message> {
        let (Some(client), Some(feed), Some(file)) = (ctx.client.cloned(), ctx.feed, self.file.clone()) else {
            return Task::none();
        };
        let (slug, meta, thumbnail) = (feed.slug.clone(), self.metadata(), self.thumbnail.clone());

        let stream = iced::stream::channel(16, async move |mut out: mpsc::Sender<Message>| {
            let (tx, mut rx) = mpsc::unbounded::<(u64, u64)>();
            // Report each 0.1% at most, so a large file doesn't flood the UI.
            let last = Arc::new(AtomicU64::new(u64::MAX));
            let upload = client.upload(&slug, &file, &meta, thumbnail.as_deref(), move |done, total| {
                let permille = done * 1000 / total.max(1);
                if last.swap(permille, Ordering::Relaxed) != permille {
                    let _ = tx.unbounded_send((done, total));
                }
            });
            let mut progress = out.clone();
            let forward = async move {
                while let Some((done, total)) = rx.next().await {
                    let _ = progress.send(Message::Progress(done, total)).await;
                }
            };
            let (result, ()) = iced::futures::join!(upload, forward);
            let _ = out.send(Message::Finished(result.map(Box::new).map_err(|e| e.to_string()))).await;
        });

        let (task, handle) = Task::run(stream, wrap).abortable();
        self.upload = Some(Upload {
            feed_title: feed.fields.title.clone(),
            done: 0,
            total: self.file_size.unwrap_or(0),
            _handle: handle.abort_on_drop(),
        });
        self.notice = None;
        task
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        if let Some(upload) = &self.upload {
            return self.progress_view(upload);
        }

        let feed_title = ctx.feed.map_or("—", |f| f.fields.title.as_str());
        let mut page = column![
            ui::heading("New video"),
            ui::notice(icon::rss(), format!("Posting to {feed_title} (change it in the sidebar)")),
        ]
        .spacing(ui::SPACING + 4)
        .max_width(760);

        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }

        let file = match &self.file {
            Some(path) => {
                let size = self.file_size.map(ui::human_size).unwrap_or_default();
                row![
                    ui::glyph(icon::film()),
                    column![text(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), ui::subtle(size)].width(Fill),
                    ui::icon_button(icon::folder_open(), "Change…", Some(wrap(Message::PickFile))),
                ]
                .spacing(10)
                .align_y(Center)
            }
            None => row![ui::icon_button(icon::folder_open(), "Choose a video file…", Some(wrap(Message::PickFile))).style(button::primary)],
        };
        page = page.push(container(file).padding(12).width(Fill).style(container::bordered_box));
        page = page.push(ui::subtle("MP4, MOV, WebM or MKV. Large files are streamed, not loaded into memory."));

        page = page
            .push(ui::field("Title", text_input("What's it called?", &self.title).on_input(|v| wrap(Message::Title(v)))))
            .push(ui::field(
                "Description",
                text_editor(&self.description).placeholder("Tell viewers about it").on_action(|a| wrap(Message::Description(a))).height(Fixed(120.0)),
            ))
            .push(ui::field("Tags (comma-separated)", text_input("cats, tutorial", &self.tags).on_input(|v| wrap(Message::Tags(v)))))
            .push(self.thumbnail_view())
            .push(self.references_view())
            .push(ui::field(
                "Related videos (optional)",
                column![
                    ui::subtle("srv videos you recommend with this one (\"Copy srv link\" on any video). They're suggested first."),
                    self.related.view(links::Kind::Videos).map(|m| wrap(Message::Related(m))),
                ]
                .spacing(6),
            ));

        let ready = self.file.is_some() && !self.title.trim().is_empty() && ctx.feed.is_some();
        page = page.push(ui::icon_button(icon::upload(), "Publish", ready.then_some(wrap(Message::Publish))).style(button::primary));
        scrollable(page).into()
    }

    fn progress_view<'a>(&'a self, upload: &'a Upload) -> Element<'a, super::Message> {
        let fraction = if upload.total == 0 { 0.0 } else { upload.done as f32 / upload.total as f32 };
        let status = if upload.done >= upload.total && upload.total > 0 {
            "Finishing up…".to_string()
        } else {
            format!("{} of {} ({:.0}%)", ui::human_size(upload.done), ui::human_size(upload.total), fraction * 100.0)
        };
        column![
            ui::heading("Uploading"),
            text(format!("\"{}\" to {}", self.title, upload.feed_title)),
            progress_bar(0.0..=1.0, fraction),
            ui::subtle(status),
            row![
                button(text("Cancel upload")).style(button::danger).on_press(wrap(Message::Cancel)),
                button(text("Keep browsing")).style(button::secondary).on_press(super::Message::Navigate(Page::Videos)),
            ]
            .spacing(8),
            ui::subtle("The upload continues on other pages and in watch mode."),
        ]
        .spacing(ui::SPACING + 4)
        .max_width(760)
        .into()
    }

    fn thumbnail_view(&self) -> Element<'_, super::Message> {
        let content: Element<'_, super::Message> = match &self.thumbnail {
            Some(path) => row![
                image(image::Handle::from_path(path)).width(Fixed(192.0)).height(Fixed(108.0)),
                column![
                    ui::icon_button(icon::image(), "Change…", Some(wrap(Message::PickThumbnail))),
                    ui::icon_button(icon::x(), "Remove", Some(wrap(Message::ClearThumbnail))),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .align_y(Center)
            .into(),
            None => ui::icon_button(icon::image(), "Choose a thumbnail…", Some(wrap(Message::PickThumbnail))).into(),
        };
        ui::field("Thumbnail (PNG, JPEG or WebP, up to 5 MiB)", content)
    }

    fn references_view(&self) -> Element<'_, super::Message> {
        let rows = self.references.iter().enumerate().map(|(i, (title, url))| {
            row![
                text_input("Sources", title).on_input(move |v| wrap(Message::ReferenceTitle(i, v))).width(Fixed(180.0)),
                text_input("https://…", url).on_input(move |v| wrap(Message::ReferenceUrl(i, v))),
                button(ui::glyph(icon::x())).style(button::text).on_press(wrap(Message::RemoveReference(i))),
            ]
            .spacing(8)
            .align_y(Center)
            .into()
        });
        ui::field(
            "References (sponsors, sources, credits)",
            column(rows).spacing(6).push(ui::icon_button(icon::plus(), "Add a link", Some(wrap(Message::AddReference)))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_from_file_names() {
        assert_eq!(title_from(Path::new("/x/my_cat-video.mp4")), "my cat video");
        assert_eq!(title_from(Path::new("clip.final.webm")), "clip final");
    }
}
