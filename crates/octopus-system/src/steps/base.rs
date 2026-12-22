//! Step 3: the packages.

use std::fs;

use super::{Context, StepError, Tell, io};
use crate::runner::Cmd;

const CACHE: &str = "var/cache/pacman/pkg";

pub fn base(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    // The boot image takes the keyboard from here and is made while the
    // packages are installed. The rest has to wait: a file that is already
    // there would make pacman leave its own aside.
    let system = &ctx.plan.system;
    let keymap = format!("KEYMAP={}\n", system.keyboard.console);
    ctx.write("etc/vconsole.conf", &keymap, 0o644)?;
    let language = format!("LANG={}\n", system.locale);
    ctx.write("etc/locale.conf", &language, 0o644)?;

    // of a pacman that was stopped halfway
    let lock = ctx.path("var/lib/pacman/db.lck");
    if lock.exists() {
        fs::remove_file(&lock).map_err(io("db.lck"))?;
    }
    let config = ctx.sources.config.to_string_lossy();
    let mut pacstrap = Cmd::new("pacstrap", &["-K", "-C", &config]);
    if ctx.sources.shared_cache.is_some() {
        pacstrap = pacstrap.arg("-c");
    }
    pacstrap = pacstrap.arg(&ctx.target.to_string_lossy());
    for package in ctx.plan.packages(ctx.catalog) {
        pacstrap = pacstrap.arg(&package);
    }
    ctx.stream(&pacstrap, tell)?;
    clear_cache(ctx)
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
