//! Runs the list of operations and checks the result.
//!
//! In this stage it only accepts virtual disks inside a virtual machine.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use octopus_core::disk::{Disk, FsKind, Partition, TableKind};
use octopus_core::ops::{Operation, partition_node};
use thiserror::Error;

use crate::probe::probe;
use crate::runner::{Cmd, CommandRunner, RunError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Checking,
    BackedUp { path: String, file: PathBuf },
    WritingTable { path: String },
    Verifying,
    Formatting { node: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// Disk and the file with its previous table.
    pub backups: Vec<(String, PathBuf)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ApplyError {
    #[error("only virtual disks inside a virtual machine are accepted")]
    NotVirtual,
    #[error("{path} is not as it was shown")]
    DisksChanged { path: String },
    /// Nothing was written yet.
    #[error("{path}: {reason}")]
    Rejected { path: String, reason: String },
    #[error("writing the table of {path}: {reason}")]
    Table {
        path: String,
        reason: String,
        /// Disks whose table was already replaced.
        written: Vec<String>,
    },
    #[error("formatting {node}: {reason}")]
    Format { node: String, reason: String },
    #[error("partition {number} of {path} is not as it was")]
    KeptPartitionChanged { path: String, number: u32 },
}

impl ApplyError {
    /// Putting the old table back only helps while nothing was formatted.
    pub fn can_restore(&self) -> bool {
        matches!(self, Self::Table { .. } | Self::KeptPartitionChanged { .. })
    }
}

struct TableWrite<'a> {
    path: &'a str,
    script: &'a str,
    new_table: bool,
    partitions: &'a [Partition],
}

impl TableWrite<'_> {
    fn command(&self, mode: &str) -> Cmd {
        sfdisk(mode, self.new_table, self.path).stdin(self.script)
    }
}

/// `sfdisk` gets the whole table, so to it every partition is new: wiping
/// partitions here would erase the ones that are kept.
fn sfdisk(mode: &str, new_table: bool, path: &str) -> Cmd {
    let wipe = if new_table { "always" } else { "never" };
    let args = [mode, "--wipe", wipe, "--wipe-partitions", "never", path];
    Cmd::new("sfdisk", &args)
}

pub fn apply(
    runner: &dyn CommandRunner,
    expected: &[Disk],
    ops: &[Operation],
    backup_dir: &Path,
    progress: &mut dyn FnMut(Progress),
) -> Result<Applied, ApplyError> {
    progress(Progress::Checking);
    if !is_virtual_machine(runner) || !ops.iter().all(|op| is_virtual_disk(op_path(op))) {
        return Err(ApplyError::NotVirtual);
    }
    let first = expected.first().map_or("", |d| d.path.as_str());
    settle(runner).map_err(|e| rejected(first, &e))?;
    let now = probe(runner).map_err(|e| rejected(first, &e))?.disks;
    if let Some(changed) = expected
        .iter()
        .find(|disk| !now.iter().any(|d| same(d, disk)))
    {
        return Err(ApplyError::DisksChanged {
            path: changed.path.clone(),
        });
    }

    let tables: Vec<TableWrite> = ops.iter().filter_map(as_table).collect();
    let mut backups = Vec::new();
    for table in &tables {
        let disk = expected
            .iter()
            .find(|d| d.path == table.path)
            .ok_or_else(|| ApplyError::DisksChanged {
                path: table.path.into(),
            })?;
        if disk.table.kind != TableKind::Missing {
            let file = back_up(runner, table.path, backup_dir)?;
            progress(Progress::BackedUp {
                path: table.path.into(),
                file: file.clone(),
            });
            backups.push((table.path.to_string(), file));
        }
    }
    for table in &tables {
        runner
            .check(&table.command("--no-act"))
            .map_err(|e| rejected(table.path, &e))?;
    }

    write_tables(runner, &tables, progress)?;
    if !tables.is_empty() {
        progress(Progress::Verifying);
        verify(runner, expected, &tables)?;
    }
    format_all(runner, ops, progress)?;
    Ok(Applied { backups })
}

