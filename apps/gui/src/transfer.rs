//! Gives this computer's settings to another of this person's devices, or takes them from one. A page of
//! the account menu. How it works is in `srv_core::transfer`.
use iced::{
    Element,
    Length::Fixed,
    Task,
    futures::{SinkExt as _, StreamExt as _, channel::mpsc},
    stream, task,
    widget::{button, checkbox, column, container, image, row, rule, text, text_input},
};
use qrcode::{EcLevel, QrCode};
use srv_core::{
    account,
    host::connection::Connection,
    transfer::{self, Contents, Link, Offer, Parts, Saved},
};

use crate::{icon, ui};

/// Long lists are cut short here, as they're only for checking that it's the right one.
const LISTED: usize = 8;
/// How wide the code is on screen, about.
const QR_WIDTH: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Send,
    Receive,
}

#[derive(Debug, Clone, Copy)]
pub enum Part {
    Follows,
    Host,
    Accounts,
}

/// How far an offer has got.
#[derive(Debug, Clone)]
pub enum Event {
    Ready(Link),
    /// Someone has the code. Sending anything to `go` sends them the rest.
    Answered { device: String, go: mpsc::Sender<()> },
    Sent,
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum Message {
    /// What there is to send.
    Gathered(Result<Contents, String>),
    Choose(Direction),
    Toggle(Part, bool),
    Start,
    Offer(Event),
    Copy,
    SendNow,
    Cancel,
    Code(String),
    Receive,
    Received(Result<Contents, String>),
    Save,
    Saved(Result<Saved, String>),
}

#[derive(Debug, Default)]
enum Stage {
    #[default]
    Choosing,
    /// Talking to the server, or the other device.
    Busy(&'static str),
    Showing { link: String, qr: Option<Picture>, copied: bool },
    Asking { device: String, go: mpsc::Sender<()> },
    /// What arrived, before it's saved.
    Reviewing(Contents),
    Done(String),
}

#[derive(Debug)]
pub struct State {
    direction: Direction,
    /// Everything on this computer that could be sent.
    here: Contents,
    parts: Parts,
    stage: Stage,
    code: String,
    error: Option<String>,
    /// Stops what's going on once this is dropped, which the other device is told about.
    running: Option<task::Handle>,
}

impl Default for State {
    fn default() -> Self {
        Self { direction: Direction::Send, here: Contents::default(), parts: STARTING_PARTS, stage: Stage::default(), code: String::new(), error: None, running: None }
    }
}

/// Private keys only go if they're asked for.
const STARTING_PARTS: Parts = Parts { follows: true, host: true, accounts: false };

/// Offers `contents`, saying how it's going. It waits to be told before sending anything.
fn offer(contents: Contents) -> Task<Event> {
    Task::stream(stream::channel(4, async move |mut events: mpsc::Sender<Event>| {
        let result = async {
            let offer = Offer::start(&transfer::server()).await?;
            let _ = events.send(Event::Ready(offer.link().clone())).await;
            let answered = offer.answered().await?;
            let (go, mut going) = mpsc::channel(1);
            let _ = events.send(Event::Answered { device: answered.device.clone(), go }).await;
            // None is when the page is gone, and this with it.
            if going.next().await.is_some() {
                answered.send(&contents).await?;
                let _ = events.send(Event::Sent).await;
            }
            srv_core::Result::Ok(())
        };
        if let Err(e) = result.await {
            let _ = events.send(Event::Failed(e.to_string())).await;
        }
    }))
}

impl State {
    /// Finds out what there is to send.
    pub fn open(&mut self) -> Task<Message> {
        let everything = Parts { follows: true, host: true, accounts: true };
        Task::perform(ui::blocking(move || Contents::gather(everything).map_err(|e| e.to_string())), Message::Gathered)
    }

    fn run(&mut self, busy: &'static str, task: Task<Message>) -> Task<Message> {
        let (task, handle) = task.abortable();
        self.running = Some(handle.abort_on_drop());
        self.stage = Stage::Busy(busy);
        self.error = None;
        task
    }

