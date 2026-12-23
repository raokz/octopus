//! The real tools on virtual disks. Run with `vm/run.sh`, never directly.
//!
//! /dev/vda is a small copy of the target PC's NVMe with Windows, /dev/vdb is
//! the disk with /home and /dev/vdc is for everything else.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use octopus_core::disk::{Disk, FsKind, LockReason};
use octopus_core::draft::{Draft, NewPart};
use octopus_core::fixtures::new_part;
use octopus_core::ops::operations;
use octopus_core::size::{GIB, SizeSpec};
use octopus_system::apply::{Applied, ApplyError, format_disks, restore, write_disks};
use octopus_system::peek::{detect_locks, peek};
use octopus_system::probe::probe;
use octopus_system::runner::RealRunner;

const KEPT: [&str; 5] = [
    "/dev/vda1",
    "/dev/vda2",
    "/dev/vda3",
    "/dev/vda4",
    "/dev/vdb1",
];

fn sh(program: &str, args: &[&str]) -> String {
    sh_with(program, args, "")
}

fn sh_with(program: &str, args: &[&str], input: &str) -> String {
    use octopus_system::runner::{Cmd, CommandRunner};
    let cmd = Cmd::new(program, args).stdin(input);
    RealRunner
        .check(&cmd)
        .unwrap_or_else(|e| panic!("{e}"))
        .stdout
}

fn require_vm() {
    let vm = Command::new("systemd-detect-virt")
        .arg("--vm")
        .output()
        .unwrap();
    assert!(
        vm.status.success() && Path::new("/dev/vdc").exists(),
        "run vm/run.sh"
    );
}

fn mounted(node: &str, options: &str, f: impl FnOnce(&Path)) {
    let dir = PathBuf::from("/tmp/mounted");
    fs::create_dir_all(&dir).unwrap();
    // `mount` can guess from an outdated cache right after a format
    let fs = blkid(node, "TYPE").replace("ntfs", "ntfs3");
    sh(
        "mount",
        &["-t", &fs, "-o", options, node, dir.to_str().unwrap()],
    );
    f(&dir);
    sh("umount", &[dir.to_str().unwrap()]);
}

fn table(disk: &str, script: &str) {
    sh_with(
        "sfdisk",
        &[
            "--quiet",
            "--wipe",
            "always",
            "--wipe-partitions",
            "always",
            disk,
        ],
        script,
    );
    sh("udevadm", &["settle"]);
}

fn noise(path: &Path, megabytes: usize) {
    let of = format!("of={}", path.display());
    sh(
        "dd",
        &[
            "if=/dev/urandom",
            &of,
            "bs=1M",
            &format!("count={megabytes}"),
            "status=none",
        ],
    );
}

/// Windows on the first disk and 200 files on the second.
fn prepare() {
    require_vm();
    table(
        "/dev/vda",
        "label: gpt\n\
         size=200MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=\"EFI system partition\"\n\
         size=16MiB, type=E3C9E316-0B5C-4DB8-817D-F92DF00215AE, name=\"Microsoft reserved partition\"\n\
         size=1GiB, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name=\"Basic data partition\"\n\
         size=300MiB, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC, attrs=\"RequiredPartition GUID:63\"\n",
    );
    sh("mkfs.fat", &["-F", "32", "/dev/vda1"]);
    noise(Path::new("/dev/vda2"), 16);
    for node in ["/dev/vda3", "/dev/vda4"] {
        sh("mkfs.ntfs", &["--quick", "--quiet", node]);
    }
    sh("udevadm", &["settle"]);
    mounted("/dev/vda1", "rw", |dir| {
        fs::create_dir_all(dir.join("EFI/Microsoft/Boot")).unwrap();
        noise(&dir.join("EFI/Microsoft/Boot/bootmgfw.efi"), 2);
    });
    sh("modprobe", &["ntfs3"]);
    mounted("/dev/vda3", "rw", |dir| {
        fs::create_dir_all(dir.join("Windows/System32")).unwrap();
        noise(&dir.join("Windows/System32/ntoskrnl.exe"), 64);
    });
    table(
        "/dev/vdb",
        "label: gpt\nsize=1GiB, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4\n",
    );
    sh("mkfs.ext4", &["-q", "-F", "-L", "datos", "/dev/vdb1"]);
    sh("udevadm", &["settle"]);
    mounted("/dev/vdb1", "rw", |dir| {
        for n in 0..200 {
            fs::write(
                dir.join(format!("file {n}")),
                format!("{n}\n").repeat(n + 1),
            )
            .unwrap();
        }
    });
    sh("sync", &[]);
}

