//! Step 3: the packages.

use std::fs;
use std::sync::atomic::Ordering;
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::{Context, Event, StepError, Tell, end_key_agent, io};
use crate::runner::{Cmd, RunError};

/// How many times it asks for the packages by itself.
const TRIES: u32 = 3;
const CACHE: &str = "var/cache/pacman/pkg";

pub fn base(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    let mut tries = 1;
    loop {
        match try_base(ctx, tell) {
            Err(StepError::Run(error)) if tries < TRIES && is_download(&error) => {
                tell(Event::Again);
                if !wait(ctx) {
                    return Err(error.into());
                }
            }
            other => return other,
        }
        tries += 1;
    }
}

/// False if someone asked to stop meanwhile.
fn wait(ctx: &Context) -> bool {
    let start = Instant::now();
    loop {
        if ctx.stop.load(Ordering::Relaxed) {
            return false;
        }
        if start.elapsed() >= ctx.retry_wait {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
}

/// What a server that is being updated causes, or a network that fails.
fn is_download(error: &RunError) -> bool {
    let said = error.reason();
    let signs = [
        "failed retrieving file",
        "failed to retrieve some files",
        "download library error",
    ];
    signs.iter().any(|sign| said.contains(sign))
}

fn try_base(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    start_again(ctx)?;
    // The boot image takes the keyboard from here and is made while the
    // packages are installed. The rest has to wait: a file that is already
    // there would make pacman leave its own aside.
    let system = &ctx.plan.system;
    let keymap = format!("KEYMAP={}\n", system.keyboard.console);
    ctx.write("etc/vconsole.conf", &keymap, 0o644)?;
    let language = format!("LANG={}\n", system.locale);
    ctx.write("etc/locale.conf", &language, 0o644)?;

    let config = ctx.sources.config.to_string_lossy();
    let mut pacstrap = Cmd::new("pacstrap", &["-K", "-C", &config]);
    if ctx.sources.shared_cache.is_some() {
        pacstrap = pacstrap.arg("-c");
    }
    pacstrap = pacstrap.arg(&ctx.target.to_string_lossy());
    // The database is new: what a kept /boot has, or an earlier try that was
    // cut while unpacking, belongs to nobody and would stop it for ever.
    pacstrap = pacstrap.arg("--overwrite=*");
    for package in ctx.plan.packages(ctx.catalog) {
        pacstrap = pacstrap.arg(&package);
    }
    ctx.stream(&pacstrap, tell)?;
    clear_cache(ctx)
}

/// Forgets what an earlier try unpacked. It would count as installed, without
/// the programs that run at the end, and one package would be half written
/// down. Both folders are always in the new disk of /; what was downloaded is
/// in another one.
fn start_again(ctx: &Context) -> Result<(), StepError> {
    end_key_agent(ctx.runner, ctx.target);
    for inside in ["etc", "var/lib/pacman/local"] {
        let folder = ctx.path(inside);
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(io(inside))?;
        }
    }
    let lock = ctx.path("var/lib/pacman/db.lck");
    if lock.exists() {
        fs::remove_file(&lock).map_err(io("db.lck"))?;
    }
    Ok(())
}

/// One gigabyte that only helped in case of trying again.
fn clear_cache(ctx: &Context) -> Result<(), StepError> {
    let folder = ctx.path(CACHE);
    if !folder.exists() {
        return Ok(());
    }
    for file in fs::read_dir(folder).map_err(io(CACHE))? {
        let file = file.map_err(io(CACHE))?;
        if file.file_type().is_ok_and(|kind| kind.is_file()) {
            fs::remove_file(file.path()).map_err(io(CACHE))?;
        }
    }
    Ok(())
}
