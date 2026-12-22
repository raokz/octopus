//! While it writes, and how it ended.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};

use super::{block, keys};
use crate::app::{App, Restore, Screen, nothing_written};
use crate::text;

pub fn draw(frame: &mut Frame, app: &App) {
    let [_, body, help] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let mut lines = Vec::new();
    let mut actions = Vec::new();
    match (app.screen(), &app.failure) {
        (Screen::Applying, _) => {
            lines.push(Line::raw("No apagues la computadora."));
            lines.push(Line::default());
            let visible = usize::from(body.height).saturating_sub(5);
            let skip = app.log.len().saturating_sub(visible);
            lines.extend(app.log.iter().skip(skip).map(|l| Line::raw(l.clone())));
        }
        (Screen::Failed, Some(failure)) => {
            let (what, written) = text::apply_error(&failure.error);
            lines.push(Line::styled(what, app.theme.lost));
            lines.push(Line::default());
            lines.push(Line::raw(written));
            lines.push(Line::default());
            match &failure.restore {
                Restore::NotPossible => {}
                Restore::Offered => {
                    lines.push(Line::raw(
                        "Se puede volver a la tabla de particiones de antes.",
                    ));
                    actions.push(("r", "Restaurar tabla"));
                }
                Restore::Running => lines.push(Line::raw("Restaurando…")),
                Restore::Done => lines.push(Line::styled(
                    "Las tablas quedaron como antes.",
                    app.theme.accent,
                )),
                Restore::Failed(error) => {
                    let text = format!("No se pudo restaurar: {error}");
                    lines.push(Line::styled(text, app.theme.lost));
                    actions.push(("r", "Restaurar tabla"));
                }
            }
            if nothing_written(&failure.error) {
                actions.push(("Esc", "volver"));
            }
            actions.push(("s", "abrir una terminal"));
            actions.push(("q", "salir"));
        }
        _ => {
            let text = "Los discos quedaron como se eligió.";
            lines.push(Line::styled(text, app.theme.accent));
            lines.push(Line::default());
            lines.push(Line::raw(
                "Esta versión llega hasta acá: todavía no instala el sistema.",
            ));
            actions.push(("Enter", "salir"));
        }
    }
    if app.screen() != Screen::Applying && !app.backups().is_empty() {
        lines.push(Line::default());
        lines.push(Line::raw("Copias de las tablas anteriores:"));
        let files = app.backups().iter();
        lines.extend(files.map(|(disk, file)| Line::raw(format!("  {disk}  {}", file.display()))));
    }
    let title = "Discos".to_string();
    let text = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block(app, title, true));
    frame.render_widget(text, body);
    frame.render_widget(keys(app, &actions), help);
}
