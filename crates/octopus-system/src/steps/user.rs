//! Step 5: the account.

use std::fs;
use std::os::unix::fs::{PermissionsExt, chown};
use std::path::Path;

use octopus_core::disk::FsKind;

use super::{Context, StepError, Tell, folder_owner, io};

pub fn user(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    let user = &ctx.plan.user;
    let name = user.name.as_str();
    let owner = user.owner();
    let home = ctx.home();
    let found = folder_owner(&ctx.path(&home))?;
    // Mounting something inside makes the folder too, as root.
    let holds_mount = ctx
        .plan
        .mounts()
        .iter()
        .any(|m| Path::new(&m.path).starts_with(&home));
    match found {
        None => {}
        Some(uid) if uid == owner.uid || uid == 0 && holds_mount => {}
        Some(uid) => {
            return Err(StepError::Unexpected(format!(
                "{home} already exists and belongs to user {uid}"
            )));
        }
    }

    let (uid, gid) = (owner.uid.to_string(), owner.gid.to_string());
    match ctx.account(name)? {
        // of an earlier try
        Some(known) if known == (owner.uid, owner.gid) => {
            let groups = ["usermod", "--append", "--groups", "wheel", name];
            ctx.runner.check(&ctx.chroot(&groups))?;
        }
        Some((other, _)) => {
            return Err(StepError::Unexpected(format!(
                "{name} already is user {other}"
            )));
        }
        None => {
            if !has_group(ctx, owner.gid)? {
                ctx.runner
                    .check(&ctx.chroot(&["groupadd", "--gid", &gid, name]))?;
            }
            let create = if user.reuse.is_some() && found.is_some() {
                "--no-create-home"
            } else {
                "--create-home"
            };
            let numbers = ["useradd", create, "--uid", &uid, "--gid", &gid];
            let rest = ["--groups", "wheel", "--shell", "/bin/bash", name];
            ctx.stream(&ctx.chroot(&[numbers.as_slice(), &rest].concat()), tell)?;
        }
    }
    if found.is_some() {
        // `useradd` leaves a folder that was already there as it is
        if user.reuse.is_none() {
            give_to_user(ctx, &home, 0o700)?;
        }
        // Only what is missing. A link that leads nowhere makes it fail, and
        // that is how the user had it.
        let copy = ["cp", "--recursive", "--update=none", "/etc/skel/.", &home];
        ctx.runner.run(&ctx.as_user(&copy))?;
    }

    let secret = ctx.password.expose();
    let passwords = ctx.chroot(&["chpasswd"]);
    let passwords = passwords.secret(&[name, ":", secret, "\nroot:", secret, "\n"]);
    ctx.runner.check(&passwords)?;

    open_new_folders(ctx)?;
    if user.cache_on_root || links_to_an_earlier_cache(ctx) {
        move_cache(ctx)?;
    }
    Ok(())
}

fn has_group(ctx: &Context, gid: u32) -> Result<bool, StepError> {
    let groups = ctx.read("etc/group")?;
    let mut numbers = groups.lines().filter_map(|line| line.split(':').nth(2));
    Ok(numbers.any(|number| number.parse() == Ok(gid)))
}

fn give_to_user(ctx: &Context, inside: &str, mode: u32) -> Result<(), StepError> {
    let owner = ctx.plan.user.owner();
    let path = ctx.path(inside);
    chown(&path, Some(owner.uid), Some(owner.gid)).map_err(io(inside))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).map_err(io(inside))
}

/// A new partition for files belongs to root, and nobody could use it.
fn open_new_folders(ctx: &Context) -> Result<(), StepError> {
    for mount in ctx.plan.mounts().iter().filter(|m| m.fresh) {
        let path = &mount.path;
        let for_people = ["/mnt/", "/media/"].iter().any(|f| path.starts_with(f))
            || path.starts_with(&(ctx.home() + "/"));
        if for_people && matches!(mount.fs, FsKind::Btrfs | FsKind::Ext4 | FsKind::Xfs) {
            give_to_user(ctx, path, 0o755)?;
        }
    }
    Ok(())
}

/// Of a system that is not there any more. No program opens a window while
/// its cache leads nowhere.
fn links_to_an_earlier_cache(ctx: &Context) -> bool {
    fs::read_link(ctx.path(&format!("{}/.cache", ctx.home())))
        .is_ok_and(|to| to.to_string_lossy().starts_with("/var/cache/home-"))
}

/// Programs keep thousands of small files there, too many for a mechanical
/// disk.
fn move_cache(ctx: &Context) -> Result<(), StepError> {
    let folder = format!("/var/cache/home-{}", ctx.plan.user.name);
    fs::create_dir_all(ctx.path(&folder)).map_err(io(&folder))?;
    give_to_user(ctx, &folder, 0o700)?;

    let link = format!("{}/.cache", ctx.home());
    let place = ctx.path(&link);
    if let Ok(to) = fs::read_link(&place) {
        let there = ctx.path(&ctx.home()).join(&to);
        let there = ctx.path(
            &there
                .strip_prefix(ctx.target)
                .unwrap_or(&there)
                .to_string_lossy(),
        );
        if there.exists() {
            return Ok(()); // it already goes here, or where the user wanted
        }
    } else if place.exists() {
        return Ok(()); // it has files
    }
    let options = ["ln", "--symbolic", "--force", "--no-target-directory"];
    let args = [options.as_slice(), &[&folder, &link]].concat();
    ctx.runner.check(&ctx.as_user(&args))?;
    Ok(())
}
