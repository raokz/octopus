//! Runs the steps and remembers how far they got.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use octopus_core::plan::InstallPlan;
use serde::{Deserialize, Serialize};

use crate::apply::{Backup, Progress};
use crate::runner::{Cmd, CommandRunner, Output, RunError};
use crate::steps::{Context, Event, Failed, STEPS, Step, StepError, run_step, unmount};

const LOG: &str = "install.log";
const PLAN: &str = "plan.json";
const PROGRESS: &str = "progress.json";

/// Everything that was done, in a folder only root can read.
pub struct Journal {
    folder: PathBuf,
    log: File,
    start: Instant,
    progress: Option<Saved>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    step: Step,
    finished: bool,
    touched: Vec<String>,
    backups: Vec<Backup>,
}

/// An installation that did not reach the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub step: Step,
    /// Disks that got a new partition table.
    pub touched: Vec<String>,
    pub backups: Vec<Backup>,
}

/// The only program that works with this folder, while the file is open. None
/// if there is another.
pub fn claim(state: &Path) -> std::io::Result<Option<File>> {
    fs::create_dir_all(state)?;
    fs::set_permissions(state, fs::Permissions::from_mode(0o700))?;
    let file = File::create(state.join("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

impl Journal {
    pub fn open(state: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(state)?;
        fs::set_permissions(state, fs::Permissions::from_mode(0o700))?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(state.join(LOG))?;
        Ok(Self {
            folder: state.into(),
            log,
            start: Instant::now(),
            progress: None,
        })
    }

    /// Only to tell the user: without the password it cannot go on alone.
    pub fn unfinished(state: &Path) -> Option<Unfinished> {
        let text = fs::read_to_string(state.join(PROGRESS)).ok()?;
        let saved: Saved = serde_json::from_str(&text).ok()?;
        let nothing_done = saved.touched.is_empty() && saved.step == Step::Partitions;
        (!saved.finished && !nothing_done).then_some(Unfinished {
            step: saved.step,
            touched: saved.touched,
            backups: saved.backups,
        })
    }

    /// A full disk must not stop an installation, so this never fails.
    pub fn line(&mut self, text: &str) {
        let seconds = self.start.elapsed().as_secs_f32();
        let _ = writeln!(self.log, "[{seconds:7.1}] {text}");
    }

    pub fn copy_to(&self, target: &Path) -> std::io::Result<()> {
        let folder = target.join("var/log/octopus");
        fs::create_dir_all(&folder)?;
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        for name in [LOG, PLAN] {
            fs::copy(self.folder.join(name), folder.join(name))?;
        }
        Ok(())
    }

    /// The tables are again as they were: nothing is left to tell.
    pub fn restored(&mut self) {
        self.line("the tables were restored");
        self.update(|saved| saved.touched.clear());
    }

    fn begin(&mut self, plan: &InstallPlan, from: Step) {
        self.line(&format!("Octopus {}", env!("CARGO_PKG_VERSION")));
        if let Ok(text) = serde_json::to_string_pretty(plan) {
            let _ = fs::write(self.folder.join(PLAN), text);
        }
        if self.progress.is_none() || from == Step::Partitions {
            self.progress = Some(Saved {
                step: from,
                finished: false,
                touched: Vec::new(),
                backups: Vec::new(),
            });
        }
    }

    fn reach(&mut self, step: Step) {
        self.line(&format!("== {step:?}"));
        self.update(|saved| saved.step = step);
    }

    fn note(&mut self, event: &Event) {
        match event {
            Event::Line(text) => self.line(&format!("  {text}")),
            Event::Again => self.line("the download failed, trying again"),
            Event::Disk(Progress::BackedUp(backup)) => {
                self.update(|saved| saved.backups.push(backup.clone()));
            }
            Event::Disk(Progress::WritingTable { path }) => {
                self.update(|saved| saved.touched.push(path.clone()));
            }
            _ => {}
        }
    }

    fn update(&mut self, change: impl FnOnce(&mut Saved)) {
        let Some(saved) = &mut self.progress else {
            return;
        };
        change(saved);
        let text = serde_json::to_string(saved).unwrap_or_default();
        let new = self.folder.join("progress.new");
        let write = || {
            let mut file = File::create(&new)?;
            file.write_all(text.as_bytes())?;
            file.sync_data()?;
            fs::rename(&new, self.folder.join(PROGRESS))
        };
        if let Err(error) = write() {
            self.line(&format!("the progress could not be saved: {error}"));
        }
    }
}

/// Writes down every command before it runs, so the last line of the log is
/// what was happening if everything stops.
struct Logged<'a, 'b> {
    inner: &'a dyn CommandRunner,
    journal: &'a Mutex<&'b mut Journal>,
}

fn lock<'a, 'b>(journal: &'a Mutex<&'b mut Journal>) -> MutexGuard<'a, &'b mut Journal> {
    journal.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Logged<'_, '_> {
    fn before(&self, cmd: &Cmd) {
        let mut journal = lock(self.journal);
        journal.line(&format!("$ {cmd}"));
        let _ = journal.log.sync_data();
    }
}

impl CommandRunner for Logged<'_, '_> {
    fn run(&self, cmd: &Cmd) -> Result<Output, RunError> {
        self.before(cmd);
        let result = self.inner.run(cmd);
        let mut journal = lock(self.journal);
        match &result {
            Ok(output) if output.status != 0 => {
                journal.line(&format!("  ({}) {}", output.status, output.stderr.trim()));
            }
            Ok(_) => {}
            Err(error) => journal.line(&format!("  {error}")),
        }
        drop(journal);
        result
    }

    // its lines get here as events
    fn stream(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output, RunError> {
        self.before(cmd);
        self.inner.stream(cmd, line)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    /// It got to the end, but these checks say that it may not start.
    WithProblems(Vec<Failed>),
    /// Everything is still mounted, to try again from `step`.
    Stopped {
        step: Step,
        error: StepError,
    },
    Interrupted {
        step: Step,
    },
}

/// `stop` is looked at between steps: none is left halfway.
pub fn install(
    ctx: &Context,
    from: Step,
    journal: &mut Journal,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Event),
) -> Outcome {
    journal.begin(ctx.plan, from);
    let journal = Mutex::new(journal);
    let runner = Logged {
        inner: ctx.runner,
        journal: &journal,
    };
    let ctx = &Context {
        runner: &runner,
        stop,
        ..*ctx
    };
    let mut tell = |event: Event| {
        lock(&journal).note(&event);
        tell(event);
    };
    let mut problems = Vec::new();
    for step in STEPS.into_iter().filter(|step| *step >= from) {
        lock(&journal).reach(step);
        if stop.load(Ordering::Relaxed) {
            lock(&journal).line("asked to stop");
            let closed = unmount(ctx.runner, ctx.target);
            if let Err(error) = closed {
                lock(&journal).line(&format!("still mounted: {error}"));
            }
            return Outcome::Interrupted { step };
        }
        match run_step(ctx, step, &mut tell) {
            Ok(failed) => problems = failed,
            Err(error) => {
                lock(&journal).line(&format!("stopped: {error}"));
                if step > Step::Base {
                    let _ = lock(&journal).copy_to(ctx.target);
                }
                return Outcome::Stopped { step, error };
            }
        }
    }
    problems.extend(close(ctx, &journal));
    if problems.is_empty() {
        Outcome::Installed
    } else {
        Outcome::WithProblems(problems)
    }
}

/// Until it is unmounted, the end could be only in memory.
fn close(ctx: &Context, journal: &Mutex<&mut Journal>) -> Option<Failed> {
    let mut held = lock(journal);
    held.line("finished");
    held.update(|saved| saved.finished = true);
    let copied = held.copy_to(ctx.target);
    drop(held);
    let closed = ctx.runner.check(&Cmd::new("sync", &[]));
    let closed = closed.and_then(|_| unmount(ctx.runner, ctx.target));
    let detail = match (closed, copied) {
        (Err(error), _) => error.to_string(),
        (_, Err(error)) => error.to_string(),
        _ => return None,
    };
    Some(Failed {
        label: "closing".into(),
        detail,
    })
}

/// While it exists the computer does not go to sleep.
pub struct KeepAwake(Child);

impl KeepAwake {
    /// None if there is nobody to ask, like in a small virtual machine.
    pub fn new() -> Option<Self> {
        let options = [
            "--what=sleep:shutdown:idle:handle-lid-switch",
            "--who=Octopus",
            "--why=Installing",
            "sleep",
            "infinity",
        ];
        let child = Command::new("systemd-inhibit")
            .args(options)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        child.ok().map(Self)
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use octopus_core::plan::Owner;

    use super::*;
    use crate::runner::fake::FakeRunner;
    use crate::steps::tests::{PASSWORD, World};

    fn go(world: &World, runner: &FakeRunner, from: Step, stop: &AtomicBool) -> Outcome {
        let mut journal = Journal::open(&world.state()).unwrap();
        install(&world.ctx(runner), from, &mut journal, stop, &mut |_| {})
    }
    fn never() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn stops_at_the_first_failure_and_resumes_there() {
        let world = World::new();
        world.fake("pacstrap-fails", "error: failed retrieving file");
        let runner = world.runner();
        let mut journal = Journal::open(&world.state()).unwrap();
        let mut go = |from| {
            install(
                &world.ctx(&runner),
                from,
                &mut journal,
                &never(),
                &mut |_| {},
            )
        };
        let Outcome::Stopped { step, error } = go(Step::Partitions) else {
            panic!("it did not stop");
        };
        assert_eq!(step, Step::Base);
        assert!(error.to_string().contains("failed retrieving file"));
        assert!(world.has_fake("mounted"));
        let before = runner.lines().len();

        world.forget("pacstrap-fails");
        assert_eq!(go(Step::Base), Outcome::Installed);
        for line in &runner.lines()[before..] {
            let writes = ["sfdisk --lock", "mkfs", "wipefs"];
            assert!(!writes.iter().any(|w| line.starts_with(w)), "{line}");
        }
        assert!(!world.has_fake("mounted"));
        assert_eq!(Journal::unfinished(&world.state()), None);
    }
    #[test]
    fn closing_the_terminal_ends_the_current_step_and_no_more() {
        let world = World::new();
        let runner = world.runner();
        let stop = never();
        let mut journal = Journal::open(&world.state()).unwrap();
        let outcome = install(
            &world.ctx(&runner),
            Step::Partitions,
            &mut journal,
            &stop,
            &mut |event| {
                if matches!(event, Event::Disk(Progress::WritingTable { .. })) {
                    stop.store(true, Ordering::Relaxed);
                }
            },
        );
        assert_eq!(outcome, Outcome::Interrupted { step: Step::Mount });
        assert!(!runner.lines().iter().any(|line| line.starts_with("mkfs")));
        assert!(!world.has_fake("mounted"));

        let unfinished = Journal::unfinished(&world.state()).unwrap();
        assert_eq!(unfinished.step, Step::Mount);
        assert_eq!(unfinished.touched, ["/dev/vda"]);
        assert_eq!(unfinished.backups[0].path, "/dev/vda");
    }
    #[test]
    fn stopping_before_writing_leaves_nothing_pending() {
        let world = World::new();
        let runner = world.runner();
        let stop = AtomicBool::new(true);
        let step = Step::Partitions;
        assert_eq!(
            go(&world, &runner, step, &stop),
            Outcome::Interrupted { step }
        );
        assert_eq!(Journal::unfinished(&world.state()), None);
    }
    #[test]
    fn the_log_has_every_command_and_no_password() {
        let mut world = World::new();
        world.plan.user.reuse = Some(Owner {
            uid: world.uid(),
            gid: world.uid(),
        });
        let runner = world.runner();
        assert_eq!(
            go(&world, &runner, Step::Partitions, &never()),
            Outcome::Installed
        );
        let log = fs::read_to_string(world.target().join("var/log/octopus/install.log")).unwrap();
        for text in [
            "$ sfdisk --lock",
            "$ pacstrap -K",
            "$ arch-chroot",
            "  installing base",
        ] {
            assert!(log.contains(text), "{text}");
        }
        assert!(world.target().join("var/log/octopus/plan.json").exists());
        assert!(
            world
                .target()
                .join("var/log/octopus/tables/vda-1.sfdisk")
                .exists()
        );
        for file in world.every_file() {
            let bytes = fs::read(&file).unwrap_or_default();
            let found = String::from_utf8_lossy(&bytes).contains(PASSWORD);
            assert!(!found, "{}", file.display());
        }
    }
    #[test]
    fn problems_are_not_success() {
        let world = World::new();
        world.fake("disabled", "greetd");
        let outcome = go(&world, &world.runner(), Step::Partitions, &never());
        let Outcome::WithProblems(problems) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(problems[0].label, "services");
        // a system that stays mounted could be missing its last files
        let world = World::new();
        let mut journal = Journal::open(&world.state()).unwrap();
        let runner = world.runner();
        world.run(&runner, Step::Partitions).unwrap();
        world.run(&runner, Step::Mount).unwrap();
        world.fake("umount-fails", "target is busy");
        let outcome = install(
            &world.ctx(&runner),
            Step::Base,
            &mut journal,
            &never(),
            &mut |_| {},
        );
        assert!(matches!(outcome, Outcome::WithProblems(p) if p[0].label == "closing"));
    }
    #[test]
    fn only_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("octopus");
        let first = claim(&state).unwrap();
        assert!(first.is_some());
        assert!(claim(&state).unwrap().is_none());
        drop(first);
        assert!(claim(&state).unwrap().is_some());
    }
}
