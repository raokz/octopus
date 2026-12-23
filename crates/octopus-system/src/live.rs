//! What is particular to running from an installation medium.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use crate::probe::{Device, Lsblk, json};
use crate::runner::{Cmd, CommandRunner, RunError};

/// The stick, unless it was copied to memory.
const BOOT_MOUNT: &str = "/run/archiso/bootmnt";
/// The live system itself, always.
const LIVE_MOUNT: &str = "/run/archiso/airootfs";
/// The second partition of every stick made with Ventoy.
const VENTOY_LABEL: &str = "VTOYEFI";

/// The sticks this system may have booted from. They are never offered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BootDisks {
    pub paths: Vec<String>,
    /// This is a live system, and nothing tells where it came from.
    pub unknown: bool,
}

pub fn boot_disks(runner: &dyn CommandRunner) -> Result<BootDisks, RunError> {
    if let Some(source) = source_of(runner, BOOT_MOUNT)? {
        // Ventoy puts a mapped device in between
        let options = ["--json", "--inverse", "--output", "NAME,PATH,TYPE", &source];
        let tree: Lsblk = json(runner, &Cmd::new("lsblk", &options))?;
        let disk = tree.blockdevices.iter().find_map(find_disk);
        // a disc is not offered anyway
        if disk.is_some() || tree.blockdevices.iter().any(|d| d.kind == "rom") {
            return Ok(BootDisks {
                paths: disk.into_iter().collect(),
                unknown: false,
            });
        }
        // a file in the stick: the menu says in which
    }
    if source_of(runner, LIVE_MOUNT)?.is_none() {
        return Ok(BootDisks::default());
    }
    // It may have been copied to memory and let go. The menu still says how it was found.
    let menu = runner.check(&Cmd::new("cat", &["/proc/cmdline"]))?.stdout;
    let names: Vec<Name> = menu.split_whitespace().filter_map(name).collect();
    let options = ["--json", "--output", "NAME,PATH,TYPE,RM,TRAN,UUID,LABEL"];
    let all: Lsblk = json(runner, &Cmd::new("lsblk", &options))?;
    let disks = || all.blockdevices.iter().filter(|d| d.kind == "disk");
    let paths = |disks: &mut dyn Iterator<Item = &Device>| -> Vec<String> {
        disks.map(|d| d.path.clone()).collect()
    };
    let named = |device: &Device| names.iter().any(|name| name.is(device));
    let mut found = paths(&mut disks().filter(|d| any(d, &named)));
    if found.is_empty() {
        let ventoy = |device: &Device| device.label.as_deref() == Some(VENTOY_LABEL);
        found = paths(&mut disks().filter(|d| d.is_removable() && any(d, &ventoy)));
    }
    Ok(BootDisks {
        unknown: found.is_empty(),
        paths: found,
    })
}

/// Every program that runs outside of the new system.
pub const TOOLS: &[&str] = &[
    "arch-chroot",
    "blkid",
    "blockdev",
    "btrfs",
    "cat",
    "curl",
    "date",
    "dd",
    "df",
    "efibootmgr",
    "findmnt",
    "localectl",
    "lsblk",
    "mkfs.btrfs",
    "mkfs.ext4",
    "mkfs.fat",
    "mkfs.xfs",
    "mkswap",
    "mount",
    "pacman",
    "pacman-key",
    "pacstrap",
    "pkill",
    "sfdisk",
    "smartctl",
    "sync",
    "systemctl",
    "systemd-detect-virt",
    "systemd-inhibit",
    "timedatectl",
    "udevadm",
    "umount",
    "wipefs",
];

/// The ones that are in no folder of `path`, which is like `$PATH`.
pub fn missing_tools(path: &OsStr) -> Vec<&'static str> {
    let folders: Vec<PathBuf> = std::env::split_paths(path).collect();
    let can_run = |file: PathBuf| {
        let found = fs::metadata(file);
        found.is_ok_and(|f| f.is_file() && f.permissions().mode() & 0o111 != 0)
    };
    let missing = |tool: &&&str| !folders.iter().any(|folder| can_run(folder.join(tool)));
    TOOLS.iter().filter(missing).copied().collect()
}

