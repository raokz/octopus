use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::MetadataExt;
use std::panic;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use clap::Parser;
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use crossterm::execute;
use octopus::app::{App, Effect, Mode, Msg};
use octopus::demo;
use octopus::screens::draw;
use octopus::theme::Theme;
use octopus::wizard::Setup;
use octopus_core::component::Catalog;
use octopus_core::disk::Disk;
use octopus_core::draft::{Action, Draft};
use octopus_core::ops::{operations, partition_node};
use octopus_core::plan::InstallPlan;
use octopus_system::apply::{on_virtual_disks, restore};
use octopus_system::journal::{Journal, KeepAwake, Outcome, claim, install};
use octopus_system::live::{is_virtual_machine, missing_tools};
use octopus_system::machine::{live_keyboard, read_machine, timezones};
use octopus_system::peek::{
    HomeFolder, PeekError, detect_locks, list_subvolumes, peek, read_homes, release,
};
use octopus_system::preflight::{
    PreflightError, Resolved, check_space, online, prepare_sources, resolve,
};
use octopus_system::probe::{Probe, probe};
use octopus_system::runner::{Cmd, CommandRunner, RealRunner, RunError};
use octopus_system::secret::Secret;
use octopus_system::steps::{Context, Step, StepError, unmount};
use ratatui::DefaultTerminal;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

/// In memory: it has the log, the saved tables and how far it got.
const STATE: &str = "/run/octopus";
const MOUNT_DIR: &str = "/run/octopus/peek";
const LISTS_DIR: &str = "/run/octopus/lists";
/// Where the new system is mounted.
const TARGET: &str = "/mnt";

/// It ended badly after showing itself. `install.sh` tells how to come back.
const FAILED_OPEN: u8 = 3;

/// A server that was just updated needs a moment.
const RETRY_WAIT: Duration = Duration::from_secs(10);

/// Held while a partition is open to look inside: there is one place to mount
/// them, and the program must not end in the middle.
static LOOKING: Mutex<()> = Mutex::new(());
/// Held while the package lists are used.
static LISTS: Mutex<()> = Mutex::new(());

/// Instalador de un Arch mínimo con los repositorios de CachyOS.
#[derive(Clone, Copy, Parser)]
#[command(version)]
struct Args {
    /// Usa discos inventados. No lee ni escribe nada
    #[arg(long)]
    demo: bool,
    /// Muestra los discos reales y hace las comprobaciones, sin instalar
    #[arg(long)]
    dry_run: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let mut opened = false;
    match start(args, &mut opened) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(&format!("octopus: {error}"));
            if opened {
                return ExitCode::from(FAILED_OPEN);
            }
            ExitCode::FAILURE
        }
    }
}

