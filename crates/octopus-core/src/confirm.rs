//! What gets lost, and what has to be typed to accept it.

use crate::draft::{Action, DiskDraft, Draft};

/// An existing partition whose contents disappear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    pub disk: usize,
    pub number: u32,
    /// Deleted, or else formatted.
    pub deleted: bool,
}

pub fn losses(draft: &Draft) -> Vec<Loss> {
    let mut losses = Vec::new();
    for (disk, d) in draft.disks.iter().enumerate() {
        losses.extend(d.deleted.iter().map(|part| Loss {
            disk,
            number: part.number,
            deleted: true,
        }));
        let formatted = d.parts.iter().filter(|p| p.action == Action::Format);
        losses.extend(formatted.map(|p| Loss {
            disk,
            number: p.part.number,
            deleted: false,
        }));
    }
    losses
}

pub fn confirmation_phrase(draft: &Draft) -> String {
    let losses = losses(draft);
    let affected: Vec<String> = (0..draft.disks.len())
        // A new table can also destroy a filesystem that no partition list shows.
        .filter(|i| draft.disks[*i].new_table || losses.iter().any(|loss| loss.disk == *i))
        .map(|i| disk_name(&draft.disks, i))
        .collect();
    if affected.is_empty() {
        "INSTALAR".into()
    } else {
        format!("BORRAR {}", affected.join(" "))
    }
}

/// The model, plus whatever tells it apart from another disk of the same model.
fn disk_name(disks: &[DiskDraft], index: usize) -> String {
    let disk = &disks[index].disk;
    let device = disk.path.rsplit('/').next().unwrap_or(&disk.path);
    let model = disk.id.model.trim();
    if model.is_empty() {
        return device.into();
    }
    let twins: Vec<_> = disks
        .iter()
        .enumerate()
        .filter(|(i, d)| *i != index && d.disk.id.model.trim() == model)
        .map(|(_, d)| serial_end(d))
        .collect();
    if twins.is_empty() {
        return model.into();
    }
    match serial_end(&disks[index]) {
        Some(end) if twins.iter().all(|t| t.as_ref().is_some_and(|t| *t != end)) => {
            format!("{model} {end}")
        }
        _ => format!("{model} {device}"),
    }
}

fn serial_end(disk: &DiskDraft) -> Option<String> {
    let serial: Vec<char> = disk.disk.id.serial.as_deref()?.trim().chars().collect();
    (serial.len() >= 4).then(|| serial[serial.len() - 4..].iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::{Disk, FsKind, TableKind};
    use crate::fixtures::*;

    /// Two disks of the same model; only the second loses data.
    fn twins(serials: [Option<&str>; 2]) -> Draft {
        let disk = |path: &str, serial: Option<&str>| -> Disk {
            let mut disk = home_hdd();
            disk.path = path.into();
            disk.id.serial = serial.map(Into::into);
            disk
        };
        let mut d = Draft::from_disks(vec![
            disk("/dev/sda", serials[0]),
            disk("/dev/sdb", serials[1]),
        ]);
        d.disks[1].format(1, FsKind::Ext4, None).unwrap();
        d
    }

    #[test]
    fn phrase_depends_on_what_is_lost() {
        assert_eq!(confirmation_phrase(&ready()), "INSTALAR");
        let mut d = ready();
        d.disks[1].format(1, FsKind::Ext4, None).unwrap();
        assert_eq!(confirmation_phrase(&d), "BORRAR ST1000LM014");
        assert_eq!(
            losses(&d),
            vec![Loss {
                disk: 1,
                number: 1,
                deleted: false
            }]
        );
        d.disks[0].unlock(4, "WINDOWS").unwrap();
        d.disks[0].delete(4).unwrap();
        assert_eq!(confirmation_phrase(&d), "BORRAR Corsair MP600 ST1000LM014");
    }
    #[test]
    fn phrase_is_never_ambiguous() {
        let phrase = |serials| confirmation_phrase(&twins(serials));
        assert_eq!(
            phrase([Some("ABCD1234"), Some("ABCD9876")]),
            "BORRAR ST1000LM014 9876"
        );
        assert_eq!(
            phrase([Some("AAAA9876"), Some("BBBB9876")]),
            "BORRAR ST1000LM014 sdb"
        );
        assert_eq!(phrase([None, None]), "BORRAR ST1000LM014 sdb");
        assert_eq!(phrase([Some("ABCD1234"), None]), "BORRAR ST1000LM014 sdb");
    }
    #[test]
    fn a_disk_without_model_uses_its_device_name() {
        let mut d = twins([None, None]);
        d.disks[1].disk.id.model = " ".into();
        assert_eq!(confirmation_phrase(&d), "BORRAR sdb");
    }
    #[test]
    fn a_new_table_always_asks_for_the_disk() {
        // no partitions to list, but there could be a filesystem on the whole disk
        let mut disk = home_hdd();
        disk.table.kind = TableKind::Missing;
        disk.table.partitions.clear();
        let mut d = Draft::from_disks(vec![disk]);
        d.disks[0].replace_table().unwrap();
        assert_eq!(confirmation_phrase(&d), "BORRAR ST1000LM014");
    }
}
