//! The form for a new or an existing partition.

use crossterm::event::KeyCode;
use octopus_core::disk::FsKind;
use octopus_core::draft::{Action, DiskDraft, EditError, FreeSpace, NewPart, PartDraft};
use octopus_core::size::{GIB, MIB, SizeSpec, parse_size};

use crate::text;

const KEEP: &str = "conservar";
const FILESYSTEMS: [(&str, FsKind); 6] = [
    ("BTRFS", FsKind::Btrfs),
    ("EXT4", FsKind::Ext4),
    ("XFS", FsKind::Xfs),
    ("FAT32", FsKind::Vfat),
    ("SWAP", FsKind::Swap),
    ("VFAT", FsKind::Vfat),
];
const MOUNTS: [&str; 4] = ["", "/", "/boot", "/home"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Size,
    Filesystem,
    Mount,
    Label,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub kind: FieldKind,
    pub text: String,
}

#[derive(Clone, Debug)]
enum Target {
    New(FreeSpace),
    /// A partition that does not exist yet.
    Planned(u32),
    Existing {
        number: u32,
        label: String,
    },
}

#[derive(Clone, Debug)]
pub struct Form {
    target: Target,
    pub fields: Vec<Field>,
    pub active: usize,
    /// The next letter replaces the whole field.
    fresh: bool,
    pub error: Option<String>,
}

struct Values {
    size: SizeSpec,
    /// None keeps what is there.
    fs: Option<FsKind>,
    mount: Option<String>,
    label: Option<String>,
}

impl Form {
    pub fn create(at: FreeSpace) -> Self {
        Self::build(Target::New(at), Some("resto".into()), "BTRFS", "", "")
    }

    pub fn edit(disk: &DiskDraft, part: &PartDraft) -> Self {
        let number = part.part.number;
        let mount = part.mount.as_deref().unwrap_or_default();
        let label = part.label.as_deref().unwrap_or_default();
        let fs = text::filesystem(part.fs.as_ref());
        match part.action {
            Action::Create => {
                let size = Some(size_text(disk, part));
                Self::build(Target::Planned(number), size, fs, mount, label)
            }
            action => {
                let target = Target::Existing {
                    number,
                    label: part.part.label.clone().unwrap_or_default(),
                };
                let fs = if action == Action::Keep { KEEP } else { fs };
                Self::build(target, None, fs, mount, label)
            }
        }
    }

    fn build(target: Target, size: Option<String>, fs: &str, mount: &str, label: &str) -> Self {
        let field = |kind, text: &str| Field {
            kind,
            text: text.into(),
        };
        let mut fields = Vec::new();
        fields.extend(size.map(|size| field(FieldKind::Size, &size)));
        fields.push(field(FieldKind::Filesystem, fs));
        fields.push(field(FieldKind::Mount, mount));
        fields.push(field(FieldKind::Label, label));
        Self {
            target,
            fields,
            active: 0,
            fresh: true,
            error: None,
        }
    }

    /// Of the partition, unless it is new.
    pub fn number(&self) -> Option<u32> {
        match self.target {
            Target::New(_) => None,
            Target::Planned(number) | Target::Existing { number, .. } => Some(number),
        }
    }

    pub fn title(&self) -> String {
        match &self.target {
            Target::New(_) => "Partición nueva".into(),
            Target::Planned(number) => format!("Partición {number}, todavía sin crear"),
            Target::Existing { number, .. } => format!("Partición {number}, ya existe"),
        }
    }