fn start(args: Args, opened: &mut bool) -> Result<(), String> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("hace falta una terminal".into());
    }
    if !args.demo && !is_root() {
        return Err("hay que abrirlo con sudo. Para ver un ejemplo sin discos: --demo".into());
    }
    let mut virtual_machine = false;
    if !args.demo {
        let missing = missing_tools(&std::env::var_os("PATH").unwrap_or_default());
        if !missing.is_empty() {
            let missing = missing.join(", ");
            return Err(format!(
                "faltan programas en este sistema: {missing}. ¿Es la ISO oficial de CachyOS?"
            ));
        }
        virtual_machine = is_virtual_machine(&RealRunner);
    }
    let choose = |disks: &[&str]| Mode::choose(args.demo, args.dry_run, virtual_machine, disks);
    // as if it could install, until the disks are known
    let mut session = Session::new(choose(&["/dev/vda"]))?;
    let mut app = session.open()?;
    let disks = app.draft().disks.iter().map(|d| d.disk.path.as_str());
    session.mode = choose(&disks.collect::<Vec<_>>());
    app.set_mode(session.mode);
    if std::env::var("COLORTERM").is_ok_and(|c| c == "truecolor" || c == "24bit") {
        app.set_theme(Theme::true_color());
    }

    let mut terminal = open_terminal().map_err(|e| e.to_string())?;
    *opened = true;
    // `ratatui` restores the terminal on a panic, but not the mouse.
    let hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    let result = session.run(&mut terminal, &mut app);
    if terminal.show_cursor().is_err() {
        // it would try once more, and end the program when it fails
        std::mem::forget(terminal);
    }
    close_terminal();
    session.close(app.has_started())?;
    if result? == End::Reboot {
        let reboot = RealRunner.check(&Cmd::new("systemctl", &["reboot"]));
        reboot.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `println!` would end the program if the terminal was closed.
fn say(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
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
    let _ = ratatui::try_restore();
}

fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Draws, and waits a moment for something to happen.
fn next(terminal: &mut DefaultTerminal, app: &App) -> io::Result<Option<Msg>> {
    terminal.draw(|frame| draw(frame, app))?;
    if !event::poll(Duration::from_millis(50))? {
        return Ok(None);
    }
    Ok(match event::read()? {
        Event::Key(key) if key.kind != KeyEventKind::Release => Some(Msg::Key(key)),
        Event::Mouse(mouse) => Some(Msg::Mouse(mouse)),
        Event::Resize(width, height) => Some(Msg::Resize(width, height)),
        _ => None,
    })
}

#[derive(PartialEq, Eq)]
enum End {
    Quit,
    Reboot,
}

struct Session {
    mode: Mode,
    catalog: Catalog,
    /// Only when it is going to install.
    journal: Option<Arc<Mutex<Journal>>>,
    /// Someone closed the terminal or asked the program to end.
    stop: Arc<AtomicBool>,
    password: Option<Arc<Secret>>,
    workers: Vec<JoinHandle<()>>,
    installing: Option<JoinHandle<()>>,
    /// Nobody else can open the program while this exists.
    _claim: Option<File>,
}

impl Session {
    fn new(mode: Mode) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        for signal in [SIGHUP, SIGINT, SIGTERM] {
            let registered = signal_hook::flag::register(signal, Arc::clone(&stop));
            registered.map_err(|e| e.to_string())?;
        }
        let mut mine = None;
        if mode != Mode::Demo {
            mine = claim(Path::new(STATE)).map_err(|e| format!("{STATE}: {e}"))?;
            if mine.is_none() {
                return Err(
                    "ya está abierto. Si cerraste su terminal, está terminando el paso \
                            en marcha: probá de nuevo en unos minutos"
                        .into(),
                );
            }
        }
        Ok(Self {
            _claim: mine,
            mode,
            catalog: Catalog::embedded().map_err(|e| e.to_string())?,
            journal: None,
            stop,
            password: None,
            workers: Vec::new(),
            installing: None,
        })
    }

    fn open(&mut self) -> Result<App, String> {
        if self.mode == Mode::Demo {
            return Ok(App::new(demo::disks(), Setup::example()));
        }
        println!("Leyendo los discos…");
        let unfinished = Journal::unfinished(Path::new(STATE));
        if self.mode == Mode::Real {
            let journal = Journal::open(Path::new(STATE));
            let journal = journal.map_err(|e| format!("{STATE}: {e}"))?;
            self.journal = Some(Arc::new(Mutex::new(journal)));
            if unfinished.is_some() {
                // what was cut is still mounted, and would look like in use
                unmount(&RealRunner, Path::new(TARGET)).map_err(|e| e.to_string())?;
            }
        }
        let setup = Setup {
            machine: read_machine(Path::new("/")),
            catalog: self.catalog.clone(),
            timezones: timezones(&RealRunner),
            keyboard: live_keyboard(&RealRunner),
        };
        let mut app = App::new(read_disks().map_err(|e| e.to_string())?, setup);
        if let Some(unfinished) = unfinished {
            app.tell_unfinished(unfinished);
        }
        Ok(app)
    }

    fn run(&mut self, terminal: &mut DefaultTerminal, app: &mut App) -> Result<End, String> {
        let text = |e: io::Error| e.to_string();
        let (sender, receiver): (Sender<Msg>, Receiver<Msg>) = channel();
        let size = terminal.size().map_err(text)?;
        app.update(Msg::Resize(size.width, size.height));
        loop {
            let mut effects = Vec::new();
            if self.stop.load(Ordering::Relaxed) {
                // what is running still has to end
                if self.installing.is_none() {
                    return Ok(End::Quit);
                }
                let _ = terminal.draw(|frame| draw(frame, app));
                thread::sleep(Duration::from_millis(50));
            } else {
                match next(terminal, app) {
                    Ok(msg) => effects.extend(msg.and_then(|msg| app.update(msg))),
                    Err(error) if io::stdout().is_terminal() => return Err(text(error)),
                    // it was closed, and the signal may be for the shell alone
                    Err(_) => self.stop.store(true, Ordering::Relaxed),
                }
            }
            let died = self.collect();
            while let Ok(msg) = receiver.try_recv() {
                effects.extend(app.update(msg));
            }
            if died {
                return Err("se detuvo por un error interno".into());
            }
            for effect in effects {
                match effect {
                    Effect::Quit => return Ok(End::Quit),
                    Effect::Reboot if self.mode == Mode::Demo => return Ok(End::Quit),
                    Effect::Reboot => return Ok(End::Reboot),
                    Effect::OpenShell => {
                        close_terminal();
                        open_shell();
                        *terminal = open_terminal().map_err(text)?;
                    }
                    Effect::OpenNmtui => {
                        close_terminal();
                        if let Err(error) = Command::new("nmtui").status() {
                            eprintln!("nmtui: {error}");
                        }
                        *terminal = open_terminal().map_err(text)?;
                        if let Some(effect) = app.back_from_nmtui() {
                            self.work(effect, app, &sender);
                        }
                    }
                    effect => self.work(effect, app, &sender),
                }
            }
        }
    }

    /// Whether some worker ended badly. Asked before reading what they sent,
    /// so that their last word is not missed.
    fn collect(&mut self) -> bool {
        let mut died = false;
        for worker in self.workers.extract_if(.., |worker| worker.is_finished()) {
            died |= worker.join().is_err();
        }
        if let Some(worker) = self.installing.take_if(|worker| worker.is_finished()) {
            died |= worker.join().is_err();
        }
        died
    }

    /// Leaves nothing halfway, nor mounted.
    fn close(&mut self, started: bool) -> Result<(), String> {
        if let Some(installing) = self.installing.take() {
            self.stop.store(true, Ordering::Relaxed);
            say("Terminando el paso en marcha…");
            let _ = installing.join();
        }
        let _one = hold(&LOOKING);
        if started && self.mode == Mode::Real {
            let closed = unmount(&RealRunner, Path::new(TARGET));
            closed.map_err(|e| format!("quedó montado {TARGET}: {e}"))?;
        }
        Ok(())
    }

    /// Everything slow runs in its own thread, and answers with a message.
    fn work(&mut self, effect: Effect, app: &mut App, sender: &Sender<Msg>) {
        let ticket = app.ticket();
        let sender = sender.clone();
        let send = move |msg| drop(sender.send(Msg::Answer(ticket, Box::new(msg))));
        if self.mode == Mode::Demo {
            if matches!(effect, Effect::Install { .. }) {
                drop(app.take_password());
            }
            self.workers
                .push(thread::spawn(move || demo::answer(&effect, &send)));
            return;
        }
        if let Effect::Install { from } = effect {
            if app.has_password() {
                self.password = Some(Arc::new(app.take_password()));
            }
            self.install(from, app.plan(), send);
            return;
        }
        let draft = app.draft().clone();
        let plan = app.plan();
        let catalog = self.catalog.clone();
        let backups = app.to_restore();
        let journal = self.journal.clone();
        let real = self.mode == Mode::Real;
        self.workers.push(thread::spawn(move || {
            send(match effect {
                Effect::Peek { disk, number } => Msg::Peeked(look_inside(&draft, disk, number)),
                Effect::Release { disk, number } => {
                    let node = node(&draft.disks[disk].disk, number);
                    Msg::Released(release(&RealRunner, &node))
                }
                Effect::Rescan => Msg::Rescanned(read_disks()),
                Effect::CheckNetwork => Msg::Online(online(&RealRunner)),
                Effect::ReadHomes => Msg::Homes(kept_homes(&draft)),
                Effect::ListSubvolumes { disk, number } => {
                    let node = node(&draft.disks[disk].disk, number);
                    let _one = hold(&LOOKING);
                    Msg::Subvolumes(list_subvolumes(&RealRunner, &node, Path::new(MOUNT_DIR)))
                }
                Effect::Check => match plan {
                    Some(plan) if real && !on_virtual_disks(&operations(&plan.draft)) => {
                        Msg::Checked(Err(PreflightError::NotVirtual))
                    }
                    Some(plan) => Msg::Checked(check(&plan, &catalog)),
                    None => return,
                },
                Effect::Restore => {
                    let restored = backups.into_iter().map(|backup| {
                        let result = restore(&RealRunner, &backup);
                        (backup.path, result)
                    });
                    let restored: Vec<_> = restored.collect();
                    if let Some(journal) = &journal
                        && restored.iter().all(|(_, result)| result.is_ok())
                    {
                        hold(journal).restored();
                    }
                    Msg::Restored(restored)
                }
                Effect::Install { .. }
                | Effect::OpenNmtui
                | Effect::OpenShell
                | Effect::Reboot
                | Effect::Quit => return,
            });
        }));
    }

    fn install(
        &mut self,
        from: Step,
        plan: Option<InstallPlan>,
        send: impl Fn(Msg) + Send + 'static,
    ) {
        let all = (plan, self.password.clone(), self.journal.clone());
        let (Some(plan), Some(password), Some(journal)) = all else {
            let error = StepError::Unexpected("the plan is not complete".into());
            send(Msg::Ended(Outcome::Stopped { step: from, error }));
            return;
        };
        let catalog = self.catalog.clone();
        let stop = Arc::clone(&self.stop);
        self.installing = Some(thread::spawn(move || {
            let _awake = KeepAwake::new();
            let sources = match prepare_sources(Path::new(STATE), plan.cpu) {
                Ok(sources) => sources,
                Err(error) => {
                    let error = StepError::Io {
                        path: STATE.into(),
                        reason: error.to_string(),
                    };
                    send(Msg::Ended(Outcome::Stopped { step: from, error }));
                    return;
                }
            };
            let context = Context {
                runner: &RealRunner,
                plan: &plan,
                catalog: &catalog,
                password: &password,
                sources: &sources,
                target: Path::new(TARGET),
                state: Path::new(STATE),
                retry_wait: RETRY_WAIT,
                stop: &stop,
            };
            let mut tell = |event| send(Msg::Installing(event));
            let outcome = install(&context, from, &mut hold(&journal), &stop, &mut tell);
            send(Msg::Ended(outcome));
        }));
    }
}

