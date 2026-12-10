//! The Videos page: the selected feed's videos, with editing and deleting.
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, container, row, scrollable, text, text_input},
};
use srv_core::{api::videos::VideoInfo, host::video::VideoStatus};

use super::{
    Ctx, Page,
    links::{self, LinkList},
};
use crate::{icon, ui};

#[derive(Debug, Default)]
pub struct State {
    feed: Option<String>,
    videos: Vec<VideoInfo>,
    loading: bool,
    editing: Option<Edit>,
    confirm_delete: Option<String>,
    notice: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
struct Edit {
    id: String,
    title: String,
    description: String,
    tags: String,
    related: LinkList,
}

#[derive(Debug, Clone)]
pub enum Message {
    Reload,
    Loaded(String, Result<Vec<VideoInfo>, String>),
    Edit(String),
    EditTitle(String),
    EditDescription(String),
    EditTags(String),
    EditRelated(links::Message),
    SaveEdit,
    CancelEdit,
    Saved(Result<Box<VideoInfo>, String>),
    Delete(String),
    ConfirmDelete(bool),
    Deleted(String, Result<(), String>),
    CopyLink(String),
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Videos(msg)
}

pub fn split_tags(tags: &str) -> Vec<String> {
    tags.split(',').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect()
}

impl State {
    /// Loads the selected feed's videos.
    pub fn load(&mut self, ctx: &Ctx) -> Task<super::Message> {
        let (Some(client), Some(feed)) = (ctx.client.cloned(), ctx.feed.map(|f| f.slug.clone())) else {
            self.videos.clear();
            self.feed = None;
            return Task::none();
        };
        if self.feed.as_deref() != Some(feed.as_str()) {
            self.videos.clear();
            self.editing = None;
            self.confirm_delete = None;
            self.notice = None;
        }
        self.feed = Some(feed.clone());
        self.loading = true;
        Task::perform(
            async move {
                let result = client.list_videos(&feed).await.map_err(|e| e.to_string());
                (feed, result)
            },
            |(feed, r)| wrap(Message::Loaded(feed, r)),
        )
    }

    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> Task<super::Message> {
        match msg {
            Message::Reload => return self.load(ctx),
            Message::Loaded(feed, result) => {
                // Ignore a slow response for a feed that's no longer selected.
                if self.feed.as_deref() == Some(feed.as_str()) {
                    self.loading = false;
                    match result {
                        Ok(videos) => self.videos = videos,
                        Err(e) => self.notice = Some(Err(e)),
                    }
                }
            }
            Message::Edit(id) => {
                if let Some(v) = self.videos.iter().find(|v| v.id == id) {
                    self.editing = Some(Edit {
                        id,
                        title: v.meta.title.clone(),
                        description: v.meta.description.clone().unwrap_or_default(),
                        tags: v.meta.tags.join(", "),
                        related: LinkList::new(v.meta.related.clone()),
                    });
                }
            }
            Message::EditTitle(v) => {
                if let Some(e) = &mut self.editing {
                    e.title = v;
                }
            }
            Message::EditDescription(v) => {
                if let Some(e) = &mut self.editing {
                    e.description = v;
                }
            }
            Message::EditTags(v) => {
                if let Some(e) = &mut self.editing {
                    e.tags = v;
                }
            }
            Message::EditRelated(msg) => {
                if let Some(e) = &mut self.editing {
                    return e.related.update(msg, links::Kind::Videos).map(|m| wrap(Message::EditRelated(m)));
                }
            }
            Message::CancelEdit => self.editing = None,
            Message::SaveEdit => {
                let (Some(client), Some(edit)) = (ctx.client.cloned(), self.editing.clone()) else { return Task::none() };
                let Some(video) = self.videos.iter().find(|v| v.id == edit.id) else { return Task::none() };
                let mut meta = video.meta.clone();
                meta.title = edit.title.trim().to_string();
                meta.description = Some(edit.description.trim().to_string()).filter(|d| !d.is_empty());
                meta.tags = split_tags(&edit.tags);
                meta.related = edit.related.links.clone();
                return Task::perform(
                    async move { client.update_video(&edit.id, &meta).await.map(Box::new).map_err(|e| e.to_string()) },
                    |r| wrap(Message::Saved(r)),
                );
            }
            Message::Saved(Ok(video)) => {
                self.editing = None;
                if let Some(slot) = self.videos.iter_mut().find(|v| v.id == video.id) {
                    *slot = *video;
                }
                self.notice = Some(Ok("Saved".into()));
            }
            Message::Saved(Err(e)) => self.notice = Some(Err(e)),
            Message::Delete(id) => self.confirm_delete = Some(id),
            Message::ConfirmDelete(false) => self.confirm_delete = None,
            Message::ConfirmDelete(true) => {
                let (Some(client), Some(id)) = (ctx.client.cloned(), self.confirm_delete.take()) else { return Task::none() };
                return Task::perform(
                    async move {
                        let result = client.delete_video(&id).await.map_err(|e| e.to_string());
                        (id, result)
                    },
                    |(id, r)| wrap(Message::Deleted(id, r)),
                );
            }
            Message::Deleted(id, Ok(())) => {
                self.videos.retain(|v| v.id != id);
                self.notice = Some(Ok("Deleted".into()));
            }
            Message::Deleted(_, Err(e)) => self.notice = Some(Err(e)),
            Message::CopyLink(link) => {
                self.notice = Some(Ok("srv link copied: use it as a related video, or paste it in watch mode".into()));
                return iced::clipboard::write(link);
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let title = ctx.feed.map_or("Videos", |f| f.fields.title.as_str());
        let header = row![
            ui::heading(title).width(Fill),
            ui::icon_button(icon::rotate_cw(), "Refresh", Some(wrap(Message::Reload))),
            ui::icon_button(icon::upload(), "New video", Some(super::Message::Navigate(Page::Upload))).style(button::primary),
        ]
        .spacing(8)
        .align_y(Center);

        let mut page = column![header].spacing(ui::SPACING);
        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }
        if self.videos.is_empty() {
            let message = if self.loading { "Loading…" } else { "No videos in this feed yet" };
            return page
                .push(ui::empty_state(icon::film(), message, Some(("Post a video", super::Message::Navigate(Page::Upload)))))
                .into();
        }

        let feed_url = match (ctx.client, ctx.feed) {
            (Some(client), Some(feed)) => client.public_feed_url(&feed.slug),
            _ => String::new(),
        };
        let rows = self.videos.iter().map(|video| match &self.editing {
            Some(edit) if edit.id == video.id => self.edit_view(edit),
            _ => self.row_view(video, &feed_url),
        });
        page.push(scrollable(column(rows).spacing(8))).into()
    }

    fn row_view<'a>(&'a self, video: &'a VideoInfo, feed_url: &str) -> Element<'a, super::Message> {
        let views = if video.views == 1 { "1 view".to_string() } else { format!("{} views", video.views) };
        let mut info = vec![ui::human_size(video.size), ui::date(video.created_at), views];
        match video.status {
            VideoStatus::Pending | VideoStatus::Processing => info.insert(0, "Converting, not visible yet".to_string()),
            VideoStatus::Failed => info.insert(
                0,
                format!("Conversion failed: {}", video.status_error.as_deref().unwrap_or("unknown error")),
            ),
            VideoStatus::Ready => {}
        }
        if !video.meta.tags.is_empty() {
            info.push(video.meta.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "));
        }
        // The video's srv link: how other videos (and viewers) refer to it.
        let link = srv_core::feed::VideoRef::new(feed_url, &video.id).to_string();
        let mut content: Element<'a, super::Message> = row![
            ui::glyph(if video.has_thumbnail { icon::image() } else { icon::film() }).size(22).color(ui::GRAY),
            column![text(&video.meta.title).size(16), ui::subtle(info.join("  ·  "))].width(Fill).spacing(2),
            iced::widget::tooltip(
                button(ui::glyph(icon::link())).style(button::text).on_press(wrap(Message::CopyLink(link))),
                container(text("Copy srv link").size(13)).padding(6).style(container::rounded_box),
                iced::widget::tooltip::Position::Bottom,
            ),
            button(ui::glyph(icon::pencil())).style(button::text).on_press(wrap(Message::Edit(video.id.clone()))),
            button(ui::glyph(icon::trash())).style(button::text).on_press(wrap(Message::Delete(video.id.clone()))),
        ]
        .spacing(10)
        .align_y(Center)
        .into();

        if self.confirm_delete.as_deref() == Some(video.id.as_str()) {
            content = column![
                content,
                row![
                    ui::subtle("Delete this video for good?").width(Fill),
                    button(text("Delete")).style(button::danger).on_press(wrap(Message::ConfirmDelete(true))),
                    button(text("Keep it")).style(button::secondary).on_press(wrap(Message::ConfirmDelete(false))),
                ]
                .spacing(8)
                .align_y(Center),
            ]
            .spacing(8)
            .into();
        }
        container(content).padding(10).width(Fill).style(container::rounded_box).into()
    }

    fn edit_view<'a>(&'a self, edit: &'a Edit) -> Element<'a, super::Message> {
        container(
            column![
                ui::field("Title", text_input("", &edit.title).on_input(|v| wrap(Message::EditTitle(v)))),
                ui::field("Description", text_input("", &edit.description).on_input(|v| wrap(Message::EditDescription(v)))),
                ui::field("Tags (comma-separated)", text_input("", &edit.tags).on_input(|v| wrap(Message::EditTags(v)))),
                ui::field("Related videos", edit.related.view(links::Kind::Videos).map(|m| wrap(Message::EditRelated(m)))),
                row![
                    button(text("Save")).on_press_maybe((!edit.title.trim().is_empty()).then_some(wrap(Message::SaveEdit))),
                    button(text("Cancel")).style(button::secondary).on_press(wrap(Message::CancelEdit)),
                ]
                .spacing(8),
            ]
            .spacing(8),
        )
        .padding(10)
        .width(Fill)
        .style(container::rounded_box)
        .into()
    }
}