/// The live system prepares the keys of `pacman` while the desktop is already
/// open. Asking to start what is starting waits until it ends.
pub fn keys_ready(runner: &dyn CommandRunner) -> Result<(), RunError> {
    let unit = "pacman-init.service";
    if runner.run(&Cmd::new("systemctl", &["cat", unit]))?.status != 0 {
        return Ok(());
    }
    let start = Cmd::new("systemctl", &["start", unit]);
    runner.check(&start).map(drop)
}

pub fn is_virtual_machine(runner: &dyn CommandRunner) -> bool {
    let detect = Cmd::new("systemd-detect-virt", &["--vm"]);
    runner.check(&detect).is_ok()
}

fn source_of(runner: &dyn CommandRunner, folder: &str) -> Result<Option<String>, RunError> {
    let options = ["--noheadings", "--output", "SOURCE", folder];
    let found = runner.run(&Cmd::new("findmnt", &options))?;
    let source = found.stdout.trim();
    Ok((found.status == 0 && !source.is_empty()).then(|| source.into()))
}

fn find_disk(device: &Device) -> Option<String> {
    if device.kind == "disk" {
        return Some(device.path.clone());
    }
    device.children.iter().find_map(find_disk)
}

/// The device or something inside it.
fn any(device: &Device, wanted: &dyn Fn(&Device) -> bool) -> bool {
    wanted(device) || device.children.iter().any(|child| any(child, wanted))
}

/// How the menu of the medium names it.
enum Name {
    Uuid(String),
    Label(String),
    Path(String),
}

impl Name {
    fn is(&self, device: &Device) -> bool {
        match self {
            Self::Uuid(uuid) => device.uuid.as_ref() == Some(uuid),
            Self::Label(label) => device.label.as_ref() == Some(label),
            Self::Path(path) => device.path == *path,
        }
    }
}

