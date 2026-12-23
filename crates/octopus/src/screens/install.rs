//! The nine steps, and how it ended.

use octopus_system::steps::{STEPS, Step};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Padding, Paragraph};

use super::{block, keys};
use crate::app::{App, Mode, Restore};
use crate::installing::{Installation, State, Way};
use crate::text;

const STEPS_WIDTH: u16 = 27;

struct Areas {
    steps: Rect,
    body: Rect,
    keys: Rect,
}

fn areas(app: &App, size: Size) -> Areas {
    let whole = Rect::new(0, 0, size.width, size.height);
    let [_, body, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(whole);
    let full = app.installation.as_ref().is_some_and(|i| i.show_log);
    let left = if full { 0 } else { STEPS_WIDTH };
    let columns = [Constraint::Length(left), Constraint::Fill(1)];
    let [steps, body] = Layout::horizontal(columns).areas(body);
    Areas { steps, body, keys }
}

/// Two borders and a space next to each.
const AROUND: u16 = 4;

fn wrapped<'a>(lines: Vec<Line<'a>>, width: u16, indent: usize) -> Vec<Line<'a>> {
    let lines = lines.into_iter().flat_map(|line| {
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        let style = line.style;
        let pieces = text::wrap(&text, width.saturating_sub(AROUND).into(), indent);
        pieces
            .into_iter()
            .map(move |piece| Line::styled(piece, style))
    });
    lines.collect()
}

/// The text of the right side, whole.
fn lines<'a>(app: &App, width: u16) -> Vec<Line<'a>> {
    let Some(installation) = &app.installation else {
        return Vec::new();
    };
    let log = || {
        let lines = installation.log.iter();
        lines
            .map(|line| Line::raw(line.clone()))
            .collect::<Vec<_>>()
    };
    let is_log = installation.show_log || installation.state == State::Running;
    let lines = match &installation.state {
        _ if installation.show_log => log(),
        State::Running => log(),
        State::Stopped(error) => {
            let what = text::step_error(error);
            let what = what
                .lines()
                .map(|l| Line::styled(l.to_string(), app.theme.lost));
            let mut lines: Vec<Line> = what.chain([Line::default()]).collect();
            lines.push(Line::raw(text::what_was_written(installation)));
            restore_lines(app, installation, &mut lines);
            lines
        }
        State::Interrupted => vec![Line::raw(
            "Se pidió terminar. No quedó ningún paso a medias.",
        )],
        State::Finished(failed) if failed.is_empty() => finished(app),
        State::Finished(failed) => problems(app, failed),
    };
    wrapped(lines, width, if is_log { 2 } else { 0 })
}

fn finished<'a>(app: &App) -> Vec<Line<'a>> {
    let mut lines = vec![
        Line::styled(
            "El sistema quedó instalado y pasó todas las comprobaciones.",
            app.theme.accent,
        ),
        Line::default(),
        Line::raw("Al reiniciar aparece el menú de arranque y después la pantalla para entrar."),
        Line::default(),
        Line::raw("Ya se puede sacar el pendrive."),
        Line::default(),
        Line::raw("SUPER+Enter abre la terminal; SUPER+Espacio, el lanzador de programas."),
        Line::default(),
        Line::styled(
            "El registro quedó en /var/log/octopus del sistema nuevo.",
            app.theme.dim,
        ),
    ];
    if app.mode == Mode::Demo {
        lines = vec![Line::raw(
            "Así termina. Era una demostración: no se escribió nada.",
        )];
    }
    lines
}

fn problems<'a>(app: &App, failed: &[octopus_system::steps::Failed]) -> Vec<Line<'a>> {
    let mut lines = vec![
        Line::styled(
            "El sistema se instaló, pero esto no pasó la comprobación:",
            app.theme.lost,
        ),
        Line::default(),
    ];
    for one in failed {
        lines.push(Line::raw(format!("• {}", text::check(&one.label))));
        lines.push(Line::styled(format!("  {}", one.detail), app.theme.dim));
    }
    lines.push(Line::default());
    let last = "Puede que no arranque. El registro está en /run/octopus y en /var/log/octopus del sistema nuevo.";
    lines.push(Line::raw(last));
    lines
}

pub fn max_scroll(app: &App, size: Size) -> usize {
    let body = areas(app, size).body;
    let shown = usize::from(body.height.saturating_sub(2));
    lines(app, body.width).len().saturating_sub(shown)
}

