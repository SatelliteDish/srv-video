//! Small building blocks shared by every page, so pages look alike.
use iced::{
    Alignment::Center,
    Color, Element,
    Length::Fill,
    widget::{Text, button, column, container, row, space, text},
};

use crate::icon;

/// Runs `f` on its own thread, for slow blocking work (key generation, file I/O) that would
/// freeze the UI.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.unwrap_or_else(|_| Err("stopped unexpectedly".into()))
}

pub const SIDEBAR_WIDTH: f32 = 250.0;
pub const PAGE_PADDING: u16 = 24;
pub const SPACING: u32 = 12;

pub const GREEN: Color = Color::from_rgb(0.31, 0.80, 0.46);
pub const AMBER: Color = Color::from_rgb(0.95, 0.70, 0.25);
pub const RED: Color = Color::from_rgb(0.93, 0.36, 0.36);
pub const GRAY: Color = Color::from_rgb(0.55, 0.55, 0.60);

/// An icon sized to sit inline with text.
pub fn glyph<'a>(icon: Text<'a>) -> Text<'a> {
    icon.size(16).align_y(Center)
}

pub fn dot<'a>(color: Color) -> Text<'a> {
    glyph(icon::circle()).size(10).color(color)
}

/// A sidebar menu entry. `badge` is shown at the right, e.g. a status dot.
pub fn menu_item<'a, M: Clone + 'a>(
    icon: Text<'a>,
    label: &'a str,
    active: bool,
    badge: Option<Element<'a, M>>,
    on_press: M,
) -> Element<'a, M> {
    let mut content = row![glyph(icon), text(label), space().width(Fill)].spacing(10).align_y(Center);
    if let Some(badge) = badge {
        content = content.push(badge);
    }
    button(content)
        .width(Fill)
        .style(if active { button::primary } else { button::text })
        .on_press(on_press)
        .into()
}

pub fn heading<'a>(title: &'a str) -> Text<'a> {
    text(title).size(24)
}

pub fn subtle<'a>(content: impl text::IntoFragment<'a>) -> Text<'a> {
    text(content).size(13).color(GRAY)
}

/// A dismissible error line shown at the top of a page.
pub fn error_banner<'a, M: Clone + 'a>(message: &'a str, on_dismiss: M) -> Element<'a, M> {
    container(
        row![
            glyph(icon::alert()).color(RED),
            text(message).width(Fill),
            button(glyph(icon::x())).style(button::text).on_press(on_dismiss),
        ]
        .spacing(10)
        .align_y(Center),
    )
    .padding(10)
    .width(Fill)
    .style(container::bordered_box)
    .into()
}

pub fn notice<'a, M: 'a>(icon: Text<'a>, message: impl text::IntoFragment<'a>) -> Element<'a, M> {
    row![glyph(icon), text(message)].spacing(10).align_y(Center).into()
}

/// A centred placeholder for a page that has nothing to show yet.
pub fn empty_state<'a, M: Clone + 'a>(
    icon: Text<'a>,
    message: &'a str,
    action: Option<(&'a str, M)>,
) -> Element<'a, M> {
    let mut content = column![icon.size(40).color(GRAY), text(message).color(GRAY)].spacing(SPACING).align_x(Center);
    if let Some((label, msg)) = action {
        content = content.push(button(text(label)).on_press(msg));
    }
    container(content).center(Fill).into()
}

/// A labelled form field.
pub fn field<'a, M: 'a>(label: &'a str, input: impl Into<Element<'a, M>>) -> Element<'a, M> {
    column![text(label).size(14), input.into()].spacing(4).into()
}

pub fn icon_button<'a, M: Clone + 'a>(icon: Text<'a>, label: &'a str, on_press: Option<M>) -> button::Button<'a, M> {
    button(row![glyph(icon), text(label)].spacing(8).align_y(Center)).on_press_maybe(on_press)
}

/// Opens a link from a feed in the default browser or player. Feeds are untrusted, so only
/// web URLs are opened, never `file://` or app-specific schemes.
pub fn open_link(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(format!("Not opening \"{url}\": only web links can be opened"));
    }
    open::that_detached(url).map_err(|e| format!("Could not open {url}: {e}"))
}

/// Shortens `s` to `max` characters, ending in "…" if cut.
pub fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", s[..cut].trim_end()),
        None => s.to_string(),
    }
}

/// `m:ss`, or `h:mm:ss` for an hour or more.
pub fn clock(secs: f64) -> String {
    let secs = secs.max(0.0) as u64;
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{size:.1} {}", UNITS[unit]) }
}

pub fn human_duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
        _ => format!("{}d {}h", secs / 86400, secs % 86400 / 3600),
    }
}

/// `YYYY-MM-DD` (UTC) for a Unix timestamp.
pub fn date(unix: u64) -> String {
    // Civil-from-days, from Howard Hinnant's date algorithms.
    let z = (unix / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(3 * 1024 * 1024 + 512 * 1024), "3.5 MiB");
        assert_eq!(human_duration(59), "59s");
        assert_eq!(human_duration(3 * 3600 + 120), "3h 2m");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_796_753_468), "2026-12-08");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(truncate("hello world", 5), "hello…");
        assert_eq!(truncate("héllo", 10), "héllo");
    }

    #[test]
    fn only_web_links_open() {
        assert!(open_link("file:///etc/passwd").is_err());
        assert!(open_link("javascript:alert(1)").is_err());
    }
}
