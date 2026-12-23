//! The nine steps of an installation.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread::sleep;
use std::time::Duration;

use octopus_core::component::Catalog;
use octopus_core::ops::operations;
use octopus_core::plan::InstallPlan;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::apply::{ApplyError, Progress, guard};
use crate::preflight::Sources;
use crate::runner::{Cmd, CommandRunner, RunError};
use crate::secret::Secret;

mod base;
mod boot;
mod configure;
mod desktop;
mod disks;
mod user;
mod verify;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Step {
    Partitions,
    Mount,
    Base,
    Configure,
    User,
    Boot,
    Compositor,
    Shell,
    Check,
}

pub const STEPS: [Step; 9] = [
    Step::Partitions,
    Step::Mount,
    Step::Base,
    Step::Configure,
    Step::User,
    Step::Boot,
    Step::Compositor,
    Step::Shell,
    Step::Check,
];

#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub runner: &'a dyn CommandRunner,
    pub plan: &'a InstallPlan,
    pub catalog: &'a Catalog,
    pub password: &'a Secret,
    pub sources: &'a Sources,
    /// Where the new system gets mounted.
    pub target: &'a Path,
    /// What the installer remembers, outside of the new system.
    pub state: &'a Path,
    /// Before downloading again.
    pub retry_wait: Duration,
    /// Someone asked the program to end.
    pub stop: &'a AtomicBool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Started(Step),
    Line(String),
    /// A download failed, and what was missing is asked for once more.
    Again,
    Disk(Progress),
    Finished(Step),
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StepError {
    #[error("only virtual disks inside a virtual machine are accepted")]
    NotVirtual,
    #[error("{0}")]
    Disk(ApplyError),
    #[error("{0}")]
    Run(#[from] RunError),
    #[error("{path}: {reason}")]
    Io { path: String, reason: String },
    #[error("{0}")]
    Unexpected(String),
}

impl From<ApplyError> for StepError {
    fn from(error: ApplyError) -> Self {
        match error {
            ApplyError::NotVirtual => Self::NotVirtual,
            other => Self::Disk(other),
        }
    }
}

/// A final check that did not pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub label: String,
    pub detail: String,
}

type Tell<'a> = &'a mut dyn FnMut(Event);

/// The list is always empty except for `Step::Check`.
pub fn run_step(ctx: &Context, step: Step, tell: Tell) -> Result<Vec<Failed>, StepError> {
    let ops = operations(&ctx.plan.draft);
    guard(ctx.runner, &ops)?;
    tell(Event::Started(step));
    if step > Step::Mount
        && let Some(folder) = not_mounted(ctx)?
    {
        // It would go to the memory of the live system, or to the disk of /
        // what is meant for another.
        let folder = folder.display();
        return Err(StepError::Unexpected(format!("{folder} is not mounted")));
    }
    let mut failed = Vec::new();
    match step {
        Step::Partitions => disks::partitions(ctx, &ops, tell)?,
        Step::Mount => disks::mount(ctx, &ops, tell)?,
        Step::Base => base::base(ctx, tell)?,
        Step::Configure => configure::configure(ctx, tell)?,
        Step::User => user::user(ctx, tell)?,
        Step::Boot => boot::boot(ctx, tell)?,
        Step::Compositor => desktop::component(ctx, &ctx.plan.compositor)?,
        Step::Shell => {
            if let Some(shell) = &ctx.plan.shell {
                desktop::component(ctx, shell)?;
            }
        }
        Step::Check => failed = verify::verify(ctx),
    }
    tell(Event::Finished(step));
    Ok(failed)
}

pub fn unmount(runner: &dyn CommandRunner, target: &Path) -> Result<(), RunError> {
    if !is_mounted(runner, target)? {
        return Ok(());
    }
    end_key_agent(runner, target);
    let umount = Cmd::new("umount", &["--recursive", &target.to_string_lossy()]);
    // something that is ending takes a moment to let go
    for _ in 0..10 {
        match runner.check(&umount) {
            Err(error) if error.reason().contains("busy") => sleep(Duration::from_millis(200)),
            other => return other.map(drop),
        }
    }
    runner.check(&umount).map(drop)
}

/// `pacstrap -K` leaves a program of `gpg` running, with files open in the new
/// system. It is found by its arguments: `gpgconf` looks for it by the exact
/// spelling of the folder, which has two slashes in the middle.
fn end_key_agent(runner: &dyn CommandRunner, target: &Path) {
    let target: String = target
        .to_string_lossy()
        .chars()
        .flat_map(|c| {
            let escape = !(c.is_alphanumeric() || matches!(c, '/' | '_' | '-'));
            escape.then_some('\\').into_iter().chain([c])
        })
        .collect();
    let agents = "^(gpg-agent|keyboxd|dirmngr|scdaemon)";
    let pattern = format!("{agents} .*--homedir {target}/+etc/pacman\\.d/gnupg");
    // 1 is that there was none
    let _ = runner.run(&Cmd::new("pkill", &["--full", &pattern]));
}

