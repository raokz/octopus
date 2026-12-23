//! Language, keyboard and time zone.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::page::Page;
use crate::app::{App, Mode};
use crate::text;
use crate::wizard::{KEYBOARD, LANGUAGE, TIMEZONE, TRIAL};

const SHOWN_ZONES: usize = 5;

pub fn page(app: &App) -> Page<'_> {
    let wizard = &app.wizard;
    let system = &wizard.system;
    let row = |field: usize, name: &str, value: String| {
        let active = wizard.field == field;
        let mark = if active { "► " } else { "  " };
        let style = if active {
            app.theme.accent
        } else {
            Style::new()
        };
        let line = vec![
            Span::styled(format!("{mark}{}", text::fit(name, 18)), style),
            Span::raw(value),
        ];
        (Some(field), Line::from(line))
    };
    let blank = || (None, Line::default());
    let options = |field: usize, value: String| match wizard.field == field {
        true => format!("◄ {value} ►"),
        false => value,
    };
    let cursor = |field: usize| if wizard.field == field { "█" } else { "" };

    let mut lines = vec![
        blank(),
        row(
            LANGUAGE,
            "Idioma",
            options(LANGUAGE, text::language(&system.locale)),
        ),
        blank(),
        row(
            KEYBOARD,
            "Teclado",
            options(KEYBOARD, system.keyboard.name.clone()),
        ),
        blank(),
        row(
            TIMEZONE,
            "Zona horaria",
            options(TIMEZONE, system.timezone.clone()),
        ),
    ];
    if wizard.field == TIMEZONE {
        let search = format!("{}buscar: {}█", " ".repeat(20), wizard.filter);
        lines.push((None, Line::styled(search, app.theme.dim)));
        let found = app.found_timezones();
        let others = found.iter().filter(|zone| **zone != system.timezone);
        lines.extend(others.take(SHOWN_ZONES).map(|zone| {
            let zone = format!("{}{zone}", " ".repeat(22));
            (None, Line::styled(zone, app.theme.dim))
        }));
        if found.is_empty() {
            let none = format!("{}ninguna con ese nombre", " ".repeat(22));
            lines.push((None, Line::styled(none, app.theme.lost)));
        }
    }
    lines.push(blank());
    let trial = format!("{}{}", wizard.trial, cursor(TRIAL));
    lines.push(row(TRIAL, "Probar el teclado", trial));

    let mut notes = Vec::new();
    if app.mode == Mode::Preview {
        notes.push(Line::styled(text::PREVIEW, app.theme.created));
    }
    notes.extend(keyboard_note(app));
    for warning in text::machine_warnings(&app.setup.machine) {
        notes.push(Line::styled(warning, app.theme.created));
    }
    Page {
        title: "Idioma, teclado y hora".into(),
        lines,
        notes,
        keys: vec![
            ("↑↓", "campo"),
            ("←→", "cambiar"),
            ("Enter", "seguir"),
            ("F1", "ayuda"),
            ("Esc", "salir"),
        ],
    }
}

/// Octopus does not change the keyboard of the live system, so what is typed
/// here could come out different there.
pub fn keyboard_note(app: &App) -> Option<Line<'static>> {
    let live = app.setup.keyboard.as_ref()?;
    let chosen = &app.wizard.system.keyboard;
    (*live != chosen.layout).then(|| {
        let text = format!(
            "Acá el teclado está en “{live}” y el sistema nuevo va a usar “{}”.",
            chosen.layout
        );
        Line::styled(text, app.theme.created)
    })
}
