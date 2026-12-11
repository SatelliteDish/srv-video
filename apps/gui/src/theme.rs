//! The colour theme: any of the ones built into iced. Shared by every account on this computer,
//! and saved by name in the user's config so it's remembered between runs.
use iced::Theme;
use srv_core::{
    Result,
    dirs::{self, Role},
};
use std::fs;

const FILE: &str = "gui-theme.json";
const DEFAULT: Theme = Theme::Dracula;

fn from_name(name: &str) -> Option<Theme> {
    Theme::ALL.iter().find(|t| t.to_string() == name).cloned()
}

/// The saved theme, or the default if none (or it can't be read).
pub fn load() -> Theme {
    let read = || -> Result<String> {
        Ok(serde_json::from_slice(&fs::read(dirs::config_dir(Role::User)?.join(FILE))?)?)
    };
    read().ok().and_then(|name| from_name(&name)).unwrap_or(DEFAULT)
}

pub fn save(theme: &Theme) -> Result<()> {
    dirs::write_atomic(&dirs::config_dir(Role::User)?.join(FILE), &serde_json::to_vec(&theme.to_string())?, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_is_found_by_its_name() {
        for theme in Theme::ALL {
            assert_eq!(from_name(&theme.to_string()).as_ref(), Some(theme));
        }
        assert_eq!(from_name("No such theme"), None);
    }
}
