//! The disks on the left, the partitions of the chosen one on the right.

use octopus_core::disk::{Content, Health, LockReason};
use octopus_core::draft::{Action, DiskDraft, PartDraft};
use octopus_core::rules::can_continue;
use octopus_core::size::format_size;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect, Size};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{block, keys};
use crate::app::{App, Focus, Row};
use crate::text;

/// The bar, an empty line and the column names.
const ABOVE_ROWS: u16 = 3;

pub enum Hit {
    Disk(usize),
    Row(usize),
}

struct Areas {
    list: Rect,
    table: Rect,
    status: Rect,
    keys: Rect,
}

fn areas(size: Size) -> Areas {
    let whole = Rect::new(0, 0, size.width, size.height);
    let [_, body, status, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(3),
        Constraint::Length(2),
    ])
    .areas(whole);
    let list_width = if size.width >= 120 { 38 } else { 28 };
    let [list, table] =
        Layout::horizontal([Constraint::Length(list_width), Constraint::Fill(1)]).areas(body);
    Areas {
        list,
        table,
        status,
        keys,
    }
}

fn inside(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

fn rows_area(table: Rect) -> Rect {
    let inner = inside(table);
    Rect {
        y: inner.y + ABOVE_ROWS,
        height: inner.height.saturating_sub(ABOVE_ROWS),
        ..inner
    }
}

/// How many lines to skip so the last wanted line is visible.
fn offset(last_wanted: usize, height: u16) -> usize {
    (last_wanted + 1).saturating_sub(height.into())
}

/// What is under the mouse.
pub fn hit(app: &App, size: Size, x: u16, y: u16) -> Option<Hit> {
    let areas = areas(size);
    let mouse = Position::new(x, y);
    let list = inside(areas.list);
    if list.contains(mouse) {
        let (lines, skip) = disk_list(app, list);
        let line = usize::from(y - list.y) + skip;
        return lines.get(line)?.0.map(Hit::Disk);
    }
    let table = rows_area(areas.table);
    if table.contains(mouse) {
        let row = usize::from(y - table.y) + offset(app.row, table.height);
        return (row < app.rows().len()).then_some(Hit::Row(row));
    }
    None
}

pub fn draw(frame: &mut Frame, app: &App) {
    let areas = areas(frame.area().as_size());

    let title = "Discos".to_string();
    let list = inside(areas.list);
    frame.render_widget(block(app, title, app.focus == Focus::Disks), areas.list);
    let (lines, skip) = disk_list(app, list);
    let lines: Vec<Line> = lines.into_iter().skip(skip).map(|(_, line)| line).collect();
    frame.render_widget(Paragraph::new(lines), list);

    match app.current_disk() {
        Some(disk) => draw_table(frame, app, disk, areas.table),
        None => {
            frame.render_widget(block(app, "Particiones".into(), false), areas.table);
            let text = "No hay discos para mostrar. Conectá uno y tocá F5.";
            let area = inside(areas.table);
            frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
        }
    }

    draw_status(frame, app, areas.status);
    let help = [
        keys(
            app,
            &[
                ("n", "nueva"),
                ("e", "editar"),
                ("d", "borrar"),
                ("v", "mirar"),
                ("t", "tabla nueva"),
                ("L", "candado"),
            ],
        ),
        keys(
            app,
            &[
                ("u", "deshacer"),
                ("r", "rehacer"),
                ("F5", "releer"),
                ("Tab", "zona"),
                ("F1", "ayuda"),
                ("Esc", "volver"),
                ("→", "seguir"),
            ],
        ),
    ];
    frame.render_widget(Paragraph::new(help.to_vec()), areas.keys);
}

/// Every line with the disk it belongs to, and how many to skip.
fn disk_list<'a>(app: &App, area: Rect) -> (Vec<(Option<usize>, Line<'a>)>, usize) {
    let width = usize::from(area.width);
    let mut lines = Vec::new();
    let mut last_wanted = 0;
    if app.unknown_stick {
        let pieces = text::wrap(text::UNKNOWN_STICK, width, 0).into_iter();
        lines.extend(pieces.map(|piece| (None, Line::styled(piece, app.theme.lost))));
    }
    for (index, d) in app.draft().disks.iter().enumerate() {
        let disk = &d.disk;
        let selected = index == app.disk;
        let mark = if selected { "► " } else { "  " };
        let kind = text::disk_kind(&disk.kind);
        let model = text::fit(text::model(disk), width.saturating_sub(7));
        let style = match (selected, app.focus) {
            (true, Focus::Disks) => app.theme.selected,
            _ => Style::new(),
        };
        let first = Line::styled(format!("{mark}{model}{}", text::fit(kind, 5)), style);
        lines.push((Some(index), first));
        let mut second = format_size(disk.id.size_bytes);
        if let Some(serial) = &disk.id.serial {
            second += &format!(" · {}", serial.trim());
        }
        let second = text::fit(&second, width.saturating_sub(2));
        lines.push((
            Some(index),
            Line::styled(format!("  {second}"), app.theme.dim),
        ));
        let mut warnings = Vec::new();
        if disk.health == Health::Failing {
            warnings.push(("está fallando", app.theme.lost));
        }
        let mut parts = disk.table.partitions.iter();
        if disk.in_use.is_some() || parts.any(|p| p.in_use.is_some()) {
            warnings.push(("en uso", app.theme.created));
        }
        if disk.removable {
            warnings.push(("extraíble", app.theme.created));
        }
        if !warnings.is_empty() {
            let spans = warnings
                .into_iter()
                .map(|(word, style)| Span::styled(format!(" {word}"), style));
            lines.push((Some(index), Line::from_iter(spans)));
        }
        if selected {
            last_wanted = lines.len() - 1;
        }
    }
    for disk in app.unreadable() {
        let text = format!("  {}: no se pudo leer: {}", disk.path, disk.reason);
        let pieces = text::wrap(&text, width, 2).into_iter();
        lines.extend(pieces.map(|piece| (None, Line::styled(piece, app.theme.dim))));
    }
    let skip = offset(last_wanted, area.height);
    (lines, skip)
}