fn open_shell() {
    let mounted = Cmd::new("findmnt", &["--noheadings", "--mountpoint", TARGET]);
    if RealRunner.run(&mounted).is_ok_and(|out| out.status == 0) {
        println!("El sistema nuevo está en {TARGET}. Para entrar: arch-chroot {TARGET}");
    }
    println!("Para volver a Octopus: exit");
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    if let Err(error) = Command::new(shell).status() {
        eprintln!("{error}");
    }
}

fn check(plan: &InstallPlan, catalog: &Catalog) -> Result<Resolved, PreflightError> {
    if !online(&RealRunner) {
        return Err(PreflightError::Offline);
    }
    let looking = hold(&LOOKING);
    check_space(&RealRunner, plan, Path::new(MOUNT_DIR))?;
    drop(looking);
    let _lists = hold(&LISTS);
    // a program that was cut leaves them locked
    let lists = Path::new(LISTS_DIR);
    let _ = std::fs::remove_dir_all(lists);
    let sources = prepare_sources(lists, plan.cpu);
    let sources = sources.map_err(|e| PreflightError::Run(RunError::Io(e.to_string())))?;
    resolve(&RealRunner, &sources, &plan.packages(catalog), lists)
}

fn look_inside(
    draft: &Draft,
    disk: usize,
    number: u32,
) -> Result<octopus_system::peek::PeekResult, PeekError> {
    let disk = &draft.disks[disk].disk;
    let part = disk.table.partitions.iter().find(|p| p.number == number);
    let fs = match number {
        0 => disk.content.as_ref().map(|c| &c.fs),
        _ => part.and_then(|p| p.fs.as_ref()),
    };
    let fs = fs.ok_or(PeekError::Unsupported)?;
    let _one = hold(&LOOKING);
    peek(&RealRunner, &node(disk, number), fs, Path::new(MOUNT_DIR))
}

fn kept_homes(draft: &Draft) -> Result<Vec<HomeFolder>, PeekError> {
    let home = draft.disks.iter().find_map(|d| {
        let mut kept = d.parts.iter().filter(|p| p.action == Action::Keep);
        let part = kept.find(|p| p.mount.as_deref() == Some("/home"))?;
        Some((node(&d.disk, part.part.number), part))
    });
    let Some((node, part)) = home else {
        return Ok(Vec::new());
    };
    let fs = part.fs.as_ref().ok_or(PeekError::Unsupported)?;
    let subvol = part.subvol.as_deref();
    let _one = hold(&LOOKING);
    read_homes(&RealRunner, &node, fs, subvol, Path::new(MOUNT_DIR))
}

/// The partition, or the disk itself for number 0.
fn node(disk: &Disk, number: u32) -> String {
    match number {
        0 => disk.path.clone(),
        _ => partition_node(&disk.path, number),
    }
}

fn read_disks() -> Result<Probe, RunError> {
    let _one = hold(&LOOKING);
    let mut found = probe(&RealRunner)?;
    detect_locks(&RealRunner, &mut found.disks, Path::new(MOUNT_DIR));
    Ok(found)
}
