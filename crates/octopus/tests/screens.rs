use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use octopus::app::{App, Effect, Mode, Msg, Screen};
use octopus::demo::packages;
use octopus::screens::draw;
use octopus::wizard::Setup;
use octopus_core::disk::{Content, FsKind, Health, TableKind};
use octopus_core::draft::{Action, Draft};
use octopus_core::fixtures::{home_hdd, ready, windows_nvme};
use octopus_core::plan::Owner;
use octopus_core::size::GIB;
use octopus_system::apply::{ApplyError, Backup, Progress};
use octopus_system::journal::{Outcome, Unfinished};
use octopus_system::live::BootDisks;
use octopus_system::peek::{HomeFolder, PeekError, PeekResult};
use octopus_system::preflight::PreflightError;
use octopus_system::probe::{Probe, Unreadable};
use octopus_system::runner::RunError;
use octopus_system::steps::{Event, Failed, STEPS, Step, StepError};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

fn app() -> App {
    probed(Probe {
        disks: vec![windows_nvme(), home_hdd()],
        boot: BootDisks::default(),
        unreadable: vec![],
    })
}
/// Past the first two screens.
fn probed(probe: Probe) -> App {
    let mut app = App::new(probe, Setup::example());
    assert_eq!(keys(&mut app, "<Enter>"), Some(Effect::CheckNetwork));
    app.update(Msg::Online(true));
    keys(&mut app, "<Enter>");
    app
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
                    "F2" => KeyCode::F(2),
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
    let mut app = at_user(draft, &[]);
    let effect = keys(&mut app, "ana<Tab>secreta<Tab>secreta<Enter>");
    assert_eq!(
        (app.screen(), effect),
        (Screen::Summary, Some(Effect::Check))
    );
    app.update(Msg::Checked(Ok(packages())));
    app
}
/// With these folders in /home: name and owner.
fn at_user(draft: Draft, homes: &[(&str, u32)]) -> App {
    let mut app = App::for_draft(draft);
    keys(&mut app, "<Tab>l");
    assert_eq!(app.screen(), Screen::Software);
    if keys(&mut app, "<Enter>") == Some(Effect::ReadHomes) {
        app.update(Msg::Homes(Ok(folders(homes))));
    }
    assert_eq!(app.screen(), Screen::User);
    app
}
fn folders(homes: &[(&str, u32)]) -> Vec<HomeFolder> {
    let folder = |(name, id): &(&str, u32)| HomeFolder {
        name: (*name).into(),
        owner: Owner { uid: *id, gid: *id },
    };
    homes.iter().map(folder).collect()
}
fn type_phrase(draft: Draft, phrase: &str) -> Option<Effect> {
    keys(&mut at_summary(draft), &format!("{phrase}<Enter>"))
}
const START: Effect = Effect::Install {
    from: Step::Partitions,
};
fn installing(draft: Draft) -> App {
    let mut a = at_summary(draft);
    let phrase = octopus_core::confirm::confirmation_phrase(a.draft());
    assert_eq!(
        keys(&mut a, &format!("{phrase}<Enter>")),
        Some(Effect::Check)
    );
    assert_eq!(a.update(Msg::Checked(Ok(packages()))), Some(START));
    a
}
fn stopped_at(step: Step, error: StepError) -> App {
    let mut a = installing(ready());
    if step > Step::Partitions {
        let path = "/dev/nvme0n1".to_string();
        a.update(Msg::Installing(Event::Disk(Progress::WritingTable {
            path,
        })));
    }
    if step > Step::Mount {
        let node = "/dev/nvme0n1p5".to_string();
        a.update(Msg::Installing(Event::Disk(Progress::Formatting { node })));
    }
    a.update(Msg::Ended(Outcome::Stopped { step, error }));
    a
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
    for expected in ["Disco 5", "se crea /home/ana"] {
        let found = (0..90).any(|_| {
            keys(&mut a, "<Down>");
            render(&a, 80, 24).contains(expected)
        });
        assert!(found, "{expected}");
    }
    assert!(render(&a, 80, 24).contains("INSTALAR"));
}
#[test]
fn wrong_phrase_does_nothing() {
    assert_eq!(type_phrase(ready(), "instalar"), None);
    assert_eq!(type_phrase(ready(), ""), None);
}
#[test]
fn right_phrase_checks_once_more_and_installs() {
    assert_eq!(type_phrase(ready(), "INSTALAR"), Some(Effect::Check));
    installing(ready());
}
#[test]
fn nothing_is_applied_when_only_trying() {
    let mut a = at_summary(ready());
    a.set_mode(Mode::DryRun);
    assert_eq!(keys(&mut a, "INSTALAR<Enter>"), Some(Effect::Check));
    assert_eq!(a.update(Msg::Checked(Ok(packages()))), None);
    assert_eq!(a.screen(), Screen::Summary);
    assert!(render(&a, 80, 24).contains("no escribe"));
}
#[test]
fn a_real_computer_never_gets_to_install() {
    let mut a = at_summary(ready());
    a.set_mode(Mode::choose(false, false, true, &["/dev/sda"]));
    assert_eq!(keys(&mut a, "INSTALAR<Enter>"), Some(Effect::Check));
    assert_eq!(a.update(Msg::Checked(Ok(packages()))), None);
    assert_eq!(a.screen(), Screen::Summary);
    let text = render(&a, 80, 24);
    assert!(
        text.contains("instala solo en máquinas virtuales, en discos VirtIO"),
        "{text}"
    );
}
#[test]
fn the_mode_depends_on_the_computer() {
    let (own, vm) = (["/dev/nvme0n1", "/dev/sda"], ["/dev/sda", "/dev/vda"]);
    assert_eq!(Mode::choose(false, false, true, &vm), Mode::Real);
    assert_eq!(Mode::choose(false, false, false, &own), Mode::Preview);
    assert_eq!(Mode::choose(false, false, false, &vm), Mode::Preview);
    assert_eq!(Mode::choose(false, true, true, &vm), Mode::DryRun);
    assert_eq!(Mode::choose(false, true, false, &own), Mode::DryRun);
    assert_eq!(Mode::choose(true, false, false, &own), Mode::Demo);
    // VirtualBox and others: a virtual machine with none it can write to
    assert_eq!(Mode::choose(false, false, true, &own), Mode::Preview);
}
#[test]
fn the_first_screen_says_that_it_is_a_preview() {
    let mut a = first(Setup::example());
    let flat = |a: &App| {
        let text = render(a, 80, 24).replace('│', " ");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let say = "Por ahora Octopus instala solo en máquinas virtuales, en discos VirtIO (/dev/vda). Acá podés ver tus discos y comprobar todo.";
    assert!(!flat(&a).contains(say));
    a.set_mode(Mode::Preview);
    assert!(flat(&a).contains(say), "{}", flat(&a));
    assert!(flat(&a).contains("prueba, no escribe nada"));
    // also with the list of time zones open
    keys(&mut a, "<Down><Down>");
    assert!(flat(&a).contains(say), "{}", flat(&a));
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
    let mut a = installing(ready());
    for path in backups {
        let saved = Progress::BackedUp(backup(path));
        a.update(Msg::Installing(Event::Disk(saved)));
    }
    let step = match error {
        ApplyError::Format { .. } => Step::Mount,
        _ => Step::Partitions,
    };
    let error = StepError::Disk(error);
    a.update(Msg::Ended(Outcome::Stopped { step, error }));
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
    assert!(render(&a, 80, 24).contains("restaurar tabla"));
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
    assert!(!render(&a, 80, 24).contains("restaurar tabla"));
    assert_eq!(keys(&mut a, "r"), None);
}
#[test]
fn the_tables_can_be_restored_until_something_is_formatted() {
    let stopped = |formatting: bool| {
        let mut a = installing(ready());
        let path = "/dev/nvme0n1".to_string();
        let mut events = vec![
            Progress::BackedUp(backup(&path)),
            Progress::WritingTable { path },
        ];
        if formatting {
            let node = "/dev/nvme0n1p5".into();
            events.push(Progress::Formatting { node });
        }
        for event in events {
            a.update(Msg::Installing(Event::Disk(event)));
        }
        let error = StepError::Unexpected("ocupado".into());
        let step = Step::Mount;
        a.update(Msg::Ended(Outcome::Stopped { step, error }));
        a
    };
    let text = render(&stopped(true), 80, 24);
    assert!(text.contains("formatear: volver"), "{text}");
    assert!(!text.contains("restaurar tabla"));

    let mut a = stopped(false);
    let text = render(&a, 80, 24);
    assert!(
        text.contains("Discos con la tabla cambiada") && !text.contains("formatear: volver"),
        "{text}"
    );
    assert!(text.contains("reintentar"));
    assert_eq!(keys(&mut a, "r"), Some(Effect::Restore));
    a.update(Msg::Restored(vec![("/dev/nvme0n1".into(), Ok(()))]));
    // the new table is not there any more
    assert_eq!(keys(&mut a, "<Enter>"), Some(START));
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
    assert!(!render(&a, 80, 24).contains("restaurar tabla"));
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
    let mut a = installing(ready());
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.update(Msg::Key(ctrl_c)), None);
    assert_eq!(keys(&mut a, "<Esc>q"), None);
    assert_eq!(a.screen(), Screen::Installing);
    a.update(Msg::Ended(Outcome::Installed));
    assert_eq!(a.screen(), Screen::Finished);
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
        boot: BootDisks::default(),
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
    let a = probed(Probe {
        disks,
        boot: BootDisks::default(),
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
    let mut none = probed(Probe {
        disks: vec![],
        boot: BootDisks::default(),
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
    let a = probed(Probe {
        disks: vec![windows_nvme()],
        boot: BootDisks::default(),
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

// The screens around the disks.

fn first(setup: Setup) -> App {
    let probe = Probe {
        disks: vec![windows_nvme(), home_hdd()],
        boot: BootDisks::default(),
        unreadable: vec![],
    };
    App::new(probe, setup)
}
#[test]
fn the_other_screens_at_both_sizes() {
    let mut a = first(Setup::example());
    let look = |name: &str, a: &App| {
        insta::assert_snapshot!(format!("{name}_80x24"), render(a, 80, 24));
        insta::assert_snapshot!(format!("{name}_140x45"), render(a, 140, 45));
    };
    keys(&mut a, "<Down><Down>arg");
    look("locale", &a);
    keys(&mut a, "<Enter>");
    a.update(Msg::Online(true));
    look("network", &a);
    look("software", &{
        let mut a = App::for_draft(ready());
        keys(&mut a, "<Tab>l");
        a
    });
    let mut a = at_user(ready(), &[]);
    keys(&mut a, "ana<Tab>secreta<Tab>secre");
    look("user", &a);
}
#[test]
fn walks_the_seven_screens_and_back() {
    let mut a = first(Setup::example());
    let header = |a: &App| render(a, 80, 24).lines().next().unwrap().to_string();
    assert!(header(&a).contains("1/7"));
    keys(&mut a, "<Right><Down><Right><Down>monte<Enter>");
    a.update(Msg::Online(true));
    assert!(header(&a).contains("2/7"));
    keys(&mut a, "<Enter>");
    assert!(header(&a).contains("3/7"));
    keys(&mut a, "<Tab><End>n4G<Tab>FAT32<Tab>/boot<Enter>");
    keys(&mut a, "<End>nresto<Tab>BTRFS<Tab>/<Enter><Right>");
    assert!(header(&a).contains("4/7"));
    keys(&mut a, "<Enter>");
    assert!(header(&a).contains("5/7"));
    keys(
        &mut a,
        "ana<Tab>secreta<Tab>secreta<Tab><Back><Tab> <Enter>",
    );
    assert!(header(&a).contains("6/7"));
    let plan = a.plan().unwrap();
    assert_eq!(plan.system.locale, "es_ES.UTF-8");
    assert_eq!(plan.system.keyboard.layout, "es");
    assert_eq!(plan.system.timezone, "America/Montevideo");
    assert_eq!(
        (plan.user.name.as_str(), plan.user.autologin),
        ("ana", true)
    );
    assert_eq!(plan.system.hostname, "smoot");
    for screen in [
        Screen::User,
        Screen::Software,
        Screen::Disks,
        Screen::Network,
        Screen::Locale,
    ] {
        keys(&mut a, "<Esc>");
        assert_eq!(a.screen(), screen);
    }
    keys(&mut a, "<Enter>");
    a.update(Msg::Online(true));
    keys(&mut a, "<Enter><Right><Enter><Enter>");
    assert_eq!(a.screen(), Screen::Summary); // with the password still there
    assert_eq!(a.plan(), Some(plan));
    keys(&mut a, "INSTALAR<Enter>");
    a.update(Msg::Checked(Ok(packages())));
    assert!(header(&a).contains("7/7"), "{}", render(&a, 80, 24));
}
#[test]
fn without_uefi_it_does_not_start() {
    let mut setup = Setup::example();
    setup.machine.uefi = false;
    let mut a = first(setup);
    assert!(render(&a, 80, 24).contains("sin UEFI"));
    assert_eq!(keys(&mut a, "<Right><Down>x"), None);
    assert_eq!(a.screen(), Screen::Locale);
    assert_eq!(keys(&mut a, "<Enter>"), Some(Effect::Quit));
}
#[test]
fn other_hardware_is_only_a_warning() {
    let mut setup = Setup::example();
    setup.machine.amd_cpu = false;
    setup.machine.amd_gpu = false;
    setup.machine.memory_bytes = 2 * GIB;
    let mut a = first(setup);
    let text = render(&a, 80, 24);
    for expected in [
        "procesador no es AMD",
        "placa de video AMD",
        "menos de 4 GB",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(keys(&mut a, "<Enter>"), Some(Effect::CheckNetwork));
}
#[test]
fn offline_cannot_continue() {
    let mut a = first(Setup::example());
    keys(&mut a, "<Enter><Enter>");
    assert_eq!(a.screen(), Screen::Network); // nobody answered yet
    a.update(Msg::Online(false));
    let text = render(&a, 80, 24);
    assert!(
        text.contains("No hay internet") && text.contains("nmtui"),
        "{text}"
    );
    keys(&mut a, "<Enter>");
    assert_eq!(a.screen(), Screen::Network);
    assert_eq!(keys(&mut a, "w"), Some(Effect::OpenNmtui));
    assert_eq!(keys(&mut a, "<F5>"), Some(Effect::CheckNetwork));
}
#[test]
fn an_answer_that_comes_late_does_not_count() {
    let mut a = first(Setup::example());
    keys(&mut a, "<Enter>");
    let old = a.ticket();
    keys(&mut a, "<F5>");
    a.update(Msg::Answer(old, Box::new(Msg::Online(true))));
    keys(&mut a, "<Enter>");
    assert_eq!(a.screen(), Screen::Network);
    a.update(Msg::Answer(a.ticket(), Box::new(Msg::Online(true))));
    keys(&mut a, "<Enter>");
    assert_eq!(a.screen(), Screen::Disks);
}
#[test]
fn smooty_is_shown_but_cannot_be_chosen() {
    let mut a = App::for_draft(ready());
    keys(&mut a, "<Tab>l<Down><Down> ");
    let text = render(&a, 80, 24);
    assert!(text.contains("todavía no disponible"), "{text}");
    assert!(text.contains("(•) Sin shell"), "{text}");
    assert!(text.contains("Smooty todavía no está disponible"), "{text}");
}
#[test]
fn f2_shows_the_password_while_typing() {
    let mut a = at_user(ready(), &[]);
    keys(&mut a, "ana<Tab>ñandú 1");
    let shown = |a: &App| render(a, 80, 24).contains("ñandú 1");
    assert!(!shown(&a) && render(&a, 80, 24).contains("•••••••"));
    keys(&mut a, "<F2>");
    assert!(shown(&a));
    keys(&mut a, "<F2>");
    assert!(!shown(&a));
}
#[test]
fn a_different_iso_keyboard_is_mentioned() {
    let mut setup = Setup::example();
    setup.keyboard = Some("us".into());
    let mut a = first(setup);
    let says = |a: &App| render(a, 80, 24).contains("Acá el teclado está en “us”");
    assert!(says(&a));
    keys(&mut a, "<Enter>");
    a.update(Msg::Online(true));
    keys(&mut a, "<Enter><Down><Tab>eBTRFS<Tab>/<Enter>");
    assert!(!says(&first(Setup::example())));
    let mut unknown = Setup::example();
    unknown.keyboard = None;
    assert!(!says(&first(unknown)));
}
#[test]
fn mistakes_in_the_account_are_explained_where_they_are() {
    for (typed, expected) in [
        ("<Enter>", "Falta el nombre de usuario"),
        ("Ana<Enter>", "solo minúsculas"),
        ("video<Enter>", "lo usa el sistema"),
        ("ana<Enter>", "Falta la contraseña"),
        ("ana<Tab>a<Tab>b<Enter>", "no son iguales"),
        ("ana<Tab>a<Tab>a<Tab>-<Enter>", "nombre del equipo"),
    ] {
        let mut a = at_user(ready(), &[]);
        assert_eq!(keys(&mut a, typed), None);
        let text = render(&a, 80, 24);
        assert!(text.contains(expected), "{typed}: {text}");
        assert_eq!(a.screen(), Screen::User);
    }
}
const ACCOUNT: &str = "ana<Tab>secreta<Tab>secreta<Enter>";
#[test]
fn an_existing_home_folder_asks() {
    let mut a = at_user(ready(), &[("ana", 1234), ("beto", 1001)]);
    assert_eq!(keys(&mut a, ACCOUNT), None);
    assert!(render(&a, 80, 24).contains("ya está la carpeta de “ana”"));
    keys(&mut a, "<Esc>");
    assert_eq!(a.screen(), Screen::User);
    assert_eq!(keys(&mut a, "<Enter><Enter>"), Some(Effect::Check));
    let owner = Owner {
        uid: 1234,
        gid: 1234,
    };
    assert_eq!(a.plan().unwrap().user.reuse, Some(owner));

    // another name gets a number that nobody has there
    let mut a = at_user(ready(), &[("ana", 1234), ("beto", 1001)]);
    keys(&mut a, "eva<Tab>secreta<Tab>secreta<Enter>");
    let user = a.plan().unwrap().user;
    assert_eq!((user.reuse, user.fresh_id), (None, 1235));
}
#[test]
fn a_home_folder_of_the_system_cannot_be_used() {
    for owner in [0, 999, 65534] {
        let mut a = at_user(ready(), &[("ana", owner)]);
        assert_eq!(keys(&mut a, ACCOUNT), None);
        assert!(render(&a, 80, 24).contains("es del sistema: elegí otro"));
        keys(&mut a, "<Enter>");
        assert_eq!(a.screen(), Screen::User);
    }
}
#[test]
fn a_home_that_was_not_seen_does_not_pass() {
    let mut a = App::for_draft(ready());
    assert_eq!(keys(&mut a, "<Tab>l<Enter>"), Some(Effect::ReadHomes));
    assert_eq!(keys(&mut a, ACCOUNT), None);
    assert!(render(&a, 80, 24).contains("Todavía se está mirando"));
    a.update(Msg::Homes(Err(PeekError::Mount("wrong fs type".into()))));
    assert_eq!(keys(&mut a, "<Enter>"), None);
    assert!(render(&a, 80, 24).contains("wrong fs type"));
}
#[test]
fn a_kept_btrfs_home_lets_you_pick_a_subvolume() {
    let mut disks = vec![windows_nvme(), home_hdd()];
    disks[1].table.partitions[0].fs = Some(FsKind::Btrfs);
    let mut draft = Draft::from_disks(disks);
    draft.disks[0] = ready().disks[0].clone();
    let mut a = App::for_draft(draft);
    let ask = Effect::ListSubvolumes { disk: 1, number: 1 };
    assert_eq!(keys(&mut a, "<Down><Tab>e<Tab>/home<Enter>"), Some(ask));
    let found = vec!["@home".to_string(), "fotos".into()];
    a.update(Msg::Subvolumes(Ok(found)));
    let text = render(&a, 80, 24);
    assert!(text.contains("(raíz)") && text.contains("@home"), "{text}");
    keys(&mut a, "<Down><Enter>");
    let subvol = |a: &App| a.draft().disks[1].parts[0].subvol.clone();
    assert_eq!(subvol(&a).as_deref(), Some("@home"));
    let mut b = at_summary(a.draft().clone());
    keys(&mut b, "<Down>");
    assert!(render(&b, 140, 45).contains("/home (subvolumen @home)"));
    // an ext4 has none to choose
    let mut a = app();
    assert_eq!(keys(&mut a, "<Down><Tab>e<Tab>/home<Enter>"), None);
}
#[test]
fn passwords_are_wiped_when_leaving() {
    let ctrl_c = || Msg::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    let mut a = at_summary(ready());
    assert!(a.has_password());
    assert_eq!(a.update(ctrl_c()), Some(Effect::Quit));
    assert!(!a.has_password());
    let mut a = installing(ready());
    assert_eq!(a.take_password().expose(), "secreta");
    assert!(!a.has_password());
}

// The summary and the installation.

/// Without the borders and with one space between words.
fn words(a: &App) -> String {
    let text = render(a, 80, 90);
    let lines = text.lines().map(|l| l.trim_matches(['│', ' ']));
    let all = lines.collect::<Vec<_>>().join(" ");
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}
#[test]
fn the_summary_has_everything() {
    let a = at_summary(ready());
    let text = words(&a);
    for expected in [
        "Corsair MP600",
        "Español, Argentina",
        "latam, la-latin1",
        "America/Argentina/Buenos_Aires",
        "Equipo smooty",
        "ana, administra con sudo (grupo wheel)",
        "root recibe la misma contraseña",
        "Compositor Mango",
        "Shell Sin shell",
        "377, 1,1 GB para bajar",
        "NetworkManager",
        "Windows se suma al menú",
        "hora local",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
}
#[test]
fn the_summary_tells_what_happens_to_home() {
    let mut a = at_user(ready(), &[("ana", 1234)]);
    keys(&mut a, &format!("{ACCOUNT}<Enter>"));
    let text = words(&a);
    for expected in [
        "se usa /home/ana, que ya existe",
        "mango.bak-",
        "/var/cache/home-ana",
        "Paquetes calculando…",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    insta::assert_snapshot!(render(&a, 80, 45));
}
#[test]
fn nothing_is_written_until_the_checks_pass() {
    let mut a = at_summary(ready());
    assert_eq!(keys(&mut a, "INSTALAR<Enter>"), Some(Effect::Check));
    assert!(render(&a, 80, 24).contains("Comprobando"));
    let missing = PreflightError::MissingPackages(vec!["mangowm".into()]);
    assert_eq!(a.update(Msg::Checked(Err(missing))), None);
    assert_eq!(a.screen(), Screen::Summary);
    let text = words(&a);
    assert!(text.contains("No se tocó ningún disco"), "{text}");
    assert!(
        text.contains("no están en los repositorios: mangowm"),
        "{text}"
    );
    // the phrase again: nothing is kept from before
    assert_eq!(keys(&mut a, "<Enter>"), None);
    assert_eq!(keys(&mut a, "<F5>"), Some(Effect::Check));
}
#[test]
fn the_check_that_is_running_is_enough() {
    let mut a = at_user(ready(), &[]);
    assert_eq!(keys(&mut a, ACCOUNT), Some(Effect::Check));
    assert_eq!(keys(&mut a, "INSTALAR<Enter>"), None);
    assert_eq!(a.update(Msg::Checked(Ok(packages()))), Some(START));
}
#[test]
fn steps_show_done_current_and_pending() {
    let mut a = installing(ready());
    for step in &STEPS[..2] {
        a.update(Msg::Installing(Event::Started(*step)));
        a.update(Msg::Installing(Event::Finished(*step)));
    }
    a.update(Msg::Installing(Event::Started(Step::Base)));
    for n in 1..60 {
        let line = format!("installing package-{n}...");
        a.update(Msg::Installing(Event::Line(line)));
    }
    insta::assert_snapshot!(render(&a, 80, 24));
}
#[test]
fn a_failure_offers_what_makes_sense() {
    let error = || StepError::Unexpected("algo".into());
    for step in STEPS {
        let mut a = stopped_at(step, error());
        let text = render(&a, 80, 24);
        for always in ["reintentar", "terminal", "registro", "salir", "algo"] {
            assert!(text.contains(always), "{step:?}: {text}");
        }
        assert_eq!(text.contains("terminar sin shell"), step == Step::Shell);
        assert!(!text.contains("restaurar tabla"));
        let untouched = step == Step::Partitions;
        assert_eq!(text.contains("No se escribió nada"), untouched, "{text}");
        assert_eq!(
            keys(&mut a, "<Enter>"),
            Some(Effect::Install { from: step })
        );
        assert_eq!(keys(&mut a, "<Enter>"), None); // running
    }
    let mut a = stopped_at(Step::Shell, error());
    let shell = Effect::Install { from: Step::Shell };
    assert_eq!(keys(&mut a, "t"), Some(shell));
    assert_eq!(a.plan().unwrap().shell, None);
}
#[test]
fn a_table_half_written_cannot_be_retried_until_it_is_restored() {
    let mut a = failed(table_error("/dev/vda", &[]), &["/dev/vda"]);
    let text = render(&a, 80, 24);
    assert!(
        !text.contains("reintentar") && !text.contains("No se escribió nada"),
        "{text}"
    );
    assert_eq!(keys(&mut a, "<Enter>"), None);
    assert_eq!(keys(&mut a, "<Esc>"), None);
    assert_eq!(a.screen(), Screen::Installing);
    keys(&mut a, "r");
    a.update(Msg::Restored(vec![("/dev/vda".into(), Ok(()))]));
    assert_eq!(keys(&mut a, "<Enter>"), Some(START));
}
#[test]
fn when_nothing_was_written_the_disks_can_be_chosen_again() {
    let changed = ApplyError::DisksChanged {
        path: "/dev/vda".into(),
    };
    let mut a = failed(changed, &[]);
    keys(&mut a, "<Esc>");
    assert_eq!(a.screen(), Screen::Disks);
    assert_eq!(keys(&mut a, "<F5><Enter>"), Some(Effect::Rescan));
}
#[test]
fn the_log_can_be_read_after_a_failure() {
    let mut a = installing(ready());
    for n in 0..100 {
        a.update(Msg::Installing(Event::Line(format!("line {n}."))));
    }
    let error = StepError::Unexpected("algo".into());
    let step = Step::Base;
    a.update(Msg::Ended(Outcome::Stopped { step, error }));
    keys(&mut a, "l");
    assert!(render(&a, 80, 24).contains("line 99."));
    keys(&mut a, &"<Up>".repeat(100));
    assert!(render(&a, 80, 24).contains("line 0."));
    keys(&mut a, "<Esc>");
    assert!(render(&a, 80, 24).contains("algo"));
}
#[test]
fn done_only_when_everything_passed() {
    let mut a = installing(ready());
    a.update(Msg::Ended(Outcome::Installed));
    insta::assert_snapshot!(render(&a, 80, 24));
    assert_eq!(keys(&mut a, "<Enter>"), Some(Effect::Reboot));
    let mut a = installing(ready());
    a.update(Msg::Ended(Outcome::WithProblems(vec![Failed {
        label: "windows".into(),
        detail: "the entry is gone".into(),
    }])));
    let text = render(&a, 80, 24);
    assert!(text.contains("Instalado con problemas"), "{text}");
    assert!(text.contains("La entrada de Windows"), "{text}");
    assert!(
        text.contains("the entry is gone") && !text.contains("Listo"),
        "{text}"
    );
}
#[test]
fn an_unfinished_install_is_told_at_the_start() {
    let mut a = first(Setup::example());
    a.tell_unfinished(Unfinished {
        step: Step::Base,
        touched: vec!["/dev/vda".into()],
        backups: vec![backup("/dev/vda")],
    });
    let text = render(&a, 80, 24);
    for expected in ["Sistema base", "tabla cambiada: /dev/vda", "/b//dev/vda"] {
        assert!(text.contains(expected), "{text}");
    }
    keys(&mut a, "<Enter>");
    assert!(!render(&a, 80, 24).contains("Sistema base"));
}
#[test]
fn a_click_chooses_a_line() {
    let mut a = at_user(ready(), &[]);
    let text = render(&a, 80, 24);
    let row = text.lines().position(|l| l.contains("Nombre del equipo"));
    a.update(Msg::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: row.unwrap() as u16,
        modifiers: KeyModifiers::NONE,
    }));
    keys(&mut a, "2");
    assert!(render(&a, 80, 24).contains("smooty2"));
}

#[test]
fn the_disks_screen_says_when_the_stick_is_unknown() {
    let say = "No sé desde qué pendrive arrancaste: fijate de no elegirlo";
    let mut probe = Probe {
        disks: vec![windows_nvme(), home_hdd()],
        boot: BootDisks::default(),
        unreadable: vec![],
    };
    // the column of the disks
    let flat = |a: &App| {
        let mut text = String::new();
        for line in render(a, 80, 24).lines() {
            text.extend(line.chars().take(27).filter(|c| *c != '│'));
            text.push(' ');
        }
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    assert!(!flat(&probed(probe.clone())).contains(say));
    probe.boot.unknown = true;
    let mut a = probed(probe.clone());
    assert!(flat(&a).contains(say), "{}", flat(&a));
    probe.boot.unknown = false; // it can be found later
    a.update(Msg::Rescanned(Ok(probe)));
    assert!(!flat(&a).contains(say));
}

#[test]
fn each_error_of_pacman_has_its_line() {
    let mut a = installing(ready());
    let error = StepError::Run(RunError::Failed {
        cmd: "pacstrap -K /mnt".into(),
        status: 1,
        stderr: "error: one\nx downloading...\nerror: two".into(),
    });
    let step = Step::Base;
    a.update(Msg::Ended(Outcome::Stopped { step, error }));
    let text = render(&a, 80, 24);
    let line = |word: &str| text.lines().position(|l| l.contains(word)).unwrap();
    assert_eq!(line("• two"), line("• one") + 1, "{text}");
    assert!(!text.contains("downloading"));
}
