//! Undo and redo over every disk at once.

use crate::draft::{Draft, EditError};

#[derive(Clone, Debug)]
pub struct History {
    past: Vec<Draft>,
    current: Draft,
    future: Vec<Draft>,
}

impl History {
    pub fn new(initial: Draft) -> Self {
        Self {
            past: Vec::new(),
            current: initial,
            future: Vec::new(),
        }
    }

    pub fn current(&self) -> &Draft {
        &self.current
    }

    /// Applies an edit to a copy and keeps it only if it worked.
    pub fn edit<T>(
        &mut self,
        f: impl FnOnce(&mut Draft) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let mut next = self.current.clone();
        let value = f(&mut next)?;
        if next != self.current {
            self.past.push(std::mem::replace(&mut self.current, next));
            self.future.clear();
        }
        Ok(value)
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.past.pop() else {
            return false;
        };
        self.future
            .push(std::mem::replace(&mut self.current, previous));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past.push(std::mem::replace(&mut self.current, next));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::*;

    #[test]
    fn undo_crosses_disks() {
        let mut h = History::new(Draft::from_disks(vec![windows_nvme(), home_hdd()]));
        let start = h.current().clone();
        h.edit(|d| d.disks[0].unlock(4, "WINDOWS")).unwrap();
        h.edit(|d| d.disks[1].set_mount(1, Some("/home".into())))
            .unwrap();
        assert!(h.undo());
        assert!(h.undo());
        assert_eq!(h.current(), &start);
        assert!(!h.undo());
        assert!(h.redo());
        assert!(h.current().disks[0].unlocked.contains(&4));
    }
    #[test]
    fn a_failed_edit_changes_nothing() {
        let mut h = History::new(Draft::from_disks(vec![windows_nvme()]));
        assert!(h.edit(|d| d.disks[0].delete(3)).is_err());
        assert!(!h.undo());
    }
    #[test]
    fn a_new_edit_drops_redo() {
        let mut h = History::new(Draft::from_disks(vec![home_hdd()]));
        h.edit(|d| d.disks[0].set_mount(1, Some("/home".into())))
            .unwrap();
        h.undo();
        h.edit(|d| d.disks[0].set_mount(1, Some("/mnt/datos".into())))
            .unwrap();
        assert!(!h.redo());
    }
}
