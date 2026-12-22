use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use octopus::app::{App, Effect, Msg, Screen};
use octopus::screens::draw;
use octopus_core::disk::{FsKind, Health};
use octopus_core::draft::{Action, Draft};
use octopus_core::fixtures::{home_hdd, ready, windows_nvme};
use octopus_system::apply::{Applied, ApplyError, Progress};
use octopus_system::peek::PeekResult;
use octopus_system::probe::Probe;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

fn app() -> App {
    let disks = vec![windows_nvme(), home_hdd()];
    App::new(Probe {
        disks,
        hidden_boot_disk: None,
    })
}
fn buffer(app: &App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}
fn render(app: &App, width: u16, height: u16) -> String {
    let buffer = buffer(app, width, height);
    let line = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
            .trim_end()
            .to_string()
            + "\n"
    };
    (0..height).map(line).collect()
}
fn key(app: &mut App, code: KeyCode) -> Option<Effect> {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}
/// "<Tab>n4G<Enter>": names in brackets, everything else letter by letter.
fn keys(app: &mut App, text: &str) -> Option<Effect> {
    let mut effect = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let code =
            if let Some((name, after)) = rest.strip_prefix('<').and_then(|r| r.split_once('>')) {
                rest = after;
                match name {
                    "Tab" => KeyCode::Tab,
                    "End" => KeyCode::End,
                    "Home" => KeyCode::Home,
                    "Down" => KeyCode::Down,
                    "Up" => KeyCode::Up,
                    "Left" => KeyCode::Left,
                    "Right" => KeyCode::Right,
                    "Enter" => KeyCode::Enter,
                    "Esc" => KeyCode::Esc,
                    "Back" => KeyCode::Backspace,
                    "F1" => KeyCode::F(1),
                    "F5" => KeyCode::F(5),
                    other => panic!("{other}"),
                }
            } else {
                rest = &rest[c.len_utf8()..];
                KeyCode::Char(c)
            };
        effect = key(app, code);
    }
    effect
}
fn at_summary(draft: Draft) -> App {
    let mut app = App::for_draft(draft);
    keys(&mut app, "<Tab>l");
    assert_eq!(app.screen(), Screen::Summary);
    app
}
fn type_phrase(draft: Draft, phrase: &str) -> Option<Effect> {
    keys(&mut at_summary(draft), &format!("{phrase}<Enter>"))
}

