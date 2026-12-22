use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use octopus::app::{App, Effect, Msg, Screen};
use octopus::screens::draw;
use octopus_core::disk::{Content, FsKind, Health, TableKind};
use octopus_core::draft::{Action, Draft};
use octopus_core::fixtures::{home_hdd, ready, windows_nvme};
use octopus_system::apply::{Applied, ApplyError, Backup, Progress};
use octopus_system::peek::{PeekError, PeekResult};
use octopus_system::probe::{Probe, Unreadable};
use octopus_system::runner::RunError;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

fn app() -> App {
    let disks = vec![windows_nvme(), home_hdd()];
    App::new(Probe {
        disks,
        hidden_boot_disk: None,
        unreadable: vec![],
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
fn failed(error: ApplyError, backups: &[&str]) -> App {
    let mut a = at_summary(ready());
    keys(&mut a, "INSTALAR<Enter>");
    for path in backups {
        a.update(Msg::Progress(Progress::BackedUp(backup(path))));
    }
    a.update(Msg::Applied(Err(error)));
    a
}
fn backup(path: &str) -> Backup {
    Backup {
        path: path.into(),
        dump: format!("/b/{path}").into(),
        head: "/b/head".into(),
        tail: "/b/tail".into(),
        tail_start: 0,
    }
}
fn table_error(path: &str, written: &[&str]) -> ApplyError {
    ApplyError::Table {
        path: path.into(),
        reason: "x".into(),
        written: written.iter().map(|w| (*w).into()).collect(),
    }
}

#[test]
fn failure_offers_restore_only_when_possible() {
    let mut a = failed(table_error("/dev/vda", &[]), &["/dev/vda"]);
    assert!(render(&a, 80, 24).contains("Restaurar tabla"));
    assert_eq!(keys(&mut a, "r"), Some(Effect::Restore));
    assert_eq!(keys(&mut a, "rq"), None); // running
    a.update(Msg::Restored(vec![("/dev/vda".into(), Ok(()))]));
    assert!(render(&a, 80, 24).contains("Las tablas quedaron como antes"));
    assert_eq!(keys(&mut a, "r"), None);

    let error = ApplyError::Format {
        node: "/dev/vda5".into(),
        reason: "x".into(),
    };
    let mut a = failed(error, &["/dev/vda"]);
    assert!(!render(&a, 80, 24).contains("Restaurar tabla"));
    assert_eq!(keys(&mut a, "r"), None);
}
#[test]
fn restoring_tells_the_truth_about_every_disk() {
    // vda had no table to save; vdc was never reached
    let error = table_error("/dev/vdb", &["/dev/vda"]);
    let mut a = failed(error, &["/dev/vdb", "/dev/vdc"]);
    let gone = "/dev/vda no tenía tabla";
    assert!(render(&a, 80, 24).contains(gone));
    keys(&mut a, "r");
    assert_eq!(a.to_restore(), [backup("/dev/vdb")]);
    let busy = RunError::Io("ocupado".into());
    a.update(Msg::Restored(vec![("/dev/vdb".into(), Err(busy))]));
    let text = render(&a, 80, 24);
    assert!(
        text.contains("/dev/vdb: no se pudo restaurar") && text.contains("ocupado"),
        "{text}"
    );
    assert_eq!(keys(&mut a, "r"), Some(Effect::Restore));
    a.update(Msg::Restored(vec![("/dev/vdb".into(), Ok(()))]));
    let text = render(&a, 80, 24);
    assert!(
        text.contains("/dev/vdb quedó como antes") && text.contains(gone),
        "{text}"
    );
    assert!(!text.contains("Las tablas quedaron como antes"));
}
#[test]
fn nothing_to_restore_when_only_an_empty_disk_was_written() {
    let mut a = failed(table_error("/dev/vda", &[]), &[]);
    assert!(!render(&a, 80, 24).contains("Restaurar tabla"));
    assert_eq!(keys(&mut a, "r"), None);
}
#[test]
fn formatting_windows_says_windows() {
    let mut draft = ready();
    draft.disks[0].unlock(3, "WINDOWS").unwrap();
    let a = App::for_draft(draft.clone());
    let row = |a: &App, number: &str| {
        let text = render(a, 80, 24);
        let start = format!("│  {number}  ");
        text.lines()
            .find(|l| l.contains(&start))
            .unwrap()
            .to_string()
    };
    assert!(row(&a, "3").contains("Windows"), "{}", row(&a, "3")); // unlocked is not forgotten
    draft.disks[0].format(3, FsKind::Btrfs, None).unwrap();
    assert!(row(&App::for_draft(draft.clone()), "3").contains("Windows"));
    let text = render(&at_summary(draft), 80, 24);
    assert!(text.contains("se pierde: NTFS, Windows"), "{text}");
}
#[test]
fn a_long_summary_line_is_wrapped_not_cut() {
    let mut draft = ready();
    let label = "fotos de la familia desde 2009 hasta 2024, no borrar";
    draft.disks[1].disk.table.partitions[0].label = Some(label.into());
    draft.disks[1].disk.table.partitions[0].fs = Some(FsKind::Other("crypto_LUKS".into()));
    draft = Draft::from_disks(draft.disks.iter().map(|d| d.disk.clone()).collect());
    draft.disks[0] = ready().disks[0].clone();
    let mount = Some("/mnt/almacenamiento/compartido/de/toda/la/casa/en/un/solo/lugar".to_string());
    let mut formatted = draft.clone();
    formatted.disks[1]
        .format(1, FsKind::Ext4, Some("datos-nuevos".into()))
        .unwrap();
    formatted.disks[1].set_mount(1, mount).unwrap();
    draft.disks[1].delete(1).unwrap();
    for draft in [draft, formatted] {
        let text = render(&at_summary(draft), 80, 24);
        let joined: String = text
            .lines()
            .map(|l| l.trim_matches(['│', ' ']).to_string() + " ")
            .collect();
        let joined = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            joined.contains(label) && joined.contains("crypto_LUKS"),
            "{text}"
        );
    }
}
#[test]
fn a_disk_filled_without_partitions_does_not_look_free() {
    let mut disk = home_hdd();
    disk.table.kind = TableKind::Missing;
    disk.table.partitions.clear();
    disk.content = Some(Content {
        fs: FsKind::Ext4,
        label: Some("FOTOS".into()),
    });
    let mut a = App::for_draft(Draft::from_disks(vec![windows_nvme(), disk]));
    keys(&mut a, "<Down>");
    let text = render(&a, 80, 24);
    assert!(
        text.contains("EXT4") && text.contains("disco entero") && !text.contains("libre"),
        "{text}"
    );
    keys(&mut a, "t");
    let text = render(&a, 80, 24);
    assert!(text.contains("EXT4 “FOTOS”"), "{text}");
    keys(&mut a, "<Enter>");
    assert!(render(&a, 80, 24).contains("libre"));
    let mut draft = ready();
    draft.disks[1] = a.draft().disks[1].clone();
    let text = render(&at_summary(draft), 80, 24);
    assert!(text.contains("se pierde: EXT4 “FOTOS”"), "{text}");
}
#[test]
fn what_is_in_use_is_shown_and_explained() {
    let mut disks = vec![windows_nvme(), home_hdd()];
    disks[1].table.partitions[0].in_use = Some("/run/media/fotos".into());
    let mut a = App::for_draft(Draft::from_disks(disks));
    assert!(render(&a, 80, 24).contains("en uso"));
    keys(&mut a, "<Down><Tab>eEXT4<Enter>");
    let text = render(&a, 80, 24);
    assert!(text.contains("montada en /run/media/fotos"), "{text}");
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
        free_bytes: 800 << 30,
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
        unreadable: vec![],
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
        unreadable: vec![],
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
        unreadable: vec![],
    });
    assert!(render(&none, 80, 24).contains("No hay discos"));
    keys(&mut none, "<Tab>nedvtLur<Down><End><Enter>"); // nothing to act on, nothing breaks
}

