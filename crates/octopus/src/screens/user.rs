//! The account and the name of the computer.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::locale::keyboard_note;
use super::page::Page;
use crate::app::App;
use crate::text;
use crate::wizard::{AUTOLOGIN, HOSTNAME, Homes, NAME, PASSWORD, REPEAT};

pub fn page(app: &App) -> Page<'_> {
    let wizard = &app.wizard;
    let row = |field: usize, name: &str, value: String| {
        let active = wizard.field == field;
        let (mark, style) = match active {
            true => ("► ", app.theme.accent),
            false => ("  ", Style::new()),
        };
        let cursor = if active && field != AUTOLOGIN {
            "█"
        } else {
            ""
        };
        let line = vec![
            Span::styled(format!("{mark}{}", text::fit(name, 24)), style),
            Span::raw(value),
            Span::raw(cursor),
        ];
        (Some(field), Line::from(line))
    };
    let secret = |text: &str| match wizard.visible {
        true => text.to_string(),
        false => "•".repeat(text.chars().count()),
    };
    let blank = || (None, Line::default());
    let autologin = if wizard.autologin {
        "[x] sí"
    } else {
        "[ ] no"
    };
    let lines = vec![
        blank(),
        row(NAME, "Nombre de usuario", wizard.user_name.clone()),
        row(PASSWORD, "Contraseña", secret(&wizard.password)),
        row(REPEAT, "Repetir la contraseña", secret(&wizard.repeat)),
        blank(),
        row(
            HOSTNAME,
            "Nombre del equipo",
            wizard.system.hostname.clone(),
        ),
        blank(),
        row(AUTOLOGIN, "Entrar sin contraseña", autologin.into()),
    ];
    let mut notes: Vec<Line> = keyboard_note(app).into_iter().collect();
    if wizard.homes == Homes::Reading {
        notes.push(Line::styled(
            "Mirando las carpetas de /home…",
            app.theme.dim,
        ));
    }
    let note = "Administra con sudo y su contraseña. root recibe la misma, por si hay que arreglar algo al arrancar.";
    notes.push(Line::styled(note, app.theme.dim));
    Page {
        title: "Usuario".into(),
        lines,
        notes,
        keys: vec![
            ("↑↓", "campo"),
            (
                "F2",
                if wizard.visible {
                    "ocultar"
                } else {
                    "ver contraseña"
                },
            ),
            ("Espacio", "marcar"),
            ("Enter", "seguir"),
            ("Esc", "volver"),
        ],
    }
}