#[test]
fn disks_at_80x24() {
    insta::assert_snapshot!(render(&app(), 80, 24));
}
#[test]
fn disks_at_140x45() {
    insta::assert_snapshot!(render(&App::for_draft(ready()), 140, 45));
}
#[test]
fn a_small_terminal_says_so() {
    assert!(render(&app(), 60, 15).contains("Agrandá la ventana"));
}
#[test]
fn builds_this_pc_with_the_keyboard() {
    let mut a = app();
    keys(&mut a, "<Tab><End>n4G<Tab>FAT32<Tab>/boot<Enter>");
    keys(&mut a, "<End>nresto<Tab>BTRFS<Tab>/<Enter>");
    keys(&mut a, "<Tab><Down><Tab>e<Tab>/home<Enter>");
    assert_eq!(a.draft(), &ready());
}
#[test]
fn the_form_explains_what_is_wrong_and_stays_open() {
    let mut a = app();
    keys(&mut a, "<Tab><End>n4X<Enter>");
    insta::assert_snapshot!(render(&a, 80, 24));
    keys(&mut a, "<Back>G<Tab><Tab>/etc<Enter>");
    assert!(render(&a, 80, 24).contains("Ese montaje no se puede usar"));
    assert_eq!(a.draft(), app().draft());
}
#[test]
fn editing_a_new_partition_starts_from_what_it_is() {
    let mut a = App::for_draft(ready());
    let before = a.draft().clone();
    keys(&mut a, "<Tab><End>e");
    assert!(render(&a, 80, 24).contains("resto"));
    keys(&mut a, "<Enter>");
    assert_eq!(a.draft(), &before);
    keys(&mut a, "<Up>e");
    assert!(render(&a, 80, 24).contains("4G"));
    keys(&mut a, "<Enter>");
    assert_eq!(a.draft(), &before);
}
#[test]
fn an_existing_partition_can_be_formatted_and_kept_again() {
    let mut a = app();
    let before = a.draft().clone();
    keys(&mut a, "<Down><Tab>eBTRFS<Enter>");
    let part = &a.draft().disks[1].parts[0];
    assert_eq!(
        (part.action, &part.fs),
        (Action::Format, &Some(FsKind::Btrfs))
    );
    keys(&mut a, "econservar<Enter>");
    assert_eq!(a.draft(), &before);
}
#[test]
fn undo_and_redo_have_keys() {
    let mut a = app();
    keys(&mut a, "<Tab><End>n4G<Enter>");
    assert_eq!(a.draft().disks[0].parts.len(), 5);
    keys(&mut a, "u");
    assert_eq!(a.draft(), app().draft());
    keys(&mut a, "r");
    assert_eq!(a.draft().disks[0].parts.len(), 5);
}
#[test]
fn windows_needs_its_word() {
    let mut a = app();
    keys(&mut a, "<Tab><Down><Down>d");
    assert!(render(&a, 80, 24).contains("Tiene candado"));
    keys(&mut a, "Lwindows<Enter>");
    assert!(a.draft().disks[0].is_locked(3));
    keys(&mut a, "<Esc>LWINDOWS<Enter>d");
    assert_eq!(a.draft().disks[0].deleted.len(), 1);
}
#[test]
fn a_new_table_asks_first() {
    let mut a = app();
    keys(&mut a, "t");
    assert!(render(&a, 80, 24).contains("particiones con candado")); // Windows is there
    keys(&mut a, "<Down>t");
    assert!(!a.draft().disks[1].new_table);
    keys(&mut a, "<Esc>");
    assert!(!a.draft().disks[1].new_table);
    keys(&mut a, "t<Enter>");
    assert!(a.draft().disks[1].new_table);
}
#[test]
fn cannot_continue_while_something_is_missing() {
    let mut a = app();
    keys(&mut a, "<Tab><Right>");
    assert_eq!(a.screen(), Screen::Disks);
    let text = render(&a, 80, 24);
    assert!(
        text.contains("Falta: una partición para /, una partición para /boot"),
        "{text}"
    );
}
#[test]
fn summary_lists_every_operation() {
    let app = at_summary(ready());
    let text = render(&app, 140, 45);
    for expected in [
        "Corsair MP600",
        "TEST0001",
        "crear",
        "/boot",
        "BTRFS",
        "se conserva",
        "INSTALAR",
    ] {
        assert!(text.contains(expected), "{expected}");
    }
    insta::assert_snapshot!(render(&app, 80, 24));
}
#[test]
fn a_long_summary_can_be_scrolled_to_its_end() {
    let mut disks = vec![windows_nvme()];
    disks.extend((0..6).map(|n| {
        let mut disk = home_hdd();
        disk.path = format!("/dev/sd{}", (b'a' + n) as char);
        disk.id.model = format!("Disco {n}");
        disk
    }));
    let mut draft = Draft::from_disks(disks);
    draft.disks[0] = ready().disks[0].clone();
    let mut a = at_summary(draft);
    assert!(!render(&a, 80, 24).contains("Disco 5"));
    keys(&mut a, &"<Down>".repeat(60));
    let text = render(&a, 80, 24);
    assert!(
        text.contains("Disco 5") && text.contains("INSTALAR"),
        "{text}"
    );
}
#[test]
fn wrong_phrase_does_nothing() {
    assert_eq!(type_phrase(ready(), "instalar"), None);
    assert_eq!(type_phrase(ready(), ""), None);
}
#[test]
fn right_phrase_applies() {
    assert_eq!(type_phrase(ready(), "INSTALAR"), Some(Effect::Apply));
}
#[test]
fn nothing_is_applied_when_only_trying() {
    let mut a = at_summary(ready());
    a.never_apply();
    assert_eq!(keys(&mut a, "INSTALAR<Enter>"), None);
    assert!(render(&a, 80, 24).contains("no escribe"));
}
#[test]
fn deleted_partitions_are_named_in_the_summary() {
    let mut draft = ready();
    draft.disks[0].disk.table.partitions[3].label = Some("Recovery".into());
    draft.disks[0].parts[3].part.label = Some("Recovery".into());
    draft.disks[0].unlock(4, "WINDOWS").unwrap();
    draft.disks[0].delete(4).unwrap();
    let app = at_summary(draft);
    let text = render(&app, 80, 24);
    let y = text
        .lines()
        .position(|l| l.contains("BORRAR") && l.contains("Recovery"))
        .unwrap();
    let line = text.lines().nth(y).unwrap();
    for expected in ["4", "900 MB", "NTFS"] {
        assert!(line.contains(expected), "{line}");
    }
    let x = line.chars().position(|c| c == 'B').unwrap();
    assert!(matches!(
        buffer(&app, 80, 24)[(x as u16, y as u16)].fg,
        Color::Red | Color::LightRed | Color::Rgb(..)
    ));
    assert!(text.contains("BORRAR Corsair MP600"));
}
#[test]
fn failure_offers_restore_only_when_possible() {
    let failed = |error: ApplyError| {
        let mut a = at_summary(ready());
        keys(&mut a, "INSTALAR<Enter>");
        a.update(Msg::Progress(Progress::BackedUp {
            path: "/dev/vda".into(),
            file: PathBuf::from("/b/vda-1"),
        }));
        a.update(Msg::Applied(Err(error)));
        a
    };
    let table = ApplyError::Table {
        path: "/dev/vda".into(),
        reason: "x".into(),
        written: vec![],
    };
    let mut a = failed(table);
    assert!(render(&a, 80, 24).contains("Restaurar tabla"));
    assert_eq!(keys(&mut a, "r"), Some(Effect::Restore));
    assert_eq!(
        a.backups(),
        [("/dev/vda".to_string(), PathBuf::from("/b/vda-1"))]
    );
    a.update(Msg::Restored(Ok(())));
    assert!(render(&a, 80, 24).contains("como antes"));
    assert_eq!(keys(&mut a, "r"), None);

    let mut a = failed(ApplyError::Format {
        node: "/dev/vda5".into(),
        reason: "x".into(),
    });
    assert!(!render(&a, 80, 24).contains("Restaurar tabla"));
    assert_eq!(keys(&mut a, "r"), None);
}
#[test]
fn nothing_interrupts_the_writing() {
    let mut a = at_summary(ready());
    keys(&mut a, "INSTALAR<Enter>");
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.update(Msg::Key(ctrl_c)), None);
    assert_eq!(keys(&mut a, "<Esc>q"), None);
    assert_eq!(a.screen(), Screen::Applying);
    a.update(Msg::Applied(Ok(Applied { backups: vec![] })));
    assert_eq!(a.screen(), Screen::Done);
}
#[test]
fn looking_inside_shows_the_folders() {
    let mut a = app();
    keys(&mut a, "<Down><Tab>");
    assert_eq!(keys(&mut a, "v"), Some(Effect::Peek { disk: 1, number: 1 }));
    a.update(Msg::Peeked(Ok(PeekResult {
        entries: vec!["fotos/".into(), "notas.txt".into()],
        used_bytes: 5 << 30,
        total_bytes: 900 << 30,
        is_windows: false,
        has_microsoft_boot: false,
    })));
    let text = render(&a, 80, 24);
    for expected in ["fotos/", "notas.txt", "5 GB", "900 GB"] {
        assert!(text.contains(expected), "{text}");
    }
}
#[test]
fn rereading_warns_that_edits_are_lost() {
    let mut a = App::for_draft(ready());
    assert_eq!(keys(&mut a, "<F5>"), None);
    assert_eq!(keys(&mut a, "<Enter>"), Some(Effect::Rescan));
    a.update(Msg::Rescanned(Ok(Probe {
        disks: vec![home_hdd()],
        hidden_boot_disk: None,
    })));
    assert_eq!(a.draft(), &Draft::from_disks(vec![home_hdd()]));
    render(&a, 80, 24); // the old selection must not point outside the new list
}
#[test]
fn the_mouse_selects() {
    let mut a = app();
    a.update(Msg::Resize(80, 24));
    let text = render(&a, 80, 24);
    let mut click = |word: &str| {
        let (y, line) = text
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains(word))
            .unwrap();
        let x = line
            .chars()
            .collect::<String>()
            .find(word)
            .map(|i| line[..i].chars().count())
            .unwrap();
        let kind = MouseEventKind::Down(MouseButton::Left);
        a.update(Msg::Mouse(MouseEvent {
            kind,
            column: x as u16,
            row: y as u16,
            modifiers: KeyModifiers::NONE,
        }));
    };
    click("libre");
    keys(&mut a, "n4G<Enter>");
    assert_eq!(a.draft().disks[0].parts.len(), 5);
}
#[test]
fn disks_show_their_warnings() {
    let mut disks = vec![windows_nvme(), home_hdd()];
    disks[1].health = Health::Failing;
    disks[1].removable = true;
    let a = App::new(Probe {
        disks,
        hidden_boot_disk: None,
    });
    let text = render(&a, 80, 24);
    assert!(
        text.contains("está fallando") && text.contains("extraíble"),
        "{text}"
    );
}
#[test]
fn help_and_no_disks() {
    let mut a = app();
    keys(&mut a, "<F1>");
    insta::assert_snapshot!(render(&a, 80, 24));
    let mut none = App::new(Probe {
        disks: vec![],
        hidden_boot_disk: None,
    });
    assert!(render(&none, 80, 24).contains("No hay discos"));
    keys(&mut none, "<Tab>nedvtLur<Down><End><Enter>"); // nothing to act on, nothing breaks
}
