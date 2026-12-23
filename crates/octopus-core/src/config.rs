//! The text of every file the installer writes.

use std::collections::BTreeMap;

use crate::disk::FsKind;
use crate::plan::{CpuLevel, Keyboard, Mount};

/// In the order of the boot menu: the second is there for when an update of
/// the first goes wrong.
pub const KERNELS: [&str; 2] = ["linux-cachyos", "linux-cachyos-lts"];

/// The packaged Limine is not in the boot partition: this takes it there. The
/// kernels do it on their own.
pub const LIMINE_HOOK: &str = "\
[Trigger]
Operation = Install
Operation = Upgrade
Type = Package
Target = limine

[Action]
Description = Updating Limine in /boot...
When = PostTransaction
Exec = /usr/bin/install -D /usr/share/limine/BOOTX64.EFI /boot/EFI/limine/limine_x64.efi
";

pub const SUDOERS: &str = "%wheel ALL=(ALL:ALL) ALL\n";

/// Windows keeps the local time in the clock of the computer.
pub const ADJTIME_LOCAL: &str = "0.0 0 0.0\n0\nLOCAL\n";

/// Three, because one that hangs stops the whole download.
const CACHYOS_SERVERS: [&str; 3] = [
    "https://cdn77.cachyos.org",
    "https://cdn.cachyos.org",
    "https://mirror.cachyos.org",
];
const ARCH_SERVERS: [&str; 3] = [
    "https://geo.mirror.pkgbuild.com",
    "https://mirrors.kernel.org/archlinux",
    "https://mirror.rackspace.com/archlinux",
];

/// `uuids` goes by node. The error is a node without one.
pub fn fstab(mounts: &[Mount], uuids: &BTreeMap<String, String>) -> Result<String, String> {
    let mut text = String::from("# <device> <folder> <type> <options> <dump> <check>\n");
    for mount in mounts {
        let uuid = uuids.get(&mount.node).ok_or_else(|| mount.node.clone())?;
        let check = match mount.fs {
            FsKind::Ext4 if mount.path == "/" => 1,
            FsKind::Ext4 | FsKind::Vfat => 2,
            _ => 0,
        };
        text += &format!(
            "UUID={uuid} {} {} {} 0 {check}\n",
            mount.path,
            fs_name(&mount.fs),
            mount.option_text()
        );
    }
    Ok(text)
}

/// The name the kernel gives it.
pub fn fs_name(fs: &FsKind) -> &str {
    match fs {
        FsKind::Btrfs => "btrfs",
        FsKind::Ext4 => "ext4",
        FsKind::Xfs => "xfs",
        FsKind::Vfat => "vfat",
        FsKind::Swap => "swap",
        FsKind::Ntfs => "ntfs3",
        FsKind::Exfat => "exfat",
        FsKind::Other(name) => name,
    }
}

/// The repositories for a CPU, best first, and the folder they are in.
fn cachyos_repositories(cpu: CpuLevel) -> Vec<(String, &'static str)> {
    let (suffix, folder) = match cpu {
        CpuLevel::Base => ("", ""),
        CpuLevel::V3 => ("v3", "x86_64_v3"),
        CpuLevel::V4 => ("v4", "x86_64_v4"),
        CpuLevel::Znver4 => ("znver4", "x86_64_v4"),
    };
    let mut repositories: Vec<_> = ["cachyos", "cachyos-core", "cachyos-extra"]
        .iter()
        .filter(|_| cpu != CpuLevel::Base)
        .map(|name| (format!("{name}-{suffix}"), folder))
        .collect();
    repositories.push(("cachyos".into(), "x86_64"));
    repositories
}

/// Every repository of the new system, in order.
pub fn repositories(cpu: CpuLevel) -> Vec<String> {
    let ours = cachyos_repositories(cpu).into_iter().map(|(name, _)| name);
    ours.chain(["core".into(), "extra".into()]).collect()
}

/// For when the live system has none: the packaged one has every server
/// commented out.
pub fn arch_mirrorlist() -> String {
    ARCH_SERVERS
        .map(|server| format!("Server = {server}/$repo/os/$arch\n"))
        .concat()
}

