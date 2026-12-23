//! Whether there is internet.

use ratatui::text::Line;

use super::page::Page;
use crate::app::App;
use crate::wizard::Network;

pub fn page(app: &App) -> Page<'_> {
    let line = |text: &'static str, style| (None, Line::styled(format!(" {text}"), style));
    let plain = ratatui::style::Style::new();
    let mut lines = vec![(None, Line::default())];
    match app.wizard.network {
        Network::Checking => lines.push(line("Probando la conexión…", plain)),
        Network::Online => {
            lines.push(line("Hay internet.", app.theme.accent));
            lines.push((None, Line::default()));
            lines.push(line("Los paquetes se bajan durante la instalación.", plain));
        }
        Network::Offline => {
            lines.push(line("No hay internet.", app.theme.lost));
            lines.push((None, Line::default()));
            lines.push(line(
                "Con cable: revisá que esté conectado y tocá F5.",
                plain,
            ));
            lines.push(line(
                "Con Wi-Fi: tocá w, elegí la red en nmtui y volvé.",
                plain,
            ));
        }
    }
    Page {
        title: "Red".into(),
        lines,
        notes: Vec::new(),
        keys: vec![
            ("w", "Wi-Fi (nmtui)"),
            ("F5", "probar de nuevo"),
            ("Enter", "seguir"),
            ("Esc", "volver"),
        ],
    }
}
