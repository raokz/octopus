//! Reads what is on the disks. Never writes.

use octopus_core::disk::{
    Content, Disk, DiskId, DiskKind, FsKind, Health, Partition, Table, TableKind, gpt_bounds,
};
use octopus_core::size::MIB;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::runner::{Cmd, CommandRunner, RunError};

const BOOT_MOUNT: &str = "/run/archiso/bootmnt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub disks: Vec<Disk>,
    /// The stick this system booted from. It is left out of `disks`.
    pub hidden_boot_disk: Option<String>,
    pub unreadable: Vec<Unreadable>,
}

/// A disk that is there but whose table cannot be read. It is not offered:
/// showing it as empty would invite to erase it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub path: String,
    pub reason: String,
}

#[derive(Deserialize)]
struct Lsblk {
    blockdevices: Vec<Device>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Device {
    name: String,
    path: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    size: u64,
    model: Option<String>,
    serial: Option<String>,
    tran: Option<String>,
    #[serde(default)]
    rota: bool,
    #[serde(default)]
    rm: bool,
    #[serde(default)]
    ro: bool,
    #[serde(default)]
    log_sec: u64,
    fstype: Option<String>,
    label: Option<String>,
    #[serde(default)]
    mountpoints: Vec<Option<String>>,
    #[serde(default)]
    children: Vec<Device>,
}

#[derive(Deserialize)]
struct Sfdisk {
    partitiontable: SfdiskTable,
}

#[derive(Deserialize)]
struct SfdiskTable {
    label: String,
    id: Option<String>,
    firstlba: Option<u64>,
    lastlba: Option<u64>,
    #[serde(default)]
    partitions: Vec<SfdiskPartition>,
}

#[derive(Deserialize)]
struct SfdiskPartition {
    node: String,
    start: u64,
    size: u64,
    #[serde(rename = "type")]
    type_id: String,
    uuid: Option<String>,
    name: Option<String>,
    attrs: Option<String>,
}

pub(crate) fn lsblk() -> Cmd {
    Cmd::new(
        "lsblk",
        &[
            "--json",
            "--bytes",
            "--output",
            "NAME,PATH,TYPE,SIZE,MODEL,SERIAL,TRAN,ROTA,RM,RO,LOG-SEC,PTTYPE,FSTYPE,LABEL,PKNAME,MOUNTPOINTS",
        ],
    )
}

pub fn probe(runner: &dyn CommandRunner) -> Result<Probe, RunError> {
    let hidden_boot_disk = boot_disk(runner)?;
    let devices: Lsblk = json(runner, &lsblk())?;
    let shown = devices
        .blockdevices
        .iter()
        .filter(|d| d.kind == "disk" && d.size > 0 && !d.name.starts_with("zram"))
        .filter(|d| hidden_boot_disk.as_ref() != Some(&d.path));
    let mut disks = Vec::new();
    let mut unreadable = Vec::new();
    for device in shown {
        match read_disk(runner, device) {
            Ok(disk) => disks.push(disk),
            Err(RunError::NotFound(program)) => return Err(RunError::NotFound(program)),
            Err(error) => unreadable.push(Unreadable {
                path: device.path.clone(),
                reason: error.reason(),
            }),
        }
    }
    disks.sort_by_key(|d| {
        let kind = match d.kind {
            DiskKind::Nvme => 0,
            DiskKind::Ssd => 1,
            DiskKind::Hdd => 2,
        };
        (d.removable, kind, d.path.clone())
    });
    Ok(Probe {
        disks,
        hidden_boot_disk,
        unreadable,
    })
}

/// The physical disk behind the live system. Ventoy puts a mapped device in between.
fn boot_disk(runner: &dyn CommandRunner) -> Result<Option<String>, RunError> {
    let findmnt = Cmd::new(
        "findmnt",
        &["--noheadings", "--output", "SOURCE", BOOT_MOUNT],
    );
    let found = runner.run(&findmnt)?;
    let source = found.stdout.trim();
    if found.status != 0 || source.is_empty() {
        return Ok(None);
    }
    let inverse = Cmd::new(
        "lsblk",
        &["--json", "--inverse", "--output", "NAME,PATH,TYPE", source],
    );
    let tree: Lsblk = json(runner, &inverse)?;
    Ok(tree.blockdevices.iter().find_map(find_disk))
}

fn find_disk(device: &Device) -> Option<String> {
    if device.kind == "disk" {
        return Some(device.path.clone());
    }
    device.children.iter().find_map(find_disk)
}

fn read_disk(runner: &dyn CommandRunner, device: &Device) -> Result<Disk, RunError> {
    let text = |value: &Option<String>| value.as_deref().unwrap_or("").trim().to_string();
    let sector_size = if device.log_sec == 0 {
        512
    } else {
        device.log_sec
    };
    let usb = device.tran.as_deref() == Some("usb");
    Ok(Disk {
        id: DiskId {
            model: text(&device.model),
            serial: Some(text(&device.serial)).filter(|serial| !serial.is_empty()),
            size_bytes: device.size,
        },
        path: device.path.clone(),
        sector_size,
        kind: match device.tran.as_deref() {
            Some("nvme") => DiskKind::Nvme,
            _ if device.rota => DiskKind::Hdd,
            _ => DiskKind::Ssd,
        },
        removable: device.rm || usb,
        health: health(runner, &device.path),
        content: device.fstype.as_deref().map(|fs| Content {
            fs: fs_kind(fs),
            label: device.label.clone(),
        }),
        in_use: in_use(device),
        table: read_table(runner, device, sector_size)?,
    })
}

fn read_table(
    runner: &dyn CommandRunner,
    device: &Device,
    sector_size: u64,
) -> Result<Table, RunError> {
    let cmd = Cmd::new("sfdisk", &["--json", &device.path]);
    let table: Sfdisk = match json(runner, &cmd) {
        // Only this message means "empty". A disk that cannot be read is not empty.
        Err(RunError::Failed { stderr, .. })
            if stderr.contains("does not contain a recognized partition table") =>
        {
            let (first_lba, last_lba) = gpt_bounds(device.size, sector_size);
            return Ok(Table {
                kind: TableKind::Missing,
                label_id: None,
                first_lba,
                last_lba,
                partitions: Vec::new(),
            });
        }
        other => other?,
    };
    let table = table.partitiontable;
    let partitions = table
        .partitions
        .into_iter()
        .map(|p| {
            let number =
                partition_number(&device.path, &p.node).ok_or_else(|| RunError::Parse {
                    cmd: cmd.to_string(),
                    reason: format!("partition without a number: {}", p.node),
                })?;
            let contents = device.children.iter().find(|child| child.path == p.node);
            Ok(Partition {
                number,
                start: p.start,
                size: p.size,
                type_id: p.type_id,
                uuid: p.uuid,
                name: p.name,
                attrs: p.attrs,
                fs: contents.and_then(|c| c.fstype.as_deref()).map(fs_kind),
                label: contents.and_then(|c| c.label.clone()),
                lock: None,
                in_use: contents.and_then(in_use),
                read_only: contents.is_some_and(|c| c.ro),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Table {
        kind: if table.label == "gpt" {
            TableKind::Gpt
        } else {
            TableKind::Mbr
        },
        label_id: table.id,
        first_lba: table.firstlba.unwrap_or(MIB / sector_size),
        last_lba: table
            .lastlba
            .unwrap_or((device.size / sector_size).saturating_sub(1)),
        partitions,
    })
}

/// A mount, active swap, or an open device on top, such as LUKS, LVM or RAID.
fn in_use(device: &Device) -> Option<String> {
    let mounted = device.mountpoints.iter().flatten().next().cloned();
    let holder = device.children.iter().find(|child| child.kind != "part");
    mounted.or_else(|| holder.map(|child| child.name.clone()))
}

fn partition_number(disk: &str, node: &str) -> Option<u32> {
    let rest = node.strip_prefix(disk)?;
    rest.strip_prefix('p').unwrap_or(rest).parse().ok()
}

fn fs_kind(name: &str) -> FsKind {
    match name {
        "btrfs" => FsKind::Btrfs,
        "ext4" => FsKind::Ext4,
        "xfs" => FsKind::Xfs,
        "vfat" => FsKind::Vfat,
        "swap" => FsKind::Swap,
        "ntfs" => FsKind::Ntfs,
        "exfat" => FsKind::Exfat,
        other => FsKind::Other(other.into()),
    }
}

/// The exit status of `smartctl` is a bit mask, so only its JSON counts.
fn health(runner: &dyn CommandRunner, path: &str) -> Health {
    let cmd = Cmd::new("smartctl", &["--json", "--health", path]);
    let passed = runner.run(&cmd).ok().and_then(|output| {
        let json: serde_json::Value = serde_json::from_str(&output.stdout).ok()?;
        json["smart_status"]["passed"].as_bool()
    });
    match passed {
        Some(true) => Health::Good,
        Some(false) => Health::Failing,
        None => Health::Unknown,
    }
}

fn json<T: DeserializeOwned>(runner: &dyn CommandRunner, cmd: &Cmd) -> Result<T, RunError> {
    let output = runner.check(cmd)?;
    serde_json::from_str(&output.stdout).map_err(|e| RunError::Parse {
        cmd: cmd.to_string(),
        reason: e.to_string(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use octopus_core::fixtures::{home_hdd, windows_nvme};

    use super::*;
    use crate::runner::fake::FakeRunner;

    const LSBLK: &str = include_str!("../tests/data/lsblk.json");
    const NVME: &str = include_str!("../tests/data/sfdisk_nvme0n1.json");
    const SDA: &str = include_str!("../tests/data/sfdisk_sda.json");
    const SDB: &str = include_str!("../tests/data/sfdisk_sdb.json");
    const GOOD: &str = include_str!("../tests/data/smart_good.json");
    const NO_TABLE: &str = "sfdisk: /dev/sda: does not contain a recognized partition table\n";

    fn base() -> FakeRunner {
        FakeRunner::default()
            .on(&lsblk().to_string(), 0, LSBLK, "")
            .on("sfdisk --json /dev/nvme0n1", 0, NVME, "")
            .on("sfdisk --json /dev/sdb", 0, SDB, "")
            .on("smartctl --json --health /dev/nvme0n1", 0, GOOD, "")
            .on("smartctl --json --health /dev/sdb", 1, "{}", "")
    }
    fn this_pc() -> FakeRunner {
        base().on("sfdisk --json /dev/sda", 0, SDA, "").on(
            "smartctl --json --health /dev/sda",
            0,
            GOOD,
            "",
        )
    }
    const FINDMNT: &str = "findmnt --noheadings --output SOURCE /run/archiso/bootmnt";

    fn booted_from(source: &str, tree: &str) -> Probe {
        let inverse = format!("lsblk --json --inverse --output NAME,PATH,TYPE {source}");
        let runner = this_pc()
            .on(FINDMNT, 0, &format!("{source}\n"), "")
            .on(&inverse, 0, tree, "");
        probe(&runner).unwrap()
    }
    fn paths(probe: &Probe) -> Vec<&str> {
        probe.disks.iter().map(|d| d.path.as_str()).collect()
    }

    #[test]
    fn reads_this_pc() {
        let probe = booted_from(
            "/dev/mapper/ventoy",
            include_str!("../tests/data/boot_ventoy.json"),
        );
        let mut nvme = windows_nvme();
        for part in &mut nvme.table.partitions {
            part.lock = None; // found later, by looking inside
        }
        assert_eq!(probe.disks, vec![nvme, home_hdd()]);
    }
    #[test]
    fn hides_the_boot_stick() {
        for (source, tree) in [
            (
                "/dev/mapper/ventoy",
                include_str!("../tests/data/boot_ventoy.json"),
            ),
            ("/dev/sdb1", include_str!("../tests/data/boot_direct.json")),
        ] {
            let probe = booted_from(source, tree);
            assert_eq!(probe.hidden_boot_disk.as_deref(), Some("/dev/sdb"));
            assert_eq!(paths(&probe), ["/dev/nvme0n1", "/dev/sda"]);
        }
    }
    #[test]
    fn skips_loop_zram_optical_and_card_readers_without_media() {
        let probe = probe(&this_pc().on(FINDMNT, 1, "", "")).unwrap();
        assert_eq!(probe.hidden_boot_disk, None);
        assert_eq!(paths(&probe), ["/dev/nvme0n1", "/dev/sda", "/dev/sdb"]);
        let stick = &probe.disks[2];
        assert!(stick.removable);
        assert_eq!(stick.table.kind, TableKind::Mbr);
        assert_eq!(
            (stick.table.first_lba, stick.table.last_lba),
            (2048, 121_110_527)
        );
        assert_eq!(stick.table.partitions[0].fs, Some(FsKind::Exfat));
        assert_eq!(stick.health, Health::Unknown);
    }
    #[test]
    fn a_disk_without_table_is_missing_not_an_error() {
        let runner = base()
            .on("sfdisk --json /dev/sda", 1, "", NO_TABLE)
            .on("smartctl --json --health /dev/sda", 0, GOOD, "")
            .on(FINDMNT, 1, "", "");
        let table = &probe(&runner).unwrap().disks[1].table;
        assert_eq!(table.kind, TableKind::Missing);
        assert!(table.partitions.is_empty());
        assert_eq!((table.first_lba, table.last_lba), (34, 1_953_525_134));
    }
    #[test]
    fn smart_failure_is_reported() {
        let sda = "smartctl --json --health /dev/sda";
        let with = |runner: FakeRunner| {
            let runner = runner
                .on("sfdisk --json /dev/sda", 0, SDA, "")
                .on(FINDMNT, 1, "", "");
            probe(&runner).unwrap().disks[1].health.clone()
        };
        // smartctl sets bits in its exit status even when the answer is good to read
        assert_eq!(
            with(base().on(sda, 8, r#"{"smart_status":{"passed":false}}"#, "")),
            Health::Failing
        );
        assert_eq!(with(base().on(sda, 64, GOOD, "")), Health::Good);
        assert_eq!(with(base().missing(sda)), Health::Unknown);
    }

    #[test]
    fn sees_what_is_in_use_and_disks_without_partitions() {
        let tree = r#"{"blockdevices":[
            {"name":"sda","path":"/dev/sda","type":"disk","size":8589934592,"log-sec":512,
             "fstype":"ext4","label":"FOTOS","mountpoints":["/run/media/fotos"]},
            {"name":"sdb","path":"/dev/sdb","type":"disk","size":8589934592,"log-sec":512,
             "fstype":null,"mountpoints":[null],"children":[
              {"name":"sdb1","path":"/dev/sdb1","type":"part","size":1,"mountpoints":["[SWAP]"]},
              {"name":"sdb2","path":"/dev/sdb2","type":"part","size":1,"mountpoints":[null],
               "children":[{"name":"secreto","path":"/dev/mapper/secreto","type":"crypt","size":1}]},
              {"name":"sdb3","path":"/dev/sdb3","type":"part","size":1,"mountpoints":[null]}]}]}"#;
        let part = |n: u32| {
            format!(
                r#"{{"node":"/dev/sdb{n}","start":{},"size":2048,"type":"83"}}"#,
                n * 2048
            )
        };
        let table = format!(
            r#"{{"partitiontable":{{"label":"gpt","partitions":[{},{},{}]}}}}"#,
            part(1),
            part(2),
            part(3)
        );
        let runner = FakeRunner::default()
            .on(&lsblk().to_string(), 0, tree, "")
            .on(FINDMNT, 1, "", "")
            .on("sfdisk --json /dev/sda", 1, "", NO_TABLE)
            .on("sfdisk --json /dev/sdb", 0, &table, "")
            .on("smartctl --json --health /dev/sda", 0, GOOD, "")
            .on("smartctl --json --health /dev/sdb", 0, GOOD, "");
        let disks = probe(&runner).unwrap().disks;
        assert_eq!(
            disks[0].content,
            Some(Content {
                fs: FsKind::Ext4,
                label: Some("FOTOS".into())
            })
        );
        assert_eq!(disks[0].in_use.as_deref(), Some("/run/media/fotos"));
        assert_eq!((&disks[1].content, &disks[1].in_use), (&None, &None));
        let used: Vec<_> = disks[1]
            .table
            .partitions
            .iter()
            .map(|p| p.in_use.as_deref())
            .collect();
        assert_eq!(used, [Some("[SWAP]"), Some("secreto"), None]);
    }

    #[test]
    fn one_unreadable_disk_does_not_hide_the_others() {
        let runner = base()
            .on(
                "sfdisk --json /dev/sda",
                1,
                "",
                "sfdisk: cannot open /dev/sda: Input/output error",
            )
            .on("smartctl --json --health /dev/sda", 0, GOOD, "")
            .on(FINDMNT, 1, "", "");
        let probe = probe(&runner).unwrap();
        // never shown as an empty disk either
        assert_eq!(paths(&probe), ["/dev/nvme0n1", "/dev/sdb"]);
        assert_eq!(probe.unreadable.len(), 1);
        assert_eq!(probe.unreadable[0].path, "/dev/sda");
        assert!(probe.unreadable[0].reason.contains("Input/output error"));
    }
    #[test]
    fn a_read_only_partition_is_noticed() {
        let tree = LSBLK.replacen(
            r#""path": "/dev/nvme0n1p3""#,
            r#""ro": true, "path": "/dev/nvme0n1p3""#,
            1,
        );
        assert_ne!(tree, LSBLK);
        let line = lsblk().to_string();
        let runner = this_pc()
            .only_drop(&line)
            .on(&line, 0, &tree, "")
            .on(FINDMNT, 1, "", "");
        let disks = probe(&runner).unwrap().disks;
        let read_only: Vec<_> = disks[0]
            .table
            .partitions
            .iter()
            .map(|p| p.read_only)
            .collect();
        assert_eq!(read_only, [false, false, true, false]);
        assert!(line.contains(",RO,"));
    }
}
