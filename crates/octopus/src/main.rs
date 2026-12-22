use std::io::{self, IsTerminal};
use std::os::unix::fs::MetadataExt;
use std::panic;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use clap::Parser;
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use crossterm::execute;
use octopus::app::{App, Effect, Msg};
use octopus::screens::draw;
use octopus::theme::Theme;
use octopus_core::disk::Disk;
use octopus_core::fixtures::{home_hdd, windows_nvme};
use octopus_core::ops::{operations, partition_node};
use octopus_system::apply::{format_disks, restore, write_disks};
use octopus_system::peek::{PeekError, PeekResult, detect_locks, peek, release};
use octopus_system::probe::{Probe, probe};
use octopus_system::runner::{RealRunner, RunError};
use ratatui::DefaultTerminal;

const MOUNT_DIR: &str = "/run/octopus/peek";
const BACKUP_DIR: &str = "/run/octopus/tables";

/// Instalador de CachyOS en la terminal. Esta versión solo prepara los discos.
#[derive(Clone, Copy, Parser)]
#[command(version)]
struct Args {
    /// Usa discos inventados. No lee ni escribe nada
    #[arg(long)]
    demo: bool,
    /// Muestra los discos reales y el resumen, sin escribir particiones
    #[arg(long)]
    dry_run: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match start(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("octopus: {error}");
            ExitCode::FAILURE
        }
    }
}

fn start(args: Args) -> Result<(), String> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("hace falta una terminal".into());
    }
    if !args.demo && !is_root() {
        return Err("hay que abrirlo con sudo. Para ver un ejemplo sin discos: --demo".into());
    }
    if !args.demo {
        println!("Leyendo los discos…");
    }
    let mut app = App::new(read_disks(args.demo).map_err(|e| e.to_string())?);
    if args.demo || args.dry_run {
        app.never_apply();
    }
    if std::env::var("COLORTERM").is_ok_and(|c| c == "truecolor" || c == "24bit") {
        app.set_theme(Theme::true_color());
    }

    let mut terminal = open_terminal().map_err(|e| e.to_string())?;
    // `ratatui` restores the terminal on a panic, but not the mouse.
    let hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    let result = run(&mut terminal, &mut app, args.demo);
    close_terminal();
    result
}

fn is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0)
}

fn open_terminal() -> io::Result<DefaultTerminal> {
    let terminal = ratatui::try_init()?;
    execute!(io::stdout(), EnableMouseCapture)?;
    Ok(terminal)
}

fn close_terminal() {
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
}

fn run(terminal: &mut DefaultTerminal, app: &mut App, demo: bool) -> Result<(), String> {
    let text = |e: io::Error| e.to_string();
    let (sender, receiver): (Sender<Msg>, Receiver<Msg>) = channel();
    let mut worker: Option<JoinHandle<()>> = None;
    let size = terminal.size().map_err(text)?;
    app.update(Msg::Resize(size.width, size.height));
    loop {
        terminal.draw(|frame| draw(frame, app)).map_err(text)?;
        let mut effects = Vec::new();
        if event::poll(Duration::from_millis(50)).map_err(text)? {
            let msg = match event::read().map_err(text)? {
                Event::Key(key) if key.kind != KeyEventKind::Release => Some(Msg::Key(key)),
                Event::Mouse(mouse) => Some(Msg::Mouse(mouse)),
                Event::Resize(width, height) => Some(Msg::Resize(width, height)),
                _ => None,
            };
            effects.extend(msg.and_then(|msg| app.update(msg)));
        }
        // Asked before emptying the channel, so its last message is not missed.
        let ended = worker.as_ref().is_some_and(JoinHandle::is_finished);
        while let Ok(msg) = receiver.try_recv() {
            effects.extend(app.update(msg));
        }
        if ended && worker.take().is_some_and(|w| w.join().is_err()) {
            return Err("se detuvo por un error interno".into());
        }
        for effect in effects {
            match effect {
                Effect::Quit => return Ok(()),
                Effect::OpenShell => {
                    close_terminal();
                    open_shell();
                    *terminal = open_terminal().map_err(text)?;
                }
                effect => worker = Some(work(effect, app, demo, sender.clone())),
            }
        }
    }
}

fn open_shell() {
    println!("Para volver a Octopus: exit");
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    if let Err(error) = Command::new(shell).status() {
        eprintln!("{error}");
    }
}

/// Everything that touches the disks runs in its own thread.
fn work(effect: Effect, app: &App, demo: bool, sender: Sender<Msg>) -> JoinHandle<()> {
    let draft = app.draft().clone();
    let backups = app.to_restore();
    thread::spawn(move || {
        let msg = match effect {
            Effect::Peek { .. } if demo => Msg::Peeked(Ok(example_contents())),
            Effect::Peek { disk, number } => {
                let disk = &draft.disks[disk].disk;
                let part = disk.table.partitions.iter().find(|p| p.number == number);
                let fs = match number {
                    0 => disk.content.as_ref().map(|c| &c.fs),
                    _ => part.and_then(|p| p.fs.as_ref()),
                };
                let node = node(disk, number);
                Msg::Peeked(match fs {
                    Some(fs) => peek(&RealRunner, &node, fs, Path::new(MOUNT_DIR)),
                    None => Err(PeekError::Unsupported),
                })
            }
            Effect::Release { .. } if demo => Msg::Released(Ok(())),
            Effect::Release { disk, number } => {
                let node = node(&draft.disks[disk].disk, number);
                Msg::Released(release(&RealRunner, &node))
            }
            Effect::Rescan => Msg::Rescanned(read_disks(demo)),
            Effect::Apply => {
                let expected: Vec<_> = draft.disks.iter().map(|d| d.disk.clone()).collect();
                let ops = operations(&draft);
                let dir = Path::new(BACKUP_DIR);
                let mut tell = |progress| drop(sender.send(Msg::Progress(progress)));
                let done = write_disks(&RealRunner, &expected, &ops, dir, &mut tell);
                Msg::Applied(done.and_then(|done| {
                    format_disks(&RealRunner, &draft, &ops, &mut tell)?;
                    Ok(done)
                }))
            }
            Effect::Restore => {
                let restored = backups.into_iter().map(|backup| {
                    let result = restore(&RealRunner, &backup);
                    (backup.path, result)
                });
                Msg::Restored(restored.collect())
            }
            Effect::OpenShell | Effect::Quit => return,
        };
        let _ = sender.send(msg);
    })
}

/// The partition, or the disk itself for number 0.
fn node(disk: &Disk, number: u32) -> String {
    match number {
        0 => disk.path.clone(),
        _ => partition_node(&disk.path, number),
    }
}

fn read_disks(demo: bool) -> Result<Probe, RunError> {
    if demo {
        return Ok(Probe {
            disks: vec![windows_nvme(), home_hdd()],
            hidden_boot_disk: None,
            unreadable: Vec::new(),
        });
    }
    let mut found = probe(&RealRunner)?;
    detect_locks(&RealRunner, &mut found.disks, Path::new(MOUNT_DIR));
    Ok(found)
}

fn example_contents() -> PeekResult {
    PeekResult {
        entries: vec!["Documentos/".into(), "Fotos/".into(), "Música/".into()],
        used_bytes: 420 << 30,
        total_bytes: 916 << 30,
        free_bytes: 450 << 30,
        is_windows: false,
        has_microsoft_boot: false,
    }
}