fn name(word: &str) -> Option<Name> {
    let (key, value) = word.split_once('=')?;
    match key {
        "archisosearchuuid" => Some(Name::Uuid(value.into())),
        "archisolabel" => Some(Name::Label(value.into())),
        "archisodevice" | "img_dev" => {
            let after = |starts: [&str; 2]| starts.iter().find_map(|s| value.strip_prefix(s));
            if let Some(uuid) = after(["UUID=", "/dev/disk/by-uuid/"]) {
                return Some(Name::Uuid(uuid.into()));
            }
            if let Some(label) = after(["LABEL=", "/dev/disk/by-label/"]) {
                return Some(Name::Label(label.into()));
            }
            Some(Name::Path(value.into()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::runner::fake::FakeRunner;

    const BOOT: &str = "findmnt --noheadings --output SOURCE /run/archiso/bootmnt";
    const LIVE: &str = "findmnt --noheadings --output SOURCE /run/archiso/airootfs";
    const NAMES: &str = "lsblk --json --output NAME,PATH,TYPE,RM,TRAN,UUID,LABEL";

    // The lines of the official live system of 23/11/2026.
    const MENU: &str = "BOOT_IMAGE=/arch/boot/x86_64/vmlinuz-linux-cachyos archisobasedir=arch \
        archisosearchuuid=2026-11-23-00-22-34-00 cow_spacesize=10G copytoram=auto nvme_load=yes\n";
    const LOOPBACK_MENU: &str = "archisobasedir=arch img_dev=UUID=4E21-0000 \
        img_loop=/cachyos.iso cow_spacesize=10G copytoram=auto\n";

    /// The stick, next to a disk of this computer.
    fn disks(stick: &str) -> String {
        format!(
            r#"{{"blockdevices": [
            {{"name":"loop0","path":"/dev/loop0","type":"loop","rm":false,"tran":null,"uuid":null,"label":null}},
            {{"name":"sda","path":"/dev/sda","type":"disk","rm":true,"tran":"usb",{stick}}},
            {{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","rm":false,"tran":"nvme","uuid":null,"label":null,
              "children":[{{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","rm":false,"tran":"nvme","uuid":"AAAA-BBBB","label":"SYSTEM"}}]}}
            ]}}"#
        )
    }
    const WRITTEN: &str = r#""uuid":"2026-11-23-00-22-34-00","label":"COS_202611","children":[
        {"name":"sda1","path":"/dev/sda1","type":"part","rm":true,"tran":null,"uuid":"2026-11-23-00-22-34-00","label":"COS_202611"},
        {"name":"sda2","path":"/dev/sda2","type":"part","rm":true,"tran":null,"uuid":"74A8-EAF9","label":"ARCHISO_EFI"}]"#;
    // As Ventoy 1.1.19 leaves it, in its normal mode and in the one of GRUB2.
    const VENTOY: &str = r#""uuid":null,"label":null,"children":[
        {"name":"sda1","path":"/dev/sda1","type":"part","rm":true,"tran":null,"uuid":"4E21-0000","label":"Ventoy","children":[
          {"name":"ventoy","path":"/dev/mapper/ventoy","type":"dm","rm":false,"tran":null,"uuid":"2026-11-23-00-22-34-00","label":"COS_202611"},
          {"name":"VentoyPart","path":"/dev/mapper/VentoyPart","type":"dm","rm":false,"tran":null,"uuid":"4E21-0000","label":"Ventoy"}]},
        {"name":"sda2","path":"/dev/sda2","type":"part","rm":true,"tran":null,"uuid":"223C-F3F8","label":"VTOYEFI"}]"#;
    const VENTOY_ALONE: &str = r#""uuid":null,"label":null,"children":[
        {"name":"sda1","path":"/dev/sda1","type":"part","rm":true,"tran":null,"uuid":"4E21-0000","label":"Ventoy"},
        {"name":"sda2","path":"/dev/sda2","type":"part","rm":true,"tran":null,"uuid":"223C-F3F8","label":"VTOYEFI"}]"#;

    fn copied(menu: &str, disks: &str) -> FakeRunner {
        FakeRunner::default()
            .on(BOOT, 1, "", "")
            .on(LIVE, 0, "/dev/loop0\n", "")
            .on("cat /proc/cmdline", 0, menu, "")
            .on(NAMES, 0, disks, "")
    }
    fn found(runner: &FakeRunner) -> Vec<String> {
        let boot = boot_disks(runner).unwrap();
        assert_eq!(boot.unknown, boot.paths.is_empty());
        boot.paths
    }

    #[test]
    fn found_where_it_is_mounted() {
        let tree = r#"{"blockdevices":[{"name":"sda1","path":"/dev/sda1","type":"part",
            "children":[{"name":"sda","path":"/dev/sda","type":"disk"}]}]}"#;
        let runner = FakeRunner::default().on(BOOT, 0, "/dev/sda1\n", "").on(
            "lsblk --json --inverse --output NAME,PATH,TYPE /dev/sda1",
            0,
            tree,
            "",
        );
        assert_eq!(found(&runner), ["/dev/sda"]);
    }
    #[test]
    fn found_after_it_was_copied_to_memory() {
        assert_eq!(found(&copied(MENU, &disks(WRITTEN))), ["/dev/sda"]);
    }
    #[test]
    fn found_behind_ventoy() {
        assert_eq!(found(&copied(MENU, &disks(VENTOY))), ["/dev/sda"]);
    }
    #[test]
    fn found_through_the_loopback_menu() {
        assert_eq!(
            found(&copied(LOOPBACK_MENU, &disks(VENTOY_ALONE))),
            ["/dev/sda"]
        );
    }
    /// Mounted, but with nothing that leads from there to a disk.
    fn mounted(source: &str, kind: &str, menu: &str) -> FakeRunner {
        let node = source.trim();
        let tree =
            format!(r#"{{"blockdevices":[{{"name":"x","path":"{node}","type":"{kind}"}}]}}"#);
        FakeRunner::default()
            .on(BOOT, 0, source, "")
            .on(LIVE, 0, "/dev/loop1\n", "")
            .on(
                &format!("lsblk --json --inverse --output NAME,PATH,TYPE {node}"),
                0,
                &tree,
                "",
            )
            .on("cat /proc/cmdline", 0, menu, "")
            .on(NAMES, 0, &disks(VENTOY_ALONE), "")
    }
    #[test]
    fn found_through_the_loopback_menu_without_a_copy() {
        let runner = mounted("/dev/loop0\n", "loop", LOOPBACK_MENU);
        assert_eq!(found(&runner), ["/dev/sda"]);
    }
    #[test]
    fn a_disc_has_nothing_to_hide() {
        let runner = mounted("/dev/sr0\n", "rom", MENU);
        assert_eq!(boot_disks(&runner).unwrap(), BootDisks::default());
    }
    #[test]
    fn every_way_of_naming_it_is_understood() {
        for name in [
            "archisodevice=UUID=4E21-0000",
            "archisodevice=/dev/disk/by-uuid/4E21-0000",
            "archisodevice=LABEL=Ventoy",
            "archisolabel=Ventoy",
            "img_dev=/dev/disk/by-label/Ventoy",
            "img_dev=/dev/sda1",
        ] {
            // only the name can tell: without the label of Ventoy
            let stick = VENTOY_ALONE.replace("VTOYEFI", "OTHER");
            assert_eq!(found(&copied(name, &disks(&stick))), ["/dev/sda"], "{name}");
        }
    }
    #[test]
    fn found_by_the_label_of_ventoy() {
        assert_eq!(found(&copied(MENU, &disks(VENTOY_ALONE))), ["/dev/sda"]);
    }
    #[test]
    fn a_fixed_disk_is_not_taken_for_ventoy() {
        let fixed =
            disks(VENTOY_ALONE).replace(r#""rm":true,"tran":"usb""#, r#""rm":false,"tran":"sata""#);
        assert!(found(&copied(MENU, &fixed)).is_empty());
    }
    #[test]
    fn two_sticks_with_the_same_system_are_both_left_out() {
        let second = disks(WRITTEN)
            .replace("sda", "sdb")
            .replace("nvme0n1", "sdc");
        let (first, second) = (disks(WRITTEN), second);
        let inside = |text: &str| {
            let (start, end) = (text.find('[').unwrap() + 1, text.rfind(']').unwrap());
            text[start..end].to_string()
        };
        let both = format!(
            r#"{{"blockdevices":[{},{}]}}"#,
            inside(&first),
            inside(&second)
        );
        assert_eq!(found(&copied(MENU, &both)), ["/dev/sda", "/dev/sdb"]);
    }
    #[test]
    fn an_installed_system_has_no_stick() {
        let runner = FakeRunner::default()
            .on(BOOT, 1, "", "")
            .on(LIVE, 1, "", "");
        assert_eq!(boot_disks(&runner).unwrap(), BootDisks::default());
    }
    #[test]
    fn it_says_when_it_does_not_know() {
        let boot = boot_disks(&copied("quiet\n", &disks(WRITTEN))).unwrap();
        assert_eq!(
            boot,
            BootDisks {
                paths: vec![],
                unknown: true
            }
        );
    }

    /// The names given to `Cmd::new` and the like, without the tests.
    fn programs_in(source: &str) -> Vec<String> {
        let code = source.split("#[cfg(test)]").next().unwrap();
        let after = |mark: &'static str| code.split(mark).skip(1);
        let quoted = after("Command::new(")
            .chain(after("Cmd::new("))
            .filter_map(|rest| {
                let name = rest.trim_start().strip_prefix('"')?.split('"').next()?;
                Some(name.to_string())
            });
        quoted.collect()
    }
    #[test]
    fn the_list_of_tools_is_complete() {
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut used: Vec<String> = vec![];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if !path.ends_with("tests.rs") {
                    used.extend(programs_in(&fs::read_to_string(path).unwrap()));
                }
            }
        }
        // written in another way: by file system, and what `pacstrap` needs
        let others = [
            "mkfs.fat",
            "mkfs.btrfs",
            "mkfs.ext4",
            "mkfs.xfs",
            "mkswap",
            "pacman-key",
        ];
        used.extend(others.map(String::from));
        used.sort();
        used.dedup();
        for known in ["arch-chroot", "systemd-inhibit", "sfdisk", "pkill"] {
            assert!(used.iter().any(|tool| tool == known), "{known}");
        }
        let mut listed = TOOLS.to_vec();
        listed.sort();
        assert_eq!(listed, used);
    }
    #[test]
    fn a_missing_tool_is_named() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let put = |folder: &Path, tool: &str, mode: u32| {
            let file = folder.join(tool);
            fs::write(&file, "").unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        };
        for (n, tool) in TOOLS.iter().enumerate() {
            let folder = if n % 2 == 0 { &one } else { &two };
            match *tool {
                "smartctl" => {}
                "wipefs" => put(folder.path(), tool, 0o644), // it cannot be run
                _ => put(folder.path(), tool, 0o755),
            }
        }
        let path = std::env::join_paths([one.path(), two.path()]).unwrap();
        assert_eq!(missing_tools(&path), ["smartctl", "wipefs"]);
    }
}
