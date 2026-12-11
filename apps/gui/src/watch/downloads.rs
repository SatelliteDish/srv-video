//! Videos saved on this computer: the ones finished, and the ones still on their way.
//! Downloads carry on while you browse elsewhere.
use iced::{
    Alignment::Center,
    ContentFit, Element,
    Length::{Fill, Fixed},
    Task,
    futures::channel::mpsc,
    task,
    widget::{button, column, container, image, progress_bar, row, scrollable, text},
};
use srv_core::watch::{self, downloads::{self, Download, Request}};

use crate::{icon, ui};

const THUMBNAIL_WIDTH: f32 = 128.0;
const THUMBNAIL_HEIGHT: f32 = 72.0;
/// How much arrives between progress updates, so a fast connection doesn't flood the UI.
const PROGRESS_STEP: u64 = 1024 * 1024;

#[derive(Debug)]
struct Active {
    id: String,
    title: String,
    received: u64,
    total: Option<u64>,
    handle: task::Handle,
}

impl Active {
    fn fraction(&self) -> Option<f32> {
        self.total.filter(|total| *total > 0).map(|total| self.received as f32 / total as f32)
    }
}

#[derive(Debug, Default)]
pub struct State {
    finished: Vec<Download>,
    active: Vec<Active>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Progress { id: String, received: u64, total: Option<u64> },
    Finished { id: String, result: Result<Box<Download>, String> },
    Cancel(String),
    Remove(String),
    OpenFolder,
    /// Handled by the page: plays this download.
    Play(String),
}

impl State {
    /// Loads what's already downloaded, clearing anything cut off when the app last closed.
    pub fn load() -> Result<Self, String> {
        let _ = downloads::clear_unfinished();
        let finished = watch::open_db().and_then(|db| downloads::list(&db)).map_err(|e| e.to_string())?;
        Ok(Self { finished, active: Vec::new() })
    }

    pub fn get(&self, id: &str) -> Option<&Download> {
        self.finished.iter().find(|d| d.id == id)
    }

    pub fn is_finished(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.active.iter().any(|a| a.id == id)
    }

    /// How far along a running download is, if known.
    pub fn progress(&self, id: &str) -> Option<f32> {
        self.active.iter().find(|a| a.id == id).and_then(Active::fraction)
    }

    pub fn running(&self) -> usize {
        self.active.len()
    }

    pub fn start(&mut self, request: Request) -> Task<Message> {
        let id = downloads::id_for(&request.feed_url, &request.post);
        if self.is_running(&id) {
            return Task::none();
        }
        let title = request.post.meta.title.clone();
        let stream_id = id.clone();
        let stream = iced::stream::channel(16, async move |mut updates: mpsc::Sender<Message>| {
            let mut reported = 0;
            let progress_id = stream_id.clone();
            let progress = {
                let mut updates = updates.clone();
                move |received: u64, total: Option<u64>| {
                    if received == 0 || received - reported >= PROGRESS_STEP {
                        reported = received;
                        // Dropped if the UI is behind: there'll be another soon.
                        let _ = updates.try_send(Message::Progress { id: progress_id.clone(), received, total });
                    }
                }
            };
            let result = downloads::download(request, progress).await.map(Box::new).map_err(|e| e.to_string());
            let _ = iced::futures::SinkExt::send(&mut updates, Message::Finished { id: stream_id, result }).await;
        });
        let (task, handle) = Task::stream(stream).abortable();
        self.active.push(Active { id, title, received: 0, total: None, handle });
        task
    }

    /// Stops a running download. Dropping it removes what it wrote.
    pub fn cancel(&mut self, id: &str) {
        if let Some(at) = self.active.iter().position(|a| a.id == id) {
            self.active.remove(at).handle.abort();
        }
    }