    fn stop(&mut self, error: Option<String>) {
        self.running = None;
        self.stage = Stage::Choosing;
        self.error = error;
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Gathered(Ok(here)) => self.here = here,
            Message::Gathered(Err(e)) => self.error = Some(format!("Couldn't read what's on this computer: {e}")),
            Message::Choose(direction) => {
                self.stop(None);
                self.direction = direction;
                self.parts = STARTING_PARTS;
                // There can be more to send since, if something's just arrived.
                return self.open();
            }
            Message::Toggle(part, on) => match part {
                Part::Follows => self.parts.follows = on,
                Part::Host => self.parts.host = on,
                Part::Accounts => self.parts.accounts = on,
            },
            Message::Start => return self.run("Getting a code…", offer(self.here.only(self.parts)).map(Message::Offer)),
            Message::Offer(Event::Ready(link)) => {
                let link = link.to_string();
                self.stage = Stage::Showing { qr: draw(&link), link, copied: false };
            }
            Message::Offer(Event::Answered { device, go }) => self.stage = Stage::Asking { device, go },
            Message::Offer(Event::Sent) => {
                self.running = None;
                self.stage = Stage::Done("Sent. Choose what to keep on your other device.".into());
            }
            Message::Offer(Event::Failed(e)) => self.stop(Some(e)),
            Message::Copy => {
                if let Stage::Showing { link, copied, .. } = &mut self.stage {
                    *copied = true;
                    return iced::clipboard::write(link.clone());
                }
            }
            Message::SendNow => {
                if let Stage::Asking { go, .. } = &mut self.stage {
                    // It can only be full if this was pressed twice.
                    let _ = go.try_send(());
                    self.stage = Stage::Busy("Sending…");
                }
            }
            Message::Cancel => self.stop(None),
            Message::Code(code) => self.code = code,
            Message::Receive => match Link::parse(&self.code) {
                Ok(link) => {
                    let receiving = async move { transfer::receive(&link, &transfer::device_name()).await.map_err(|e| e.to_string()) };
                    return self.run("Waiting for the other device. It may be asking you to go ahead there.", Task::perform(receiving, Message::Received));
                }
                Err(e) => self.error = Some(e.to_string()),
            },
            Message::Received(Ok(contents)) => {
                self.running = None;
                self.code.clear();
                // Someone who's already chosen a host to manage probably wants to keep it.
                self.parts = Parts { follows: true, host: !Connection::is_chosen(), accounts: true };
                self.stage = if contents.is_empty() { Stage::Done("The other device had nothing to send.".into()) } else { Stage::Reviewing(contents) };
            }
            Message::Received(Err(e)) => self.stop(Some(e)),
            Message::Save => {
                if let Stage::Reviewing(contents) = &self.stage {
                    let contents = contents.only(self.parts);
                    return Task::perform(ui::blocking(move || contents.save().map_err(|e| e.to_string())), Message::Saved);
                }
            }
            Message::Saved(Ok(Saved { follows, accounts, host })) => {
                let count = |n: usize, what: &str| format!("{n} new {what}{}", if n == 1 { "" } else { "s" });
                let host = if host { " Hosting is connected to the other device's host." } else { "" };
                self.stage = Stage::Done(format!("Added {} and {}.{host}", count(follows, "feed"), count(accounts, "account")));
            }
            Message::Saved(Err(e)) => self.error = Some(format!("Couldn't save it all: {e}")),
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let direction = |label, which| {
            button(text(label)).style(if self.direction == which { button::primary } else { button::secondary }).on_press(Message::Choose(which))
        };
        let mut page = column![
            ui::subtle("Moves the feeds you follow, and more if you like, between your own devices. It's encrypted, so nobody in between can read it."),
            row![direction("Send from this computer", Direction::Send), direction("Get from another device", Direction::Receive)].spacing(8),
            rule::horizontal(1),
        ]
        .spacing(ui::SPACING + 4);
        if let Some(error) = &self.error {
            page = page.push(ui::notice(icon::alert(), format!("This stopped: {error}")));
        }
        page.push(match (&self.stage, self.direction) {
            (Stage::Choosing, Direction::Send) => self.choose(),
            (Stage::Choosing, Direction::Receive) => self.enter_code(),
            (Stage::Busy(what), _) => column![text(*what), cancel()].spacing(ui::SPACING).into(),
            (Stage::Showing { qr, copied, .. }, _) => show(qr.as_ref(), *copied),
            (Stage::Asking { device, .. }, _) => self.ask(device),
            (Stage::Reviewing(contents), _) => self.review(contents),
            (Stage::Done(what), _) => ui::notice(icon::check(), what.as_str()),
        })
        .into()
    }

