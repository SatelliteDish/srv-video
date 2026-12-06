use iced::{ Alignment::{self, Center}, Element, Length::{self, Fill}, widget::{
        button, container, row, text,
    },
};
use crate::{AppMode,  icon};

#[derive(Debug, Clone)]
pub enum TopBarAction {
    Close,
    ChangeAppMode(AppMode),
}

#[derive(Debug)]
pub struct TopBar {
    title: String,
}

impl TopBar {
    pub fn new() -> Self {
        Self {
            title: "SrvGui".to_string(),

        }
    }

    pub fn view(&self, state: &AppMode) -> Element<'_, TopBarAction> {
        row![
            self.change_state_button(state),
            container(text(&self.title))
                .width(Fill)
                .align_x(Center),
            button(
                icon::x()
            )
                .style(button::danger)
                .on_press(TopBarAction::Close),
        ].width(Fill).into()
    }

    fn change_state_button(&self, state: &AppMode) -> Element<'_, TopBarAction> {
        let (btn_icon, msg) = match state {
                AppMode::Watch => (
                    icon::radio_tower(),
                    TopBarAction::ChangeAppMode(AppMode::Host),
                ),
                AppMode::Host => (
                    icon::eye(),
                    TopBarAction::ChangeAppMode(AppMode::Watch),
                ),
        };

        button(
            btn_icon
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
        ).on_press(msg)
            .width(Length::Fixed(50.0))
            .height(Length::Fixed(50.0))
            .style(match state {
                AppMode::Host => button::primary,
                AppMode::Watch => button::secondary,
            })
            .into()
    }
}
