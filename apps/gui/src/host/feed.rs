//! The Feed page: create a feed, or edit/delete the one selected in the sidebar.
use iced::{
    Alignment::Center,
    ContentFit, Element,
    Length::{Fill, Fixed},
    Task,
    widget::{button, column, image, row, scrollable, text, text_input},
};
use srv_core::api::feeds::{FeedFields, FeedInfo};
use std::path::PathBuf;

use super::{
    Ctx, check_image,
    links::{self, LinkList},
    pick_image,
};
use crate::{icon, ui};

#[derive(Debug, Default)]
pub struct State {
    /// `None` while creating a new feed.
    editing: Option<String>,
    slug: String,
    /// Whether the slug was typed, rather than suggested from the title.
    slug_edited: bool,
    title: String,
    link: String,
    description: String,
    /// An image URL, used when there's no uploaded image.
    image: String,
    /// A local image picked to upload on save.
    image_file: Option<PathBuf>,
    /// Whether the host has an uploaded image for this feed...
    has_uploaded: bool,
    /// ...and whether to delete it on save.
    remove_uploaded: bool,
    related: LinkList,
    busy: bool,
    confirm_delete: bool,
    notice: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Slug(String),
    Title(String),
    Link(String),
    Description(String),
    Image(String),
    PickImage,
    ImagePicked(Option<PathBuf>),
    ClearImage,
    Submit,
    /// `feed` is set if the feed itself was saved, even if the image step then failed.
    Saved { feed: Option<FeedInfo>, error: Option<String> },
    Delete,
    ConfirmDelete(bool),
    Deleted(Result<(), String>),
    CopyUrl(String),
    Related(links::Message),
}

fn wrap(msg: Message) -> super::Message {
    super::Message::Feed(msg)
}

/// A URL-safe slug suggestion: "My Cat Videos!" → "my-cat-videos".
fn suggest_slug(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').chars().take(64).collect()
}

impl State {
    pub fn is_creating(&self) -> bool {
        self.editing.is_none()
    }

    pub fn start_create(&mut self) {
        *self = Self::default();
    }

    pub fn edit(&mut self, feed: &FeedInfo) {
        if self.editing.as_deref() == Some(feed.slug.as_str()) && self.busy {
            return;
        }
        let FeedFields { title, link, description, image, related } = feed.fields.clone();
        *self = Self {
            editing: Some(feed.slug.clone()),
            slug: feed.slug.clone(),
            title,
            link,
            description,
            image: image.unwrap_or_default(),
            has_uploaded: feed.has_image_file,
            related: LinkList::new(related),
            ..Self::default()
        };
    }

    fn fields(&self) -> FeedFields {
        FeedFields {
            title: self.title.trim().to_string(),
            link: self.link.trim().to_string(),
            description: self.description.trim().to_string(),
            image: Some(self.image.trim().to_string()).filter(|s| !s.is_empty()),
            related: self.related.links.clone(),
        }
    }