    fn part(&self, part: Part, label: String) -> Element<'_, Message> {
        let on = match part {
            Part::Follows => self.parts.follows,
            Part::Host => self.parts.host,
            Part::Accounts => self.parts.accounts,
        };
        checkbox(on).label(label).on_toggle(move |on| Message::Toggle(part, on)).into()
    }

    /// A checkbox for each thing there is in `contents`.
    fn parts_of(&self, contents: &Contents) -> iced::widget::Column<'_, Message> {
        let mut parts = column![].spacing(ui::SPACING);
        if !contents.follows.is_empty() {
            parts = parts.push(self.part(Part::Follows, format!("Feeds you follow ({})", contents.follows.len())));
            parts = parts.push(listed(contents.follows.iter().map(|follow| follow.summary.title.clone())));
        }
        if let Some(host) = &contents.host {
            parts = parts.push(self.part(Part::Host, "The host you manage".into())).push(listed([host.clone()]));
        }
        if !contents.accounts.is_empty() {
            parts = parts.push(self.part(Part::Accounts, format!("Accounts, with their private keys ({})", contents.accounts.len())));
            parts = parts.push(listed(contents.accounts.iter().map(|a| format!("{} ({})", a.display_name(), account::short_fingerprint(&a.fingerprint())))));
        }
        parts
    }

    fn choose(&self) -> Element<'_, Message> {
        if self.here.is_empty() {
            return ui::subtle("There's nothing on this computer to send yet.").into();
        }
        let mut page = column![text("What to send").size(18), self.parts_of(&self.here)].spacing(ui::SPACING);
        if self.parts.accounts {
            page = page.push(ui::notice(icon::alert(), "Whoever gets a private key can act as that account, for good. Only show the code to your own device."));
        }
        let ready = !self.here.only(self.parts).is_empty();
        page.push(ui::icon_button(icon::smartphone(), "Show the code", ready.then_some(Message::Start)).style(button::primary)).into()
    }

    fn ask(&self, device: &str) -> Element<'_, Message> {
        column![
            text(format!("Send to \"{device}\"?")).size(18),
            text(format!("It has the code, and will get {}. If that isn't your device, cancel.", self.here.only(self.parts).describe())),
            row![button(text("Send")).style(button::primary).on_press(Message::SendNow), cancel()].spacing(8),
        ]
        .spacing(ui::SPACING)
        .into()
    }

    fn enter_code(&self) -> Element<'_, Message> {
        let ready = !self.code.trim().is_empty();
        column![
            text("On the other computer, choose \"Other devices\" in srv's account menu, then copy its code here. It can also come from \"srv-watch transfer send\"."),
            ui::field("Code", text_input("srv://transfer?code=…", &self.code).on_input(Message::Code).on_submit_maybe(ready.then_some(Message::Receive))),
            ui::icon_button(icon::download(), "Get it", ready.then_some(Message::Receive)).style(button::primary),
        ]
        .spacing(ui::SPACING)
        .into()
    }

    fn review(&self, contents: &Contents) -> Element<'_, Message> {
        let some = !contents.only(self.parts).is_empty();
        column![
            text("Add these to this computer?").size(18),
            self.parts_of(contents),
            ui::subtle("What's already here stays as it is, except for the host you manage."),
            row![button(text("Add")).style(button::primary).on_press_maybe(some.then_some(Message::Save)), cancel()].spacing(8),
        ]
        .spacing(ui::SPACING)
        .into()
    }
}

