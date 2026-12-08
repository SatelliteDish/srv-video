// Generated automatically by iced_lucide at build time.
// Do not edit manually.
// f562fddcdd033da07d416a54efd3e0d8138d706dd565e6171f27e9913dc4cd3e
use iced::Font;
use iced::widget::{Text, text};

pub const FONT: &[u8] = include_bytes!("../fonts/lucide.ttf");

/// All icons as `(name, codepoint_str)` pairs.
/// Use this to populate an icon-picker widget.
#[allow(dead_code)]
pub const ALL_ICONS: &[(&str, &str)] = &[
    ("alert", "\u{E193}"),
    ("arrow_left", "\u{E048}"),
    ("check", "\u{E06C}"),
    ("circle", "\u{E076}"),
    ("copy", "\u{E09E}"),
    ("external_link", "\u{E0B9}"),
    ("eye", "\u{E0BA}"),
    ("film", "\u{E0D0}"),
    ("folder_open", "\u{E247}"),
    ("image", "\u{E0F6}"),
    ("muted", "\u{E1AC}"),
    ("pause", "\u{E12E}"),
    ("pencil", "\u{E1F9}"),
    ("play", "\u{E13C}"),
    ("plus", "\u{E13D}"),
    ("radio_tower", "\u{E404}"),
    ("replay", "\u{E148}"),
    ("rotate_cw", "\u{E149}"),
    ("rss", "\u{E14A}"),
    ("search", "\u{E151}"),
    ("server", "\u{E153}"),
    ("settings", "\u{E154}"),
    ("square", "\u{E167}"),
    ("trash", "\u{E18E}"),
    ("upload", "\u{E19E}"),
    ("user", "\u{E19F}"),
    ("volume", "\u{E1AB}"),
    ("x", "\u{E1B2}"),
];

pub fn alert<'a>() -> Text<'a> {
    icon("\u{E193}")
}

pub fn arrow_left<'a>() -> Text<'a> {
    icon("\u{E048}")
}

pub fn check<'a>() -> Text<'a> {
    icon("\u{E06C}")
}

pub fn circle<'a>() -> Text<'a> {
    icon("\u{E076}")
}

pub fn copy<'a>() -> Text<'a> {
    icon("\u{E09E}")
}

pub fn external_link<'a>() -> Text<'a> {
    icon("\u{E0B9}")
}

pub fn eye<'a>() -> Text<'a> {
    icon("\u{E0BA}")
}

pub fn film<'a>() -> Text<'a> {
    icon("\u{E0D0}")
}

pub fn folder_open<'a>() -> Text<'a> {
    icon("\u{E247}")
}

pub fn image<'a>() -> Text<'a> {
    icon("\u{E0F6}")
}

pub fn muted<'a>() -> Text<'a> {
    icon("\u{E1AC}")
}

pub fn pause<'a>() -> Text<'a> {
    icon("\u{E12E}")
}

pub fn pencil<'a>() -> Text<'a> {
    icon("\u{E1F9}")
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

pub fn replay<'a>() -> Text<'a> {
    icon("\u{E148}")
}

pub fn rotate_cw<'a>() -> Text<'a> {
    icon("\u{E149}")
}

pub fn rss<'a>() -> Text<'a> {
    icon("\u{E14A}")
}

pub fn search<'a>() -> Text<'a> {
    icon("\u{E151}")
}

pub fn server<'a>() -> Text<'a> {
    icon("\u{E153}")
}

pub fn settings<'a>() -> Text<'a> {
    icon("\u{E154}")
}

pub fn square<'a>() -> Text<'a> {
    icon("\u{E167}")
}

pub fn trash<'a>() -> Text<'a> {
    icon("\u{E18E}")
}

pub fn upload<'a>() -> Text<'a> {
    icon("\u{E19E}")
}

pub fn user<'a>() -> Text<'a> {
    icon("\u{E19F}")
}

pub fn volume<'a>() -> Text<'a> {
    icon("\u{E1AB}")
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