/// Puts back a table saved by `apply`.
pub fn restore(runner: &dyn CommandRunner, path: &str, backup: &Path) -> Result<(), RunError> {
    if !is_virtual_machine(runner) || !is_virtual_disk(path) {
        return Err(RunError::Io(ApplyError::NotVirtual.to_string()));
    }
    let script = fs::read_to_string(backup).map_err(|e| RunError::Io(e.to_string()))?;
    runner.check(&sfdisk("--lock=yes", false, path).stdin(&script))?;
    settle(runner)
}

fn is_virtual_machine(runner: &dyn CommandRunner) -> bool {
    let detect = Cmd::new("systemd-detect-virt", &["--vm"]);
    runner.check(&detect).is_ok()
}

fn is_virtual_disk(path: &str) -> bool {
    path.strip_prefix("/dev/vd")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase()))
}

fn op_path(op: &Operation) -> &str {
    match op {
        Operation::WriteTable { path, .. }
        | Operation::WipeSignatures { path, .. }
        | Operation::Format { path, .. } => path,
    }
}

fn as_table(op: &Operation) -> Option<TableWrite<'_>> {
    match op {
        Operation::WriteTable {
            path,
            script,
            new_table,
            partitions,
            ..
        } => Some(TableWrite {
            path,
            script,
            new_table: *new_table,
            partitions,
        }),
        _ => None,
    }
}

/// Health can change on its own and locks come from looking inside, so
/// neither says that the disk is another one.
fn same(now: &Disk, expected: &Disk) -> bool {
    let mut expected = expected.clone();
    expected.health = now.health.clone();
    for part in &mut expected.table.partitions {
        part.lock = None;
    }
    *now == expected
}

fn settle(runner: &dyn CommandRunner) -> Result<(), RunError> {
    runner.check(&Cmd::new("udevadm", &["settle"])).map(drop)
}

fn reason(error: &RunError) -> String {
    match error {
        RunError::Failed { stderr, .. } if !stderr.is_empty() => stderr.clone(),
        other => other.to_string(),
    }
}

fn rejected(path: &str, error: &RunError) -> ApplyError {
    ApplyError::Rejected {
        path: path.into(),
        reason: reason(error),
    }
}

fn back_up(runner: &dyn CommandRunner, path: &str, dir: &Path) -> Result<PathBuf, ApplyError> {
    let dump = runner
        .check(&Cmd::new("sfdisk", &["--dump", path]))
        .map_err(|e| rejected(path, &e))?;
    let name = path.rsplit('/').next().unwrap_or(path);
    save_new(dir, name, &dump.stdout).map_err(|e| rejected(path, &RunError::Io(e.to_string())))
}

/// Never replaces an earlier file: after a failed try, that is the good one.
fn save_new(dir: &Path, name: &str, contents: &str) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut number = 1;
    loop {
        let path = dir.join(format!("{name}-{number}.sfdisk"));
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(contents.as_bytes())?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}

fn write_tables(
    runner: &dyn CommandRunner,
    tables: &[TableWrite],
    progress: &mut dyn FnMut(Progress),
) -> Result<(), ApplyError> {
    for (index, table) in tables.iter().enumerate() {
        progress(Progress::WritingTable {
            path: table.path.into(),
        });
        runner
            .check(&table.command("--lock=yes"))
            .map_err(|e| ApplyError::Table {
                path: table.path.into(),
                reason: reason(&e),
                written: paths(&tables[..index]),
            })?;
    }
    Ok(())
}

fn paths(tables: &[TableWrite]) -> Vec<String> {
    tables.iter().map(|t| t.path.to_string()).collect()
}