pub fn draw(frame: &mut Frame, app: &App) {
    let Some(installation) = &app.installation else {
        return;
    };
    let size = frame.area().as_size();
    let areas = areas(app, size);
    if areas.steps.width > 0 {
        let steps = STEPS
            .into_iter()
            .map(|step| step_line(app, installation, step));
        let steps = Paragraph::new(steps.collect::<Vec<_>>());
        frame.render_widget(steps.block(block(app, "Pasos".into(), false)), areas.steps);
    }
    let running = installation.state == State::Running;
    let title = match &installation.state {
        _ if installation.show_log => "Registro",
        State::Running => "No apagues la computadora",
        State::Stopped(_) => text::step(installation.step),
        State::Interrupted => "Interrumpida",
        State::Finished(failed) if failed.is_empty() => "Listo",
        State::Finished(_) => "Instalado con problemas",
    };
    let last = max_scroll(app, size);
    // while it runs, the end of the log
    let scroll = if running { last } else { app.scroll.min(last) };
    let mut frame_block = block(app, title.into(), true).padding(Padding::horizontal(1));
    if !running && scroll < last {
        frame_block = frame_block.title_bottom(Line::styled(" ↓ hay más ", app.theme.accent));
    }
    let shown = lines(app, areas.body.width).into_iter().skip(scroll);
    let shown = shown.take(areas.body.height.saturating_sub(2).into());
    let body = Paragraph::new(shown.collect::<Vec<_>>()).block(frame_block);
    frame.render_widget(body, areas.body);

    let help = match installation.state {
        State::Running => vec![("", "Se puede dejar sola: avisa cuando termina.")],
        State::Finished(_) => vec![("Enter", "reiniciar"), ("q", "salir sin reiniciar")],
        _ if installation.restore == Restore::Running => vec![("", "Restaurando…")],
        _ => installation.ways().into_iter().map(way).collect(),
    };
    frame.render_widget(keys(app, &help), areas.keys);
}

fn step_line<'a>(app: &App, installation: &Installation, step: Step) -> Line<'a> {
    let finished = matches!(installation.state, State::Finished(_));
    let stopped = matches!(installation.state, State::Stopped(_));
    let (mark, style) = if finished || step < installation.step {
        ("[x]", Style::new())
    } else if step > installation.step {
        ("[ ]", app.theme.dim)
    } else if stopped {
        ("[!]", app.theme.lost)
    } else {
        (" ► ", app.theme.accent)
    };
    Line::from(Span::styled(format!(" {mark} {}", text::step(step)), style))
}

fn way(way: Way) -> (&'static str, &'static str) {
    match way {
        Way::Retry => ("Enter", "reintentar"),
        Way::NoShell => ("t", "terminar sin shell"),
        Way::Restore => ("r", "restaurar tabla"),
        Way::Back => ("Esc", "volver"),
        Way::Shell => ("s", "terminal"),
        Way::Log => ("l", "registro"),
        Way::Quit => ("q", "salir"),
    }
}

fn restore_lines(app: &App, installation: &Installation, lines: &mut Vec<Line<'_>>) {
    let before = lines.len();
    match &installation.restore {
        Restore::NotPossible => {}
        Restore::Offered => {
            let text = "Se puede volver a la tabla de particiones de antes, con r.";
            lines.push(Line::raw(text));
        }
        Restore::Running => lines.push(Line::raw("Restaurando…")),
        Restore::Finished(disks) => {
            let all = installation.lost.is_empty() && disks.iter().all(|(_, r)| r.is_ok());
            if all {
                let text = "Las tablas quedaron como antes.";
                lines.push(Line::styled(text, app.theme.accent));
            } else {
                lines.extend(disks.iter().map(|(disk, result)| match result {
                    Ok(()) => Line::styled(format!("{disk} quedó como antes."), app.theme.accent),
                    Err(error) => {
                        let text = format!("{disk}: no se pudo restaurar: {error}");
                        Line::styled(text, app.theme.lost)
                    }
                }));
            }
        }
    }
    if installation.step == Step::Partitions {
        lines.extend(installation.lost.iter().map(|disk| {
            let text =
                format!("{disk} no tenía tabla de particiones, así que no se puede volver atrás.");
            Line::styled(text, app.theme.lost)
        }));
    }
    let backups = installation.backups();
    if !installation.nothing_written() && !backups.is_empty() {
        lines.push(Line::raw("Copias de las tablas anteriores:"));
        let files = backups.iter();
        lines.extend(files.map(|b| Line::raw(format!("  {}  {}", b.path, b.dump.display()))));
    }
    if lines.len() > before {
        lines.insert(before, Line::default());
    }
}