fn draw_table(frame: &mut Frame, app: &App, disk: &DiskDraft, area: Rect) {
    let kind = if disk.new_table {
        "GPT nueva"
    } else {
        text::table_kind(&disk.disk.table.kind)
    };
    let size = format_size(disk.disk.id.size_bytes);
    let title = format!("{} · {size} · {kind}", text::model(&disk.disk));
    let active = app.focus == Focus::Table;
    frame.render_widget(block(app, title, active), area);

    let inner = inside(area);
    let names = columns(
        inner.width,
        ["N", "Tamaño", "Formato", "Montaje", "Acción", "Etiqueta"],
    );
    let above = vec![
        bar(app, disk, usize::from(inner.width)),
        Line::default(),
        Line::styled(format!("  {names}"), app.theme.dim),
    ];
    frame.render_widget(Paragraph::new(above), inner);

    let area = rows_area(area);
    let rows = app.rows();
    let lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(offset(app.row, area.height))
        .map(|(index, row)| {
            let selected = index == app.row;
            let mark = if selected { "► " } else { "  " };
            let (mut cells, style) = cells(app, disk, row);
            if area.width < 80
                && let Row::Part(index) = row
                && let Some(short) = short_lock(disk, &disk.parts[*index])
            {
                cells[4] = short.into();
            }
            let cells = columns(area.width, cells.each_ref().map(String::as_str));
            let style = if selected && active {
                style.patch(app.theme.selected)
            } else {
                style
            };
            Line::styled(format!("{mark}{cells}"), style)
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

/// The same as in a wide window, in 17 letters.
fn short_lock(disk: &DiskDraft, part: &PartDraft) -> Option<&'static str> {
    let unreadable = *part.part.lock.as_ref()? == LockReason::Unreadable;
    let locked = disk.is_locked(part.part.number);
    match (part.action, locked, unreadable) {
        (Action::Create, ..) => None,
        (Action::Keep, true, false) => Some("candado Windows"),
        (Action::Keep, true, true) => Some("candado ilegible"),
        (Action::Keep, false, false) => Some("conservar Windows"),
        (Action::Keep, false, true) => Some("conservar"),
        (Action::Format, _, false) => Some("borrar Windows"),
        (Action::Format, _, true) => Some("formatear"),
    }
}

/// Lays the cells out; the last two share what is left.
fn columns(width: u16, cells: [&str; 6]) -> String {
    let rest = usize::from(width).saturating_sub(2 + 4 + 9 + 8 + 9);
    let label = if rest >= 40 { rest - 33 } else { 0 };
    let widths = [4, 9, 8, 9, rest - label, label];
    let cells = cells.iter().zip(widths);
    // always one space between a long text and the next column
    cells
        .map(|(text, w)| match w {
            0 => String::new(),
            _ => text::fit(text, w - 1) + " ",
        })
        .collect()
}

/// What fills a disk that has no partitions and will stay that way.
fn whole_content(disk: &DiskDraft) -> Option<&Content> {
    disk.disk.content.as_ref().filter(|_| !disk.new_table)
}

fn cells(app: &App, disk: &DiskDraft, row: &Row) -> ([String; 6], Style) {
    let bytes = |sectors: u64| format_size(sectors * disk.disk.sector_size);
    match row {
        Row::Free(space) if let Some(content) = whole_content(disk) => (
            [
                "—".into(),
                bytes(space.size),
                text::filesystem(Some(&content.fs)).into(),
                "—".into(),
                "disco entero".into(),
                content.label.clone().unwrap_or_default(),
            ],
            Style::new(),
        ),
        Row::Free(space) => (
            [
                "—".into(),
                bytes(space.size),
                "libre".into(),
                String::new(),
                String::new(),
                String::new(),
            ],
            app.theme.dim,
        ),
        Row::Part(index) => {
            let p = &disk.parts[*index];
            let number = p.part.number;
            let locked = disk.is_locked(number);
            let (action, style) = match (p.action, &p.part.lock) {
                (Action::Create, _) => ("crear".to_string(), app.theme.created),
                (Action::Format, Some(lock)) => (
                    format!("formatear, se pierde: {}", text::lock(lock)),
                    app.theme.lost,
                ),
                (Action::Format, None) => ("formatear".into(), app.theme.lost),
                (Action::Keep, Some(lock)) if locked => {
                    (format!("candado: {}", text::lock(lock)), Style::new())
                }
                (Action::Keep, Some(lock)) => {
                    (format!("conservar: {}", text::lock(lock)), Style::new())
                }
                (Action::Keep, None) => ("conservar".into(), Style::new()),
            };
            let cells = [
                number.to_string(),
                bytes(p.part.size),
                text::filesystem(p.fs.as_ref()).into(),
                p.mount.clone().unwrap_or_else(|| "—".into()),
                action,
                p.label.clone().unwrap_or_default(),
            ];
            (cells, style)
        }
    }
}

/// The disk to scale. Every piece is at least visible.
fn bar<'a>(app: &App, disk: &DiskDraft, width: usize) -> Line<'a> {
    let rows = app.rows();
    let sectors = |row: &Row| match row {
        Row::Part(index) => disk.parts[*index].part.size,
        Row::Free(space) => space.size,
    };
    let sizes: Vec<u64> = rows.iter().map(sectors).collect();
    let widths = proportions(&sizes, width);
    let spans = rows
        .iter()
        .zip(widths)
        .enumerate()
        .map(|(index, (row, w))| {
            let (_, mut style) = cells(app, disk, row);
            if index == app.row && app.focus == Focus::Table {
                style = app.theme.accent;
            }
            let fill = if matches!(row, Row::Free(_)) && whole_content(disk).is_none() {
                "░"
            } else {
                "█"
            };
            // a gap tells neighbours apart
            let gap = usize::from(w > 1);
            Span::styled(fill.repeat(w - gap) + &" ".repeat(gap), style)
        });
    Line::from_iter(spans)
}

fn proportions(sizes: &[u64], width: usize) -> Vec<usize> {
    let total: u128 = sizes.iter().map(|s| u128::from(*s)).sum();
    let least = if sizes.len() * 2 <= width { 2 } else { 1 };
    let mut widths: Vec<usize> = sizes
        .iter()
        .map(|s| ((u128::from(*s) * width as u128 / total.max(1)) as usize).max(least))
        .collect();
    // rounding and the minimum are paid by, or given to, the widest
    let used: usize = widths.iter().sum();
    if let Some(widest) = widths.iter_mut().max() {
        *widest = (*widest + width).saturating_sub(used).max(1);
    }
    widths
}

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let draft = app.draft();
    let created = draft
        .disks
        .iter()
        .flat_map(|d| &d.parts)
        .filter(|p| p.action == Action::Create)
        .count();
    let deleted: usize = draft.disks.iter().map(|d| d.deleted.len()).sum();
    let counts = Line::from(vec![
        Span::raw(format!(" Nuevas: {created}  ")),
        Span::styled(
            format!("Borradas: {deleted}"),
            if deleted > 0 {
                app.theme.lost
            } else {
                Style::new()
            },
        ),
    ]);
    let (text, style) = match &app.message {
        Some(message) => (message.clone(), app.theme.accent),
        None if can_continue(draft) => (text::problems(draft), Style::new()),
        None => (text::problems(draft), app.theme.created),
    };
    let [first, second] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(2)]).areas(area);
    frame.render_widget(counts, first);
    let second = Rect {
        x: second.x + 1,
        width: second.width - 2,
        ..second
    };
    let text = Paragraph::new(text).style(style).wrap(Wrap { trim: true });
    frame.render_widget(text, second);
}