    pub fn update(&mut self, msg: Message, ctx: &Ctx) -> Task<super::Message> {
        match msg {
            Message::Slug(v) => {
                self.slug = v;
                self.slug_edited = true;
            }
            Message::Title(v) => {
                if self.is_creating() && !self.slug_edited {
                    self.slug = suggest_slug(&v);
                }
                self.title = v;
            }
            Message::Link(v) => self.link = v,
            Message::Description(v) => self.description = v,
            Message::Image(v) => self.image = v,
            Message::PickImage => return Task::perform(pick_image("Choose the feed's image"), |p| wrap(Message::ImagePicked(p))),
            Message::ImagePicked(None) => {}
            Message::ImagePicked(Some(path)) => match check_image(&path, "feed image") {
                // One image at a time: a file replaces the URL.
                Ok(()) => {
                    self.image_file = Some(path);
                    self.image.clear();
                }
                Err(e) => self.notice = Some(Err(e)),
            },
            Message::ClearImage => {
                if self.image_file.take().is_none() && self.has_uploaded {
                    self.remove_uploaded = true;
                }
            }
            Message::Submit => {
                let Some(client) = ctx.client.cloned() else { return Task::none() };
                let (slug, fields, editing) = (self.slug.trim().to_string(), self.fields(), self.editing.is_some());
                let (image_file, remove_uploaded) = (self.image_file.clone(), self.remove_uploaded);
                self.busy = true;
                return Task::perform(
                    async move {
                        let saved = if editing { client.update_feed(&slug, fields).await } else { client.create_feed(&slug, fields).await };
                        let feed = match saved {
                            Ok(feed) => feed,
                            Err(e) => return (None, Some(e.to_string())),
                        };
                        let image = match (image_file, remove_uploaded) {
                            (Some(path), _) => client.set_feed_image(&slug, &path).await,
                            (None, true) => client.remove_feed_image(&slug).await,
                            (None, false) => return (Some(feed), None),
                        };
                        match image {
                            Ok(feed) => (Some(feed), None),
                            Err(e) => (Some(feed), Some(format!("Saved, but the image didn't update: {e}"))),
                        }
                    },
                    |(feed, error)| wrap(Message::Saved { feed, error }),
                );
            }
            Message::Saved { feed, error } => {
                self.busy = false;
                let created = self.is_creating();
                let reload = feed.as_ref().map(|feed| {
                    self.edit(feed);
                    Task::done(super::Message::ReloadFeeds(Some(feed.slug.clone())))
                });
                self.notice = Some(match error {
                    Some(e) => Err(e),
                    None => Ok(if created { "Feed created" } else { "Saved" }.into()),
                });
                return reload.unwrap_or_else(Task::none);
            }
            Message::Delete => self.confirm_delete = true,
            Message::ConfirmDelete(false) => self.confirm_delete = false,
            Message::ConfirmDelete(true) => {
                let (Some(client), Some(slug)) = (ctx.client.cloned(), self.editing.clone()) else { return Task::none() };
                self.busy = true;
                return Task::perform(
                    async move { client.delete_feed(&slug).await.map_err(|e| e.to_string()) },
                    |r| wrap(Message::Deleted(r)),
                );
            }
            Message::Deleted(Ok(())) => {
                self.start_create();
                return Task::done(super::Message::ReloadFeeds(None));
            }
            Message::Deleted(Err(e)) => {
                self.busy = false;
                self.confirm_delete = false;
                self.notice = Some(Err(e));
            }
            Message::CopyUrl(url) => {
                self.notice = Some(Ok("Feed URL copied".into()));
                return iced::clipboard::write(url);
            }
            Message::Related(msg) => return self.related.update(msg, links::Kind::Feeds).map(|m| wrap(Message::Related(m))),
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, ctx: Ctx<'a>) -> Element<'a, super::Message> {
        let creating = self.is_creating();
        let input = |placeholder, value: &'a str, msg: fn(String) -> Message| {
            text_input(placeholder, value).on_input(move |v| wrap(msg(v)))
        };

        let mut page = column![ui::heading(if creating { "New feed" } else { "Feed" })].spacing(ui::SPACING + 4).max_width(720);

        if let (false, Some(client)) = (creating, ctx.client) {
            let url = client.public_feed_url(&self.slug);
            page = page.push(ui::field(
                "Viewers follow",
                row![
                    text(url.clone()).font(iced::Font::MONOSPACE).width(Fill),
                    ui::icon_button(icon::copy(), "Copy", Some(wrap(Message::CopyUrl(url)))),
                ]
                .spacing(8)
                .align_y(Center),
            ));
        }

        page = page.push(ui::field("Title", input("My videos", &self.title, Message::Title)));
        if creating {
            page = page
                .push(ui::field("Slug (in the feed's URL; can't be changed later)", input("my-videos", &self.slug, Message::Slug)))
                .push(ui::subtle("Lowercase letters, digits and dashes."));
        }
        page = page
            .push(ui::field("Description", input("What's this feed about?", &self.description, Message::Description)))
            .push(ui::field("Website (optional)", input("https://…", &self.link, Message::Link)))
            .push(ui::field("Image (optional)", self.image_view()))
            .push(ui::field(
                "Related feeds (optional)",
                column![
                    ui::subtle("Other srv feeds you recommend. Viewers' suggestions follow these links."),
                    self.related.view(links::Kind::Feeds).map(|m| wrap(Message::Related(m))),
                ]
                .spacing(6),
            ));

        let can_submit = !self.busy && !self.title.trim().is_empty() && !self.slug.trim().is_empty();
        let mut actions = row![button(text(if creating { "Create feed" } else { "Save" })).on_press_maybe(can_submit.then_some(wrap(Message::Submit)))].spacing(8);
        if !creating {
            actions = actions.push(
                button(row![ui::glyph(icon::trash()), text("Delete feed")].spacing(8))
                    .style(button::danger)
                    .on_press_maybe((!self.busy).then_some(wrap(Message::Delete))),
            );
        }
        page = page.push(actions);

        if self.confirm_delete {
            page = page.push(
                column![
                    ui::notice(icon::alert(), format!("Delete \"{}\" and all of its videos? This can't be undone.", self.title)),
                    row![
                        button(text("Delete")).style(button::danger).on_press(wrap(Message::ConfirmDelete(true))),
                        button(text("Keep it")).style(button::secondary).on_press(wrap(Message::ConfirmDelete(false))),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            );
        }
        if let Some(notice) = &self.notice {
            page = page.push(match notice {
                Ok(m) => ui::notice(icon::check(), m.as_str()),
                Err(e) => ui::notice(icon::alert(), e.as_str()),
            });
        }
        scrollable(page).into()
    }
}

impl State {
    /// A URL box with a button to pick a local file instead; or the chosen/uploaded image.
    fn image_view(&self) -> Element<'_, super::Message> {
        let change = |label| ui::icon_button(icon::folder_open(), label, Some(wrap(Message::PickImage)));
        let remove = ui::icon_button(icon::x(), "Remove", Some(wrap(Message::ClearImage)));
        if let Some(path) = &self.image_file {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return row![
                image(image::Handle::from_path(path)).width(Fixed(72.0)).height(Fixed(72.0)).content_fit(ContentFit::Cover),
                column![text(name), ui::subtle("Uploads when you save")].width(Fill),
                change("Change…"),
                remove,
            ]
            .spacing(10)
            .align_y(Center)
            .into();
        }
        if self.has_uploaded && !self.remove_uploaded {
            return row![
                ui::glyph(icon::image()).size(22),
                text("Using an uploaded image").width(Fill),
                change("Replace…"),
                remove,
            ]
            .spacing(10)
            .align_y(Center)
            .into();
        }
        row![
            text_input("https://…", &self.image).on_input(|v| wrap(Message::Image(v))),
            change("Choose file…"),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::suggest_slug;

    #[test]
    fn slugs_from_titles() {
        assert_eq!(suggest_slug("My Cat Videos!"), "my-cat-videos");
        assert_eq!(suggest_slug("  --Hello,   World--  "), "hello-world");
        assert_eq!(suggest_slug("Ünïcode"), "n-code");
        assert_eq!(suggest_slug(""), "");
    }
}