fn hash(node: &str) -> String {
    // from the disk, not from memory
    sh("blockdev", &["--flushbufs", node]);
    sh("sha256sum", &[node])
}

fn hashes(nodes: &[&str]) -> Vec<String> {
    nodes.iter().map(|node| hash(node)).collect()
}

fn blkid(node: &str, tag: &str) -> String {
    sh(
        "blkid",
        &["--probe", "--output", "value", "--match-tag", tag, node],
    )
    .trim()
    .into()
}

fn read_disks() -> Vec<Disk> {
    sh("udevadm", &["settle"]);
    let mut disks = probe(&RealRunner).unwrap().disks;
    detect_locks(&RealRunner, &mut disks, Path::new("/tmp/peek"));
    sh("udevadm", &["settle"]);
    disks.sort_by_key(|d| d.path.clone());
    assert_eq!(disks.len(), 3);
    disks
}

fn create(draft: &mut Draft, disk: usize, new: NewPart) {
    let gap = draft.disks[disk].free_spaces()[0].clone();
    draft.disks[disk].create(&gap, new).unwrap();
}

fn run(draft: &Draft) -> Applied {
    try_run(draft).unwrap()
}

fn try_run(draft: &Draft) -> Result<Applied, ApplyError> {
    let expected: Vec<_> = draft.disks.iter().map(|d| d.disk.clone()).collect();
    let dir = Path::new("/tmp/backups");
    let ops = operations(draft);
    let done = write_disks(&RealRunner, &expected, &ops, dir, &mut |_| {})?;
    format_disks(&RealRunner, draft, &ops, &mut |_| {})?;
    // as after a failure: the same again
    format_disks(&RealRunner, draft, &ops, &mut |_| {})?;
    Ok(done)
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn kept_partitions_are_byte_identical() {
    prepare();
    let before = hashes(&KEPT);
    let mut draft = Draft::from_disks(read_disks());
    create(
        &mut draft,
        0,
        new_part(SizeSpec::Bytes(4 * GIB), FsKind::Vfat, Some("/boot")),
    );
    create(
        &mut draft,
        0,
        new_part(SizeSpec::Rest, FsKind::Btrfs, Some("/")),
    );
    draft.disks[1].set_mount(1, Some("/home".into())).unwrap();
    run(&draft);
    assert_eq!(hashes(&KEPT), before);
    assert_eq!(blkid("/dev/vda5", "TYPE"), "vfat");
    assert_eq!(blkid("/dev/vda6", "TYPE"), "btrfs");
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn windows_is_detected() {
    prepare();
    let before = hashes(&KEPT);
    let locks: Vec<_> = read_disks()[0]
        .table
        .partitions
        .iter()
        .map(|p| p.lock.clone())
        .collect();
    assert_eq!(
        locks,
        [
            Some(LockReason::WindowsBoot),
            Some(LockReason::WindowsReserved),
            Some(LockReason::WindowsSystem),
            Some(LockReason::WindowsRecovery)
        ]
    );
    assert_eq!(hashes(&KEPT), before);
}

/// A filesystem copied while it was in use: its journal still has work to do.
fn dirty_copy(mkfs: &str, force: &str) {
    table("/dev/vdc", "label: gpt\nsize=1GiB\nsize=1GiB\n");
    sh(mkfs, &["-q", force, "/dev/vdc1"]);
    mounted("/dev/vdc1", "rw", |dir| {
        for n in 0..50 {
            let path = dir.join(format!("file {n}"));
            fs::write(&path, vec![b'x'; 10_000]).unwrap();
            fs::File::open(&path).unwrap().sync_all().unwrap();
        }
        sh(
            "dd",
            &[
                "if=/dev/vdc1",
                "of=/dev/vdc2",
                "bs=4M",
                "conv=fsync",
                "status=none",
            ],
        );
    });
    // two filesystems with the same identifier would confuse btrfs
    sh("wipefs", &["--all", "/dev/vdc1"]);
    let _ = Command::new("btrfs")
        .args(["device", "scan", "--forget"])
        .output();
    sh("udevadm", &["settle"]);
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn peeking_a_dirty_filesystem_writes_nothing() {
    require_vm();
    for (fs, mkfs, force) in [
        (FsKind::Ext4, "mkfs.ext4", "-F"),
        (FsKind::Xfs, "mkfs.xfs", "-f"),
        (FsKind::Btrfs, "mkfs.btrfs", "-f"),
    ] {
        dirty_copy(mkfs, force);
        let before = hash("/dev/vdc2");
        peek(&RealRunner, "/dev/vdc2", &fs, Path::new("/tmp/peek")).unwrap();
        assert_eq!(hash("/dev/vdc2"), before, "{fs:?}");
        assert_eq!(sh("blockdev", &["--getro", "/dev/vdc2"]).trim(), "0");
        // The trap is real: a plain read-only mount does write.
        mounted("/dev/vdc2", "ro", |_| {});
        assert_ne!(hash("/dev/vdc2"), before, "{fs:?} was not dirty");
    }
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn restoring_the_table_brings_everything_back() {
    prepare();
    let before = (hashes(&KEPT), sh("sfdisk", &["--dump", "/dev/vda"]));
    let mut draft = Draft::from_disks(read_disks());
    draft.disks[0].unlock(3, "WINDOWS").unwrap();
    draft.disks[0].delete(3).unwrap();
    let applied = run(&draft);
    assert!(!Path::new("/dev/vda3").exists());
    restore(&RealRunner, &applied.backups[0]).unwrap();
    assert_eq!(
        (hashes(&KEPT), sh("sfdisk", &["--dump", "/dev/vda"])),
        before
    );
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn every_filesystem_formats_and_mounts() {
    require_vm();
    table("/dev/vdc", "label: gpt\nsize=1GiB\n");
    let mut draft = Draft::from_disks(read_disks());
    let disk = draft
        .disks
        .iter()
        .position(|d| d.disk.path == "/dev/vdc")
        .unwrap();
    draft.disks[disk].replace_table().unwrap();
    let kinds = [
        (FsKind::Vfat, "vfat"),
        (FsKind::Ext4, "ext4"),
        (FsKind::Btrfs, "btrfs"),
        (FsKind::Xfs, "xfs"),
        (FsKind::Swap, "swap"),
    ];
    for (fs, _) in &kinds {
        let mut new = new_part(SizeSpec::Bytes(GIB), fs.clone(), None);
        new.label = Some("MIS DATOS".into());
        create(&mut draft, disk, new);
    }
    run(&draft);
    for (number, (fs, name)) in (1..).zip(&kinds) {
        let node = format!("/dev/vdc{number}");
        assert_eq!(
            (blkid(&node, "TYPE"), blkid(&node, "LABEL")),
            ((*name).into(), "MIS DATOS".into())
        );
        if *fs != FsKind::Swap {
            mounted(&node, "rw", |dir| fs::write(dir.join("x"), "x").unwrap());
        }
    }
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn a_new_table_replaces_the_old_one() {
    prepare();
    let windows = hashes(&KEPT[..4]);
    let old = blkid("/dev/vdb1", "UUID");
    let mut draft = Draft::from_disks(read_disks());
    draft.disks[1].replace_table().unwrap();
    create(
        &mut draft,
        1,
        new_part(SizeSpec::Rest, FsKind::Ext4, Some("/home")),
    );
    run(&draft);
    let disks = read_disks();
    assert_eq!(disks[1].table.partitions.len(), 1);
    assert_ne!(disks[1].table.label_id, draft.disks[1].disk.table.label_id);
    assert_ne!(blkid("/dev/vdb1", "UUID"), old);
    assert_eq!(hashes(&KEPT[..4]), windows);
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn nothing_changes_while_something_is_mounted() {
    prepare();
    let mut draft = Draft::from_disks(read_disks());
    create(
        &mut draft,
        0,
        new_part(SizeSpec::Rest, FsKind::Btrfs, Some("/")),
    );
    draft.disks[1].format(1, FsKind::Ext4, None).unwrap();
    let dumps = || ["/dev/vda", "/dev/vdb"].map(|disk| sh("sfdisk", &["--dump", disk]));
    let before = (hashes(&KEPT), dumps());
    // read-only, or the mount itself would change it
    mounted("/dev/vdb1", "ro,noload", |_| {
        let error = try_run(&draft).unwrap_err();
        assert!(matches!(error, ApplyError::InUse { node, .. } if node == "/dev/vdb1"));
        assert!(read_disks()[1].table.partitions[0].in_use.is_some());
    });
    assert_eq!((hashes(&KEPT), dumps()), before);
    run(&draft);
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn formats_only_where_the_kernel_agrees() {
    require_vm();
    table("/dev/vdc", "label: gpt\nsize=1GiB\nsize=1GiB\n");
    let mut draft = Draft::from_disks(read_disks());
    draft.disks[2].format(1, FsKind::Ext4, None).unwrap();
    // The kernel believes that partition 1 is smaller, and an open partition
    // keeps it from reading the table again.
    let stale = || sh("resizepart", &["/dev/vdc", "1", "1048576"]);
    stale();
    let open = fs::File::open("/dev/vdc2").unwrap();
    let before = hash("/dev/vdc1");
    let error = try_run(&draft).unwrap_err();
    assert!(matches!(error, ApplyError::StaleKernel { written, .. } if written.is_empty()));
    assert_eq!(hash("/dev/vdc1"), before);
    drop(open);
    run(&draft);
    assert_eq!(
        sh("blockdev", &["--getsize64", "/dev/vdc1"]).trim(),
        "1073741824"
    );
}

#[test]
#[ignore = "runs only inside vm/run.sh"]
fn restoring_an_mbr_table_leaves_no_gpt() {
    require_vm();
    let disk = "/dev/vdc";
    sh("wipefs", &["--all", "--force", disk]);
    sh(
        "dd",
        &[
            "if=/dev/zero",
            "of=/dev/vdc",
            "bs=1M",
            "count=1",
            "conv=fsync",
            "status=none",
        ],
    );
    table(disk, "label: dos\nsize=1GiB, type=83\n");
    // made up boot code, which no text copy of the table includes
    noise(Path::new("/tmp/code"), 1);
    sh(
        "dd",
        &[
            "if=/tmp/code",
            "of=/dev/vdc",
            "bs=446",
            "count=1",
            "conv=notrunc,fsync",
            "status=none",
        ],
    );
    // udev reads the table again after that, and the partition is gone meanwhile
    sh("udevadm", &["settle"]);
    sh("mkfs.ext4", &["-q", "-F", "/dev/vdc1"]);
    let size: u64 = sh("blockdev", &["--getsize64", disk])
        .trim()
        .parse()
        .unwrap();
    let ends = || {
        sh("blockdev", &["--flushbufs", disk]);
        [0, size - (1 << 20)].map(|start| {
            let skip = format!("skip={start}");
            sh(
                "dd",
                &[
                    "if=/dev/vdc",
                    "of=/tmp/end",
                    "bs=1M",
                    "count=1",
                    "iflag=skip_bytes",
                    &skip,
                    "status=none",
                ],
            );
            sh("sha256sum", &["/tmp/end"])
        })
    };
    let before = (ends(), hash("/dev/vdc1"));
    let mut draft = Draft::from_disks(read_disks());
    draft.disks[2].replace_table().unwrap();
    create(
        &mut draft,
        2,
        new_part(SizeSpec::Bytes(2 * GIB), FsKind::Swap, None),
    );
    let expected: Vec<_> = draft.disks.iter().map(|d| d.disk.clone()).collect();
    let dir = Path::new("/tmp/backups");
    let done = write_disks(
        &RealRunner,
        &expected,
        &operations(&draft),
        dir,
        &mut |_| {},
    )
    .unwrap();
    assert_ne!(ends(), before.0);
    restore(&RealRunner, &done.backups[0]).unwrap();
    assert_eq!((ends(), hash("/dev/vdc1")), before);
    let signatures = sh("wipefs", &["--no-act", disk]);
    assert!(
        signatures.contains("dos") && !signatures.contains("gpt"),
        "{signatures}"
    );
}