fn architecture(cpu: CpuLevel) -> &'static str {
    match cpu {
        CpuLevel::Base => "Architecture = x86_64",
        CpuLevel::V3 => "Architecture = x86_64 x86_64_v3",
        CpuLevel::V4 | CpuLevel::Znver4 => "Architecture = x86_64 x86_64_v3 x86_64_v4",
    }
}

/// The packaged file with the CachyOS repositories above the ones of Arch.
/// None if it does not look like it should.
pub fn pacman_conf(packaged: &str, cpu: CpuLevel) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut ours = false;
    let mut placed = false;
    let mut known_cpu = false;
    for line in packaged.lines() {
        if line.starts_with('[') {
            // from an earlier try, or from a newer package
            ours = line.starts_with("[cachyos");
        }
        if ours {
            continue;
        }
        if line == "[core]" {
            for (name, folder) in cachyos_repositories(cpu) {
                let list = match folder {
                    "x86_64" => "cachyos-mirrorlist",
                    _ => cpu.mirrorlist()?,
                };
                let include = format!("Include = /etc/pacman.d/{list}");
                lines.extend([format!("[{name}]"), include, String::new()]);
            }
            placed = true;
        }
        if line.starts_with("Architecture") {
            known_cpu = true;
            lines.push(architecture(cpu).into());
        } else {
            lines.push(line.into());
        }
    }
    (placed && known_cpu).then(|| lines.join("\n") + "\n")
}

/// For `pacstrap`: it does not depend on what the live system has.
pub fn live_pacman_conf(cpu: CpuLevel) -> String {
    let mut text = format!(
        "[options]\n{}\nSigLevel = Required DatabaseOptional\nParallelDownloads = 10\nCheckSpace\n",
        architecture(cpu)
    );
    for (name, folder) in cachyos_repositories(cpu) {
        text += &format!("\n[{name}]\n");
        for server in CACHYOS_SERVERS {
            text += &format!("Server = {server}/repo/{folder}/$repo\n");
        }
    }
    for name in ["core", "extra"] {
        text += &format!("\n[{name}]\n");
        for server in ARCH_SERVERS {
            text += &format!("Server = {server}/$repo/os/$arch\n");
        }
    }
    text
}

/// `windows` is the PARTUUID of the partition Windows starts from.
pub fn limine_conf(root_uuid: &str, root_fs: &FsKind, windows: Option<&str>) -> String {
    let cmdline = kernel_options(root_uuid, root_fs);
    let mut text = String::from("timeout: 5\n");
    for kernel in KERNELS {
        text += &format!(
            "\n/Arch Linux ({kernel})\n    protocol: linux\n    path: boot():/vmlinuz-{kernel}\n    \
             module_path: boot():/initramfs-{kernel}.img\n    cmdline: {cmdline}\n"
        );
    }
    if let Some(partition) = windows {
        text += &format!(
            "\n/Windows\n    protocol: efi\n    path: guid({partition}):/EFI/Microsoft/Boot/bootmgfw.efi\n"
        );
    }
    text
}

pub fn kernel_options(root_uuid: &str, root_fs: &FsKind) -> String {
    let subvolume = match root_fs {
        FsKind::Btrfs => " rootflags=subvol=/@",
        _ => "",
    };
    format!("root=UUID={root_uuid}{subvolume} rw quiet")
}

/// Turns on the choice, and English because many programs assume it.
pub fn locale_gen(packaged: &str, locale: &str) -> String {
    let wanted = [locale, "en_US.UTF-8"];
    let lines = packaged.lines().map(|line| {
        let entry = line.trim_start_matches(['#', ' ']);
        let name = entry.split_whitespace().next().unwrap_or_default();
        if wanted.contains(&name) { entry } else { line }
    });
    let mut text: String = lines.map(|line| line.to_string() + "\n").collect();
    for name in wanted {
        if !text
            .lines()
            .any(|line| line.trim_end() == format!("{name} UTF-8"))
        {
            text += &format!("{name} UTF-8\n");
        }
    }
    text
}