/// Reads the disks again and compares every partition with what was asked.
fn verify(
    runner: &dyn CommandRunner,
    expected: &[Disk],
    tables: &[TableWrite],
) -> Result<(), ApplyError> {
    let failed = |path: &str, reason: String| ApplyError::Table {
        path: path.into(),
        reason,
        written: paths(tables),
    };
    let now = settle(runner)
        .and_then(|()| probe(runner))
        .map_err(|e| failed(tables[0].path, reason(&e)))?
        .disks;
    for table in tables {
        let find = |disks: &[Disk]| disks.iter().find(|d| d.path == table.path).cloned();
        let written = find(&now).ok_or_else(|| failed(table.path, "the disk is gone".into()))?;
        let old = find(expected).filter(|_| !table.new_table);
        for wanted in table.partitions {
            let number = wanted.number;
            let found = written.table.partitions.iter().find(|p| p.number == number);
            let kept = old
                .iter()
                .flat_map(|d| &d.table.partitions)
                .any(|p| p == wanted);
            let place = |p: &Partition| (p.start, p.size, p.type_id.to_ascii_uppercase());
            let ids = |p: &Partition| (p.uuid.clone(), p.name.clone(), p.attrs.clone());
            let right = found
                .is_some_and(|p| place(p) == place(wanted) && (!kept || ids(p) == ids(wanted)));
            if right {
                continue;
            }
            return Err(if kept {
                ApplyError::KeptPartitionChanged {
                    path: table.path.into(),
                    number,
                }
            } else {
                failed(table.path, format!("partition {number} was not created"))
            });
        }
        if written.table.partitions.len() != table.partitions.len() {
            return Err(failed(table.path, "there are partitions left over".into()));
        }
    }
    Ok(())
}

fn format_all(
    runner: &dyn CommandRunner,
    ops: &[Operation],
    progress: &mut dyn FnMut(Progress),
) -> Result<(), ApplyError> {
    for op in ops {
        let (node, cmd) = match op {
            Operation::WriteTable { .. } => continue,
            Operation::WipeSignatures { path, number } => {
                let node = partition_node(path, *number);
                let cmd = Cmd::new("wipefs", &["--all", &node]);
                (node, Some(cmd))
            }
            Operation::Format {
                path,
                number,
                fs,
                label,
            } => {
                let node = partition_node(path, *number);
                progress(Progress::Formatting { node: node.clone() });
                let cmd = mkfs(fs, label.as_deref(), &node);
                (node, cmd)
            }
        };
        let error = |reason: String| ApplyError::Format {
            node: node.clone(),
            reason,
        };
        let cmd = cmd.ok_or_else(|| error("this filesystem cannot be created".into()))?;
        runner.check(&cmd).map_err(|e| error(reason(&e)))?;
    }
    Ok(())
}

fn mkfs(fs: &FsKind, label: Option<&str>, node: &str) -> Option<Cmd> {
    let (program, options, label_flag): (_, &[&str], _) = match fs {
        FsKind::Vfat => ("mkfs.fat", &["-F", "32"], "-n"),
        FsKind::Ext4 => ("mkfs.ext4", &["-q", "-F"], "-L"),
        FsKind::Btrfs => ("mkfs.btrfs", &["-q", "-f"], "-L"),
        FsKind::Xfs => ("mkfs.xfs", &["-q", "-f"], "-L"),
        FsKind::Swap => ("mkswap", &[], "-L"),
        FsKind::Ntfs | FsKind::Exfat | FsKind::Other(_) => return None,
    };
    let mut args = options.to_vec();
    if let Some(label) = label {
        args.extend([label_flag, label]);
    }
    args.push(node);
    Some(Cmd::new(program, &args))
}

#[cfg(test)]
mod tests {
    use octopus_core::disk::{DiskKind, FsKind, TableKind};
    use octopus_core::draft::{Action, Draft};
    use octopus_core::fixtures::{new_part, ready};
    use octopus_core::ops::operations;
    use octopus_core::size::SizeSpec;
    use serde_json::json;

    use super::*;
    use crate::probe::lsblk;
    use crate::runner::fake::FakeRunner;

    const DETECT: &str = "systemd-detect-virt --vm";
    const SETTLE: &str = "udevadm settle";

