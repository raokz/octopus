//! Steps 1 and 2: the partition tables, the filesystems and the mounts.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use octopus_core::config::fs_name;
use octopus_core::disk::Disk;
use octopus_core::ops::Operation;
use octopus_core::plan::Mount;

use super::{Context, Event, StepError, Tell, io, unmount};
use crate::apply::{format_disks, write_disks};
use crate::runner::{Cmd, RunError};

/// What the firmware had before the installation.
pub const FIRMWARE_BEFORE: &str = "firmware.txt";
const LOG_FOLDER: &str = "var/log/octopus";

pub fn partitions(ctx: &Context, ops: &[Operation], tell: Tell) -> Result<(), StepError> {
    fs::create_dir_all(ctx.state).map_err(io(&ctx.state.to_string_lossy()))?;
    let before = ctx.state.join(FIRMWARE_BEFORE);
    if let Ok(entries) = ctx.runner.check(&Cmd::new("efibootmgr", &[])) {
        fs::write(&before, entries.stdout).map_err(io(FIRMWARE_BEFORE))?;
    }
    // if it cannot be closed, better now than with new tables
    unmount(ctx.runner, ctx.target)?;
    let disks = ctx.plan.draft.disks.iter();
    let expected: Vec<Disk> = disks.map(|d| d.disk.clone()).collect();
    let backups = ctx.state.join("tables");
    let mut progress = |p| tell(Event::Disk(p));
    write_disks(ctx.runner, &expected, ops, &backups, &mut progress)?;
    Ok(())
}

/// Doing it again formats again, so it is only offered while nothing else was
/// done.
pub fn mount(ctx: &Context, ops: &[Operation], tell: Tell) -> Result<(), StepError> {
    unmount(ctx.runner, ctx.target)?;
    let mut progress = |p| tell(Event::Disk(p));
    format_disks(ctx.runner, &ctx.plan.draft, ops, &mut progress)?;

    let mounts = ctx.plan.mounts();
    fs::create_dir_all(ctx.target).map_err(io(&ctx.target.to_string_lossy()))?;
    create_subvolumes(ctx, &mounts)?;
    for mount in mounts.iter().filter(|m| m.path != "none") {
        let folder = ctx.path(&mount.path);
        fs::create_dir_all(&folder).map_err(io(&mount.path))?;
        if mount.is_attached() {
            attach(ctx, mount, &mount.option_text(), &folder)?;
        }
        // pacman does not touch folders that are already there
        let mode = match mount.path.as_str() {
            "/root" => 0o750,
            "/var/tmp" => 0o1777,
            _ => continue,
        };
        if mount.fresh {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(&folder, mode).map_err(io(&mount.path))?;
        }
    }
    copy_tables(ctx).map_err(io(LOG_FOLDER))
}

fn attach(ctx: &Context, mount: &Mount, options: &str, folder: &Path) -> Result<(), RunError> {
    // the rest is for systemd
    let options: Vec<&str> = options
        .split(',')
        .filter(|o| *o != "nofail" && !o.starts_with("x-systemd."))
        .collect();
    let options = match options.join(",") {
        empty if empty.is_empty() => "defaults".into(),
        options => options,
    };
    let folder = folder.to_string_lossy();
    let kind = fs_name(&mount.fs);
    let mount = Cmd::new("mount", &["-t", kind, "-o", &options, &mount.node, &folder]);
    ctx.runner.check(&mount).map(drop)
}

/// The root has to be mounted without any for them to be made side by side.
fn create_subvolumes(ctx: &Context, mounts: &[Mount]) -> Result<(), StepError> {
    let root = mounts.iter().find(|m| m.path == "/");
    let Some(root) = root.filter(|root| root.fresh && root.subvol.is_some()) else {
        return Ok(());
    };
    attach(ctx, root, &root.options.join(","), ctx.target)?;
    let mine = mounts.iter().filter(|m| m.node == root.node);
    for name in mine.filter_map(|m| m.subvol.as_ref()) {
        let path = ctx.path(name);
        let args = ["subvolume", "create", &path.to_string_lossy()];
        ctx.runner.check(&Cmd::new("btrfs", &args))?;
    }
    unmount(ctx.runner, ctx.target)?;
    Ok(())
}

fn copy_tables(ctx: &Context) -> std::io::Result<()> {
    let log = ctx.path(LOG_FOLDER);
    let to = log.join("tables");
    fs::create_dir_all(&to)?;
    fs::set_permissions(&log, fs::Permissions::from_mode(0o700))?;
    let from = ctx.state.join("tables");
    if !from.exists() {
        return Ok(()); // the disks had no table
    }
    for file in fs::read_dir(from)? {
        let file = file?;
        fs::copy(file.path(), to.join(file.file_name()))?;
    }
    Ok(())
}
