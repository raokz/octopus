//! Example disks for tests and for `--demo`. Serial numbers are made up.

use crate::disk::*;
use crate::draft::{Draft, NewPart};
use crate::plan::{CpuLevel, InstallPlan, SystemChoices, UserChoices, cache_on_root, windows_boot};
use crate::size::{GIB, SizeSpec};

const SECTORS: u64 = 1_953_525_168;
const TYPE_RESERVED: &str = "E3C9E316-0B5C-4DB8-817D-F92DF00215AE";
const TYPE_RECOVERY: &str = "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC";
const TYPE_BASIC_DATA: &str = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";

fn partition(number: u32, start: u64, size: u64, type_id: &str) -> Partition {
    Partition {
        number,
        start,
        size,
        type_id: type_id.into(),
        uuid: Some(format!("00000000-0000-4000-8000-{number:012}")),
        name: None,
        attrs: None,
        fs: None,
        label: None,
        lock: None,
        in_use: None,
        read_only: false,
    }
}

fn gpt(label_id: &str, partitions: Vec<Partition>) -> Table {
    Table {
        kind: TableKind::Gpt,
        label_id: Some(label_id.into()),
        first_lba: 34,
        last_lba: SECTORS - 34,
        partitions,
    }
}

/// An NVMe disk with the four partitions Windows creates and free space after them.
pub fn windows_nvme() -> Disk {
    let mut boot = partition(1, 2048, 409_600, TYPE_ESP);
    boot.name = Some("EFI system partition".into());
    boot.fs = Some(FsKind::Vfat);
    boot.lock = Some(LockReason::WindowsBoot);
    let mut reserved = partition(2, 411_648, 32_768, TYPE_RESERVED);
    reserved.name = Some("Microsoft reserved partition".into());
    reserved.lock = Some(LockReason::WindowsReserved);
    let mut system = partition(3, 444_416, 509_607_936, TYPE_BASIC_DATA);
    system.name = Some("Basic data partition".into());
    system.fs = Some(FsKind::Ntfs);
    system.lock = Some(LockReason::WindowsSystem);
    let mut recovery = partition(4, 510_052_352, 1_843_200, TYPE_RECOVERY);
    recovery.attrs = Some("RequiredPartition GUID:63".into());
    recovery.fs = Some(FsKind::Ntfs);
    recovery.lock = Some(LockReason::WindowsRecovery);
    Disk {
        id: DiskId {
            model: "Corsair MP600".into(),
            serial: Some("TEST0001".into()),
            size_bytes: SECTORS * 512,
        },
        path: "/dev/nvme0n1".into(),
        sector_size: 512,
        kind: DiskKind::Nvme,
        removable: false,
        health: Health::Good,
        content: None,
        in_use: None,
        table: gpt(
            "11111111-1111-4111-8111-111111111111",
            vec![boot, reserved, system, recovery],
        ),
    }
}

/// A mechanical disk filled by one ext4 partition.
pub fn home_hdd() -> Disk {
    let mut home = partition(1, 2048, 1_953_521_664, TYPE_LINUX);
    home.fs = Some(FsKind::Ext4);
    Disk {
        id: DiskId {
            model: "ST1000LM014".into(),
            serial: Some("TEST0002".into()),
            size_bytes: SECTORS * 512,
        },
        path: "/dev/sda".into(),
        sector_size: 512,
        kind: DiskKind::Hdd,
        removable: false,
        health: Health::Good,
        content: None,
        in_use: None,
        table: gpt("22222222-2222-4222-8222-222222222222", vec![home]),
    }
}

/// 100 GiB with 4096-byte sectors and an empty GPT.
pub fn empty_4k_disk() -> Disk {
    let mut disk = home_hdd();
    disk.id.size_bytes = 100 << 30;
    disk.sector_size = 4096;
    disk.table.first_lba = 6;
    disk.table.last_lba = 26_214_394;
    disk.table.partitions.clear();
    disk
}

/// An MBR disk with one ext4 partition and free space after it.
pub fn mbr_disk() -> Disk {
    let mut disk = home_hdd();
    disk.table.kind = TableKind::Mbr;
    disk.table.label_id = Some("0x12345678".into());
    disk.table.first_lba = 2048;
    disk.table.last_lba = SECTORS - 1;
    let part = &mut disk.table.partitions[0];
    part.size = 209_715_200;
    part.type_id = "83".into();
    part.uuid = Some("12345678-01".into());
    disk
}

pub fn new_part(size: SizeSpec, fs: FsKind, mount: Option<&str>) -> NewPart {
    NewPart {
        size,
        fs,
        mount: mount.map(Into::into),
        label: None,
    }
}

/// The layout this installer was made for: /boot and / after Windows, and the
/// existing partition of the mechanical disk kept as /home.
pub fn ready() -> Draft {
    let mut draft = Draft::from_disks(vec![windows_nvme(), home_hdd()]);
    let nvme = &mut draft.disks[0];
    for (size, fs, mount) in [
        (SizeSpec::Bytes(4 * GIB), FsKind::Vfat, "/boot"),
        (SizeSpec::Rest, FsKind::Btrfs, "/"),
    ] {
        let gap = nvme.free_spaces()[0].clone();
        nvme.create(&gap, new_part(size, fs, Some(mount))).unwrap();
    }
    draft.disks[1].set_mount(1, Some("/home".into())).unwrap();
    draft
}

/// `ready()` with everything else chosen.
pub fn plan() -> InstallPlan {
    plan_for(ready())
}

pub fn plan_for(draft: Draft) -> InstallPlan {
    InstallPlan {
        cpu: CpuLevel::Znver4,
        system: SystemChoices::default(),
        user: UserChoices {
            name: "ana".into(),
            autologin: false,
            reuse: None,
            fresh_id: 1000,
            cache_on_root: cache_on_root(&draft),
        },
        compositor: "mango".into(),
        shell: None,
        windows_boot: windows_boot(&draft),
        draft,
    }
}
