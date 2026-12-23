//! What is missing or wrong in a draft.

use std::collections::BTreeSet;

use crate::disk::{FsKind, Health, TYPE_ESP};
use crate::draft::{Action, DiskDraft, Draft, PartDraft};
use crate::ops::changes_table;
use crate::size::GIB;

const MIN_ROOT: u64 = 30 * GIB;
const MIN_BOOT: u64 = GIB;
const RECOMMENDED_BOOT: u64 = 4 * GIB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Blocker,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    NoRoot,
    ManyRoots,
    RootFs,
    RootTooSmall,
    RootNeedsFormat,
    NoBoot,
    ManyBoots,
    BootFs,
    BootType,
    BootTooSmall,
    BootBelowRecommended,
    BootIsWindows,
    HomeFs,
    /// A system folder on a filesystem without Linux permissions.
    MountFs(String),
    /// The new system would find there what the old one had installed.
    KeptSystem(String),
    DuplicateMount(String),
    WindowsMountMustBeReadOnly {
        disk: usize,
        number: u32,
    },
    DiskFailing {
        disk: usize,
    },
    /// Something open would have to change: a partition or the whole disk.
    InUse {
        disk: usize,
        number: Option<u32>,
    },
    /// The system does not let anyone write to it.
    ReadOnly {
        disk: usize,
        number: u32,
    },
    /// Files of another system can be there already.
    BootKept,
}

impl Problem {
    pub fn severity(&self) -> Severity {
        match self {
            Self::BootBelowRecommended
            | Self::BootKept
            | Self::WindowsMountMustBeReadOnly { .. }
            | Self::DiskFailing { .. } => Severity::Warning,
            _ => Severity::Blocker,
        }
    }
}

struct Mounted<'a> {
    disk: usize,
    bytes: u64,
    path: &'a str,
    part: &'a PartDraft,
}

