//! What is going to happen, and the phrase that accepts it.

use octopus_core::confirm::confirmation_phrase;
use octopus_core::disk::Partition;
use octopus_core::draft::{Action, DiskDraft};
use octopus_core::rules::check;
use octopus_core::size::format_size;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{block, keys};
use crate::app::App;
use crate::text;

struct Areas {
    list: Rect,
    prompt: Rect,
    keys: Rect,
}

fn areas(app: &App, size: Size) -> Areas {
    let phrase = confirmation_phrase(app.draft()).chars().count();
    // the sentence with the phrase, what is typed and a notice
    let sentence = (phrase + 30).div_ceil(usize::from(size.width) - 10);
    let whole = Rect::new(0, 0, size.width, size.height);
    let [_, list, prompt, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(sentence as u16 + 2),
        Constraint::Length(1),
    ])
    .areas(whole);
    Areas { list, prompt, keys }
}

pub fn max_scroll(app: &App, size: Size) -> usize {
    let height = areas(app, size).list.height.saturating_sub(2);
    lines(app).len().saturating_sub(height.into())
}

pub fn draw(frame: &mut Frame, app: &App) {
    let size = frame.area().as_size();
    let areas = areas(app, size);
    let scroll = app.scroll.min(max_scroll(app, size));
    let mut frame_block = block(app, "Esto es lo que va a pasar".into(), false);
    if scroll < max_scroll(app, size) {
        frame_block = frame_block.title_bottom(Line::styled(" ↓ hay más ", app.theme.accent));
    }
    let list = Paragraph::new(lines(app))
        .block(frame_block)
        .scroll((scroll as u16, 0));
    frame.render_widget(list, areas.list);

    let phrase = confirmation_phrase(app.draft());
    let losing = phrase != "INSTALAR";
    let strong = if losing {
        app.theme.lost
    } else {
        app.theme.accent
    };
    let width = usize::from(size.width) - 6;
    let typed: Vec<char> = app.phrase.chars().collect();
    let typed: String = typed[typed.len().saturating_sub(width)..].iter().collect();
    let mut prompt = vec![
        Line::from(vec![
            Span::raw("Para empezar, escribí: "),
            Span::styled(phrase, strong),
        ]),
        Line::from(vec![
            Span::styled("> ", app.theme.accent),
            Span::raw(typed),
            Span::raw("█"),
        ]),
    ];
    if let Some(message) = &app.message {
        prompt.push(Line::styled(message.clone(), app.theme.accent));
    }
    let area = Rect {
        x: areas.prompt.x + 1,
        width: areas.prompt.width - 2,
        ..areas.prompt
    };
    frame.render_widget(Paragraph::new(prompt).wrap(Wrap { trim: true }), area);
    let help = keys(
        app,
        &[("↑↓", "recorrer"), ("Enter", "empezar"), ("Esc", "volver")],
    );
    frame.render_widget(help, areas.keys);
}

fn lines<'a>(app: &App) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    for disk in &app.draft().disks {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        disk_lines(app, disk, &mut lines);
    }
    let warnings = check(app.draft());
    if !warnings.is_empty() {
        lines.push(Line::default());
    }
    for warning in &warnings {
        let text = format!(" Aviso: {}", text::problem(warning, app.draft()));
        lines.push(Line::styled(text, app.theme.created));
    }
    lines
}

fn disk_lines(app: &App, d: &DiskDraft, lines: &mut Vec<Line<'_>>) {
    let disk = &d.disk;
    let mut header = format!(" {}", text::model(disk));
    if let Some(serial) = &disk.id.serial {
        header += &format!(" · {}", serial.trim());
    }
    header += &format!(" · {} · {}", format_size(disk.id.size_bytes), disk.path);
    lines.push(Line::styled(header, app.theme.accent));
    if d.new_table {
        let text = "   TABLA NUEVA: se pierde todo lo que haya en este disco";
        lines.push(Line::styled(text, app.theme.lost));
    }
    let row = |action: &str, part: &Partition, fs: &str, rest: &str, style: Style| {
        let size = format_size(part.size * disk.sector_size);
        let text = format!(
            "   {}{}{}{}{rest}",
            text::fit(action, 13),
            text::fit(&part.number.to_string(), 4),
            text::fit(&size, 10),
            text::fit(fs, 15),
        );
        Line::styled(text, style)
    };
    let label = |label: &Option<String>| match label.as_deref().map(str::trim) {
        Some(label) if !label.is_empty() => format!("  “{label}”"),
        _ => String::new(),
    };
    for part in &d.deleted {
        let mut rest = label(&part.label);
        if let Some(lock) = &part.lock {
            rest += &format!("  {}", text::lock(lock));
        }
        let fs = text::filesystem(part.fs.as_ref());
        lines.push(row("BORRAR", part, fs, rest.trim_start(), app.theme.lost));
    }
    let mut parts: Vec<_> = d.parts.iter().collect();
    parts.sort_by_key(|p| p.part.start);
    for p in parts {
        let fs = text::filesystem(p.fs.as_ref());
        let rest = p.mount.clone().unwrap_or_default() + &label(&p.label);
        let rest = rest.trim_start();
        lines.push(match p.action {
            Action::Keep => row("se conserva", &p.part, fs, rest, Style::new()),
            Action::Create => row("crear", &p.part, fs, rest, app.theme.created),
            Action::Format => {
                let change = format!("{} → {fs}", text::filesystem(p.part.fs.as_ref()));
                let old = match label(&p.part.label).trim() {
                    "" => String::new(),
                    old => format!("  se pierde {old}"),
                };
                let rest = format!("{rest}{old}");
                row(
                    "FORMATEAR",
                    &p.part,
                    &change,
                    rest.trim_start(),
                    app.theme.lost,
                )
            }
        });
    }
}
