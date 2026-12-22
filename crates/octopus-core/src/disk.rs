//! What is on the disks.

use serde::{Deserialize, Serialize};

pub const TYPE_ESP: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
pub const TYPE_LINUX: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
pub const TYPE_SWAP: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";

/// Other types that already mean "Linux": /, for x86-64, and /home.
pub const TYPES_LINUX_FOLDER: [&str; 2] = [
    "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709",
    "933AC7E1-2EB4-4F13-B844-0E14E2AEF915",
];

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
    /// Where it is mounted, "[SWAP]", or the device that sits on top of it.
    pub in_use: Option<String>,
    #[serde(default)]
    pub read_only: bool,
}

/// A filesystem, or something else, that fills a disk without partitions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    pub fs: FsKind,
    pub label: Option<String>,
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
    pub content: Option<Content>,
    /// The disk itself, not one of its partitions. Same as in `Partition`.
    pub in_use: Option<String>,
    pub table: Table,
}

/// First and last usable sectors of a GPT with the standard 128 entries.
pub fn gpt_bounds(size_bytes: u64, sector_size: u64) -> (u64, u64) {
    let table = 1 + (128 * 128_u64).div_ceil(sector_size);
    let sectors = size_bytes / sector_size;
    (1 + table, sectors.saturating_sub(1 + table))
}
