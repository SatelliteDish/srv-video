//! The bar across the top: the mode switch on the left, the theme and window buttons on the right.
use iced::{
    Alignment::Center,
    Element,
    Length::{Fill, Fixed},
    Theme,
    widget::{button, container, pick_list, row, space, text, tooltip},
};

use crate::{AppMode, icon, ui};

#[derive(Debug, Clone)]
pub enum TopBarAction {
    Close,
    Minimize,
    /// Fills the screen, or goes back to the size before.
    ToggleMaximize,
    ChangeAppMode(AppMode),
    ToggleSidebar,
    ChangeTheme(Theme),
}

#[derive(Debug)]
pub struct TopBar;

impl TopBar {
    pub fn new() -> Self {
        Self
    }

    pub fn view(&self, mode: &AppMode, sidebar_open: bool, theme: &Theme) -> Element<'_, TopBarAction> {
        let (mode_label, switch_hint) = match mode {
            AppMode::Watch => ("Watching", "Switch to host mode"),
            AppMode::Host => ("Hosting", "Switch to watch mode"),
        };
        container(
            row![
                tooltip(
                    button(ui::glyph(icon::panel_left()).size(20)).style(button::text).on_press(TopBarAction::ToggleSidebar),
                    container(text(if sidebar_open { "Hide the sidebar" } else { "Show the sidebar" }).size(13))
                        .padding(6)
                        .style(container::rounded_box),
                    tooltip::Position::Right,
                ),
                tooltip(
                    self.mode_button(mode),
                    container(text(switch_hint).size(13)).padding(6).style(container::rounded_box),
                    tooltip::Position::Right,
                ),
                text(mode_label).size(16),
                space().width(Fill),
                text("srv").size(16).color(ui::GRAY),
                space().width(Fill),
                tooltip(
                    pick_list(Theme::ALL, Some(theme.clone()), TopBarAction::ChangeTheme).text_size(13),
                    container(text("Theme").size(13)).padding(6).style(container::rounded_box),
                    tooltip::Position::Left,
                ),
                row![
                    button(ui::glyph(icon::minus())).style(button::secondary).on_press(TopBarAction::Minimize),
                    button(ui::glyph(icon::square())).style(button::secondary).on_press(TopBarAction::ToggleMaximize),
                    button(ui::glyph(icon::x())).style(button::danger).on_press(TopBarAction::Close),
                ]
                .spacing(6),
            ]
            .spacing(12)
            .align_y(Center),
        )
        .padding([6, 10])
        .style(container::bordered_box)
        .into()
    }

    fn mode_button(&self, mode: &AppMode) -> Element<'_, TopBarAction> {
        let (icon, next) = match mode {
            AppMode::Watch => (icon::radio_tower(), AppMode::Host),
            AppMode::Host => (icon::eye(), AppMode::Watch),
        };
        button(container(ui::glyph(icon).size(20)).center(Fixed(24.0)))
            .on_press(TopBarAction::ChangeAppMode(next))
            .style(match mode {
                AppMode::Host => button::primary,
                AppMode::Watch => button::secondary,
            })
            .into()
    }
}
