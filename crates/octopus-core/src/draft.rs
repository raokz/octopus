//! What should be on the disks: the edits, before anything is written.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::disk::{
    Disk, FsKind, Partition, TYPE_ESP, TYPE_LINUX, TYPE_SWAP, TYPES_LINUX_FOLDER, TableKind,
    gpt_bounds,
};
use crate::size::{MIB, SizeSpec};

/// What has to be typed to unlock a Windows partition.
pub const UNLOCK_PHRASE: &str = "WINDOWS";
const MAX_PARTITIONS: u32 = 128;
const FORBIDDEN_MOUNTS: [&str; 12] = [
    "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64", "/dev", "/proc", "/sys", "/run", "/root",
    "/tmp",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Keep,
    Format,
    Create,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartDraft {
    /// As it is on the disk, or as it will be if `action` is `Create`. With
    /// `Format` only the type can differ from the disk.
    pub part: Partition,
    pub action: Action,
    /// Filesystem and label once applied.
    pub fs: Option<FsKind>,
    pub mount: Option<String>,
    pub label: Option<String>,
    /// Which part of a kept BTRFS gets mounted; its root if None.
    #[serde(default)]
    pub subvol: Option<String>,
}

/// In sectors, aligned to 1 MiB.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeSpace {
    pub start: u64,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPart {
    pub size: SizeSpec,
    pub fs: FsKind,
    pub mount: Option<String>,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskDraft {
    /// The disk as it was read. Edits never change it.
    pub disk: Disk,
    pub new_table: bool,
    pub parts: Vec<PartDraft>,
    pub deleted: Vec<Partition>,
    pub unlocked: BTreeSet<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub disks: Vec<DiskDraft>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum EditError {
    #[error("the partition is locked")]
    Locked,
    #[error("no such partition")]
    NoSuchPartition,
    #[error("it does not fit")]
    DoesNotFit,
    #[error("too small for its filesystem")]
    TooSmall,
    #[error("the disk needs a new GPT table")]
    NeedsGpt,
    #[error("this filesystem cannot be created")]
    NotFormattable,
    #[error("invalid mount point")]
    BadMount,
    #[error("invalid label for this filesystem")]
    BadLabel,
    #[error("the subvolume cannot be used")]
    BadSubvolume,
    #[error("wrong phrase")]
    WrongPhrase,
}

impl Draft {
    pub fn from_disks(disks: Vec<Disk>) -> Self {
        let disks = disks
            .into_iter()
            .map(|disk| DiskDraft {
                new_table: false,
                parts: disk.table.partitions.iter().map(PartDraft::kept).collect(),
                deleted: Vec::new(),
                unlocked: BTreeSet::new(),
                disk,
            })
            .collect();
        Self { disks }
    }
}

impl PartDraft {
    fn kept(part: &Partition) -> Self {
        Self {
            part: part.clone(),
            action: Action::Keep,
            fs: part.fs.clone(),
            mount: None,
            label: part.label.clone(),
            subvol: None,
        }
    }
}

impl DiskDraft {
    pub fn free_spaces(&self) -> Vec<FreeSpace> {
        let align = self.sectors_per_mib();
        let (first, last) = if self.new_table {
            gpt_bounds(self.disk.id.size_bytes, self.disk.sector_size)
        } else {
            (self.disk.table.first_lba, self.disk.table.last_lba)
        };
        let end = last + 1;
        let mut used: Vec<(u64, u64)> = self
            .parts
            .iter()
            .map(|p| (p.part.start, p.part.start + p.part.size))
            .collect();
        used.sort_unstable();
        used.push((end, end));

        let mut spaces = Vec::new();
        let mut cursor = first;
        for (start, stop) in used {
            // Never offer the first MiB: some boot loaders live there.
            let from = cursor.next_multiple_of(align).max(align);
            let to = start.min(end) / align * align;
            if to > from {
                spaces.push(FreeSpace {
                    start: from,
                    size: to - from,
                });
            }
            cursor = cursor.max(stop);
        }
        spaces
    }

    /// Creates a partition at the beginning of a free space and returns its number.
    pub fn create(&mut self, at: &FreeSpace, new: NewPart) -> Result<u32, EditError> {
        self.require_gpt()?;
        if !self.free_spaces().contains(at) {
            return Err(EditError::DoesNotFit);
        }
        let number = (1..=MAX_PARTITIONS)
            .find(|n| self.parts.iter().all(|p| p.part.number != *n))
            .ok_or(EditError::DoesNotFit)?;
        let created = self.build_new(number, at, new)?;
        self.parts.push(created);
        Ok(number)
    }

    /// Changes a partition that does not exist yet. It keeps its start and can
    /// grow into the free space that follows it.
    pub fn edit_new(&mut self, number: u32, new: NewPart) -> Result<(), EditError> {
        let index = self.editable(number)?;
        if self.parts[index].action != Action::Create {
            return Err(EditError::NoSuchPartition);
        }
        let start = self.parts[index].part.start;
        let mut without = self.clone();
        without.parts.remove(index);
        let room = without
            .free_spaces()
            .into_iter()
            .find(|s| s.start <= start && start < s.start + s.size)
            .map(|s| FreeSpace {
                start,
                size: s.start + s.size - start,
            })
            .ok_or(EditError::DoesNotFit)?;
        self.parts[index] = self.build_new(number, &room, new)?;
        Ok(())
    }

    pub fn delete(&mut self, number: u32) -> Result<(), EditError> {
        let index = self.editable(number)?;
        if self.parts[index].action != Action::Create {
            self.require_gpt()?;
            self.deleted.push(self.parts[index].part.clone());
        }
        self.parts.remove(index);
        Ok(())
    }

    pub fn format(
        &mut self,
        number: u32,
        fs: FsKind,
        label: Option<String>,
    ) -> Result<(), EditError> {
        let index = self.editable(number)?;
        self.require_gpt()?;
        let bytes = self.parts[index].part.size * self.disk.sector_size;
        check_filesystem(&fs, bytes, label.as_deref())?;
        let part = &mut self.parts[index];
        if part.action == Action::Keep {
            part.action = Action::Format;
        }
        if fs == FsKind::Swap {
            part.mount = None;
        }
        part.fs = Some(fs);
        part.label = label;
        part.subvol = None;
        self.update_type(index);
        Ok(())
    }

    /// Goes back to leaving an existing partition as it is.
    pub fn keep(&mut self, number: u32) -> Result<(), EditError> {
        let index = self.index(number)?;
        let original = self
            .disk
            .table
            .partitions
            .iter()
            .find(|p| p.number == number);
        let part = &mut self.parts[index];
        let original = original
            .filter(|_| part.action != Action::Create)
            .ok_or(EditError::NoSuchPartition)?;
        let mount = part.mount.take();
        *part = PartDraft::kept(original);
        part.mount = mount.filter(|_| can_mount(part.fs.as_ref()));
        Ok(())
    }

    pub fn set_mount(&mut self, number: u32, mount: Option<String>) -> Result<(), EditError> {
        let index = self.index(number)?;
        let part = &mut self.parts[index];
        check_mount(part.fs.as_ref(), mount.as_deref())?;
        part.mount = mount;
        self.update_type(index);
        Ok(())
    }

    pub fn set_subvol(&mut self, number: u32, subvol: Option<String>) -> Result<(), EditError> {
        let index = self.index(number)?;
        let part = &mut self.parts[index];
        // it ends up in `fstab`, where these mean something else
        let clean = |name: &str| {
            let bad =
                |c: char| c.is_whitespace() || c.is_control() || matches!(c, ',' | '\\' | '#');
            !name.is_empty() && !name.starts_with('/') && !name.contains(bad)
        };
        let usable = part.action == Action::Keep && part.fs == Some(FsKind::Btrfs);
        if subvol
            .as_deref()
            .is_some_and(|name| !usable || !clean(name))
        {
            return Err(EditError::BadSubvolume);
        }
        part.subvol = subvol;
        Ok(())
    }

    /// Windows goes by the type, not by the contents: a Linux filesystem with
    /// a Microsoft type looks to it like a disk to be formatted.
    fn update_type(&mut self, index: usize) {
        let part = &mut self.parts[index];
        if part.action == Action::Keep {
            return;
        }
        let wanted = type_for(part.fs.as_ref(), part.mount.as_deref());
        let now = &part.part.type_id;
        let fits = |types: &[&str]| types.iter().any(|t| now.eq_ignore_ascii_case(t));
        let already = fits(&[wanted])
            || part.action == Action::Format
                && wanted == TYPE_LINUX
                && (part.fs == Some(FsKind::Vfat) || fits(&TYPES_LINUX_FOLDER));
        if !already {
            part.part.type_id = wanted.into();
        }
    }

    /// Drops every partition and starts an empty GPT.
    pub fn replace_table(&mut self) -> Result<(), EditError> {
        if self.parts.iter().any(|p| self.is_locked(p.part.number)) {
            return Err(EditError::Locked);
        }
        for part in self.parts.drain(..) {
            if part.action != Action::Create {
                self.deleted.push(part.part);
            }
        }
        self.new_table = true;
        Ok(())
    }

    pub fn unlock(&mut self, number: u32, phrase: &str) -> Result<(), EditError> {
        self.index(number)?;
        if phrase != UNLOCK_PHRASE {
            return Err(EditError::WrongPhrase);
        }
        self.unlocked.insert(number);
        Ok(())
    }

    pub fn is_locked(&self, number: u32) -> bool {
        self.parts.iter().any(|p| {
            p.part.number == number
                && p.action != Action::Create
                && p.part.lock.is_some()
                && !self.unlocked.contains(&number)
        })
    }

    fn sectors_per_mib(&self) -> u64 {
        MIB / self.disk.sector_size
    }

    fn index(&self, number: u32) -> Result<usize, EditError> {
        self.parts
            .iter()
            .position(|p| p.part.number == number)
            .ok_or(EditError::NoSuchPartition)
    }

    fn editable(&self, number: u32) -> Result<usize, EditError> {
        let index = self.index(number)?;
        if self.is_locked(number) {
            return Err(EditError::Locked);
        }
        Ok(index)
    }

    fn require_gpt(&self) -> Result<(), EditError> {
        if self.new_table || self.disk.table.kind == TableKind::Gpt {
            Ok(())
        } else {
            Err(EditError::NeedsGpt)
        }
    }

    fn build_new(&self, number: u32, at: &FreeSpace, new: NewPart) -> Result<PartDraft, EditError> {
        let align = self.sectors_per_mib();
        let size = match new.size {
            SizeSpec::Rest => at.size,
            SizeSpec::Percent(percent) => {
                (u128::from(at.size) * u128::from(percent) / 100) as u64 / align * align
            }
            SizeSpec::Bytes(bytes) => bytes / MIB * align,
        };
        if size > at.size {
            return Err(EditError::DoesNotFit);
        }
        check_filesystem(&new.fs, size * self.disk.sector_size, new.label.as_deref())?;
        check_mount(Some(&new.fs), new.mount.as_deref())?;
        Ok(PartDraft {
            part: Partition {
                number,
                start: at.start,
                size,
                type_id: type_for(Some(&new.fs), new.mount.as_deref()).into(),
                uuid: None,
                name: None,
                attrs: None,
                fs: None,
                label: None,
                lock: None,
                in_use: None,
                read_only: false,
            },
            action: Action::Create,
            fs: Some(new.fs),
            mount: new.mount,
            label: new.label,
            subvol: None,
        })
    }
}

fn type_for(fs: Option<&FsKind>, mount: Option<&str>) -> &'static str {
    match (fs, mount) {
        (Some(FsKind::Swap), _) => TYPE_SWAP,
        (_, Some("/boot")) => TYPE_ESP,
        _ => TYPE_LINUX,
    }
}

/// Everything `mkfs` would reject, checked before any table is written.
fn check_filesystem(fs: &FsKind, bytes: u64, label: Option<&str>) -> Result<(), EditError> {
    let (min_mib, max_label) = match fs {
        FsKind::Btrfs => (128, 255),
        FsKind::Ext4 => (8, 16),
        FsKind::Xfs => (300, 12),
        FsKind::Vfat => (64, 11),
        FsKind::Swap => (1, 15),
        FsKind::Ntfs | FsKind::Exfat | FsKind::Other(_) => return Err(EditError::NotFormattable),
    };
    if bytes < min_mib * MIB {
        return Err(EditError::TooSmall);
    }
    let valid = |label: &str| {
        !label.is_empty()
            && label.len() <= max_label
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.'))
            && (*fs != FsKind::Vfat || !label.contains('.'))
    };
    match label {
        Some(label) if !valid(label) => Err(EditError::BadLabel),
        _ => Ok(()),
    }
}

fn can_mount(fs: Option<&FsKind>) -> bool {
    !matches!(fs, None | Some(FsKind::Swap | FsKind::Other(_)))
}

fn check_mount(fs: Option<&FsKind>, mount: Option<&str>) -> Result<(), EditError> {
    match mount {
        None => Ok(()),
        Some(path) if can_mount(fs) && is_valid_mount(path) => Ok(()),
        Some(_) => Err(EditError::BadMount),
    }
}

fn is_valid_mount(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    let Some(relative) = path.strip_prefix('/') else {
        return false;
    };
    let clean = relative.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    });
    let forbidden = FORBIDDEN_MOUNTS.iter().any(|bad| {
        path.strip_prefix(bad)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    });
    clean && !forbidden
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::*;
    use crate::size::parse_size;

    fn draft(disk: Disk) -> DiskDraft {
        Draft::from_disks(vec![disk]).disks.remove(0)
    }
    fn new(size: &str, fs: FsKind, mount: &str) -> NewPart {
        NewPart {
            size: parse_size(size).unwrap(),
            fs,
            mount: Some(mount.into()),
            label: None,
        }
    }
    fn part(d: &DiskDraft, number: u32) -> &PartDraft {
        d.parts.iter().find(|p| p.part.number == number).unwrap()
    }

    #[test]
    fn finds_free_space_after_windows() {
        let d = draft(windows_nvme());
        assert_eq!(
            d.free_spaces(),
            vec![FreeSpace {
                start: 511_895_552,
                size: 1_441_628_160
            }]
        );
    }
    #[test]
    fn creates_boot_and_root() {
        let mut d = draft(windows_nvme());
        let gap = d.free_spaces()[0].clone();
        assert_eq!(d.create(&gap, new("4G", FsKind::Vfat, "/boot")), Ok(5));
        let gap = d.free_spaces()[0].clone();
        assert_eq!(gap.start, 520_284_160);
        assert_eq!(d.create(&gap, new("resto", FsKind::Btrfs, "/")), Ok(6));
        assert_eq!(part(&d, 6).part.size, 1_433_239_552);
        assert_eq!(part(&d, 5).part.type_id, TYPE_ESP);
        assert!(d.free_spaces().is_empty());
    }
    #[test]
    fn percent_is_of_the_chosen_gap() {
        let mut d = draft(windows_nvme());
        let gap = d.free_spaces()[0].clone();
        d.create(&gap, new("50%", FsKind::Ext4, "/")).unwrap();
        assert_eq!(part(&d, 5).part.size, 720_814_080);
    }
    #[test]
    fn works_with_4k_sectors() {
        let mut d = draft(empty_4k_disk());
        let gap = d.free_spaces()[0].clone();
        assert_eq!(gap.start, 256);
        d.create(&gap, new("4G", FsKind::Vfat, "/boot")).unwrap();
        assert_eq!(part(&d, 1).part.size, 1_048_576);
    }
    #[test]
    fn locked_partitions_resist() {
        let mut d = draft(windows_nvme());
        assert_eq!(d.delete(3), Err(EditError::Locked));
        assert_eq!(d.format(3, FsKind::Ext4, None), Err(EditError::Locked));
        assert_eq!(d.replace_table(), Err(EditError::Locked));
        assert_eq!(d.unlock(3, "windows"), Err(EditError::WrongPhrase));
        d.unlock(3, "WINDOWS").unwrap();
        assert_eq!(d.delete(3), Ok(()));
        assert_eq!(d.replace_table(), Err(EditError::Locked)); // 1, 2 and 4 are still locked
    }
    #[test]
    fn a_new_table_empties_the_disk_and_remembers_what_was_there() {
        let mut d = draft(mbr_disk());
        d.replace_table().unwrap();
        assert!(d.new_table && d.parts.is_empty());
        assert_eq!(d.deleted, d.disk.table.partitions);
        // the whole disk, inside what a GPT leaves usable
        assert_eq!(
            d.free_spaces(),
            vec![FreeSpace {
                start: 2048,
                size: 1_953_521_664
            }]
        );
        d.create(
            &d.free_spaces()[0].clone(),
            new("10G", FsKind::Ext4, "/mnt/x"),
        )
        .unwrap();
    }
    #[test]
    fn existing_partitions_start_as_keep() {
        assert!(
            draft(windows_nvme())
                .parts
                .iter()
                .all(|p| p.action == Action::Keep && p.mount.is_none())
        );
    }
    #[test]
    fn keeping_again_undoes_a_format() {
        let mut d = draft(home_hdd());
        let before = d.clone();
        d.format(1, FsKind::Btrfs, Some("datos".into())).unwrap();
        assert_eq!(part(&d, 1).fs, Some(FsKind::Btrfs));
        d.keep(1).unwrap();
        assert_eq!(d, before);
    }
    #[test]
    fn deleting_a_new_partition_leaves_no_trace() {
        let mut d = draft(windows_nvme());
        let before = d.clone();
        let gap = d.free_spaces()[0].clone();
        let n = d.create(&gap, new("4G", FsKind::Vfat, "/boot")).unwrap();
        d.delete(n).unwrap();
        assert_eq!(d, before);
    }
    #[test]
    fn a_new_partition_can_be_edited_in_place() {
        let mut d = draft(windows_nvme());
        let gap = d.free_spaces()[0].clone();
        let n = d.create(&gap, new("4G", FsKind::Ext4, "/")).unwrap();
        d.edit_new(n, new("40G", FsKind::Btrfs, "/")).unwrap();
        assert_eq!(
            (part(&d, n).part.start, part(&d, n).part.size),
            (511_895_552, 83_886_080)
        );
        assert_eq!(
            d.edit_new(n, new("900G", FsKind::Btrfs, "/")),
            Err(EditError::DoesNotFit)
        );
        assert_eq!(part(&d, n).part.size, 83_886_080); // a failed edit changes nothing
        assert_eq!(
            d.edit_new(1, new("1G", FsKind::Vfat, "/boot")),
            Err(EditError::Locked)
        );
    }
    #[test]
    fn system_paths_are_rejected_as_mounts() {
        let mut d = draft(home_hdd());
        for bad in [
            "/etc",
            "/usr/share",
            "/dev",
            "/proc",
            "/sys",
            "/run",
            "home",
            "/a/../b",
            "/mnt/x y",
            "/home/",
            "//",
            "/a/./b",
        ] {
            assert_eq!(
                d.set_mount(1, Some(bad.into())),
                Err(EditError::BadMount),
                "{bad}"
            );
        }
        assert_eq!(d.set_mount(1, Some("/mnt/datos".into())), Ok(()));
    }
    #[test]
    fn swap_is_never_mounted() {
        let mut d = draft(home_hdd());
        d.set_mount(1, Some("/home".into())).unwrap();
        d.format(1, FsKind::Swap, None).unwrap();
        assert_eq!(part(&d, 1).mount, None);
        assert_eq!(
            d.set_mount(1, Some("/home".into())),
            Err(EditError::BadMount)
        );
    }
    #[test]
    fn mkfs_would_reject_these() {
        let mut d = draft(windows_nvme());
        let gap = d.free_spaces()[0].clone();
        assert_eq!(
            d.create(&gap, new("100M", FsKind::Btrfs, "/")),
            Err(EditError::TooSmall)
        );
        assert_eq!(
            d.create(&gap, new("4G", FsKind::Ntfs, "/mnt/x")),
            Err(EditError::NotFormattable)
        );
        let mut labeled = new("4G", FsKind::Vfat, "/boot");
        labeled.label = Some("DOCE LETRAS!".into()); // FAT allows 11
        assert_eq!(d.create(&gap, labeled), Err(EditError::BadLabel));
    }
    #[test]
    fn mbr_disks_need_a_new_table_to_create() {
        let mut d = draft(mbr_disk());
        let gap = d.free_spaces()[0].clone();
        assert_eq!(
            d.create(&gap, new("10G", FsKind::Ext4, "/mnt/x")),
            Err(EditError::NeedsGpt)
        );
        assert_eq!(d.delete(1), Err(EditError::NeedsGpt)); // would rewrite the MBR table
    }

    #[test]
    fn formatting_gives_the_partition_a_matching_type() {
        // Windows treats its own type as its own disk, whatever is inside
        let mut d = draft(windows_nvme());
        let before = d.clone();
        d.unlock(3, UNLOCK_PHRASE).unwrap();
        d.format(3, FsKind::Btrfs, None).unwrap();
        assert_eq!(part(&d, 3).part.type_id, TYPE_LINUX);
        d.format(3, FsKind::Vfat, None).unwrap();
        d.set_mount(3, Some("/boot".into())).unwrap();
        assert_eq!(part(&d, 3).part.type_id, TYPE_ESP);
        d.format(3, FsKind::Swap, None).unwrap();
        assert_eq!(part(&d, 3).part.type_id, TYPE_SWAP);
        d.keep(3).unwrap();
        assert_eq!(d.parts, before.parts);
    }
    #[test]
    fn a_linux_type_is_left_as_it_is() {
        const HOME: &str = "933AC7E1-2EB4-4F13-B844-0E14E2AEF915";
        let mut disk = home_hdd();
        disk.table.partitions[0].type_id = HOME.into();
        let mut d = draft(disk);
        d.format(1, FsKind::Btrfs, None).unwrap();
        assert_eq!(part(&d, 1).part.type_id, HOME);
    }
    #[test]
    fn mbr_partitions_are_not_formatted() {
        let mut d = draft(mbr_disk());
        assert_eq!(d.format(1, FsKind::Ext4, None), Err(EditError::NeedsGpt));
        d.set_mount(1, Some("/home".into())).unwrap();
    }

    #[test]
    fn a_subvolume_needs_a_kept_btrfs_and_a_clean_name() {
        let mut disk = Draft::from_disks(vec![home_hdd()]).disks.remove(0);
        let home = || Some("@home".to_string());
        assert_eq!(disk.set_subvol(1, home()), Err(EditError::BadSubvolume));
        disk.parts[0].fs = Some(FsKind::Btrfs);
        for bad in ["", "/@", "a b", "a,b", "a\\b", "a\nb"] {
            let bad = Some(bad.to_string());
            assert_eq!(disk.set_subvol(1, bad), Err(EditError::BadSubvolume));
        }
        disk.set_subvol(1, home()).unwrap();
        assert_eq!(disk.parts[0].subvol, home());
        disk.format(1, FsKind::Btrfs, None).unwrap();
        assert_eq!(disk.parts[0].subvol, None);
    }
}