fn cancel<'a>() -> Element<'a, Message> {
    button(text("Cancel")).style(button::secondary).on_press(Message::Cancel).into()
}

fn listed<'a>(names: impl IntoIterator<Item = String>) -> Element<'a, Message> {
    let mut names: Vec<String> = names.into_iter().map(|name| ui::truncate(&name, 60)).collect();
    let more = names.len().saturating_sub(LISTED);
    names.truncate(LISTED);
    if more > 0 {
        names.push(format!("and {more} more"));
    }
    container(ui::subtle(names.join("\n"))).padding(iced::Padding::ZERO.left(26)).into()
}

#[derive(Debug)]
struct Picture {
    handle: image::Handle,
    width: f32,
}

/// The code as a picture. iced has a widget for these, but it's blank with the software renderer, which is
/// what's used on computers without a working graphics driver. It's always dark on light, whatever the
/// theme, as not every phone can read the opposite.
fn draw(link: &str) -> Option<Picture> {
    const QUIET: usize = 4;
    let code = QrCode::with_error_correction_level(link, EcLevel::L).ok()?;
    let cells = code.width() + QUIET * 2;
    // Whole pixels, so that nothing's blurred.
    let cell = (QR_WIDTH / cells).max(1);
    let width = cells * cell;
    let is_dark = |pixel: usize| {
        let place = |at: usize| (at / cell).checked_sub(QUIET).filter(|at| *at < code.width());
        matches!((place(pixel % width), place(pixel / width)), (Some(x), Some(y)) if code[(x, y)] == qrcode::Color::Dark)
    };
    let pixels: Vec<u8> = (0..width * width).flat_map(|pixel| if is_dark(pixel) { [0, 0, 0, 255] } else { [255; 4] }).collect();
    Some(Picture { handle: image::Handle::from_rgba(width as u32, width as u32, pixels), width: width as f32 })
}

fn show<'a>(qr: Option<&'a Picture>, copied: bool) -> Element<'a, Message> {
    let mut page = column![].spacing(ui::SPACING);
    if let Some(Picture { handle, width }) = qr {
        page = page
            .push(text("On your phone, open srv, choose Accounts, then Get from another device, and scan this."))
            .push(image(handle.clone()).width(Fixed(*width)).height(Fixed(*width)).filter_method(image::FilterMethod::Nearest));
    }
    page.push(text("For another computer, copy the code and paste it there:"))
        .push(ui::icon_button(icon::copy(), if copied { "Copied" } else { "Copy the code" }, Some(Message::Copy)))
        .push(ui::subtle("The code works once, for 10 minutes. You'll be asked before anything is sent."))
        .push(cancel())
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_drawn_dark_on_light_with_space_around_them() {
        let link = format!("srv://transfer?code=1.{}.{}&server=ws%3A%2F%2F192.168.100.100%3A3002", "A".repeat(22), "B".repeat(43));
        let Some(Picture { handle: image::Handle::Rgba { width, height, pixels, .. }, .. }) = draw(&link) else { panic!() };
        assert_eq!((width, pixels.len()), (height, (width * height * 4) as usize));
        assert!((200..=QR_WIDTH as u32).contains(&width), "{width}");
        let at = |x: u32, y: u32| pixels[((y * width + x) * 4) as usize];
        let first_dark = (0..width).find(|i| at(*i, *i) == 0).unwrap();
        assert!((0..width).all(|x| (0..first_dark).all(|y| at(x, y) == 255 && at(x, height - 1 - y) == 255 && at(y, x) == 255)));
        assert!(first_dark >= 4 * 3);
    }
}
