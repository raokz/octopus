//! The real `sfdisk`, on an image file: no root and no real disk needed.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use octopus_core::disk::*;
use octopus_core::draft::*;
use octopus_core::fixtures::{home_hdd, new_part};
use octopus_core::ops::table_script;
use octopus_core::size::{GIB, SizeSpec};
use serde_json::Value;

fn sfdisk(args: &[&str], image: &Path, script: Option<&str>) -> String {
    let mut child = Command::new("sfdisk")
        .args(args)
        .arg(image)
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sfdisk is installed");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(script.unwrap_or("").as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn read(image: &Path) -> Disk {
    let json: Value = serde_json::from_str(&sfdisk(&["--json"], image, None)).unwrap();
    let table = &json["partitiontable"];
    let text = |v: &Value| v.as_str().map(String::from);
    let mut disk = home_hdd();
    disk.path = image.to_str().unwrap().into();
    disk.id.size_bytes = 64 * GIB;
    disk.table.label_id = text(&table["id"]);
    disk.table.first_lba = table["firstlba"].as_u64().unwrap();
    disk.table.last_lba = table["lastlba"].as_u64().unwrap();
    disk.table.partitions = table["partitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Partition {
            number: p["node"]
                .as_str()
                .unwrap()
                .rsplit(".img")
                .next()
                .unwrap()
                .parse()
                .unwrap(),
            start: p["start"].as_u64().unwrap(),
            size: p["size"].as_u64().unwrap(),
            type_id: text(&p["type"]).unwrap(),
            uuid: text(&p["uuid"]),
            name: text(&p["name"]),
            attrs: text(&p["attrs"]),
            fs: Some(FsKind::Ext4),
            label: None,
            lock: None,
            in_use: None,
            read_only: false,
        })
        .collect();
    disk
}

#[test]
fn sfdisk_keeps_everything_that_was_there() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("disk.img");
    std::fs::File::create(&image)
        .unwrap()
        .set_len(64 * GIB)
        .unwrap();
    let path = image.display();
    let start = format!(
        "label: gpt\n\
         {path}1 : start=2048, size=2097152, type={TYPE_ESP}\n\
         {path}2 : start=2099200, size=2097152, type={TYPE_LINUX}, name=\"dátos \\x22viejos\\x22 \\x5c 1\"\n\
         {path}5 : start=4196352, size=2097152, type={TYPE_LINUX}\n\
         {path}3 : start=6293504, size=2097152, type={TYPE_LINUX}, attrs=\"RequiredPartition GUID:63\"\n"
    );
    sfdisk(
        &["--wipe", "never", "--wipe-partitions", "never"],
        &image,
        Some(&start),
    );

    let before = read(&image);
    assert_eq!(before.table.partitions.len(), 4);
    let names: Vec<_> = before
        .table
        .partitions
        .iter()
        .filter_map(|p| p.name.as_deref())
        .collect();
    assert_eq!(names, ["dátos \"viejos\" \\ 1"]);

    let mut draft = Draft::from_disks(vec![before.clone()]).disks.remove(0);
    let gap = draft.free_spaces()[0].clone();
    let new = new_part(SizeSpec::Bytes(8 * GIB), FsKind::Btrfs, Some("/"));
    let number = draft.create(&gap, new).unwrap();
    assert_eq!(number, 4); // the free number, not the last one
    sfdisk(
        &["--wipe", "never", "--wipe-partitions", "never"],
        &image,
        Some(&table_script(&draft)),
    );

    let mut after = read(&image);
    let created = after
        .table
        .partitions
        .iter()
        .position(|p| p.number == number)
        .unwrap();
    let created = after.table.partitions.remove(created);
    assert_eq!((created.start, created.size), (gap.start, 8 * GIB / 512));
    assert_eq!(after.table, before.table);
}
