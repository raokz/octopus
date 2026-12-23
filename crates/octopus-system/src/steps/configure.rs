//! Step 4: the files of the new system.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;

use octopus_core::config::{
    ADJTIME_LOCAL, SUDOERS, arch_mirrorlist, fstab, greetd, locale_gen, pacman_conf,
};

use super::{Context, StepError, Tell, io};
use crate::runner::Cmd;

pub fn configure(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    let system = &ctx.plan.system;
    ctx.write("etc/fstab", &wanted_fstab(ctx)?, 0o644)?;

    let packaged = ctx.read("etc/pacman.conf")?;
    let ours = pacman_conf(&packaged, ctx.plan.cpu)
        .ok_or_else(|| StepError::Unexpected("pacman.conf has no [core]".into()))?;
    ctx.write("etc/pacman.conf", &ours, 0o644)?;
    if !has_servers(ctx) {
        ctx.write("etc/pacman.d/mirrorlist", &arch_mirrorlist(), 0o644)?;
    }

    ctx.write("etc/hostname", &format!("{}\n", system.hostname), 0o644)?;
    let locales = locale_gen(&ctx.read("etc/locale.gen")?, &system.locale);
    ctx.write("etc/locale.gen", &locales, 0o644)?;
    ctx.stream(&ctx.chroot(&["locale-gen"]), tell)?;
    set_timezone(ctx)?;
    if ctx.plan.windows_boot.is_some() {
        ctx.write("etc/adjtime", ADJTIME_LOCAL, 0o644)?;
    }

    ctx.write("etc/sudoers.d/10-wheel", SUDOERS, 0o440)?;
    let user = &ctx.plan.user;
    let command = session_command(ctx)?;
    let login = greetd(&command, user.autologin.then_some(user.name.as_str()));
    ctx.write("etc/greetd/config.toml", &login, 0o644)?;

    let root = format!("--root={}", ctx.target.display());
    let enable = Cmd::new("systemctl", &[&root, "enable"]);
    let services = ctx.catalog.services.iter();
    let enable = services.fold(enable, |cmd, service| cmd.arg(service));
    ctx.runner.check(&enable)?;
    Ok(())
}

pub fn wanted_fstab(ctx: &Context) -> Result<String, StepError> {
    let mounts = ctx.plan.mounts();
    let mut uuids = BTreeMap::new();
    for mount in &mounts {
        if !uuids.contains_key(&mount.node) {
            uuids.insert(mount.node.clone(), ctx.tag(&mount.node, "UUID")?);
        }
    }
    fstab(&mounts, &uuids).map_err(|node| StepError::Unexpected(format!("{node} has no UUID")))
}

pub fn has_servers(ctx: &Context) -> bool {
    let list = ctx.read("etc/pacman.d/mirrorlist").unwrap_or_default();
    list.lines().any(|line| line.starts_with("Server"))
}

fn session_command(ctx: &Context) -> Result<String, StepError> {
    let id = &ctx.plan.compositor;
    let compositor = ctx.catalog.component(id);
    let command = compositor.and_then(|c| c.session_command.clone());
    command.ok_or_else(|| StepError::Unexpected(format!("{id} is not a compositor")))
}

fn set_timezone(ctx: &Context) -> Result<(), StepError> {
    let zone = format!("usr/share/zoneinfo/{}", ctx.plan.system.timezone);
    if !ctx.path(&zone).is_file() {
        return Err(StepError::Unexpected(format!("/{zone} does not exist")));
    }
    let link = ctx.path("etc/localtime");
    if link.is_symlink() || link.exists() {
        fs::remove_file(&link).map_err(io("etc/localtime"))?;
    }
    symlink(format!("../{zone}"), link).map_err(io("etc/localtime"))
}
