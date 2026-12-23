//! Everything that was chosen, and what follows from it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::component::{Catalog, When};
use crate::disk::{DiskKind, FsKind, LockReason, TableKind};
use crate::draft::{Action, DiskDraft, Draft, PartDraft};
use crate::ops::partition_node;

/// Subvolumes of a new BTRFS root, and where each one goes.
const SUBVOLUMES: [(&str, &str); 7] = [
    ("/", "@"),
    ("/home", "@home"),
    ("/root", "@root"),
    ("/srv", "@srv"),
    ("/var/cache", "@cache"),
    ("/var/log", "@log"),
    ("/var/tmp", "@tmp"),
];
/// First number for a person; the ones below are of the system.
pub const FIRST_USER_ID: u32 = 1000;
const SHORT_WAIT: &str = "x-systemd.device-timeout=10s";

pub const LOCALES: [&str; 4] = ["es_AR.UTF-8", "es_ES.UTF-8", "es_MX.UTF-8", "en_US.UTF-8"];

/// The best instructions the CPU has, as the CachyOS repositories group them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuLevel {
    Base,
    V3,
    V4,
    Znver4,
}

impl CpuLevel {
    /// The package and the file with the servers for this level.
    pub fn mirrorlist(self) -> Option<&'static str> {
        match self {
            Self::Base => None,
            Self::V3 => Some("cachyos-v3-mirrorlist"),
            Self::V4 | Self::Znver4 => Some("cachyos-v4-mirrorlist"),
        }
    }
}

/// The same keys for the desktop and for the console.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keyboard {
    pub name: String,
    pub layout: String,
    pub variant: String,
    pub console: String,
}

