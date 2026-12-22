//! Drawing. Nothing here changes the app.

pub mod dialog;
pub mod disks;
pub mod install;
pub mod locale;
pub mod network;
pub mod page;
pub mod software;
pub mod summary;
pub mod user;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::app::{App, Mode, Screen};
use crate::text;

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
    let (number, title) = match app.screen() {
        Screen::Locale => (1, "Idioma y teclado"),
        Screen::Network => (2, "Red"),
        Screen::Disks => (3, "Discos"),
        Screen::Software => (4, "Escritorio"),
        Screen::User => (5, "Usuario"),
        Screen::Summary => (6, "Resumen"),
        Screen::Installing | Screen::Finished => (7, "Instalación"),
    };
    let mut header = vec![
        Span::styled(" Octopus", app.theme.accent),
        Span::raw(format!(" · {number}/7 {title}")),
    ];
    if app.mode != Mode::Real {
        header.push(Span::styled(" · prueba, no escribe nada", app.theme.dim));
    }
    frame.render_widget(Line::from(header), Rect { height: 1, ..area });
    if app.unsupported() {
        unsupported(frame, app);
        return;
    }
    match app.screen() {
        Screen::Locale => locale::page(app).draw(frame, app),
        Screen::Network => network::page(app).draw(frame, app),
        Screen::Disks => disks::draw(frame, app),
        Screen::Software => software::page(app).draw(frame, app),
        Screen::User => user::page(app).draw(frame, app),
        Screen::Summary => summary::draw(frame, app),
        Screen::Installing | Screen::Finished => install::draw(frame, app),
    }
    if let Some(dialog) = &app.dialog {
        dialog::draw(frame, app, dialog);
    }
}

fn unsupported(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let body = Rect::new(0, 1, area.width, area.height - 2);
    let text = Paragraph::new(text::UNSUPPORTED).wrap(Default::default());
    frame.render_widget(
        text.block(block(app, "No se puede instalar acá".into(), true)),
        body,
    );
    let last = Rect::new(0, area.height - 1, area.width, 1);
    frame.render_widget(keys(app, &[("Enter", "salir")]), last);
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
