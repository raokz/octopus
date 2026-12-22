//! What is on the disks.

use serde::{Deserialize, Serialize};

pub const TYPE_ESP: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
pub const TYPE_LINUX: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
pub const TYPE_SWAP: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FsKind {
    Btrfs,
    Ext4,
    Xfs,
    Vfat,
    Swap,
    Ntfs,
    Exfat,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiskKind {
    Nvme,
    Ssd,
    Hdd,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Health {
    Good,
    Failing,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TableKind {
    Gpt,
    Mbr,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockReason {
    WindowsBoot,
    WindowsReserved,
    WindowsSystem,
    WindowsRecovery,
    /// It could hold Windows but its contents could not be read.
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskId {
    pub model: String,
    pub serial: Option<String>,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    pub number: u32,
    /// In sectors, like `size`.
    pub start: u64,
    pub size: u64,
    pub type_id: String,
    pub uuid: Option<String>,
    pub name: Option<String>,
    pub attrs: Option<String>,
    pub fs: Option<FsKind>,
    pub label: Option<String>,
    pub lock: Option<LockReason>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub kind: TableKind,
    pub label_id: Option<String>,
    /// First and last usable sectors, both included.
    pub first_lba: u64,
    pub last_lba: u64,
    pub partitions: Vec<Partition>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    pub id: DiskId,
    pub path: String,
    pub sector_size: u64,
    pub kind: DiskKind,
    pub removable: bool,
    pub health: Health,
    pub table: Table,
}

/// First and last usable sectors of a GPT with the standard 128 entries.
pub fn gpt_bounds(size_bytes: u64, sector_size: u64) -> (u64, u64) {
    let table = 1 + (128 * 128_u64).div_ceil(sector_size);
    let sectors = size_bytes / sector_size;
    (1 + table, sectors.saturating_sub(1 + table))
}