    /// `ready()` on virtual disks.
    fn virtual_ready() -> Draft {
        let mut draft = ready();
        for (disk, path) in draft.disks.iter_mut().zip(["/dev/vda", "/dev/vdb"]) {
            disk.disk.path = path.into();
        }
        draft
    }
    fn before(draft: &Draft) -> Vec<Disk> {
        draft.disks.iter().map(|d| d.disk.clone()).collect()
    }
    /// The disks once the draft is applied.
    fn after(draft: &Draft) -> Vec<Disk> {
        let mut disks = before(draft);
        for (disk, d) in disks.iter_mut().zip(&draft.disks) {
            disk.table.partitions = d.parts.iter().map(|p| p.part.clone()).collect();
            for part in disk
                .table
                .partitions
                .iter_mut()
                .filter(|p| p.uuid.is_none())
            {
                part.uuid = Some(format!("NEW-{}", part.number));
            }
        }
        disks
    }
    /// Answers `probe` as if these were the disks.
    fn sees(mut runner: FakeRunner, disks: &[Disk]) -> FakeRunner {
        let fs = |fs: &Option<FsKind>| match fs {
            Some(FsKind::Vfat) => json!("vfat"),
            Some(FsKind::Ntfs) => json!("ntfs"),
            Some(FsKind::Ext4) => json!("ext4"),
            _ => json!(null),
        };
        let devices: Vec<_> = disks
            .iter()
            .map(|d| {
                let children: Vec<_> = d
                    .table
                    .partitions
                    .iter()
                    .map(|p| json!({"name": "part", "path": partition_node(&d.path, p.number), "type": "part", "fstype": fs(&p.fs), "label": p.label}))
                    .collect();
                json!({"name": "disk", "path": d.path, "type": "disk", "size": d.id.size_bytes, "model": d.id.model, "serial": d.id.serial, "log-sec": d.sector_size, "tran": (d.kind == DiskKind::Nvme).then_some("nvme"), "rota": d.kind == DiskKind::Hdd, "children": children})
            })
            .collect();
        runner = runner.on(
            &lsblk().to_string(),
            0,
            &json!({"blockdevices": devices}).to_string(),
            "",
        );
        for d in disks {
            let parts: Vec<_> = d
                .table
                .partitions
                .iter()
                .map(|p| json!({"node": partition_node(&d.path, p.number), "start": p.start, "size": p.size, "type": p.type_id, "uuid": p.uuid, "name": p.name, "attrs": p.attrs}))
                .collect();
            let table = json!({"partitiontable": {"label": "gpt", "id": d.table.label_id, "firstlba": d.table.first_lba, "lastlba": d.table.last_lba, "partitions": parts}});
            runner = runner.on(
                &format!("sfdisk --json {}", d.path),
                0,
                &table.to_string(),
                "",
            );
        }
        runner
    }
    fn fixed(status_of_detect: i32) -> FakeRunner {
        let mut runner = FakeRunner::default()
            .on(DETECT, status_of_detect, "", "")
            .on(SETTLE, 0, "", "")
            .on(
                "findmnt --noheadings --output SOURCE /run/archiso/bootmnt",
                1,
                "",
                "",
            );
        for path in ["/dev/vda", "/dev/vdb"] {
            runner = runner
                .on(&format!("smartctl --json --health {path}"), 0, "", "")
                .on(
                    &format!("sfdisk --dump {path}"),
                    0,
                    &format!("dump of {path}\n"),
                    "",
                );
        }
        runner
    }
    fn tables(mut runner: FakeRunner, path: &str, rehearsal: i32, write: i32) -> FakeRunner {
        for wipe in ["never", "always"] {
            let options = format!("--wipe {wipe} --wipe-partitions never {path}");
            runner = runner
                .on(
                    &format!("sfdisk --no-act {options}"),
                    rehearsal,
                    "",
                    "bad script",
                )
                .on(
                    &format!("sfdisk --lock=yes {options}"),
                    write,
                    "",
                    "write failed",
                );
        }
        runner
    }
    fn formats(runner: FakeRunner, status: i32) -> FakeRunner {
        runner
            .on("wipefs --all /dev/vda5", 0, "", "")
            .on("wipefs --all /dev/vda6", 0, "", "")
            .on("wipefs --all /dev/vdb1", 0, "", "")
            .on("mkfs.fat -F 32 /dev/vda5", status, "", "no space")
            .on("mkfs.btrfs -q -f /dev/vda6", 0, "", "")
            .on("mkfs.ext4 -q -F /dev/vdb1", 0, "", "")
    }
    fn happy(draft: &Draft) -> FakeRunner {
        let runner = sees(sees(fixed(0), &before(draft)), &after(draft));
        formats(
            tables(tables(runner, "/dev/vda", 0, 0), "/dev/vdb", 0, 0),
            0,
        )
    }
    fn run(runner: &FakeRunner, draft: &Draft) -> Result<Applied, ApplyError> {
        let dir = tempfile::tempdir().unwrap();
        apply(
            runner,
            &before(draft),
            &operations(draft),
            dir.path(),
            &mut |_| {},
        )
    }
    fn writes(line: &str) -> bool {
        line.starts_with("sfdisk --lock") || line.starts_with("wipefs") || line.starts_with("mk")
    }
    /// Both disks get a new partition table.
    fn two_tables() -> Draft {
        let mut draft = virtual_ready();
        draft.disks[1].replace_table().unwrap();
        let gap = draft.disks[1].free_spaces()[0].clone();
        let home = new_part(SizeSpec::Rest, FsKind::Ext4, Some("/home"));
        draft.disks[1].create(&gap, home).unwrap();
        draft
    }

