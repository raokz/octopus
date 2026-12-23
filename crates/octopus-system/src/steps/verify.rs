//! Step 9: whether it will really start. Finishing the other steps is not
//! enough to say so.

use std::fs;
use std::os::unix::fs::MetadataExt;

use octopus_core::config::{KERNELS, kernel_options, repositories};

use super::boot::{Firmware, MENU, has_content, our_entry};
use super::configure::{has_servers, wanted_fstab};
use super::disks::FIRMWARE_BEFORE;
use super::{Context, Failed, StepError};
use crate::apply::mismatch;
use crate::probe::probe;
use crate::runner::Cmd;

/// Ok(Some) is what is wrong; an error is a check that could not be done, and
/// that is not passing it either.
type Finding = Result<Option<String>, StepError>;
type Check = fn(&Context) -> Finding;

const CHECKS: [(&str, Check); 12] = [
    ("fstab", fstab),
    ("kernels", kernels),
    ("boot options", boot_options),
    ("firmware", firmware),
    ("windows", windows),
    ("repositories", repository_list),
    ("packages", packages),
    ("user", user),
    ("services", services),
    ("login", login),
    ("mango", mango),
    ("kept partitions", kept_partitions),
];

pub fn verify(ctx: &Context) -> Vec<Failed> {
    let checks = CHECKS.iter().filter_map(|(label, check)| {
        let detail = match check(ctx) {
            Ok(None) => return None,
            Ok(Some(wrong)) => wrong,
            Err(error) => error.to_string(),
        };
        Some(Failed {
            label: (*label).into(),
            detail,
        })
    });
    checks.collect()
}

fn wrong(is_wrong: bool, detail: impl Into<String>) -> Finding {
    Ok(is_wrong.then(|| detail.into()))
}

fn fstab(ctx: &Context) -> Finding {
    let wanted = wanted_fstab(ctx)?;
    wrong(
        ctx.read("etc/fstab")? != wanted,
        "it is not what was chosen",
    )
}

fn kernels(ctx: &Context) -> Finding {
    let menu = ctx.read(MENU)?;
    for kernel in KERNELS {
        let files = [
            format!("vmlinuz-{kernel}"),
            format!("initramfs-{kernel}.img"),
        ];
        for file in files {
            let listed = menu
                .lines()
                .any(|line| line.ends_with(&format!("boot():/{file}")));
            if !listed {
                return Ok(Some(format!("the menu does not have {file}")));
            }
            if !has_content(&ctx.path(&format!("boot/{file}"))) {
                return Ok(Some(format!("/boot/{file} is missing")));
            }
        }
    }
    Ok(None)
}

fn boot_options(ctx: &Context) -> Finding {
    let mounts = ctx.plan.mounts();
    let root = mounts.iter().find(|m| m.path == "/");
    let root = root.ok_or_else(|| StepError::Unexpected("there is no root".into()))?;
    let wanted = kernel_options(&ctx.tag(&root.node, "UUID")?, &root.fs);
    let menu = ctx.read(MENU)?;
    let options = menu
        .lines()
        .filter_map(|l| l.trim().strip_prefix("cmdline: "));
    let options: Vec<&str> = options.collect();
    let right = !options.is_empty() && options.iter().all(|o| *o == wanted);
    wrong(!right, format!("expected {wanted}"))
}

fn firmware(ctx: &Context) -> Finding {
    let (firmware, ours) = our_entry(ctx)?;
    let Some(ours) = ours else {
        return Ok(Some("the firmware does not have Limine".into()));
    };
    wrong(
        firmware.order.first() != Some(&ours),
        "Limine is not the first one",
    )
}

fn windows(ctx: &Context) -> Finding {
    const BOOT: &str = "bootmgfw.efi";
    let Some(partition) = &ctx.plan.windows_boot else {
        return Ok(None);
    };
    if !ctx.read(MENU)?.contains(&format!("guid({partition})")) {
        return Ok(Some("the menu does not have Windows".into()));
    }
    // without an entry before, there is nothing to miss
    let before = fs::read_to_string(ctx.state.join(FIRMWARE_BEFORE)).unwrap_or_default();
    let had = Firmware::parse(&before).find(partition, BOOT).is_some();
    if !had {
        return Ok(None);
    }
    let (now, _) = our_entry(ctx)?;
    let has = now.find(partition, BOOT).is_some();
    wrong(!has, "its entry disappeared from the firmware")
}

