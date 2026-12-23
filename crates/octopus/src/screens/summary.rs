//! What is going to happen, and the phrase that accepts it.

use octopus_core::confirm::confirmation_phrase;
use octopus_core::disk::Partition;
use octopus_core::draft::{Action, DiskDraft};
use octopus_core::plan::InstallPlan;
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

/// Where the partition number starts, and lines that continue another one.
const INDENT: usize = 16;

struct Areas {
    list: Rect,
    prompt: Rect,
    keys: Rect,
}

fn areas(app: &App, size: Size) -> Areas {
    let phrase = confirmation_phrase(app.draft()).chars().count();
    // the sentence with the phrase, what is typed and a notice
    let width = usize::from(size.width).saturating_sub(10).max(1);
    let sentence = (phrase + 30).div_ceil(width).min(10);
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
    lines(app, size.width).len().saturating_sub(height.into())
}

pub fn draw(frame: &mut Frame, app: &App) {
    let size = frame.area().as_size();
    let areas = areas(app, size);
    let scroll = app.scroll.min(max_scroll(app, size));
    let mut frame_block = block(app, "Esto es lo que va a pasar".into(), false);
    if scroll < max_scroll(app, size) {
        frame_block = frame_block.title_bottom(Line::styled(" ↓ hay más ", app.theme.accent));
    }
    let list = Paragraph::new(lines(app, size.width))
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
        &[
            ("↑↓", "recorrer"),
            ("F5", "comprobar de nuevo"),
            ("Enter", "empezar"),
            ("Esc", "volver"),
        ],
    );
    frame.render_widget(help, areas.keys);
}

/// Every line fits, so none of what is lost can end up outside the window.
fn lines<'a>(app: &App, width: u16) -> Vec<Line<'a>> {
    let width = usize::from(width.saturating_sub(2));
    let mut lines = Vec::new();
    for disk in &app.draft().disks {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        disk_lines(app, disk, &mut lines);
    }
    if let Some(plan) = app.plan() {
        lines.push(Line::default());
        plan_lines(app, &plan, &mut lines);
    }
    let warnings = check(app.draft());
    if !warnings.is_empty() {
        lines.push(Line::default());
    }
    for warning in &warnings {
        let text = format!(" Aviso: {}", text::problem(warning, app.draft()));
        lines.push(Line::styled(text, app.theme.created));
    }
    let wrapped = lines.into_iter().flat_map(|line| {
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        let pieces = text::wrap(&text, width, INDENT).into_iter();
        pieces.map(move |piece| Line::styled(piece, line.style))
    });
    wrapped.collect()
}

fn disk_lines(app: &App, d: &DiskDraft, lines: &mut Vec<Line<'_>>) {
    let disk = &d.disk;
    let mut header = format!(" {}", text::model(disk));
    if let Some(serial) = &disk.id.serial {
        header += &format!(" · {}", serial.trim());
    }
    header += &format!(" · {} · {}", format_size(disk.id.size_bytes), disk.path);
    lines.push(Line::styled(header, app.theme.accent));
    let loss = |what: Vec<String>| {
        let what: Vec<_> = what.into_iter().filter(|w| !w.is_empty()).collect();
        let text = format!("{}se pierde: {}", " ".repeat(INDENT), what.join(", "));
        Line::styled(text, app.theme.lost)
    };
    let lock = |part: &Partition| part.lock.as_ref().map_or("", text::lock).to_string();
    if d.new_table {
        let text = "   TABLA NUEVA: se pierde todo lo que haya en este disco";
        lines.push(Line::styled(text, app.theme.lost));
        lines.extend(disk.content.iter().map(|c| loss(vec![text::content(c)])));
    }
    let row = |action: &str, part: &Partition, fs: &str, rest: &str, style: Style| {
        let size = format_size(part.size * disk.sector_size);
        let text = format!(
            "   {}{}{}{} {rest}",
            text::fit(action, 13),
            text::fit(&part.number.to_string(), 4),
            text::fit(&size, 10),
            text::fit(fs, fs.chars().count().max(8)),
        );
        Line::styled(text.trim_end().to_string(), style)
    };
    for part in &d.deleted {
        let rest = [lock(part), text::label(part.label.as_deref())].join("  ");
        let fs = text::filesystem(part.fs.as_ref());
        lines.push(row("BORRAR", part, fs, rest.trim(), app.theme.lost));
    }
    let mut parts: Vec<_> = d.parts.iter().collect();
    parts.sort_by_key(|p| p.part.start);
    for p in parts {
        let fs = text::filesystem(p.fs.as_ref());
        let mut mount = p.mount.clone().unwrap_or_default();
        if let Some(subvol) = &p.subvol {
            mount += &format!(" (subvolumen {subvol})");
        }
        let rest = format!("{mount}  {}", text::label(p.label.as_deref()));
        let (action, style) = match p.action {
            Action::Keep => ("se conserva", Style::new()),
            Action::Create => ("crear", app.theme.created),
            Action::Format => ("FORMATEAR", app.theme.lost),
        };
        lines.push(row(action, &p.part, fs, rest.trim(), style));
        if p.action == Action::Format {
            let old = text::filesystem(p.part.fs.as_ref());
            let label = text::label(p.part.label.as_deref());
            lines.push(loss(vec![old.into(), lock(&p.part), label]));
        }
    }
}

