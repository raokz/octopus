//! Step 6: what turns on the new system.

use std::fs;
use std::path::Path;

use octopus_core::config::{KERNELS, LIMINE_HOOK, limine_conf};

use super::{Context, StepError, Tell, io};
use crate::runner::Cmd;

const PACKAGED: &str = "usr/share/limine/BOOTX64.EFI";
/// Where the firmware entry points to, and the hook keeps up to date.
const LIMINE: &str = "boot/EFI/limine/limine_x64.efi";
/// For firmware that forgets its entries.
const FALLBACK: &str = "boot/EFI/BOOT/BOOTX64.EFI";
pub const MENU: &str = "boot/limine.conf";
const HOOK: &str = "etc/pacman.d/hooks/90-limine.hook";
/// Limine takes the first one it finds.
const MENUS: [&str; 6] = [
    "boot/EFI/limine/limine.conf",
    "boot/EFI/BOOT/limine.conf",
    "boot/boot/limine/limine.conf",
    "boot/boot/limine.conf",
    "boot/limine/limine.conf",
    MENU,
];

pub fn boot(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    let kernels = KERNELS.map(|k| {
        [
            format!("boot/vmlinuz-{k}"),
            format!("boot/initramfs-{k}.img"),
        ]
    });
    for file in kernels.iter().flatten() {
        if !has_content(&ctx.path(file)) {
            return Err(StepError::Unexpected(format!("/{file} is missing")));
        }
    }
    let menu = wanted_menu(ctx)?;
    for old in MENUS {
        set_aside(ctx, old, menu.as_bytes(), old == MENU)?;
    }
    ctx.write(MENU, &menu, 0o644)?;

    let limine = fs::read(ctx.path(PACKAGED)).map_err(io(PACKAGED))?;
    set_aside(ctx, FALLBACK, &limine, true)?;
    for place in [LIMINE, FALLBACK] {
        let to = ctx.path(place);
        let folder = to.parent().unwrap_or(ctx.target);
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&to, &limine))
            .map_err(io(place))?;
    }
    ctx.write(HOOK, LIMINE_HOOK, 0o644)?;
    register(ctx, tell)
}

pub fn wanted_menu(ctx: &Context) -> Result<String, StepError> {
    let mounts = ctx.plan.mounts();
    let root = mounts.iter().find(|m| m.path == "/");
    let root = root.ok_or_else(|| StepError::Unexpected("there is no root".into()))?;
    let uuid = ctx.tag(&root.node, "UUID")?;
    let windows = ctx.plan.windows_boot.as_deref();
    Ok(limine_conf(&uuid, &root.fs, windows))
}

pub fn has_content(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|found| found.is_file() && found.len() > 0)
}

/// Of another system, on a boot partition that was kept. What we are about to
/// write there is `ours`.
fn set_aside(ctx: &Context, inside: &str, ours: &[u8], used: bool) -> Result<(), StepError> {
    let path = ctx.path(inside);
    match fs::read(&path) {
        Ok(found) if used && found == ours => return Ok(()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io(inside)(e)),
    }
    let free = (1..).find_map(|number| {
        let end = if number == 1 {
            String::new()
        } else {
            format!("-{number}")
        };
        let name = ctx.path(&format!("{inside}.before-octopus{end}"));
        (!name.exists()).then_some(name)
    });
    let Some(free) = free else {
        return Ok(());
    };
    fs::rename(&path, free).map_err(io(inside))
}

/// Entries of the firmware, as `efibootmgr` prints them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Firmware {
    pub order: Vec<String>,
    /// Number, and everything after it.
    pub entries: Vec<(String, String)>,
}

impl Firmware {
    pub fn parse(text: &str) -> Self {
        let mut firmware = Self::default();
        for line in text.lines() {
            if let Some(order) = line.strip_prefix("BootOrder: ") {
                firmware.order = order.split(',').map(|id| id.trim().into()).collect();
            } else if let Some(rest) = line.strip_prefix("Boot")
                && let Some((id, rest)) = rest.split_at_checked(4)
                && id.chars().all(|c| c.is_ascii_hexdigit())
            {
                firmware.entries.push((id.into(), rest.into()));
            }
        }
        firmware
    }

    /// The entry that starts `file` from this partition.
    pub fn find(&self, partition: &str, file: &str) -> Option<&str> {
        let (partition, file) = (partition.to_lowercase(), file.to_lowercase());
        let mut entries = self.entries.iter();
        let found = entries.find(|(_, entry)| {
            let entry = entry.to_lowercase();
            entry.contains(&partition) && entry.contains(&file)
        });
        found.map(|(id, _)| id.as_str())
    }
}

/// Our entry in the firmware, if it is there.
pub fn our_entry(ctx: &Context) -> Result<(Firmware, Option<String>), StepError> {
    let (disk, number) = boot_partition(ctx)?;
    let node = octopus_core::ops::partition_node(&disk, number);
    let partition = ctx.tag(&node, "PART_ENTRY_UUID")?;
    let listed = ctx.runner.check(&ctx.chroot(&["efibootmgr"]))?;
    let firmware = Firmware::parse(&listed.stdout);
    let ours = firmware.find(&partition, "limine_x64.efi").map(Into::into);
    Ok((firmware, ours))
}

fn boot_partition(ctx: &Context) -> Result<(String, u32), StepError> {
    let disks = ctx.plan.draft.disks.iter();
    let mut parts = disks.flat_map(|d| d.parts.iter().map(move |p| (d, p)));
    let boot = parts.find(|(_, p)| p.mount.as_deref() == Some("/boot"));
    boot.map(|(d, p)| (d.disk.path.clone(), p.part.number))
        .ok_or_else(|| StepError::Unexpected("there is no /boot".into()))
}

/// First in the order, without losing any of the others.
fn register(ctx: &Context, tell: Tell) -> Result<(), StepError> {
    let (firmware, ours) = our_entry(ctx)?;
    let Some(ours) = ours else {
        let (disk, number) = boot_partition(ctx)?;
        let create: Cmd = ctx.chroot(&[
            "efibootmgr",
            "--create",
            "--disk",
            &disk,
            "--part",
            &number.to_string(),
            "--label",
            "Limine",
            "--loader",
            r"\EFI\limine\limine_x64.efi",
        ]);
        return Ok(ctx.stream(&create, tell)?);
    };
    if firmware.order.first() != Some(&ours) {
        let mut order = firmware.order;
        order.retain(|id| *id != ours);
        order.insert(0, ours);
        let order = order.join(",");
        ctx.stream(&ctx.chroot(&["efibootmgr", "--bootorder", &order]), tell)?;
    }
    Ok(())
}
