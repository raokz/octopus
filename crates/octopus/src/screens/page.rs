//! A frame with lines that can be chosen, the shape of most screens.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect, Size};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};

use super::{block, keys};
use crate::app::App;

pub struct Page<'a> {
    pub title: String,
    /// With the number of what a click there chooses.
    pub lines: Vec<(Option<usize>, Line<'a>)>,
    pub notes: Vec<Line<'a>>,
    pub keys: Vec<(&'a str, &'a str)>,
}

const NOTES: u16 = 4;

fn areas(size: Size) -> [Rect; 3] {
    let whole = Rect::new(0, 0, size.width, size.height);
    let [_, body, notes, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(NOTES),
        Constraint::Length(1),
    ])
    .areas(whole);
    [body, notes, keys]
}

impl Page<'_> {
    pub fn draw(self, frame: &mut Frame, app: &App) {
        let [body, notes, help] = areas(frame.area().as_size());
        let lines: Vec<Line> = self.lines.into_iter().map(|(_, line)| line).collect();
        let text = Paragraph::new(lines).block(block(app, self.title, true));
        frame.render_widget(text, body);
        let mut below = self.notes;
        if let Some(message) = &app.message {
            below.insert(0, Line::styled(message.clone(), app.theme.accent));
        }
        let inner = Rect {
            x: notes.x + 1,
            width: notes.width - 2,
            ..notes
        };
        frame.render_widget(Paragraph::new(below).wrap(Wrap { trim: true }), inner);
        frame.render_widget(keys(app, &self.keys), help);
    }

    pub fn hit(&self, size: Size, x: u16, y: u16) -> Option<usize> {
        let [body, ..] = areas(size);
        let inside = body.inner(ratatui::layout::Margin::new(1, 1));
        let line = usize::from(y.checked_sub(inside.y)?);
        let on = inside.contains(Position::new(x, y));
        self.lines.get(line).filter(|_| on)?.0
    }
}