/// Everything that is not a partition.
fn plan_lines(app: &App, plan: &InstallPlan, lines: &mut Vec<Line<'_>>) {
    let title = |text: &str| Line::styled(format!(" {text}"), app.theme.accent);
    let row = |name: &str, what: String| Line::raw(format!("   {}{what}", text::fit(name, 13)));
    let catalog = &app.setup.catalog;
    let name = |id: &str| catalog.component(id).map_or(id.into(), |c| c.name.clone());
    let system = &plan.system;

    lines.push(title("Sistema"));
    lines.push(row("Idioma", text::language(&system.locale)));
    let keyboard = &system.keyboard;
    let codes = format!(
        "{} ({}, {})",
        keyboard.name, keyboard.layout, keyboard.console
    );
    lines.push(row("Teclado", codes));
    lines.push(row("Hora", system.timezone.clone()));
    lines.push(row("Equipo", system.hostname.clone()));
    lines.push(row("Compositor", name(&plan.compositor)));
    let shell = plan.shell.as_deref().map_or("Sin shell".into(), name);
    lines.push(row("Shell", shell));
    lines.push(match &app.checked {
        None => row("Paquetes", "calculando…".into()),
        Some(Ok(resolved)) => {
            let size = format_size(resolved.download_bytes);
            let count = resolved.packages.len();
            row("Paquetes", format!("{count}, {size} para bajar"))
        }
        Some(Err(error)) => row("Paquetes", text::preflight_error(error)).style(app.theme.lost),
    });
    lines.push(row("Servicios", catalog.services.join(", ")));
    lines.push(row(
        "Arranque",
        "Limine, con una entrada nueva en la placa".into(),
    ));
    if plan.windows_boot.is_some() {
        lines.push(row(
            "Windows",
            "se suma al menú de arranque; su partición no se toca".into(),
        ));
        let clock = "queda en hora local, para que Windows no la muestre corrida";
        lines.push(row("Reloj", clock.into()));
    }

    lines.push(Line::default());
    lines.push(title("Usuario"));
    let user = &plan.user;
    lines.push(row(
        "Nombre",
        format!("{}, administra con sudo (grupo wheel)", user.name),
    ));
    lines.push(row("root", "recibe la misma contraseña".into()));
    let login = match user.autologin {
        true => "entra sin contraseña al encender",
        false => "pide la contraseña",
    };
    lines.push(row("Entrada", login.into()));
    match user.reuse {
        Some(owner) => {
            let folder = format!(
                "se usa /home/{}, que ya existe: no se pisa ningún archivo y sigue siendo del \
                 usuario {}",
                user.name, owner.uid
            );
            lines.push(row("Carpeta", folder));
            let mango = "si ya hay una configuración, pasa a llamarse mango.bak-AAAAMMDD-HHMMSS";
            lines.push(row("Mango", mango.into()));
            let links = "si .config lleva a un lugar que no existe, se renombra igual";
            lines.push(row("Enlaces", links.into()));
        }
        None => lines.push(row("Carpeta", format!("se crea /home/{}", user.name))),
    }
    if user.cache_on_root {
        let cache = format!(
            "~/.cache va en el disco del sistema: /var/cache/home-{}",
            user.name
        );
        lines.push(row("Caché", cache));
    }
}