/// With a user, the first session after turning on the computer starts alone.
pub fn greetd(session_command: &str, autologin: Option<&str>) -> String {
    let mut text = format!(
        "[terminal]\nvt = 1\n\n[default_session]\n\
         command = \"tuigreet --time --remember --cmd {session_command}\"\nuser = \"greeter\"\n"
    );
    if let Some(user) = autologin {
        text +=
            &format!("\n[initial_session]\ncommand = \"{session_command}\"\nuser = \"{user}\"\n");
    }
    text
}

/// Completes a file from `components/`.
pub fn fill(template: &str, keyboard: &Keyboard) -> String {
    // a setting without a value is an error for Mango
    let empty = |line: &str| keyboard.variant.is_empty() && line.contains("@VARIANT@");
    let lines = template.split_inclusive('\n').filter(|line| !empty(line));
    let text: String = lines.collect();
    text.replace("@LAYOUT@", &keyboard.layout)
        .replace("@VARIANT@", &keyboard.variant)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::Catalog;
    use crate::fixtures::plan;
    use crate::plan::keyboards;

    const PACKAGED: &str = "\
# General
[options]
HoldPkg     = pacman glibc
Architecture = auto
ParallelDownloads = 5

#[core-testing]
#Include = /etc/pacman.d/mirrorlist

[core]
Include = /etc/pacman.d/mirrorlist

[extra]
Include = /etc/pacman.d/mirrorlist

#[multilib]
#Include = /etc/pacman.d/mirrorlist
";

    #[test]
    fn boot_menu() {
        assert_eq!(
            limine_conf("AAAA-1", &FsKind::Btrfs, Some("BBBB")),
            concat!(
                "timeout: 5\n",
                "\n/Arch Linux (linux-cachyos)\n    protocol: linux\n    path: boot():/vmlinuz-linux-cachyos\n",
                "    module_path: boot():/initramfs-linux-cachyos.img\n    cmdline: root=UUID=AAAA-1 rootflags=subvol=/@ rw quiet\n",
                "\n/Arch Linux (linux-cachyos-lts)\n    protocol: linux\n    path: boot():/vmlinuz-linux-cachyos-lts\n",
                "    module_path: boot():/initramfs-linux-cachyos-lts.img\n    cmdline: root=UUID=AAAA-1 rootflags=subvol=/@ rw quiet\n",
                "\n/Windows\n    protocol: efi\n    path: guid(BBBB):/EFI/Microsoft/Boot/bootmgfw.efi\n"
            )
        );
    }
    #[test]
    fn boot_menu_for_ext4_has_no_rootflags() {
        let text = limine_conf("AAAA-1", &FsKind::Ext4, None);
        assert_eq!(
            text.matches("cmdline: root=UUID=AAAA-1 rw quiet\n").count(),
            2
        );
        assert!(!text.contains("rootflags") && !text.contains("Windows"));
    }
    #[test]
    fn both_kernels_are_installed() {
        let packages = plan().packages(&Catalog::embedded().unwrap());
        for kernel in KERNELS {
            assert!(packages.iter().any(|p| p == kernel));
        }
    }
    #[test]
    fn limine_is_renewed_by_pacman() {
        assert_eq!(
            LIMINE_HOOK,
            concat!(
                "[Trigger]\nOperation = Install\nOperation = Upgrade\nType = Package\nTarget = limine\n\n",
                "[Action]\nDescription = Updating Limine in /boot...\nWhen = PostTransaction\n",
                "Exec = /usr/bin/install -D /usr/share/limine/BOOTX64.EFI /boot/EFI/limine/limine_x64.efi\n"
            )
        );
    }
    #[test]
    fn login() {
        let base = "[terminal]\nvt = 1\n\n[default_session]\ncommand = \"tuigreet --time --remember --cmd mango\"\nuser = \"greeter\"\n";
        assert_eq!(greetd("mango", None), base);
        assert_eq!(
            greetd("mango", Some("ana")),
            format!("{base}\n[initial_session]\ncommand = \"mango\"\nuser = \"ana\"\n")
        );
    }
    #[test]
    fn new_system_repositories() {
        let text = pacman_conf(PACKAGED, CpuLevel::Znver4).unwrap();
        insta::assert_snapshot!(text);
        // doing it again changes nothing
        assert_eq!(pacman_conf(&text, CpuLevel::Znver4).unwrap(), text);
        let base = pacman_conf(PACKAGED, CpuLevel::Base).unwrap();
        assert!(!base.contains("v4") && base.contains("[cachyos]\n"));
        let v3 = pacman_conf(PACKAGED, CpuLevel::V3).unwrap();
        assert!(v3.contains("[cachyos-core-v3]\nInclude = /etc/pacman.d/cachyos-v3-mirrorlist\n"));
        assert_eq!(
            pacman_conf("[options]\nArchitecture = auto\n", CpuLevel::V3),
            None
        );
        assert_eq!(pacman_conf("[options]\n[core]\n", CpuLevel::V3), None);
    }
    #[test]
    fn live_repositories_have_three_servers() {
        for (cpu, count) in [
            (CpuLevel::Base, 3),
            (CpuLevel::V3, 6),
            (CpuLevel::Znver4, 6),
        ] {
            let text = live_pacman_conf(cpu);
            let (options, repositories) = text.split_once("\n\n").unwrap();
            assert!(options.contains("SigLevel = Required DatabaseOptional"));
            assert!(options.contains("ParallelDownloads = 10"));
            // says how much is missing before it unpacks anything
            assert!(options.contains("CheckSpace"));
            let repositories: Vec<_> = repositories.split("\n\n").collect();
            assert_eq!(repositories.len(), count);
            for repository in repositories {
                assert_eq!(
                    repository.matches("Server = https://").count(),
                    3,
                    "{repository}"
                );
            }
        }
        let text = live_pacman_conf(CpuLevel::Znver4);
        assert!(text.contains(
            "[cachyos-znver4]\nServer = https://cdn77.cachyos.org/repo/x86_64_v4/$repo\n"
        ));
        assert!(text.contains("[cachyos]\nServer = https://cdn77.cachyos.org/repo/x86_64/$repo\n"));
        assert!(!text.contains("multilib"));
    }
    #[test]
    fn fstab_of_this_pc() {
        let mounts = plan().mounts();
        let uuids = mounts.iter().map(|m| {
            let name = m.node.rsplit('/').next().unwrap();
            (m.node.clone(), format!("of-{name}"))
        });
        let mut uuids: BTreeMap<_, _> = uuids.collect();
        insta::assert_snapshot!(fstab(&mounts, &uuids).unwrap());
        uuids.remove("/dev/sda1");
        assert_eq!(fstab(&mounts, &uuids), Err("/dev/sda1".into()));
    }
    #[test]
    fn languages() {
        let packaged =
            "# Comment\n#en_US.UTF-8 UTF-8  \n#es_AR.UTF-8 UTF-8  \n#es_AR ISO-8859-1  \n";
        let text = locale_gen(packaged, "es_AR.UTF-8");
        assert_eq!(
            text,
            "# Comment\nen_US.UTF-8 UTF-8  \nes_AR.UTF-8 UTF-8  \n#es_AR ISO-8859-1  \n"
        );
        assert_eq!(locale_gen(&text, "es_AR.UTF-8"), text);
        assert_eq!(locale_gen("", "en_US.UTF-8"), "en_US.UTF-8 UTF-8\n");
    }
    #[test]
    fn the_keyboard_gets_into_the_mango_config() {
        let catalog = Catalog::embedded().unwrap();
        let template = catalog.file("mango/config.conf").unwrap();
        let text = fill(template, &keyboards()[0]);
        // Mango refuses a line without a value, and words it does not know
        assert!(text.contains("\nxkb_rules_layout=latam\n"));
        assert!(!text.contains("xkb_rules_variant"));
        assert!(text.contains("\nexec_once=/usr/lib/polkit-gnome/"));
        let text = fill(template, &keyboards()[3]);
        assert!(text.contains("\nxkb_rules_variant=intl\n") && !text.contains('@'));
    }
}