pub fn keyboards() -> Vec<Keyboard> {
    [
        ("Latinoamericano", "latam", "", "la-latin1"),
        ("España", "es", "", "es"),
        ("Estados Unidos", "us", "", "us"),
        ("Estados Unidos, internacional", "us", "intl", "us-acentos"),
    ]
    .map(|(name, layout, variant, console)| Keyboard {
        name: name.into(),
        layout: layout.into(),
        variant: variant.into(),
        console: console.into(),
    })
    .into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemChoices {
    pub locale: String,
    pub keyboard: Keyboard,
    pub timezone: String,
    pub hostname: String,
}

impl Default for SystemChoices {
    fn default() -> Self {
        Self {
            locale: LOCALES[0].into(),
            keyboard: keyboards().remove(0),
            timezone: "America/Argentina/Buenos_Aires".into(),
            hostname: "smooty".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
}

/// There is no password here on purpose: this gets saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserChoices {
    pub name: String,
    pub autologin: bool,
    /// The folder of the same name that /home already has.
    pub reuse: Option<Owner>,
    /// For a new folder. It must not be the number of anyone in a kept /home,
    /// or their files would change hands.
    pub fresh_id: u32,
    pub cache_on_root: bool,
}

impl UserChoices {
    pub fn owner(&self) -> Owner {
        self.reuse.unwrap_or(Owner {
            uid: self.fresh_id,
            gid: self.fresh_id,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallPlan {
    pub draft: Draft,
    pub cpu: CpuLevel,
    pub system: SystemChoices,
    pub user: UserChoices,
    pub compositor: String,
    pub shell: Option<String>,
    /// PARTUUID of the partition Windows starts from.
    pub windows_boot: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mount {
    pub node: String,
    /// "none" for swap.
    pub path: String,
    pub fs: FsKind,
    pub subvol: Option<String>,
    /// Without the subvolume.
    pub options: Vec<String>,
    /// Without it the system must not start.
    pub required: bool,
    /// The installer made it, so it can also make its subvolumes.
    pub fresh: bool,
}

impl Mount {
    /// Whether the installer mounts it. Nothing gets written to the others.
    pub fn is_attached(&self) -> bool {
        self.path != "none" && (self.required || self.fresh)
    }

    /// As `mount -o` and `fstab` take them.
    pub fn option_text(&self) -> String {
        let subvol = self.subvol.iter().map(|name| format!("subvol=/{name}"));
        let all: Vec<_> = self.options.iter().cloned().chain(subvol).collect();
        if all.is_empty() {
            "defaults".into()
        } else {
            all.join(",")
        }
    }
}

impl InstallPlan {
    /// Parents before what goes inside them, swap at the end.
    pub fn mounts(&self) -> Vec<Mount> {
        let parts = || {
            let disks = self.draft.disks.iter();
            disks.flat_map(|d| d.parts.iter().map(move |p| (d, p)))
        };
        let mut mounts: Vec<Mount> = parts().filter_map(|(d, p)| self.mount(d, p)).collect();
        let own: BTreeSet<String> = mounts.iter().map(|m| m.path.clone()).collect();
        let root = mounts.iter().find(|m| m.path == "/").cloned();
        if let Some(root) = root.filter(|root| root.fs == FsKind::Btrfs) {
            mounts.retain(|m| m.path != "/");
            let wanted = SUBVOLUMES
                .iter()
                .filter(|(path, _)| *path == "/" || !own.contains(*path));
            mounts.extend(wanted.map(|(path, name)| Mount {
                path: (*path).into(),
                subvol: Some((*name).into()),
                ..root.clone()
            }));
        }
        mounts.sort_by(|a, b| a.path.cmp(&b.path));
        let swaps = parts().filter(|(_, p)| p.fs == Some(FsKind::Swap) && p.action != Action::Keep);
        mounts.extend(swaps.map(|(d, p)| Mount {
            node: partition_node(&d.disk.path, p.part.number),
            path: "none".into(),
            fs: FsKind::Swap,
            subvol: None,
            options: vec!["nofail".into(), SHORT_WAIT.into()],
            required: false,
            fresh: true,
        }));
        mounts
    }

    fn mount(&self, d: &DiskDraft, p: &PartDraft) -> Option<Mount> {
        let path = p.mount.clone()?;
        let fs = p.fs.clone()?;
        let mut options: Vec<String> = match fs {
            FsKind::Btrfs => vec!["noatime".into(), "compress=zstd".into()],
            FsKind::Ext4 | FsKind::Xfs => vec!["noatime".into()],
            FsKind::Vfat if path == "/boot" => vec!["umask=0077".into()],
            // they do not know about owners: everything is of one user
            FsKind::Vfat | FsKind::Exfat | FsKind::Ntfs => {
                let Owner { uid, gid } = self.user.owner();
                vec![
                    format!("uid={uid}"),
                    format!("gid={gid}"),
                    "umask=0022".into(),
                ]
            }
            FsKind::Swap | FsKind::Other(_) => return None,
        };
        let windows = p.action == Action::Keep && p.part.lock.is_some();
        if windows && path != "/boot" {
            options.insert(0, "ro".into());
        }
        let kept_btrfs = p.action == Action::Keep && fs == FsKind::Btrfs;
        let subvol = kept_btrfs.then(|| p.subvol.clone().unwrap_or_default());
        let inside = |folder: &str| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let system = ["/var", "/opt", "/srv"].iter().any(|f| inside(f));
        let required = system || matches!(path.as_str(), "/" | "/boot" | "/home");
        if !required {
            options.push("nofail".into());
        }
        if !matches!(path.as_str(), "/" | "/boot") {
            options.push(SHORT_WAIT.into());
        }
        Some(Mount {
            node: partition_node(&d.disk.path, p.part.number),
            path,
            fs,
            subvol,
            options,
            required,
            fresh: p.action != Action::Keep,
        })
    }

    /// In alphabetical order and without repeats.
    pub fn packages(&self, catalog: &Catalog) -> Vec<String> {
        let mounted: Vec<FsKind> = self.mounts().into_iter().map(|m| m.fs).collect();
        let wanted = |when: When| match when {
            When::Always => true,
            When::Btrfs => mounted.contains(&FsKind::Btrfs),
            When::Ext4 => mounted.contains(&FsKind::Ext4),
            When::Xfs => mounted.contains(&FsKind::Xfs),
            When::Exfat => mounted.contains(&FsKind::Exfat),
            When::Ntfs => mounted.contains(&FsKind::Ntfs),
        };
        let groups = catalog.groups.iter().filter(|g| wanted(g.when));
        let chosen = [Some(&self.compositor), self.shell.as_ref()];
        let chosen = chosen.into_iter().flatten();
        let components = chosen.filter_map(|id| catalog.component(id));
        let all: BTreeSet<String> = groups
            .flat_map(|g| g.packages.iter().cloned())
            .chain(components.flat_map(|c| c.packages.iter().cloned()))
            .chain(self.cpu.mirrorlist().map(String::from))
            .collect();
        all.into_iter().collect()
    }
}

/// The partition Windows starts from, if it stays. The boot menu finds it by
/// its GPT identifier.
pub fn windows_boot(draft: &Draft) -> Option<String> {
    let disks = draft.disks.iter();
    let disks = disks.filter(|d| d.disk.table.kind == TableKind::Gpt && !d.new_table);
    let mut parts = disks.flat_map(|d| &d.parts);
    let boot = parts.find(|p| {
        p.action == Action::Keep
            && p.part.lock == Some(LockReason::WindowsBoot)
            && p.fs == Some(FsKind::Vfat)
    });
    Some(boot?.part.uuid.as_ref()?.to_lowercase())
}

/// Thousands of small files are slow on a mechanical disk.
pub fn cache_on_root(draft: &Draft) -> bool {
    let kind_of = |path: &str| {
        let mut disks = draft.disks.iter();
        let holds = |d: &&DiskDraft| d.parts.iter().any(|p| p.mount.as_deref() == Some(path));
        disks.find(holds).map(|d| &d.disk.kind)
    };
    kind_of("/home") == Some(&DiskKind::Hdd) && kind_of("/") != Some(&DiskKind::Hdd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{new_part, plan, ready};
    use crate::size::{GIB, SizeSpec};

    fn at<'a>(mounts: &'a [Mount], path: &str) -> &'a Mount {
        mounts.iter().find(|m| m.path == path).unwrap()
    }
    fn has(mount: &Mount, option: &str) -> bool {
        mount.options.iter().any(|o| o == option)
    }
    /// The free space of the first disk goes to another partition too.
    fn with_extra(fs: FsKind, path: Option<&str>) -> InstallPlan {
        let mut plan = plan();
        let nvme = &mut plan.draft.disks[0];
        nvme.edit_new(
            6,
            new_part(SizeSpec::Bytes(100 * GIB), FsKind::Btrfs, Some("/")),
        )
        .unwrap();
        let gap = nvme.free_spaces()[0].clone();
        nvme.create(&gap, new_part(SizeSpec::Rest, fs, path))
            .unwrap();
        plan
    }

    #[test]
    fn mounts_of_this_pc() {
        let mounts = plan().mounts();
        let got: Vec<_> = mounts
            .iter()
            .map(|m| (m.path.as_str(), m.subvol.as_deref(), m.required))
            .collect();
        assert_eq!(
            got,
            [
                ("/", Some("@"), true),
                ("/boot", None, true),
                ("/home", None, true),
                ("/root", Some("@root"), true),
                ("/srv", Some("@srv"), true),
                ("/var/cache", Some("@cache"), true),
                ("/var/log", Some("@log"), true),
                ("/var/tmp", Some("@tmp"), true)
            ]
        );
        assert_eq!(mounts[0].node, "/dev/nvme0n1p6");
        assert_eq!(mounts[2].node, "/dev/sda1");
        assert_eq!(mounts[0].option_text(), "noatime,compress=zstd,subvol=/@");
        assert_eq!(mounts[1].option_text(), "umask=0077");
    }
    #[test]
    fn home_is_a_subvolume_without_its_own_partition() {
        let mut plan = plan();
        plan.draft.disks[1].set_mount(1, None).unwrap();
        let mounts = plan.mounts();
        let home = at(&mounts, "/home");
        assert_eq!(home.subvol.as_deref(), Some("@home"));
        assert_eq!(home.node, "/dev/nvme0n1p6");
    }
    #[test]
    fn a_folder_with_its_own_partition_is_not_a_subvolume_too() {
        let mounts = with_extra(FsKind::Ext4, Some("/var/log")).mounts();
        let logs: Vec<_> = mounts.iter().filter(|m| m.path == "/var/log").collect();
        assert_eq!(logs.len(), 1);
        assert_eq!((&logs[0].subvol, logs[0].required), (&None, true));
    }
    #[test]
    fn extra_mounts_are_optional() {
        let mounts = with_extra(FsKind::Ext4, Some("/mnt/datos")).mounts();
        let extra = at(&mounts, "/mnt/datos");
        assert!(!extra.required);
        assert!(has(extra, "nofail") && has(extra, "x-systemd.device-timeout=10s"));
    }
    #[test]
    fn home_waits_ten_seconds_but_is_required() {
        let mounts = plan().mounts();
        let home = at(&mounts, "/home");
        assert!(home.required && !has(home, "nofail"));
        assert!(has(home, "x-systemd.device-timeout=10s"));
    }
    #[test]
    fn a_windows_partition_is_mounted_read_only() {
        let mut plan = plan();
        let windows = Some("/mnt/windows".to_string());
        plan.draft.disks[0].set_mount(3, windows).unwrap();
        let mounts = plan.mounts();
        assert!(has(at(&mounts, "/mnt/windows"), "ro"));
        assert!(!has(at(&mounts, "/boot"), "ro"));
    }
    #[test]
    fn files_on_a_disk_without_owners_belong_to_the_user() {
        let mut plan = with_extra(FsKind::Vfat, Some("/mnt/usb"));
        plan.user.reuse = Some(Owner {
            uid: 1234,
            gid: 1235,
        });
        let mounts = plan.mounts();
        let usb = at(&mounts, "/mnt/usb");
        assert!(has(usb, "uid=1234") && has(usb, "gid=1235"));
        assert!(!has(at(&mounts, "/boot"), "uid=1234"));
    }
    #[test]
    fn only_new_swap_is_used_and_goes_last() {
        let mounts = with_extra(FsKind::Swap, None).mounts();
        let last = mounts.last().unwrap();
        assert_eq!(
            (last.path.as_str(), last.fs.clone()),
            ("none", FsKind::Swap)
        );
        assert!(has(last, "nofail"));
        let mut plan = plan();
        plan.draft.disks[0].parts[3].fs = Some(FsKind::Swap); // of another system
        assert!(plan.mounts().iter().all(|m| m.fs != FsKind::Swap));
    }
    #[test]
    fn a_kept_btrfs_says_which_subvolume() {
        let mut plan = plan();
        let home = &mut plan.draft.disks[1];
        home.parts[0].fs = Some(FsKind::Btrfs);
        let text = |plan: &InstallPlan| at(&plan.mounts(), "/home").option_text();
        // its default subvolume could be another one
        assert!(text(&plan).ends_with(",subvol=/"), "{}", text(&plan));
        plan.draft.disks[1]
            .set_subvol(1, Some("@home".into()))
            .unwrap();
        assert!(text(&plan).ends_with(",subvol=/@home"));
        assert!(!at(&plan.mounts(), "/home").fresh);
    }
    #[test]
    fn packages_follow_the_choices() {
        let catalog = Catalog::embedded().unwrap();
        let packages = |plan: &InstallPlan| plan.packages(&catalog);
        let has = |list: &[String], name: &str| list.iter().filter(|p| *p == name).count() == 1;
        let all = packages(&plan());
        for name in [
            "btrfs-progs",
            "cachyos-v4-mirrorlist",
            "e2fsprogs",
            "linux-cachyos",
            "linux-cachyos-lts",
            "mangowm",
        ] {
            assert!(has(&all, name), "{name}");
        }
        assert!(all.is_sorted());
        for name in ["cachyos-v3-mirrorlist", "exfatprogs", "ntfs-3g", "xfsprogs"] {
            assert!(!has(&all, name), "{name}");
        }
        let mut other = plan();
        other.cpu = CpuLevel::V3;
        let root = new_part(SizeSpec::Rest, FsKind::Ext4, Some("/"));
        other.draft.disks[0].edit_new(6, root).unwrap();
        other.draft.disks[1].parts[0].fs = Some(FsKind::Exfat);
        let other = packages(&other);
        assert!(has(&other, "exfatprogs") && has(&other, "cachyos-v3-mirrorlist"));
        assert!(!has(&other, "btrfs-progs") && !has(&other, "cachyos-v4-mirrorlist"));
    }
    #[test]
    fn windows_is_found_only_if_it_stays() {
        let uuid = Some("00000000-0000-4000-8000-000000000001".to_string());
        assert_eq!(windows_boot(&ready()), uuid);
        let mut formatted = ready();
        formatted.disks[0].unlock(1, "WINDOWS").unwrap();
        formatted.disks[0].format(1, FsKind::Vfat, None).unwrap();
        assert_eq!(windows_boot(&formatted), None);
        let mut deleted = ready();
        deleted.disks[0].unlock(1, "WINDOWS").unwrap();
        deleted.disks[0].delete(1).unwrap();
        assert_eq!(windows_boot(&deleted), None);
    }
    #[test]
    fn the_cache_leaves_a_mechanical_disk() {
        assert!(cache_on_root(&ready()));
        let mut together = ready();
        together.disks[1].set_mount(1, None).unwrap();
        assert!(!cache_on_root(&together));
    }
    #[test]
    fn the_saved_plan_reads_back_equal() {
        let json = serde_json::to_string(&plan()).unwrap();
        assert_eq!(serde_json::from_str::<InstallPlan>(&json).unwrap(), plan());
        assert!(!json.contains("pass") && !json.contains("secret"));
    }
}
