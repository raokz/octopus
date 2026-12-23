//! Looks inside a partition without writing a single byte to it.
//!
//! A plain read-only mount can still replay the journal, so the device itself
//! is made read-only first and the filesystem is told not to try.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use octopus_core::disk::{Disk, FsKind, LockReason, Partition};
use octopus_core::ops::partition_node;
use octopus_core::plan::Owner;
use thiserror::Error;

use crate::runner::{Cmd, CommandRunner, RunError};

const MAX_ENTRIES: usize = 200;
const TYPES_RESERVED: [&str; 1] = ["E3C9E316-0B5C-4DB8-817D-F92DF00215AE"];
// The second one is its MBR equivalent.
const TYPES_RECOVERY: [&str; 2] = ["DE94BBA4-06D1-4D40-A16A-BFD50179D6AC", "27"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeekResult {
    /// Names in the root folder; folders end with "/".
    pub entries: Vec<String>,
    pub used_bytes: u64,
    pub total_bytes: u64,
    /// What a user can still fill.
    pub free_bytes: u64,
    pub is_windows: bool,
    pub has_microsoft_boot: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PeekError {
    #[error("the partition is in use")]
    InUse,
    #[error("this filesystem cannot be opened")]
    Unsupported,
    #[error("{0}")]
    Mount(String),
    #[error("the partition was left read-only until the next boot: {0}")]
    StillReadOnly(String),
}

pub fn peek(
    runner: &dyn CommandRunner,
    node: &str,
    fs: &FsKind,
    mount_dir: &Path,
) -> Result<PeekResult, PeekError> {
    open(runner, node, fs, None, mount_dir, |dir| look(runner, dir))
}

/// Someone's folder in a /home that already exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeFolder {
    pub name: String,
    pub owner: Owner,
}

pub fn read_homes(
    runner: &dyn CommandRunner,
    node: &str,
    fs: &FsKind,
    subvol: Option<&str>,
    mount_dir: &Path,
) -> Result<Vec<HomeFolder>, PeekError> {
    // the way it will be mounted
    let subvol = (*fs == FsKind::Btrfs).then(|| subvol.unwrap_or_default());
    open(runner, node, fs, subvol, mount_dir, homes)
}

fn homes(dir: &Path) -> Result<Vec<HomeFolder>, PeekError> {
    let failed = |e: std::io::Error| PeekError::Mount(e.to_string());
    let mut homes = Vec::new();
    for entry in fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let found = fs::symlink_metadata(entry.path()).map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "lost+found" {
            let owner = Owner {
                uid: found.uid(),
                gid: found.gid(),
            };
            homes.push(HomeFolder { name, owner });
        }
    }
    homes.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(homes)
}

pub fn list_subvolumes(
    runner: &dyn CommandRunner,
    node: &str,
    mount_dir: &Path,
) -> Result<Vec<String>, PeekError> {
    open(runner, node, &FsKind::Btrfs, Some(""), mount_dir, |dir| {
        let list = Cmd::new("btrfs", &["subvolume", "list", &dir.to_string_lossy()]);
        let output = runner.check(&list);
        let output = output.map_err(|e| PeekError::Mount(e.to_string()))?;
        let lines = output.stdout.lines();
        let paths = lines.filter_map(|line| Some(line.split_once(" path ")?.1.to_string()));
        Ok(paths.collect())
    })
}