pub fn check(draft: &Draft) -> Vec<Problem> {
    let mounted: Vec<Mounted> = draft
        .disks
        .iter()
        .enumerate()
        .flat_map(|(index, disk)| {
            disk.parts.iter().filter_map(move |part| {
                Some(Mounted {
                    disk: index,
                    bytes: part.part.size * disk.disk.sector_size,
                    path: part.mount.as_deref()?,
                    part,
                })
            })
        })
        .collect();

    let mut problems = Vec::new();
    check_root(&mounted, &mut problems);
    check_boot(&mounted, &mut problems);
    for m in &mounted {
        if m.path == "/home" && !is_linux(m.part) {
            problems.push(Problem::HomeFs);
        }
        let system = ["/var", "/opt", "/srv"].iter().any(|folder| {
            m.path
                .strip_prefix(folder)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        if system && !is_linux(m.part) {
            problems.push(Problem::MountFs(m.path.into()));
        }
        let packages = ["/var", "/var/lib"].contains(&m.path)
            || m.path == "/var/lib/pacman"
            || m.path.starts_with("/var/lib/pacman/");
        if packages && m.part.action == Action::Keep {
            problems.push(Problem::KeptSystem(m.path.into()));
        }
        if m.part.action == Action::Keep && m.part.part.lock.is_some() && m.path != "/boot" {
            problems.push(Problem::WindowsMountMustBeReadOnly {
                disk: m.disk,
                number: m.part.part.number,
            });
        }
    }
    let mut seen = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for m in &mounted {
        if !matches!(m.path, "/" | "/boot") && !seen.insert(m.path) {
            repeated.insert(m.path);
        }
    }
    problems.extend(
        repeated
            .into_iter()
            .map(|path| Problem::DuplicateMount(path.into())),
    );
    for (disk, _) in draft
        .disks
        .iter()
        .enumerate()
        .filter(|(_, d)| d.disk.health == Health::Failing)
    {
        problems.push(Problem::DiskFailing { disk });
    }
    for (index, disk) in draft.disks.iter().enumerate() {
        check_in_use(index, disk, &mut problems);
        check_read_only(index, disk, &mut problems);
    }
    problems
}

/// `sfdisk` refuses a disk with anything open, even a partition that is kept.
fn check_in_use(index: usize, d: &DiskDraft, problems: &mut Vec<Problem>) {
    let table = changes_table(d);
    if table && d.disk.in_use.is_some() {
        problems.push(Problem::InUse {
            disk: index,
            number: None,
        });
    }
    let formatted = |number| {
        let mut parts = d.parts.iter();
        parts.any(|p| p.part.number == number && p.action == Action::Format)
    };
    for part in &d.disk.table.partitions {
        if part.in_use.is_some() && (table || formatted(part.number)) {
            problems.push(Problem::InUse {
                disk: index,
                number: Some(part.number),
            });
        }
    }
}

fn check_read_only(index: usize, d: &DiskDraft, problems: &mut Vec<Problem>) {
    for p in &d.parts {
        let written = match p.action {
            Action::Create => false,
            Action::Format => true,
            Action::Keep => p.mount.is_some() && p.part.lock.is_none(),
        };
        if p.part.read_only && written {
            problems.push(Problem::ReadOnly {
                disk: index,
                number: p.part.number,
            });
        }
    }
}

pub fn can_continue(draft: &Draft) -> bool {
    check(draft)
        .iter()
        .all(|problem| problem.severity() != Severity::Blocker)
}

fn check_root(mounted: &[Mounted], problems: &mut Vec<Problem>) {
    let roots: Vec<_> = mounted.iter().filter(|m| m.path == "/").collect();
    match roots.len() {
        0 => problems.push(Problem::NoRoot),
        1 => {}
        _ => problems.push(Problem::ManyRoots),
    }
    for root in roots {
        if !is_linux(root.part) {
            problems.push(Problem::RootFs);
        }
        if root.bytes < MIN_ROOT {
            problems.push(Problem::RootTooSmall);
        }
        if root.part.action == Action::Keep {
            problems.push(Problem::RootNeedsFormat);
        }
    }
}

fn check_boot(mounted: &[Mounted], problems: &mut Vec<Problem>) {
    let boots: Vec<_> = mounted.iter().filter(|m| m.path == "/boot").collect();
    match boots.len() {
        0 => problems.push(Problem::NoBoot),
        1 => {}
        _ => problems.push(Problem::ManyBoots),
    }
    for boot in boots {
        if boot.part.action != Action::Create && boot.part.part.lock.is_some() {
            problems.push(Problem::BootIsWindows);
            continue;
        }
        if boot.part.fs != Some(FsKind::Vfat) {
            problems.push(Problem::BootFs);
        }
        if !boot.part.part.type_id.eq_ignore_ascii_case(TYPE_ESP) {
            problems.push(Problem::BootType);
        }
        if boot.bytes < MIN_BOOT {
            problems.push(Problem::BootTooSmall);
        } else if boot.bytes < RECOMMENDED_BOOT {
            problems.push(Problem::BootBelowRecommended);
        }
        if boot.part.action == Action::Keep {
            problems.push(Problem::BootKept);
        }
    }
}

fn is_linux(part: &PartDraft) -> bool {
    matches!(part.fs, Some(FsKind::Btrfs | FsKind::Ext4 | FsKind::Xfs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::{FsKind, Health, TYPE_LINUX};
    use crate::draft::NewPart;
    use crate::fixtures::*;
    use crate::size::parse_size;

    fn drop_mount(d: &mut Draft, mount: &str) {
        let part = find(d, mount);
        part.mount = None;
    }
    fn find<'a>(d: &'a mut Draft, mount: &str) -> &'a mut PartDraft {
        d.disks
            .iter_mut()
            .flat_map(|d| &mut d.parts)
            .find(|p| p.mount.as_deref() == Some(mount))
            .unwrap()
    }
    fn recreate(d: &mut Draft, number: u32, size: &str, fs: FsKind, mount: &str) {
        let new = NewPart {
            size: parse_size(size).unwrap(),
            fs,
            mount: Some(mount.into()),
            label: None,
        };
        d.disks[0].edit_new(number, new).unwrap();
    }
    fn mount(d: &mut Draft, disk: usize, number: u32, mount: &str) {
        d.disks[disk].set_mount(number, Some(mount.into())).unwrap();
    }

    #[test]
    fn this_pc_is_ready() {
        assert_eq!(check(&ready()), vec![]);
    }
    #[test]
    fn each_rule_has_its_problem() {
        type Case = (&'static str, fn(&mut Draft), Problem);
        let cases: Vec<Case> = vec![
            ("no root", |d| drop_mount(d, "/"), Problem::NoRoot),
            ("two roots", |d| mount(d, 1, 1, "/"), Problem::ManyRoots),
            (
                "small root",
                |d| recreate(d, 6, "29G", FsKind::Btrfs, "/"),
                Problem::RootTooSmall,
            ),
            (
                "fat root",
                |d| recreate(d, 6, "resto", FsKind::Vfat, "/"),
                Problem::RootFs,
            ),
            ("no boot", |d| drop_mount(d, "/boot"), Problem::NoBoot),
            ("two boots", |d| mount(d, 1, 1, "/boot"), Problem::ManyBoots),
            (
                "ext4 boot",
                |d| recreate(d, 5, "4G", FsKind::Ext4, "/boot"),
                Problem::BootFs,
            ),
            (
                "boot type",
                |d| find(d, "/boot").part.type_id = TYPE_LINUX.into(),
                Problem::BootType,
            ),
            (
                "tiny boot",
                |d| recreate(d, 5, "900M", FsKind::Vfat, "/boot"),
                Problem::BootTooSmall,
            ),
            (
                "small boot",
                |d| recreate(d, 5, "2G", FsKind::Vfat, "/boot"),
                Problem::BootBelowRecommended,
            ),
            (
                "windows boot",
                |d| {
                    drop_mount(d, "/boot");
                    mount(d, 0, 1, "/boot")
                },
                Problem::BootIsWindows,
            ),
            (
                "ntfs home",
                |d| {
                    drop_mount(d, "/home");
                    mount(d, 0, 3, "/home")
                },
                Problem::HomeFs,
            ),
            (
                "old var",
                |d| {
                    drop_mount(d, "/home");
                    mount(d, 1, 1, "/var")
                },
                Problem::KeptSystem("/var".into()),
            ),
            (
                "old pacman",
                |d| {
                    drop_mount(d, "/home");
                    mount(d, 1, 1, "/var/lib/pacman/local")
                },
                Problem::KeptSystem("/var/lib/pacman/local".into()),
            ),
            (
                "ntfs var",
                |d| mount(d, 0, 3, "/var/data"),
                Problem::MountFs("/var/data".into()),
            ),
            (
                "twice",
                |d| {
                    mount(d, 1, 1, "/mnt/x");
                    mount(d, 0, 3, "/mnt/x")
                },
                Problem::DuplicateMount("/mnt/x".into()),
            ),
            (
                "windows data",
                |d| mount(d, 0, 3, "/mnt/windows"),
                Problem::WindowsMountMustBeReadOnly { disk: 0, number: 3 },
            ),
            (
                "failing disk",
                |d| d.disks[1].disk.health = Health::Failing,
                Problem::DiskFailing { disk: 1 },
            ),
        ];
        for (name, change, expected) in cases {
            let mut d = ready();
            change(&mut d);
            assert!(check(&d).contains(&expected), "{name}: {:?}", check(&d));
        }
    }
    #[test]
    fn keeping_an_old_root_is_blocked() {
        let mut d = ready();
        drop_mount(&mut d, "/");
        mount(&mut d, 1, 1, "/");
        assert!(check(&d).contains(&Problem::RootNeedsFormat));
        assert!(!can_continue(&d));
    }
    #[test]
    fn warnings_do_not_block() {
        let mut d = ready();
        recreate(&mut d, 5, "2G", FsKind::Vfat, "/boot");
        assert_eq!(check(&d), vec![Problem::BootBelowRecommended]);
        assert!(can_continue(&d));
    }

    #[test]
    fn what_is_in_use_cannot_change() {
        let mut busy = ready();
        busy.disks[0].disk.table.partitions[2].in_use = Some("/run/media/x".into());
        let blocked = Problem::InUse {
            disk: 0,
            number: Some(3),
        };
        assert_eq!(check(&busy), vec![blocked.clone()]);
        assert_eq!(blocked.severity(), Severity::Blocker);
        // the second disk is only mounted later, so it may be in use now
        let mut kept = ready();
        kept.disks[1].disk.table.partitions[0].in_use = Some("/home".into());
        assert_eq!(check(&kept), vec![]);
        kept.disks[1].format(1, FsKind::Ext4, None).unwrap();
        assert_eq!(
            check(&kept),
            vec![Problem::InUse {
                disk: 1,
                number: Some(1)
            }]
        );
        let mut whole = ready();
        whole.disks[0].disk.in_use = Some("md0".into());
        assert_eq!(
            check(&whole),
            vec![Problem::InUse {
                disk: 0,
                number: None
            }]
        );
    }

    #[test]
    fn a_kept_boot_partition_is_a_warning() {
        let mut draft = ready();
        let boot = find(&mut draft, "/boot");
        boot.action = Action::Keep;
        let problems = check(&draft);
        assert_eq!(problems, [Problem::BootKept]);
        assert!(can_continue(&draft));
    }
    #[test]
    fn a_read_only_partition_cannot_be_written() {
        let mut draft = ready();
        let home = find(&mut draft, "/home");
        home.part.read_only = true;
        let expected = [Problem::ReadOnly { disk: 1, number: 1 }];
        assert_eq!(check(&draft), expected);
        draft.disks[1].set_mount(1, None).unwrap();
        assert_eq!(check(&draft), []); // kept and not used
        draft.disks[1].format(1, FsKind::Ext4, None).unwrap();
        assert_eq!(check(&draft), expected);
        assert!(!can_continue(&draft));
    }
}