    /// Returns an error to show, if something went wrong.
    pub fn update(&mut self, msg: Message) -> Option<String> {
        match msg {
            Message::Progress { id, received, total } => {
                if let Some(active) = self.active.iter_mut().find(|a| a.id == id) {
                    active.received = received;
                    active.total = total;
                }
            }
            Message::Finished { id, result } => {
                let title = self.active.iter().find(|a| a.id == id).map(|a| a.title.clone()).unwrap_or_default();
                self.active.retain(|a| a.id != id);
                match result {
                    Ok(download) => {
                        self.finished.retain(|d| d.id != id);
                        self.finished.insert(0, *download);
                    }
                    Err(e) => return Some(format!("Could not download \"{title}\": {e}")),
                }
            }
            Message::Cancel(id) => self.cancel(&id),
            Message::Remove(id) => match watch::open_db().and_then(|db| downloads::remove(&db, &id)) {
                Ok(()) => self.finished.retain(|d| d.id != id),
                Err(e) => return Some(format!("Could not delete this download: {e}")),
            },
            Message::OpenFolder => {
                let opened = downloads::folder().map_err(|e| e.to_string()).and_then(|dir| open::that_detached(dir).map_err(|e| e.to_string()));
                if let Err(e) = opened {
                    return Some(format!("Could not open the downloads folder: {e}"));
                }
            }
            Message::Play(_) => {}
        }
        None
    }

    pub fn view(&self) -> Element<'_, Message> {
        let header = row![
            column![
                ui::heading("Downloads"),
                ui::subtle(format!("{} on this computer", ui::human_size(self.finished.iter().map(|d| d.size).sum()))),
            ]
            .spacing(4)
            .width(Fill),
            ui::icon_button(icon::folder_open(), "Open folder", Some(Message::OpenFolder)).style(button::secondary),
        ]
        .align_y(Center);

        if self.active.is_empty() && self.finished.is_empty() {
            return column![header, ui::empty_state(icon::download(), "Videos you download show up here", None)].spacing(ui::SPACING * 2).into();
        }
        let rows = column(self.active.iter().map(active_row).chain(self.finished.iter().map(finished_row))).spacing(ui::SPACING);
        column![header, scrollable(rows.padding(iced::padding::right(12))).height(Fill)].spacing(ui::SPACING * 2).into()
    }
}

fn active_row(active: &Active) -> Element<'_, Message> {
    let status = match active.total {
        Some(total) => format!("{} of {}", ui::human_size(active.received), ui::human_size(total)),
        None => ui::human_size(active.received),
    };
    row![
        container(ui::glyph(icon::download()).size(28).color(ui::GRAY))
            .center_x(Fixed(THUMBNAIL_WIDTH))
            .center_y(Fixed(THUMBNAIL_HEIGHT))
            .style(container::rounded_box),
        column![text(ui::truncate(&active.title, 80)), progress_bar(0.0..=1.0, active.fraction().unwrap_or(0.0)), ui::subtle(status)].spacing(4).width(Fill),
        ui::icon_button(icon::x(), "Cancel", Some(Message::Cancel(active.id.clone()))).style(button::secondary),
    ]
    .spacing(ui::SPACING)
    .align_y(Center)
    .into()
}

fn finished_row(download: &Download) -> Element<'_, Message> {
    let thumbnail: Element<'_, Message> = match &download.thumbnail {
        Some(path) => image(path).width(Fixed(THUMBNAIL_WIDTH)).height(Fixed(THUMBNAIL_HEIGHT)).content_fit(ContentFit::Cover).into(),
        None => container(ui::glyph(icon::film()).size(28).color(ui::GRAY))
            .center_x(Fixed(THUMBNAIL_WIDTH))
            .center_y(Fixed(THUMBNAIL_HEIGHT))
            .style(container::rounded_box)
            .into(),
    };
    let details = format!("{}  ·  {}  ·  {}", download.feed_title, ui::human_size(download.size), ui::date(download.created_at));
    row![
        button(row![thumbnail, column![text(ui::truncate(&download.meta.title, 80)), ui::subtle(details)].spacing(4)].spacing(ui::SPACING).align_y(Center))
            .style(button::text)
            .padding(0)
            .width(Fill)
            .on_press(Message::Play(download.id.clone())),
        ui::icon_button(icon::trash(), "Delete", Some(Message::Remove(download.id.clone()))).style(button::secondary),
    ]
    .spacing(ui::SPACING)
    .align_y(Center)
    .into()
}