fn open<T>(
    runner: &dyn CommandRunner,
    node: &str,
    fs: &FsKind,
    subvol: Option<&str>,
    mount_dir: &Path,
    look: impl FnOnce(&Path) -> Result<T, PeekError>,
) -> Result<T, PeekError> {
    let mount = mount_command(node, fs, subvol, mount_dir).ok_or(PeekError::Unsupported)?;
    let failed = |e: &dyn std::fmt::Display| PeekError::Mount(e.to_string());

    let findmnt = Cmd::new("findmnt", &["--noheadings", "--source", node]);
    let mounted = runner.run(&findmnt).map_err(|e| failed(&e))?;
    if mounted.status == 0 {
        return Err(PeekError::InUse);
    }
    let getro = Cmd::new("blockdev", &["--getro", node]);
    let read_only = runner.check(&getro).map_err(|e| failed(&e))?;
    fs::create_dir_all(mount_dir).map_err(|e| failed(&e))?;

    let mut guard = Guard {
        runner,
        node,
        mount_dir,
        mounted: false,
        unlock: false,
    };
    if read_only.stdout.trim() != "1" {
        let setro = Cmd::new("blockdev", &["--setro", node]);
        runner.check(&setro).map_err(|e| failed(&e))?;
        guard.unlock = true;
    }
    let result = runner.check(&mount).map_err(|e| failed(&e)).and_then(|_| {
        guard.mounted = true;
        look(mount_dir)
    });
    guard.release().map_err(PeekError::StillReadOnly)?;
    result
}

/// Unmounts what the file manager of the live system opened. Never by force:
/// if a program is using it, that is for the user to close.
pub fn release(runner: &dyn CommandRunner, node: &str) -> Result<(), RunError> {
    runner.check(&Cmd::new("umount", &[node])).map(drop)
}

/// Unmounts and unlocks, also if reading panics.
struct Guard<'a> {
    runner: &'a dyn CommandRunner,
    node: &'a str,
    mount_dir: &'a Path,
    mounted: bool,
    unlock: bool,
}

impl Guard<'_> {
    fn release(&mut self) -> Result<(), String> {
        if std::mem::take(&mut self.mounted) {
            let umount = Cmd::new("umount", &[&self.mount_dir.to_string_lossy()]);
            if let Err(e) = self.runner.check(&umount) {
                // Still mounted: unlocking now would allow the writes this avoids.
                self.unlock = false;
                return Err(e.to_string());
            }
        }
        if std::mem::take(&mut self.unlock) {
            let setrw = Cmd::new("blockdev", &["--setrw", self.node]);
            self.runner.check(&setrw).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

fn mount_command(node: &str, fs: &FsKind, subvol: Option<&str>, dir: &Path) -> Option<Cmd> {
    let (kind, extra) = match fs {
        FsKind::Ext4 => ("ext4", ",noload"),
        FsKind::Xfs => ("xfs", ",norecovery"),
        FsKind::Btrfs => ("btrfs", ",rescue=nologreplay"),
        FsKind::Vfat => ("vfat", ""),
        FsKind::Exfat => ("exfat", ""),
        FsKind::Ntfs => ("ntfs3", ""),
        FsKind::Swap | FsKind::Other(_) => return None,
    };
    let mut options = format!("ro,nosuid,nodev,noexec{extra}");
    if let Some(name) = subvol {
        options += &format!(",subvol=/{name}");
    }
    let dir = dir.to_string_lossy();
    Some(Cmd::new("mount", &["-t", kind, "-o", &options, node, &dir]))
}

fn look(runner: &dyn CommandRunner, dir: &Path) -> Result<PeekResult, PeekError> {
    let failed = |e: std::io::Error| PeekError::Mount(e.to_string());
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(failed)?.take(MAX_ENTRIES) {
        let entry = entry.map_err(failed)?;
        let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name: String = entry
            .file_name()
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_control() { '\u{fffd}' } else { c })
            .collect();
        entries.push(if folder { name + "/" } else { name });
    }
    entries.sort();

    let path = dir.to_string_lossy();
    let df = Cmd::new("df", &["--block-size=1", "--output=used,size,avail", &path]);
    let space = runner
        .check(&df)
        .map_err(|e| PeekError::Mount(e.to_string()))?;
    let mut numbers = space
        .stdout
        .lines()
        .last()
        .unwrap_or("")
        .split_whitespace()
        .map(|n| n.parse().unwrap_or(0));
    Ok(PeekResult {
        entries,
        used_bytes: numbers.next().unwrap_or(0),
        total_bytes: numbers.next().unwrap_or(0),
        free_bytes: numbers.next().unwrap_or(0),
        is_windows: contains(dir, &["Windows", "System32"]),
        has_microsoft_boot: contains(dir, &["EFI", "Microsoft"]) || contains(dir, &["bootmgr"]),
    })
}

/// Ignores case, as Windows does, and never follows links.
fn contains(dir: &Path, path: &[&str]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return true;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.file_name().eq_ignore_ascii_case(first)
            && (rest.is_empty()
                || entry.file_type().is_ok_and(|kind| kind.is_dir())
                    && contains(&entry.path(), rest))
    })
}

