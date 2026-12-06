// Generated automatically by iced_lucide at build time.
// Do not edit manually.
// 278bde6a4cefb54917d8ae36a546ff93f1232d266c86db578483196670378652
use iced::Font;
use iced::widget::{Text, text};

pub const FONT: &[u8] = include_bytes!("../fonts/lucide.ttf");

/// All icons as `(name, codepoint_str)` pairs.
/// Use this to populate an icon-picker widget.
#[allow(dead_code)]
pub const ALL_ICONS: &[(&str, &str)] = &[
    ("eye", "\u{E0BA}"),
    ("minus", "\u{E11C}"),
    ("pause", "\u{E12E}"),
    ("play", "\u{E13C}"),
    ("plus", "\u{E13D}"),
    ("radio_tower", "\u{E404}"),
    ("search", "\u{E151}"),
    ("x", "\u{E1B2}"),
];

pub fn eye<'a>() -> Text<'a> {
    icon("\u{E0BA}")
}

pub fn minus<'a>() -> Text<'a> {
    icon("\u{E11C}")
}

pub fn pause<'a>() -> Text<'a> {
    icon("\u{E12E}")
}

pub fn play<'a>() -> Text<'a> {
    icon("\u{E13C}")
}

pub fn plus<'a>() -> Text<'a> {
    icon("\u{E13D}")
}

pub fn radio_tower<'a>() -> Text<'a> {
    icon("\u{E404}")
}

pub fn search<'a>() -> Text<'a> {
    icon("\u{E151}")
}

pub fn x<'a>() -> Text<'a> {
    icon("\u{E1B2}")
}

/// Render any Lucide icon by its codepoint string.
/// Use this together with [`ALL_ICONS`] to display icons dynamically:
/// ```ignore
/// for (name, cp) in ALL_ICONS {
///     button(render(cp)).on_press(Msg::Pick(name.to_string()))
/// }
/// ```
pub fn render(codepoint: &str) -> Text<'_> {
    text(codepoint).font(Font::with_name("lucide"))
}

fn icon(codepoint: &str) -> Text<'_> {
    render(codepoint)
}