    /// The options that the arrows go through.
    pub fn suggestions(&self, kind: FieldKind) -> Vec<&'static str> {
        match kind {
            FieldKind::Size | FieldKind::Label => Vec::new(),
            FieldKind::Mount => MOUNTS.to_vec(),
            FieldKind::Filesystem => {
                let keep = matches!(self.target, Target::Existing { .. }).then_some(KEEP);
                let names = FILESYSTEMS[..5].iter().map(|(name, _)| *name);
                keep.into_iter().chain(names).collect()
            }
        }
    }

    pub fn key(&mut self, code: KeyCode) {
        let count = self.fields.len();
        match code {
            KeyCode::Tab | KeyCode::Down => self.go_to((self.active + 1) % count),
            KeyCode::BackTab | KeyCode::Up => self.go_to((self.active + count - 1) % count),
            KeyCode::Right => self.suggest(1),
            KeyCode::Left => self.suggest(-1),
            KeyCode::Char(c) => {
                let fresh = std::mem::take(&mut self.fresh);
                let text = &mut self.fields[self.active].text;
                if fresh {
                    text.clear();
                }
                text.push(c);
            }
            KeyCode::Backspace => {
                let fresh = std::mem::take(&mut self.fresh);
                let text = &mut self.fields[self.active].text;
                if fresh {
                    text.clear();
                } else {
                    text.pop();
                }
            }
            _ => return,
        }
        self.error = None;
    }

    fn go_to(&mut self, field: usize) {
        self.active = field;
        self.fresh = true;
    }

    fn suggest(&mut self, step: isize) {
        let options = self.suggestions(self.fields[self.active].kind);
        if options.is_empty() {
            return;
        }
        let text = &mut self.fields[self.active].text;
        let current = options.iter().position(|o| o.eq_ignore_ascii_case(text));
        let next = current.map_or(0, |i| {
            (i as isize + step).rem_euclid(options.len() as isize) as usize
        });
        *text = options[next].into();
        self.fresh = true;
    }

    /// Applies the form to a copy of the disk; the caller drops it on error.
    pub fn apply(&self, disk: &mut DiskDraft) -> Result<(), String> {
        let values = self.values()?;
        self.edit_disk(disk, values)
            .map_err(|e| text::edit_error(e).into())
    }

    fn edit_disk(&self, disk: &mut DiskDraft, values: Values) -> Result<(), EditError> {
        let Values {
            size,
            fs,
            mount,
            label,
        } = values;
        match (&self.target, fs) {
            (Target::Existing { number, .. }, Some(fs)) => {
                disk.format(*number, fs, label)?;
                disk.set_mount(*number, mount)
            }
            (Target::Existing { number, .. }, None) => {
                disk.keep(*number)?;
                disk.set_mount(*number, mount)
            }
            (Target::New(at), Some(fs)) => {
                let new = NewPart {
                    size,
                    fs,
                    mount,
                    label,
                };
                disk.create(at, new).map(drop)
            }
            (Target::Planned(number), Some(fs)) => {
                let new = NewPart {
                    size,
                    fs,
                    mount,
                    label,
                };
                disk.edit_new(*number, new)
            }
            (_, None) => Err(EditError::NotFormattable),
        }
    }

    fn values(&self) -> Result<Values, String> {
        let text = |kind| {
            let field = self.fields.iter().find(|f| f.kind == kind);
            field.map_or("", |f| f.text.trim())
        };
        let optional = |kind| Some(text(kind).to_string()).filter(|t| !t.is_empty());
        let label = optional(FieldKind::Label);
        let size = match text(FieldKind::Size) {
            "" if matches!(self.target, Target::Existing { .. }) => SizeSpec::Rest,
            size => parse_size(size).map_err(text::size_error)?,
        };
        let name = text(FieldKind::Filesystem);
        let fs = match &self.target {
            Target::Existing { label: old, .. } if name.eq_ignore_ascii_case(KEEP) => {
                if label.as_deref().unwrap_or_default() != old.trim() {
                    return Err("Para cambiar la etiqueta hay que formatear.".into());
                }
                None
            }
            _ => {
                let known = FILESYSTEMS
                    .into_iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(name));
                Some(known.ok_or("Ese formato no se conoce.")?.1)
            }
        };
        Ok(Values {
            size,
            fs,
            mount: optional(FieldKind::Mount),
            label,
        })
    }
}

/// The size as it would be typed; it has to give the same partition back.
fn size_text(disk: &DiskDraft, part: &PartDraft) -> String {
    let bytes = part.part.size * disk.disk.sector_size;
    let rest = part.fs.clone().is_some_and(|fs| {
        let mut copy = disk.clone();
        let new = NewPart {
            size: SizeSpec::Rest,
            fs,
            mount: part.mount.clone(),
            label: part.label.clone(),
        };
        copy.edit_new(part.part.number, new).is_ok() && copy == *disk
    });
    if rest {
        "resto".into()
    } else if bytes.is_multiple_of(GIB) {
        format!("{}G", bytes / GIB)
    } else {
        format!("{}M", bytes / MIB)
    }
}
