//! Drawing. Nothing here changes the app.

pub mod dialog;
pub mod disks;
pub mod progress;
pub mod summary;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::app::{App, Screen};

pub const MIN_WIDTH: u16 = 80;
pub const MIN_HEIGHT: u16 = 24;

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!(
            "Agrandá la ventana: hacen falta {MIN_WIDTH}×{MIN_HEIGHT} y tiene {}×{}.",
            area.width, area.height
        );
        frame.render_widget(Paragraph::new(text).wrap(Default::default()), area);
        return;
    }
    let title = match app.screen() {
        Screen::Disks => "Discos",
        Screen::Summary => "Resumen",
        Screen::Applying => "Aplicando",
        Screen::Done => "Listo",
        Screen::Failed => "Algo falló",
    };
    let mut header = vec![
        Span::styled(" Octopus", app.theme.accent),
        Span::raw(format!(" · {title}")),
    ];
    if app.only_trying() {
        header.push(Span::styled(" · prueba, no escribe nada", app.theme.dim));
    }
    frame.render_widget(Line::from(header), Rect { height: 1, ..area });
    match app.screen() {
        Screen::Disks => disks::draw(frame, app),
        Screen::Summary => summary::draw(frame, app),
        Screen::Applying | Screen::Done | Screen::Failed => progress::draw(frame, app),
    }
    if let Some(dialog) = &app.dialog {
        dialog::draw(frame, app, dialog);
    }
}

fn block<'a>(app: &App, title: String, active: bool) -> Block<'a> {
    let style = if active {
        app.theme.accent
    } else {
        app.theme.dim
    };
    Block::bordered()
        .border_type(app.theme.borders)
        .border_style(style)
        .title(format!(" {title} "))
}

/// "n nueva  e editar", with the keys standing out.
fn keys<'a>(app: &App, pairs: &[(&'a str, &'a str)]) -> Line<'a> {
    let mut spans = Vec::new();
    for (key, action) in pairs {
        spans.push(Span::styled(format!(" {key}"), app.theme.accent));
        spans.push(Span::raw(format!(" {action} ")));
    }
    Line::from(spans)
}
