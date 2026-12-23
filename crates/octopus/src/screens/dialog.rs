//! The windows that open over a screen.

use octopus_core::size::format_size;
use octopus_system::journal::Unfinished;
use octopus_system::peek::PeekResult;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use super::{block, keys};
use crate::app::{App, Dialog, PHRASE, Question, Screen};
use crate::form::{FieldKind, Form};
use crate::text;

const WIDTH: u16 = 68;
const HELP: [(&str, &str); 13] = [
    ("Flechas, hjkl", "moverse; → desde la tabla, seguir"),
    ("Tab", "pasar de los discos a las particiones"),
    ("Enter", "crear en lo libre, editar lo que existe"),
    ("n", "partición nueva en el espacio libre elegido"),
    ("e", "editar formato, montaje y etiqueta"),
    ("d", "borrar la partición elegida"),
    ("v", "mirar adentro sin escribir nada"),
    ("m", "desmontar lo que abrió el explorador de archivos"),
    ("t", "vaciar el disco y empezar una tabla nueva"),
    ("L", "quitar el candado de una partición de Windows"),
    ("u, r", "deshacer, rehacer"),
    ("F5", "volver a leer los discos"),
    ("Esc, q", "cerrar o volver; salir"),
];

const GENERAL_HELP: [(&str, &str); 7] = [
    ("↑↓, Tab", "pasar de una línea a otra"),
    ("←→", "cambiar lo elegido"),
    ("Espacio", "elegir o marcar"),
    ("F2", "mostrar u ocultar la contraseña"),
    ("Enter", "seguir a la pantalla siguiente"),
    ("Esc", "volver a la anterior sin perder nada"),
    (
        "Ctrl+C",
        "salir; hasta confirmar el resumen no se escribe nada",
    ),
];

pub fn draw(frame: &mut Frame, app: &App, dialog: &Dialog) {
    let (title, mut lines, actions): (String, Vec<Line>, &[(&str, &str)]) = match dialog {
        Dialog::Form(form) => (
            form.title(),
            form_lines(app, form),
            &[
                ("Tab", "campo"),
                ("←→", "opciones"),
                ("Enter", "aceptar"),
                ("Esc", "cancelar"),
            ],
        ),
        Dialog::Unlock {
            number,
            input,
            wrong,
        } => {
            let mut lines = vec![
                Line::raw(format!(
                    "La partición {number} es de Windows o podría serlo. Sin candado se puede \
                     borrar o formatear."
                )),
                Line::default(),
                Line::raw(format!("Para quitarlo, escribí {PHRASE}:")),
                Line::raw(format!("> {input}█")),
            ];
            if *wrong {
                lines.push(Line::styled("No es la palabra pedida.", app.theme.lost));
            }
            (
                "Quitar candado".into(),
                lines,
                &[("Enter", "quitar"), ("Esc", "cancelar")],
            )
        }
        Dialog::Ask(question) => {
            let (title, text) = question_text(app, *question);
            let lines = vec![Line::raw(text)];
            (title.into(), lines, &[("Enter", "sí"), ("Esc", "no")])
        }
        Dialog::Busy(text) => ("Un momento".into(), vec![Line::raw(*text)], &[]),
        Dialog::Contents(found) => (
            "Adentro".into(),
            contents(app, found, frame.area().height),
            &[("Esc", "cerrar")],
        ),
        Dialog::Subvolume {
            options, chosen, ..
        } => {
            let mut lines = vec![
                Line::raw("¿Qué parte de este BTRFS se monta?"),
                Line::default(),
            ];
            let room = usize::from(frame.area().height).saturating_sub(9).max(1);
            let skip = (chosen + 1).saturating_sub(room);
            let shown = options.iter().enumerate().skip(skip).take(room);
            lines.extend(shown.map(|(index, name)| {
                let name = if name.is_empty() { "(raíz)" } else { name };
                let name = text::fit(name, usize::from(WIDTH) - 8);
                match index == *chosen {
                    true => Line::styled(format!("► {}", name.trim_end()), app.theme.accent),
                    false => Line::raw(format!("  {}", name.trim_end())),
                }
            }));
            (
                "Subvolumen".into(),
                lines,
                &[("↑↓", "moverse"), ("Enter", "elegir"), ("Esc", "la raíz")],
            )
        }
        Dialog::Unfinished(before) => (
            "Hay una instalación sin terminar".into(),
            unfinished_lines(before),
            &[("Enter", "entendido")],
        ),
        Dialog::Help => {
            let help: &[(&str, &str)] = match app.screen() {
                Screen::Disks => &HELP,
                _ => &GENERAL_HELP,
            };
            let lines = help.iter().map(|(key, action)| {
                Line::from(vec![
                    Span::styled(text::fit(key, 15), app.theme.accent),
                    Span::raw(*action),
                ])
            });
            ("Ayuda".into(), lines.collect(), &[("Esc", "cerrar")])
        }
    };
    if !actions.is_empty() {
        lines.push(Line::default());
        lines.push(keys(app, actions));
    }

    let screen = frame.area();
    let inner = usize::from(WIDTH - 4);
    let height: usize = lines.iter().map(|l| l.width().div_ceil(inner).max(1)).sum();
    // one spare line: wrapping by words can need more than the letters do
    let long = lines.iter().any(|l| l.width() > inner);
    let height = (height + 2 + usize::from(long)).min(screen.height.into()) as u16;
    let area = Rect {
        x: (screen.width - WIDTH) / 2,
        y: (screen.height - height) / 2,
        width: WIDTH,
        height,
    };
    frame.render_widget(Clear, area);
    let block = block(app, title, true).padding(ratatui::widgets::Padding::horizontal(1));
    let text = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(text, area);
}

