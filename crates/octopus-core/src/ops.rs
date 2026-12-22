//! The list of operations: what the summary shows is what gets executed.

use std::fmt::Write;

use serde::{Deserialize, Serialize};

use crate::disk::{DiskId, FsKind, Partition};
use crate::draft::{Action, DiskDraft, Draft};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    WriteTable {
        disk: DiskId,
        path: String,
        script: String,
        new_table: bool,
        /// The whole table as it has to be once written.
        partitions: Vec<Partition>,
    },
    /// `path` is the disk, here and in `Format`.
    WipeSignatures { path: String, number: u32 },
    Format {
        path: String,
        number: u32,
        fs: FsKind,
        label: Option<String>,
    },
}

/// Every table first, then the formats, in the order of the screen.
pub fn operations(draft: &Draft) -> Vec<Operation> {
    let tables = draft
        .disks
        .iter()
        .filter(|d| changes_table(d))
        .map(|d| Operation::WriteTable {
            disk: d.disk.id.clone(),
            path: d.disk.path.clone(),
            script: table_script(d),
            new_table: d.new_table,
            partitions: d.parts.iter().map(|p| p.part.clone()).collect(),
        });
    let formats = draft.disks.iter().flat_map(|d| {
        d.parts
            .iter()
            .filter(|p| p.action != Action::Keep)
            .filter_map(|p| Some((p, p.fs.clone()?)))
            .flat_map(|(p, fs)| {
                let (path, number) = (d.disk.path.clone(), p.part.number);
                [
                    Operation::WipeSignatures {
                        path: path.clone(),
                        number,
                    },
                    Operation::Format {
                        path,
                        number,
                        fs,
                        label: p.label.clone(),
                    },
                ]
            })
    });
    tables.chain(formats).collect()
}

pub(crate) fn changes_table(d: &DiskDraft) -> bool {
    let same_type = |part: &Partition| {
        let mut on_disk = d.disk.table.partitions.iter();
        on_disk.any(|p| p.number == part.number && p.type_id == part.type_id)
    };
    d.new_table
        || !d.deleted.is_empty()
        || d.parts
            .iter()
            .any(|p| p.action == Action::Create || !same_type(&p.part))
}

/// The whole table as `sfdisk` reads it, existing partitions included.
pub fn table_script(d: &DiskDraft) -> String {
    let table = &d.disk.table;
    let mut lines = vec!["label: gpt".to_string()];
    if let (false, Some(id)) = (d.new_table, &table.label_id) {
        lines.push(format!("label-id: {id}"));
    }
    lines.push(format!("device: {}", d.disk.path));
    lines.push("unit: sectors".into());
    if !d.new_table {
        lines.push(format!("first-lba: {}", table.first_lba));
        lines.push(format!("last-lba: {}", table.last_lba));
    }
    lines.push(format!("sector-size: {}", d.disk.sector_size));
    lines.push(String::new());

    let mut parts: Vec<_> = d.parts.iter().map(|p| &p.part).collect();
    parts.sort_by_key(|p| p.number);
    for p in parts {
        let node = partition_node(&d.disk.path, p.number);
        let mut line = format!(
            "{node} : start={}, size={}, type={}",
            p.start, p.size, p.type_id
        );
        if let Some(uuid) = &p.uuid {
            line += &format!(", uuid={uuid}");
        }
        if let Some(name) = &p.name {
            line += &format!(", name=\"{}\"", escape(name));
        }
        if let Some(attrs) = &p.attrs {
            line += &format!(", attrs=\"{attrs}\"");
        }
        lines.push(line);
    }
    lines.join("\n") + "\n"
}

/// "/dev/sda" and 1 make "/dev/sda1"; "/dev/nvme0n1" and 1 make "/dev/nvme0n1p1".
pub fn partition_node(disk_path: &str, number: u32) -> String {
    let separator = if disk_path.ends_with(|c: char| c.is_ascii_digit()) {
        "p"
    } else {
        ""
    };
    format!("{disk_path}{separator}{number}")
}

/// `sfdisk` reads `\xHH` inside a quoted name.
fn escape(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for c in name.chars() {
        if c == '"' || c == '\\' || c.is_ascii_control() {
            let _ = write!(escaped, "\\x{:02x}", u32::from(c));
        } else {
            escaped.push(c);
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::*;

    #[test]
    fn partition_nodes() {
        assert_eq!(partition_node("/dev/nvme0n1", 5), "/dev/nvme0n1p5");
        assert_eq!(partition_node("/dev/sda", 1), "/dev/sda1");
        assert_eq!(partition_node("/dev/vda", 2), "/dev/vda2");
    }
    #[test]
    fn nothing_changed_means_no_operations() {
        assert_eq!(
            operations(&Draft::from_disks(vec![windows_nvme(), home_hdd()])),
            vec![]
        );
    }
    #[test]
    fn mounting_a_kept_partition_is_not_an_operation() {
        let mut d = Draft::from_disks(vec![home_hdd()]);
        d.disks[0].set_mount(1, Some("/home".into())).unwrap();
        assert_eq!(operations(&d), vec![]);
    }
    #[test]
    fn this_pc_writes_one_table_and_formats_two() {
        let ops = operations(&ready());
        assert_eq!(ops.len(), 5); // table, wipe 5, format 5, wipe 6, format 6
        assert!(
            matches!(&ops[0], Operation::WriteTable { path, new_table: false, .. } if path == "/dev/nvme0n1")
        );
    }
    #[test]
    fn tables_go_before_any_format() {
        let mut d = ready();
        d.disks[1].replace_table().unwrap();
        let gap = d.disks[1].free_spaces()[0].clone();
        let new = new_part(crate::size::SizeSpec::Rest, FsKind::Ext4, Some("/home"));
        d.disks[1].create(&gap, new).unwrap();
        let tables: Vec<bool> = operations(&d)
            .iter()
            .map(|op| matches!(op, Operation::WriteTable { .. }))
            .collect();
        assert_eq!(
            tables,
            [true, true, false, false, false, false, false, false]
        );
    }
    #[test]
    fn script_keeps_every_field() {
        insta::assert_snapshot!(table_script(&ready().disks[0]));
    }
    #[test]
    fn a_new_table_lets_sfdisk_choose_ids_and_bounds() {
        let mut d = ready();
        d.disks[1].replace_table().unwrap();
        let script = table_script(&d.disks[1]);
        assert_eq!(
            script,
            "label: gpt\ndevice: /dev/sda\nunit: sectors\nsector-size: 512\n\n"
        );
    }
    #[test]
    fn names_are_escaped() {
        let mut disk = home_hdd();
        disk.table.partitions[0].name = Some("dátos \"viejos\" \\ 1\n".into());
        let d = Draft::from_disks(vec![disk]);
        let script = table_script(&d.disks[0]);
        assert!(
            script.contains(r#"name="dátos \x22viejos\x22 \x5c 1\x0a""#),
            "{script}"
        );
    }

    #[test]
    fn a_new_type_is_written_before_formatting() {
        let mut d = Draft::from_disks(vec![windows_nvme()]);
        d.disks[0].unlock(3, "WINDOWS").unwrap();
        d.disks[0].format(3, FsKind::Btrfs, None).unwrap();
        let ops = operations(&d);
        assert!(matches!(&ops[0], Operation::WriteTable { script, .. }
            if script.contains(&format!("type={}, uuid=00000000-0000-4000-8000-000000000003", crate::disk::TYPE_LINUX))));
        assert!(matches!(ops[2], Operation::Format { number: 3, .. }));
    }
}