/// Puts a lock on everything that belongs, or could belong, to Windows.
pub fn detect_locks(runner: &dyn CommandRunner, disks: &mut [Disk], mount_dir: &Path) {
    for disk in disks {
        for part in &mut disk.table.partitions {
            let node = partition_node(&disk.path, part.number);
            part.lock = lock_for(runner, part, &node, mount_dir);
        }
    }
}

fn lock_for(
    runner: &dyn CommandRunner,
    part: &Partition,
    node: &str,
    mount_dir: &Path,
) -> Option<LockReason> {
    let is = |types: &[&str]| types.iter().any(|t| part.type_id.eq_ignore_ascii_case(t));
    if is(&TYPES_RESERVED) {
        return Some(LockReason::WindowsReserved);
    }
    if is(&TYPES_RECOVERY) {
        return Some(LockReason::WindowsRecovery);
    }
    let fs = part.fs.as_ref()?;
    match fs {
        FsKind::Other(name) if name == "BitLocker" => return Some(LockReason::Unreadable),
        FsKind::Vfat | FsKind::Ntfs => {}
        _ => return None,
    }
    match peek(runner, node, fs, mount_dir) {
        Err(_) => Some(LockReason::Unreadable),
        Ok(found) if found.is_windows && *fs == FsKind::Ntfs => Some(LockReason::WindowsSystem),
        Ok(found) if found.has_microsoft_boot => Some(LockReason::WindowsBoot),
        Ok(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use octopus_core::fixtures::windows_nvme;

    use super::*;
    use crate::runner::fake::FakeRunner;

    const NODE: &str = "/dev/vdb1";

    fn script(
        runner: FakeRunner,
        node: &str,
        fs: &FsKind,
        dir: &Path,
        mount_status: i32,
    ) -> FakeRunner {
        let mount = mount_command(node, fs, None, dir).unwrap().to_string();
        runner
            .on(&format!("findmnt --noheadings --source {node}"), 1, "", "")
            .on(&format!("blockdev --getro {node}"), 0, "0\n", "")
            .on(&format!("blockdev --setro {node}"), 0, "", "")
            .on(&mount, mount_status, "", "mount: wrong fs type")
            .on(
                &format!(
                    "df --block-size=1 --output=used,size,avail {}",
                    dir.display()
                ),
                0,
                " Used 1B-blocks Avail\n 1000 5000 3500\n",
                "",
            )
            .on(&format!("umount {}", dir.display()), 0, "", "")
            .on(&format!("blockdev --setrw {node}"), 0, "", "")
    }

    #[test]
    fn mounts_without_replaying_the_journal() {
        for (fs, options) in [
            (FsKind::Ext4, "ro,nosuid,nodev,noexec,noload"),
            (FsKind::Xfs, "ro,nosuid,nodev,noexec,norecovery"),
            (FsKind::Btrfs, "ro,nosuid,nodev,noexec,rescue=nologreplay"),
            (FsKind::Vfat, "ro,nosuid,nodev,noexec"),
            (FsKind::Ntfs, "ro,nosuid,nodev,noexec"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("fotos")).unwrap();
            let runner = script(FakeRunner::default(), NODE, &fs, dir.path(), 0);
            let result = peek(&runner, NODE, &fs, dir.path()).unwrap();
            assert_eq!(result.entries, ["fotos/"]);
            assert_eq!((result.used_bytes, result.total_bytes), (1000, 5000));
            assert_eq!(result.free_bytes, 3500);
            let calls = runner.lines();
            assert_eq!(calls[1], "blockdev --getro /dev/vdb1");
            assert_eq!(calls[2], "blockdev --setro /dev/vdb1");
            assert!(
                calls[3].starts_with("mount ") && calls[3].contains(&format!(" {options} ")),
                "{}",
                calls[3]
            );
            let umount = format!("umount {}", dir.path().display());
            assert_eq!(
                calls[calls.len() - 2..],
                [umount, "blockdev --setrw /dev/vdb1".into()]
            );
        }
    }
    #[test]
    fn a_mounted_partition_is_left_alone() {
        let runner = FakeRunner::default().on(
            "findmnt --noheadings --source /dev/vdb1",
            0,
            "/home /dev/vdb1 ext4 rw",
            "",
        );
        assert_eq!(
            peek(&runner, NODE, &FsKind::Ext4, Path::new("/x")),
            Err(PeekError::InUse)
        );
        assert_eq!(runner.lines().len(), 1);
    }
    #[test]
    fn swap_and_unknown_filesystems_are_not_touched() {
        let runner = FakeRunner::default();
        for fs in [FsKind::Swap, FsKind::Other("crypto_LUKS".into())] {
            assert_eq!(
                peek(&runner, NODE, &fs, Path::new("/x")),
                Err(PeekError::Unsupported)
            );
        }
        assert!(runner.lines().is_empty());
    }
    #[test]
    fn an_already_read_only_device_stays_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let answers = script(FakeRunner::default(), NODE, &FsKind::Ext4, dir.path(), 0);
        let runner = FakeRunner::default()
            .on("findmnt --noheadings --source /dev/vdb1", 1, "", "")
            .on("blockdev --getro /dev/vdb1", 0, "1\n", "")
            .fallback(answers);
        peek(&runner, NODE, &FsKind::Ext4, dir.path()).unwrap();
        assert!(runner.lines().iter().all(|c| !c.contains("--setr")));
    }
    #[test]
    fn cleans_up_when_mount_fails() {
        let dir = tempfile::tempdir().unwrap();
        let runner = script(FakeRunner::default(), NODE, &FsKind::Ext4, dir.path(), 32);
        assert!(matches!(
            peek(&runner, NODE, &FsKind::Ext4, dir.path()),
            Err(PeekError::Mount(_))
        ));
        let calls = runner.lines();
        assert_eq!(calls.last().unwrap(), "blockdev --setrw /dev/vdb1");
        assert!(calls.iter().all(|c| !c.starts_with("umount")));
    }
    #[test]
    fn says_so_when_the_device_stays_locked() {
        let dir = tempfile::tempdir().unwrap();
        let answers = script(FakeRunner::default(), NODE, &FsKind::Ext4, dir.path(), 0);
        let runner = FakeRunner::default()
            .on(
                &format!("umount {}", dir.path().display()),
                32,
                "",
                "target is busy",
            )
            .fallback(answers);
        let result = peek(&runner, NODE, &FsKind::Ext4, dir.path());
        assert!(
            matches!(result, Err(PeekError::StillReadOnly(_))),
            "{result:?}"
        );
    }
    #[test]
    fn hostile_names_cannot_control_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a\x1b[2Jb"), "").unwrap();
        let runner = script(FakeRunner::default(), NODE, &FsKind::Ext4, dir.path(), 0);
        let result = peek(&runner, NODE, &FsKind::Ext4, dir.path()).unwrap();
        assert_eq!(result.entries, ["a\u{fffd}[2Jb"]);
    }

    fn unlocked_nvme() -> Disk {
        let mut disk = windows_nvme();
        for part in &mut disk.table.partitions {
            part.lock = None;
        }
        disk
    }
    fn locks(disk: &Disk) -> Vec<Option<LockReason>> {
        disk.table
            .partitions
            .iter()
            .map(|p| p.lock.clone())
            .collect()
    }

    #[test]
    fn windows_partitions_get_locks() {
        let dir = tempfile::tempdir().unwrap();
        // one folder stands for both filesystems; Windows does not care about case
        fs::create_dir_all(dir.path().join("efi/MICROSOFT/Boot")).unwrap();
        fs::create_dir_all(dir.path().join("windows/system32")).unwrap();
        let runner = script(
            FakeRunner::default(),
            "/dev/nvme0n1p1",
            &FsKind::Vfat,
            dir.path(),
            0,
        );
        let runner = script(runner, "/dev/nvme0n1p3", &FsKind::Ntfs, dir.path(), 0);
        let mut disks = [unlocked_nvme()];
        detect_locks(&runner, &mut disks, dir.path());
        assert_eq!(locks(&disks[0]), locks(&windows_nvme()));
    }
    #[test]
    fn a_plain_data_ntfs_is_not_locked() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Fotos")).unwrap();
        let runner = script(
            FakeRunner::default(),
            "/dev/nvme0n1p1",
            &FsKind::Vfat,
            dir.path(),
            0,
        );
        let runner = script(runner, "/dev/nvme0n1p3", &FsKind::Ntfs, dir.path(), 0);
        let mut disks = [unlocked_nvme()];
        detect_locks(&runner, &mut disks, dir.path());
        assert_eq!(locks(&disks[0])[2], None);
    }
    #[test]
    fn unreadable_windows_filesystems_are_locked_too() {
        let dir = tempfile::tempdir().unwrap();
        let runner = script(
            FakeRunner::default(),
            "/dev/nvme0n1p1",
            &FsKind::Vfat,
            dir.path(),
            32,
        );
        let mut disks = [unlocked_nvme()];
        disks[0].table.partitions[2].fs = Some(FsKind::Other("BitLocker".into()));
        detect_locks(&runner, &mut disks, dir.path());
        assert_eq!(locks(&disks[0])[0], Some(LockReason::Unreadable));
        assert_eq!(locks(&disks[0])[2], Some(LockReason::Unreadable));
    }

    #[test]
    fn home_folders_come_with_their_owner() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["beto", "ana", "lost+found"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        let runner = script(FakeRunner::default(), NODE, &FsKind::Ext4, dir.path(), 0);
        let homes = read_homes(&runner, NODE, &FsKind::Ext4, None, dir.path()).unwrap();
        let names: Vec<_> = homes.iter().map(|home| home.name.as_str()).collect();
        assert_eq!(names, ["ana", "beto"]);
        assert_eq!(homes[0].owner.uid, fs::metadata(dir.path()).unwrap().uid());
        assert!(runner.lines().contains(&format!("blockdev --setrw {NODE}")));
    }
    #[test]
    fn subvolumes_are_listed_from_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let mount = mount_command(NODE, &FsKind::Btrfs, Some(""), dir.path()).unwrap();
        assert!(mount.to_string().contains("rescue=nologreplay,subvol=/ "));
        let list = "ID 256 gen 8 top level 5 path @home\nID 257 gen 9 top level 5 path a b\n";
        let runner = script(FakeRunner::default(), NODE, &FsKind::Btrfs, dir.path(), 0)
            .on(&mount.to_string(), 0, "", "")
            .on(
                &format!("btrfs subvolume list {}", dir.path().display()),
                0,
                list,
                "",
            );
        let found = list_subvolumes(&runner, NODE, dir.path()).unwrap();
        assert_eq!(found, ["@home", "a b"]);
    }
}