fn question_text(app: &App, question: Question) -> (&'static str, String) {
    match question {
        Question::NewTable => {
            let disk = app.current_disk().map(|d| &d.disk);
            let content = disk.and_then(|d| d.content.as_ref()).map(text::content);
            let content = content.map_or(String::new(), |c| format!(": {c}"));
            let disk = disk.map_or("", text::model);
            (
                "Tabla nueva",
                format!(
                    "Se va a perder todo lo que hay en {disk}{content}. Todavía no se escribe nada y se \
                     puede deshacer con u. ¿Vaciarlo?"
                ),
            )
        }
        Question::Reread => (
            "Volver a leer",
            "Se pierden los cambios que hiciste en esta pantalla. ¿Leer los discos de nuevo?"
                .into(),
        ),
        Question::Release { .. } => {
            let place = app.chosen_use().map_or("", |(_, place)| place);
            (
                "Desmontar",
                format!(
                    "Está montada en {place}. Después de desmontarla se leen los discos de nuevo y \
                     se pierden los cambios de esta pantalla. ¿Desmontar?"
                ),
            )
        }
        Question::UseHome { .. } => (
            "Esa carpeta ya existe",
            format!(
                "En /home ya está la carpeta de “{}”. Si la usás, el usuario nuevo queda como su \
                 dueño y no se pisa ningún archivo. Si no, elegí otro nombre. ¿Usarla?",
                app.wizard.user_name
            ),
        ),
        Question::Quit => ("Salir", "No se escribió nada en los discos. ¿Salir?".into()),
    }
}

fn unfinished_lines<'a>(before: &Unfinished) -> Vec<Line<'a>> {
    let step = text::step(before.step);
    let mut lines = vec![Line::raw(format!("Se cortó en el paso “{step}”."))];
    if !before.touched.is_empty() {
        let disks = before.touched.join(", ");
        lines.push(Line::raw(format!("Discos con la tabla cambiada: {disks}.")));
    }
    if !before.backups.is_empty() {
        lines.push(Line::raw("Copias de las tablas anteriores:"));
        let files = before.backups.iter();
        lines.extend(files.map(|b| Line::raw(format!("  {}  {}", b.path, b.dump.display()))));
    }
    lines.push(Line::default());
    let next = "Se puede empezar de nuevo desde acá. El registro está en /run/octopus/install.log.";
    lines.push(Line::raw(next));
    lines
}

fn form_lines<'a>(app: &App, form: &Form) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    for (index, field) in form.fields.iter().enumerate() {
        let active = index == form.active;
        let name = match field.kind {
            FieldKind::Size => "Tamaño",
            FieldKind::Filesystem => "Formato",
            FieldKind::Mount => "Montaje",
            FieldKind::Label => "Etiqueta",
        };
        let (mark, cursor, style) = if active {
            ("► ", "█", app.theme.accent)
        } else {
            ("  ", "", Style::new())
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{mark}{}", text::fit(name, 10)), style),
            Span::raw(field.text.clone()),
            Span::raw(cursor),
        ]));
    }
    lines.push(Line::default());
    let active = form.fields[form.active].kind;
    let hint = match active {
        FieldKind::Size => "4G, 500M, 50% del espacio libre, o resto".into(),
        FieldKind::Label => "Opcional: un nombre corto".into(),
        FieldKind::Filesystem => form.suggestions(active).join(", "),
        FieldKind::Mount => "/, /boot, /home, otra ruta como /mnt/datos, o vacío".into(),
    };
    lines.push(Line::styled(hint, app.theme.dim));
    if let Some(error) = &form.error {
        lines.push(Line::styled(error.clone(), app.theme.lost));
    }
    lines
}

fn contents<'a>(app: &App, found: &PeekResult, height: u16) -> Vec<Line<'a>> {
    let used = format_size(found.used_bytes);
    let total = format_size(found.total_bytes);
    let mut lines = vec![
        Line::raw(format!("Usado: {used} de {total}")),
        Line::default(),
    ];
    if found.entries.is_empty() {
        lines.push(Line::raw("Está vacía."));
    }
    let room = usize::from(height).saturating_sub(9).max(1);
    let width = usize::from(WIDTH) - 4;
    lines.extend(
        found
            .entries
            .iter()
            .take(room)
            .map(|name| Line::raw(text::fit(name, width).trim_end().to_string())),
    );
    if found.entries.len() > room {
        let more = format!("… y {} más", found.entries.len() - room);
        lines.push(Line::styled(more, app.theme.dim));
    }
    lines
}