    #[test]
    fn refuses_outside_a_vm() {
        let runner = fixed(1);
        assert_eq!(run(&runner, &virtual_ready()), Err(ApplyError::NotVirtual));
        assert_eq!(runner.lines(), [DETECT]);
    }
    #[test]
    fn refuses_non_virtual_disks() {
        for path in ["/dev/nvme0n1", "/dev/sda", "/dev/vda/../sda", "/dev/vd"] {
            let mut draft = virtual_ready();
            draft.disks[0].disk.path = path.into();
            assert_eq!(
                run(&fixed(0), &draft),
                Err(ApplyError::NotVirtual),
                "{path}"
            );
            let backup = tempfile::NamedTempFile::new().unwrap();
            assert!(restore(&fixed(0), path, backup.path()).is_err());
        }
    }
    #[test]
    fn refuses_when_the_disk_changed() {
        let draft = virtual_ready();
        let changes: [fn(&mut Vec<Disk>); 5] = [
            |d| {
                d[0].table.partitions.pop();
            },
            |d| d[0].id.serial = Some("OTHER".into()),
            |d| d[0].table.partitions[3].start += 2048,
            |d| d[1].table.partitions[0].fs = Some(FsKind::Ntfs),
            |d| {
                d.remove(1);
            },
        ];
        for change in changes {
            let mut now = before(&draft);
            change(&mut now);
            let runner = sees(fixed(0), &now);
            assert!(matches!(
                run(&runner, &draft),
                Err(ApplyError::DisksChanged { .. })
            ));
            assert!(runner.lines().iter().all(|c| !writes(c)));
        }
    }
    #[test]
    fn every_script_is_tried_before_any_is_written() {
        let draft = two_tables();
        let runner = sees(fixed(0), &before(&draft));
        let runner = tables(tables(runner, "/dev/vda", 0, 0), "/dev/vdb", 1, 0);
        assert_eq!(
            run(&runner, &draft).unwrap_err(),
            ApplyError::Rejected {
                path: "/dev/vdb".into(),
                reason: "bad script".into()
            }
        );
        assert!(runner.lines().iter().all(|c| !writes(c)));
    }
    #[test]
    fn never_wipes_partitions_through_sfdisk() {
        for (draft, wipes) in [
            (virtual_ready(), vec!["never"]),
            (two_tables(), vec!["never", "always"]),
        ] {
            let runner = happy(&draft);
            run(&runner, &draft).unwrap();
            let written: Vec<_> = runner
                .lines()
                .into_iter()
                .filter(|c| c.starts_with("sfdisk --lock"))
                .collect();
            assert_eq!(written.len(), wipes.len());
            for (line, wipe) in written.iter().zip(wipes) {
                assert!(
                    line.contains(&format!("--wipe {wipe} --wipe-partitions never")),
                    "{line}"
                );
            }
        }
    }
    #[test]
    fn formats_only_after_all_tables_are_verified() {
        let draft = two_tables();
        let runner = happy(&draft);
        run(&runner, &draft).unwrap();
        let lines = runner.lines();
        let at = |text: &str| {
            lines
                .iter()
                .position(|l| l.starts_with(text))
                .unwrap_or_else(|| panic!("{text}"))
        };
        let last = |text: &str| lines.iter().rposition(|l| l.starts_with(text)).unwrap();
        assert!(last("sfdisk --lock") < last(SETTLE));
        assert!(last(SETTLE) < last("sfdisk --json"));
        assert!(last("sfdisk --json") < at("wipefs"));
        assert_eq!(
            lines[at("wipefs")..],
            [
                "wipefs --all /dev/vda5",
                "mkfs.fat -F 32 /dev/vda5",
                "wipefs --all /dev/vda6",
                "mkfs.btrfs -q -f /dev/vda6",
                "wipefs --all /dev/vdb1",
                "mkfs.ext4 -q -F /dev/vdb1"
            ]
        );
    }
    #[test]
    fn a_changed_kept_partition_stops_everything() {
        let draft = virtual_ready();
        let mut wrong = after(&draft);
        wrong[0].table.partitions[2].uuid = Some("OTHER".into());
        let runner = sees(sees(fixed(0), &before(&draft)), &wrong);
        let runner = formats(tables(runner, "/dev/vda", 0, 0), 0);
        let error = run(&runner, &draft).unwrap_err();
        assert_eq!(
            error,
            ApplyError::KeptPartitionChanged {
                path: "/dev/vda".into(),
                number: 3
            }
        );
        assert!(error.can_restore());
        assert!(
            runner
                .lines()
                .iter()
                .all(|c| !c.starts_with("wipefs") && !c.starts_with("mk"))
        );
    }
    #[test]
    fn restore_is_offered_only_before_formatting() {
        let draft = two_tables();
        let base = || sees(sees(fixed(0), &before(&draft)), &after(&draft));
        let table = formats(
            tables(tables(base(), "/dev/vda", 0, 0), "/dev/vdb", 0, 1),
            0,
        );
        let error = run(&table, &draft).unwrap_err();
        assert_eq!(
            error,
            ApplyError::Table {
                path: "/dev/vdb".into(),
                reason: "write failed".into(),
                written: vec!["/dev/vda".into()]
            }
        );
        assert!(error.can_restore());
        let format = formats(
            tables(tables(base(), "/dev/vda", 0, 0), "/dev/vdb", 0, 0),
            1,
        );
        let error = run(&format, &draft).unwrap_err();
        assert_eq!(
            error,
            ApplyError::Format {
                node: "/dev/vda5".into(),
                reason: "no space".into()
            }
        );
        assert!(!error.can_restore());
    }
    #[test]
    fn a_retry_keeps_the_first_backup() {
        let draft = virtual_ready();
        let dir = tempfile::tempdir().unwrap();
        let mut backups = Vec::new();
        for _ in 0..2 {
            let runner = happy(&draft);
            let ops = operations(&draft);
            let done = apply(&runner, &before(&draft), &ops, dir.path(), &mut |_| {}).unwrap();
            assert_eq!(done.backups[0].0, "/dev/vda");
            backups.push(done.backups[0].1.clone());
        }
        assert_ne!(backups[0], backups[1]);
        assert_eq!(
            std::fs::read_to_string(&backups[0]).unwrap(),
            "dump of /dev/vda\n"
        );
    }
    #[test]
    fn a_disk_without_table_has_nothing_to_back_up() {
        let mut draft = two_tables();
        draft.disks[1].disk.table.kind = TableKind::Missing;
        draft.disks[1].disk.table.partitions.clear();
        draft.disks[1].disk.table.label_id = None;
        let json = "sfdisk --json /dev/vdb";
        let empty =
            FakeRunner::default().on(json, 1, "", "does not contain a recognized partition table");
        // first read: no table; second read: the one that was just written
        let written = after(&draft);
        let runner = sees(empty, &written[1..])
            .only(json)
            .fallback(happy(&draft));
        let dir = tempfile::tempdir().unwrap();
        let done = apply(
            &runner,
            &before(&draft),
            &operations(&draft),
            dir.path(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.backups.len(), 1);
        assert!(runner.lines().iter().all(|l| l != "sfdisk --dump /dev/vdb"));
    }
    #[test]
    fn labels_reach_mkfs_as_one_argument() {
        let mut draft = virtual_ready();
        draft.disks[1]
            .format(1, FsKind::Ext4, Some("mis datos".into()))
            .unwrap();
        assert_eq!(draft.disks[1].parts[0].action, Action::Format);
        let runner = happy(&draft).on("mkfs.ext4 -q -F -L mis datos /dev/vdb1", 0, "", "");
        run(&runner, &draft).unwrap();
        let calls = runner.calls();
        assert_eq!(
            calls.last().unwrap().args,
            ["-q", "-F", "-L", "mis datos", "/dev/vdb1"]
        );
    }
}