fn repository_list(ctx: &Context) -> Finding {
    let listed = ctx
        .runner
        .check(&ctx.chroot(&["pacman-conf", "--repo-list"]))?;
    let listed: Vec<&str> = listed.stdout.lines().collect();
    if listed != repositories(ctx.plan.cpu) {
        return Ok(Some(format!("found {}", listed.join(", "))));
    }
    wrong(!has_servers(ctx), "the Arch servers are missing")
}

fn packages(ctx: &Context) -> Finding {
    let wanted = ctx.plan.packages(ctx.catalog);
    let test = ctx.chroot(&["pacman", "--deptest"]);
    let test = wanted.iter().fold(test, |cmd, name| cmd.arg(name));
    let output = ctx.runner.run(&test)?;
    let missing = output.stdout.split_whitespace().collect::<Vec<_>>();
    let database = ctx.runner.run(&ctx.chroot(&["pacman", "-Dkq"]))?;
    if database.status != 0 {
        let said = format!("{} {}", database.stdout.trim(), database.stderr.trim());
        return Ok(Some(said.trim().into()));
    }
    wrong(
        output.status != 0 || !missing.is_empty(),
        format!("missing: {} {}", missing.join(", "), output.stderr.trim()),
    )
}

fn user(ctx: &Context) -> Finding {
    let user = &ctx.plan.user;
    let owner = user.owner();
    if ctx.account(&user.name)? != Some((owner.uid, owner.gid)) {
        return Ok(Some(format!("{} is not in the system", user.name)));
    }
    let shadow = ctx.read("etc/shadow")?;
    for name in [user.name.as_str(), "root"] {
        let mut lines = shadow.lines().map(|line| line.split(':'));
        let password = lines.find_map(|mut f| (f.next() == Some(name)).then(|| f.next()));
        if !password.flatten().is_some_and(|text| text.starts_with('$')) {
            return Ok(Some(format!("{name} has no password")));
        }
    }
    let home = ctx.home();
    let found = fs::symlink_metadata(ctx.path(&home)).map_err(super::io(&home))?;
    wrong(
        found.uid() != owner.uid || !found.is_dir(),
        format!("{home} belongs to user {}", found.uid()),
    )
}

fn services(ctx: &Context) -> Finding {
    let root = format!("--root={}", ctx.target.display());
    for service in &ctx.catalog.services {
        let query = Cmd::new("systemctl", &[&root, "is-enabled", service]);
        let state = ctx.runner.run(&query)?.stdout;
        if state.trim() != "enabled" {
            return Ok(Some(format!("{service} is {}", state.trim())));
        }
    }
    Ok(None)
}

fn login(ctx: &Context) -> Finding {
    let id = &ctx.plan.compositor;
    let compositor = ctx.catalog.component(id);
    let command = compositor.and_then(|c| c.session_command.as_deref());
    let Some(command) = command else {
        return Ok(Some(format!("{id} is not a compositor")));
    };
    for program in [command, "tuigreet"] {
        if !ctx.path(&format!("usr/bin/{program}")).exists() {
            return Ok(Some(format!("/usr/bin/{program} is missing")));
        }
    }
    let text = ctx.read("etc/greetd/config.toml")?;
    wrong(
        !text.contains(command),
        format!("it does not start {command}"),
    )
}

fn mango(ctx: &Context) -> Finding {
    if ctx.plan.compositor != "mango" {
        return Ok(None);
    }
    let path = format!("{}/.config/mango/config.conf", ctx.home());
    let test = ctx.as_user(&["mango", "-c", &path, "-p"]);
    let output = ctx.runner.run(&test)?;
    let said = format!("{} {}", output.stdout.trim(), output.stderr.trim());
    wrong(output.status != 0, without_colors(said.trim()))
}

fn without_colors(text: &str) -> String {
    let mut pieces = text.split("\u{1b}[");
    let mut plain = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        plain += piece.split_once('m').map_or(piece, |(_, rest)| rest);
    }
    plain
}

fn kept_partitions(ctx: &Context) -> Finding {
    let now = probe(ctx.runner)?.disks;
    for d in &ctx.plan.draft.disks {
        let path = &d.disk.path;
        let Some(disk) = now.iter().find(|n| n.path == *path && n.id == d.disk.id) else {
            return Ok(Some(format!("{path} is gone")));
        };
        let wanted: Vec<_> = d.parts.iter().map(|p| p.part.clone()).collect();
        if mismatch(disk, &wanted, d.new_table).is_some() {
            return Ok(Some(format!("{path} is not as it should be")));
        }
    }
    Ok(None)
}
