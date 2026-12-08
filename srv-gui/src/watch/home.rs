//! What watch mode shows before you open a feed.
use iced::Element;

use super::Message;
use crate::{icon, ui};

pub fn view<'a>(follows_anything: bool) -> Element<'a, Message> {
    let message = if follows_anything {
        "Pick a feed from the sidebar, or paste a feed's URL above"
    } else {
        "Paste a feed's URL above to start watching"
    };
    ui::empty_state(icon::rss(), message, None)
}
