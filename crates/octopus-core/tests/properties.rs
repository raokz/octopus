//! Random disks and random edits: whatever is kept is never touched.

use octopus_core::confirm::losses;
use octopus_core::disk::*;
use octopus_core::draft::*;
use octopus_core::fixtures::{home_hdd, new_part};
use octopus_core::ops::*;
use octopus_core::size::{MIB, SizeSpec};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Edit {
    Create(usize, SizeSpec, FsKind),
    EditNew(u32, SizeSpec, FsKind),
    Delete(u32),
    Format(u32, FsKind),
    Keep(u32),
    Mount(u32),
    ReplaceTable,
}

fn fs() -> impl Strategy<Value = FsKind> {
    prop_oneof![
        Just(FsKind::Btrfs),
        Just(FsKind::Ext4),
        Just(FsKind::Vfat),
        Just(FsKind::Swap)
    ]
}

fn size() -> impl Strategy<Value = SizeSpec> {
    prop_oneof![
        (1..200_000_u64).prop_map(|mib| SizeSpec::Bytes(mib * MIB + mib)),
        (1..=100_u8).prop_map(SizeSpec::Percent),
        Just(SizeSpec::Rest),
    ]
}

fn edit() -> impl Strategy<Value = Edit> {
    let number = 1..20_u32;
    prop_oneof![
        6 => (0..5_usize, size(), fs()).prop_map(|(i, s, f)| Edit::Create(i, s, f)),
        3 => (number.clone(), size(), fs()).prop_map(|(n, s, f)| Edit::EditNew(n, s, f)),
        3 => number.clone().prop_map(Edit::Delete),
        2 => (number.clone(), fs()).prop_map(|(n, f)| Edit::Format(n, f)),
        1 => number.clone().prop_map(Edit::Keep),
        1 => number.prop_map(Edit::Mount),
        // rare: it leaves nothing to check
        1 => prop::bool::weighted(0.1).prop_map(|yes| if yes { Edit::ReplaceTable } else { Edit::Keep(1) }),
    ]
}

/// Up to 12 partitions, not always aligned, with shuffled and missing numbers.
fn disk() -> impl Strategy<Value = Disk> {
    let numbers = Just((1..=18_u32).collect::<Vec<_>>()).prop_shuffle();
    let pieces = prop::collection::vec(
        (0..40_000_000_u64, 1..120_000_000_u64, any::<bool>()),
        0..12,
    );
    (numbers, pieces).prop_map(|(numbers, pieces)| {
        let mut disk = home_hdd();
        let model = disk.table.partitions[0].clone();
        disk.table.partitions.clear();
        let mut cursor = 34;
        for (number, (gap, size, aligned)) in numbers.into_iter().zip(pieces) {
            let start = if aligned {
                (cursor + gap).next_multiple_of(2048)
            } else {
                cursor + gap
            };
            if start + size > disk.table.last_lba {
                break;
            }
            let mut part = model.clone();
            part.number = number;
            part.start = start;
            part.size = size;
            part.uuid = Some(format!("UUID-{number}"));
            part.name = (number % 2 == 0).then(|| format!("name {number}"));
            part.attrs = (number % 3 == 0).then(|| "GUID:63".into());
            cursor = start + size;
            disk.table.partitions.push(part);
        }
        disk.table.partitions.sort_by_key(|p| p.number);
        disk
    })
}

fn apply_all(disk: Disk, edits: Vec<Edit>) -> DiskDraft {
    let mut d = Draft::from_disks(vec![disk]).disks.remove(0);
    for edit in edits {
        // Many edits are invalid on purpose; they must change nothing.
        let before = d.clone();
        let result = match edit {
            Edit::Create(i, size, fs) => match d.free_spaces().get(i).cloned() {
                Some(gap) => d.create(&gap, new_part(size, fs, None)).map(drop),
                None => Ok(()),
            },
            Edit::EditNew(n, size, fs) => d.edit_new(n, new_part(size, fs, None)),
            Edit::Delete(n) => d.delete(n),
            Edit::Format(n, fs) => d.format(n, fs, None),
            Edit::Keep(n) => d.keep(n),
            Edit::Mount(n) => d.set_mount(n, Some("/mnt/x".into())),
            Edit::ReplaceTable => d.replace_table(),
        };
        if result.is_err() {
            assert_eq!(d, before);
        }
    }
    d
}

fn touches(ops: &[Operation], n: u32) -> bool {
    ops.iter().any(|op| match op {
        Operation::WriteTable { .. } => false,
        Operation::WipeSignatures { number, .. } | Operation::Format { number, .. } => *number == n,
    })
}

fn script(ops: &[Operation]) -> Option<&str> {
    ops.iter().find_map(|op| match op {
        Operation::WriteTable { script, .. } => Some(script.as_str()),
        _ => None,
    })
}

fn expected_line(p: &Partition) -> String {
    let mut line = format!(
        "/dev/sda{} : start={}, size={}, type={}",
        p.number, p.start, p.size, p.type_id
    );
    line += &format!(", uuid={}", p.uuid.as_ref().unwrap());
    if let Some(name) = &p.name {
        line += &format!(", name=\"{name}\"");
    }
    if let Some(attrs) = &p.attrs {
        line += &format!(", attrs=\"{attrs}\"");
    }
    line
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]
    #[test]
    fn kept_partitions_are_never_touched(disk in disk(), edits in prop::collection::vec(edit(), 0..20)) {
        let d = apply_all(disk.clone(), edits);
        let draft = Draft { disks: vec![d.clone()] };
        let ops = operations(&draft);
        let lost = losses(&draft);

        for original in &disk.table.partitions {
            let kept = d.parts.iter().find(|p| p.part.number == original.number && p.action == Action::Keep);
            match kept {
                Some(kept) => {
                    prop_assert_eq!(&kept.part, original);
                    prop_assert!(!touches(&ops, original.number));
                    if let Some(script) = script(&ops) {
                        prop_assert!(script.lines().any(|l| l == expected_line(original)));
                    }
                }
                // Nothing disappears without being listed as lost.
                None => prop_assert!(lost.iter().any(|l| l.number == original.number)),
            }
        }

        let mut ranges: Vec<_> = d.parts.iter().map(|p| (p.part.start, p.part.start + p.part.size)).collect();
        ranges.sort_unstable();
        prop_assert!(ranges.windows(2).all(|w| w[0].1 <= w[1].0), "overlap");
        prop_assert!(ranges.iter().all(|r| r.0 >= 34 && r.1 <= disk.table.last_lba + 1), "out of bounds");
        for new in d.parts.iter().filter(|p| p.action == Action::Create) {
            prop_assert!(new.part.start % 2048 == 0 && new.part.size % 2048 == 0 && new.part.size > 0);
        }
        let mut numbers: Vec<_> = d.parts.iter().map(|p| p.part.number).collect();
        numbers.sort_unstable();
        numbers.dedup();
        prop_assert_eq!(numbers.len(), d.parts.len());
    }
}
