//! The compositor and the shell.

use octopus_core::component::Kind;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::page::Page;
use crate::app::App;
use crate::text;

pub fn page(app: &App) -> Page<'_> {
    let wizard = &app.wizard;
    let heading = |name: &'static str| (None, Line::styled(format!(" {name}"), app.theme.accent));
    let mut lines = vec![(None, Line::default()), heading("Compositor")];
    for (index, option) in app.software().into_iter().enumerate() {
        let (name, detail, chosen) = match option {
            None => {
                lines.extend([(None, Line::default()), heading("Shell")]);
                let detail = "Mango solo, sin barra ni paneles".to_string();
                ("Sin shell", detail, wizard.shell.is_none())
            }
            Some(one) => {
                let chosen = match one.kind {
                    Kind::Compositor => one.id == wizard.compositor,
                    Kind::Shell => wizard.shell.as_ref() == Some(&one.id),
                };
                let detail = match one.available {
                    true => one.description.clone(),
                    false => format!("{}: todavía no disponible", one.description),
                };
                (one.name.as_str(), detail, chosen)
            }
        };
        let active = index == wizard.field;
        let mark = if active { "►" } else { " " };
        let dot = if chosen { "(•)" } else { "( )" };
        let dim = option.is_some_and(|one| !one.available);
        let style = match (active, dim) {
            (true, _) => app.theme.accent,
            (_, true) => app.theme.dim,
            _ => Style::new(),
        };
        let line = vec![
            Span::styled(format!(" {mark} {dot} {}", text::fit(name, 12)), style),
            Span::styled(detail, app.theme.dim),
        ];
        lines.push((Some(index), Line::from(line)));
    }
    let note = "Se instala lo mínimo: Arch, los repositorios de CachyOS y lo que necesita Mango.";
    Page {
        title: "Escritorio".into(),
        lines,
        notes: vec![Line::styled(note, app.theme.dim)],
        keys: vec![
            ("↑↓", "moverse"),
            ("Espacio", "elegir"),
            ("Enter", "seguir"),
            ("F1", "ayuda"),
            ("Esc", "volver"),
        ],
    }
}