#[test]
fn the_summary_survives_a_narrow_window() {
    let mut a = at_summary(ready());
    for width in 0..=20 {
        a.update(Msg::Resize(width, 24));
        keys(&mut a, "<Down>");
        render(&a, width.max(1), 24);
    }
}
fn mounted_at(place: &str) -> App {
    let mut disks = vec![windows_nvme(), home_hdd()];
    disks[1].table.partitions[0].in_use = Some(place.into());
    let mut a = App::for_draft(Draft::from_disks(disks));
    keys(&mut a, "<Down><Tab>");
    a
}
#[test]
fn a_mounted_partition_can_be_released() {
    for place in ["/run/media/ana/fotos", "/media/x", "/mnt"] {
        let mut a = mounted_at(place);
        assert_eq!(keys(&mut a, "m"), None);
        assert!(render(&a, 80, 24).contains(place));
        let release = Effect::Release { disk: 1, number: 1 };
        assert_eq!(keys(&mut a, "<Enter>"), Some(release));
        assert_eq!(a.update(Msg::Released(Ok(()))), Some(Effect::Rescan));
    }
    let mut a = mounted_at("/run/media/ana/fotos");
    keys(&mut a, "m<Enter>");
    let busy = RunError::Io("target is busy".into());
    assert_eq!(a.update(Msg::Released(Err(busy))), None);
    assert!(render(&a, 80, 24).contains("target is busy"));
}
#[test]
fn what_the_system_uses_is_not_released() {
    for place in ["[SWAP]", "/home", "/mnt2", "secreto", "/run/mediateca"] {
        let mut a = mounted_at(place);
        assert_eq!(keys(&mut a, "m<Enter>"), None, "{place}");
    }
    assert_eq!(keys(&mut app(), "<Down><Tab>m<Enter>"), None);
}
#[test]
fn a_whole_disk_filesystem_can_be_looked_at() {
    let mut disk = home_hdd();
    disk.table.kind = TableKind::Missing;
    disk.table.partitions.clear();
    let mut empty = disk.clone();
    empty.path = "/dev/sdc".into();
    disk.content = Some(Content {
        fs: FsKind::Ext4,
        label: None,
    });
    let mut a = App::for_draft(Draft::from_disks(vec![disk, empty]));
    let peek = Effect::Peek { disk: 0, number: 0 };
    assert_eq!(keys(&mut a, "<Tab>v"), Some(peek));
    a.update(Msg::Peeked(Err(PeekError::InUse)));
    assert_eq!(keys(&mut a, "<Tab><Down><Tab>v"), None);
}
#[test]
fn unreadable_disks_are_listed_with_their_reason() {
    let a = App::new(Probe {
        disks: vec![windows_nvme()],
        hidden_boot_disk: None,
        unreadable: vec![Unreadable {
            path: "/dev/sdb".into(),
            reason: "Input/output error".into(),
        }],
    });
    let text = render(&a, 140, 45);
    assert!(
        text.contains("/dev/sdb") && text.contains("no se pudo leer"),
        "{text}"
    );
    assert!(text.contains("Input/output error"), "{text}");
}