/// The first folder that does not have its partition.
fn not_mounted(ctx: &Context) -> Result<Option<PathBuf>, StepError> {
    #[derive(Deserialize)]
    struct Found {
        target: PathBuf,
        source: String,
    }
    #[derive(Deserialize)]
    struct List {
        filesystems: Vec<Found>,
    }
    let options = [
        "--json",
        "--list",
        "--nofsroot",
        "--output",
        "TARGET,SOURCE",
    ];
    let text = ctx.runner.check(&Cmd::new("findmnt", &options))?.stdout;
    let list: List = serde_json::from_str(&text)
        .map_err(|error| StepError::Unexpected(format!("findmnt: {error}")))?;
    let mounts = ctx.plan.mounts();
    let ours = mounts.iter().filter(|mount| mount.is_attached());
    let missing = ours.map(|mount| (ctx.path(&mount.path), &mount.node));
    let mut missing = missing.filter(|(folder, node)| {
        // the last one covers the others
        let mut there = list.filesystems.iter().rev();
        // `join` leaves a / at the end of the root
        let there = there.find(|f| f.target.components().eq(folder.components()));
        there.is_none_or(|f| f.source != **node)
    });
    Ok(missing
        .next()
        .map(|(folder, _)| folder.components().collect()))
}

fn is_mounted(runner: &dyn CommandRunner, target: &Path) -> Result<bool, RunError> {
    let target = target.to_string_lossy();
    let findmnt = Cmd::new("findmnt", &["--noheadings", "--mountpoint", &target]);
    Ok(runner.run(&findmnt)?.status == 0)
}

impl Context<'_> {
    /// Where something of the new system is now.
    fn path(&self, inside: &str) -> PathBuf {
        self.target.join(inside.trim_start_matches('/'))
    }

    fn chroot(&self, args: &[&str]) -> Cmd {
        let cmd = Cmd::new("arch-chroot", &[&self.target.to_string_lossy()]);
        args.iter().fold(cmd, |cmd, arg| cmd.arg(arg))
    }

    /// For anything inside the home folder: a link there must lead nowhere the
    /// user could not go.
    fn as_user(&self, args: &[&str]) -> Cmd {
        let target = self.target.to_string_lossy();
        let cmd = Cmd::new("arch-chroot", &["-u", &self.plan.user.name, &target]);
        args.iter().fold(cmd, |cmd, arg| cmd.arg(arg))
    }

    fn home(&self) -> String {
        format!("/home/{}", self.plan.user.name)
    }

    fn stream(&self, cmd: &Cmd, tell: Tell) -> Result<(), RunError> {
        let mut line = |text: &str| tell(Event::Line(text.into()));
        self.runner.stream(cmd, &mut line).map(drop)
    }

    /// The identifier `tag` of a partition, read from the disk and not from a
    /// cache that could be of what was there before.
    fn tag(&self, node: &str, tag: &str) -> Result<String, StepError> {
        let options = ["--probe", "--match-tag", tag, "--output", "value", node];
        let output = self.runner.check(&Cmd::new("blkid", &options))?;
        let value = output.stdout.trim();
        if value.is_empty() {
            return Err(StepError::Unexpected(format!("{node} has no {tag}")));
        }
        Ok(value.into())
    }

    fn read(&self, inside: &str) -> Result<String, StepError> {
        fs::read_to_string(self.path(inside)).map_err(io(inside))
    }

    /// Whole or not at all, and with these permissions from the start.
    fn write(&self, inside: &str, text: &str, mode: u32) -> Result<(), StepError> {
        let path = self.path(inside);
        let new = PathBuf::from(format!("{}.octopus-new", path.display()));
        let write = || {
            fs::create_dir_all(path.parent().unwrap_or(self.target))?;
            fs::write(&new, text)?;
            fs::set_permissions(&new, fs::Permissions::from_mode(mode))?;
            fs::rename(&new, &path)
        };
        write().map_err(io(inside))
    }

    /// User and group of an account of the new system.
    fn account(&self, name: &str) -> Result<Option<(u32, u32)>, StepError> {
        let text = self.read("etc/passwd")?;
        let mut lines = text.lines().map(|line| line.split(':').collect::<Vec<_>>());
        let line = lines.find(|fields| fields.len() > 3 && fields[0] == name);
        Ok(line.and_then(|fields| Some((fields[2].parse().ok()?, fields[3].parse().ok()?))))
    }
}

fn io(path: &str) -> impl Fn(std::io::Error) -> StepError {
    move |error| StepError::Io {
        path: path.into(),
        reason: error.to_string(),
    }
}

/// The owner of a folder that is really a folder, or None if there is nothing.
fn folder_owner(path: &Path) -> Result<Option<u32>, StepError> {
    let shown = path.display().to_string();
    match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => Ok(Some(found.uid())),
        Ok(_) => Err(StepError::Unexpected(format!("{shown} is not a folder"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(&shown)(e)),
    }
}

#[cfg(test)]
pub(crate) mod tests;
