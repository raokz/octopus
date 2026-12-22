//! Colors. Meaning is always written too, so nothing depends on seeing them.

use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::BorderType;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub lost: Style,
    pub created: Style,
    pub accent: Style,
    pub dim: Style,
    pub selected: Style,
    pub borders: BorderType,
}

impl Theme {
    /// The 16 colors every console has.
    pub fn basic() -> Self {
        Self::build(
            [
                Color::LightRed,
                Color::Yellow,
                Color::LightCyan,
                Color::Gray,
            ],
            BorderType::Plain,
        )
    }

    pub fn true_color() -> Self {
        Self::build(
            [
                Color::Rgb(255, 115, 115),
                Color::Rgb(245, 200, 90),
                Color::Rgb(175, 150, 255),
                Color::Rgb(150, 150, 165),
            ],
            BorderType::Rounded,
        )
    }

    fn build([lost, created, accent, dim]: [Color; 4], borders: BorderType) -> Self {
        let color = |c| Style::new().fg(c);
        Self {
            lost: color(lost).add_modifier(Modifier::BOLD),
            created: color(created),
            accent: color(accent).add_modifier(Modifier::BOLD),
            dim: color(dim),
            selected: Style::new().add_modifier(Modifier::REVERSED),
            borders,
        }
    }
}
