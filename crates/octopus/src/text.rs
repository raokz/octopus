//! Everything the user reads that depends on data.

use octopus_core::disk::{Content, Disk, DiskKind, FsKind, LockReason, TableKind};
use octopus_core::draft::{Draft, EditError};
use octopus_core::rules::{Problem, Severity, check};
use octopus_core::size::SizeError;
use octopus_system::apply::{ApplyError, Progress};
use octopus_system::peek::PeekError;

/// Cuts or pads to an exact width.
pub fn fit(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_string() + &" ".repeat(width - count);
    }
    let mut cut: String = text.chars().take(width.saturating_sub(1)).collect();
    if width > 0 {
        cut.push('…');
    }
    cut
}

/// Splits by words so that no line is wider; what follows the first line is
/// indented. A word that does not fit is cut in pieces.
pub fn wrap(text: &str, width: usize, indent: usize) -> Vec<String> {
    let indent = indent.min(width / 2);
    let mut lines = Vec::new();
    let mut rest: Vec<char> = text.chars().collect();
    while rest.len() > width.max(1) {
        let space = rest[..=width].iter().rposition(|c| *c == ' ');
        let at = space.filter(|at| *at > indent).unwrap_or(width.max(1));
        let tail: String = rest[at..].iter().collect();
        lines.push(rest[..at].iter().collect());
        rest = " "
            .repeat(indent)
            .chars()
            .chain(tail.trim_start().chars())
            .collect();
    }
    lines.push(rest.into_iter().collect());
    lines
}

/// “label”, or nothing.
pub fn label(label: Option<&str>) -> String {
    match label.map(str::trim) {
        Some(label) if !label.is_empty() => format!("“{label}”"),
        _ => String::new(),
    }
}

pub fn content(content: &Content) -> String {
    let label = label(content.label.as_deref());
    format!("{} {label}", filesystem(Some(&content.fs)))
        .trim_end()
        .into()
}

fn in_use(by: &str) -> String {
    match by {
        "[SWAP]" => "swap activa".into(),
        path if path.starts_with('/') => format!("montada en {path}"),
        device => format!("la usa {device}"),
    }
}

pub fn filesystem(fs: Option<&FsKind>) -> &str {
    match fs {
        Some(FsKind::Btrfs) => "BTRFS",
        Some(FsKind::Ext4) => "EXT4",
        Some(FsKind::Xfs) => "XFS",
        Some(FsKind::Vfat) => "FAT32",
        Some(FsKind::Swap) => "SWAP",
        Some(FsKind::Ntfs) => "NTFS",
        Some(FsKind::Exfat) => "EXFAT",
        Some(FsKind::Other(name)) => name,
        None => "—",
    }
}

pub fn disk_kind(kind: &DiskKind) -> &'static str {
    match kind {
        DiskKind::Nvme => "NVMe",
        DiskKind::Ssd => "SSD",
        DiskKind::Hdd => "HDD",
    }
}

pub fn table_kind(kind: &TableKind) -> &'static str {
    match kind {
        TableKind::Gpt => "GPT",
        TableKind::Mbr => "MBR",
        TableKind::Missing => "sin tabla",
    }
}

pub fn model(disk: &Disk) -> &str {
    match disk.id.model.trim() {
        "" => &disk.path,
        model => model,
    }
}

pub fn lock(reason: &LockReason) -> &'static str {
    match reason {
        LockReason::WindowsBoot => "arranque de Windows",
        LockReason::WindowsReserved => "reservada de Windows",
        LockReason::WindowsSystem => "Windows",
        LockReason::WindowsRecovery => "recuperación de Windows",
        LockReason::Unreadable => "no se pudo leer",
    }
}

pub fn size_error(error: SizeError) -> &'static str {
    match error {
        SizeError::Zero => "El tamaño no puede ser cero.",
        SizeError::PercentOutOfRange => "El porcentaje va de 1 a 100, sin decimales.",
        _ => "El tamaño no se entiende. Probá con 4G, 500M, 50% o resto.",
    }
}

pub fn edit_error(error: EditError) -> &'static str {
    match error {
        EditError::Locked => "Tiene candado. Se quita con L.",
        EditError::NoSuchPartition => "Esa partición ya no está.",
        EditError::DoesNotFit => "No entra en ese espacio.",
        EditError::TooSmall => "Es muy chica para ese formato.",
        EditError::NeedsGpt => {
            "Este disco no tiene tabla GPT. Primero hace falta una tabla nueva, con t."
        }
        EditError::NotFormattable => "Ese formato no se puede crear.",
        EditError::BadMount => "Ese montaje no se puede usar acá.",
        EditError::BadLabel => {
            "Esa etiqueta no sirve para este formato: letras sin acento, números, espacios y - _"
        }
        EditError::BadSubvolume => "Ese subvolumen no se puede usar.",
        EditError::WrongPhrase => "No es la palabra pedida.",
    }
}

fn missing(problem: &Problem) -> Option<&'static str> {
    match problem {
        Problem::NoRoot => Some("una partición para /"),
        Problem::NoBoot => Some("una partición para /boot"),
        _ => None,
    }
}

pub fn problem(problem: &Problem, draft: &Draft) -> String {
    match problem {
        Problem::NoRoot | Problem::NoBoot => {
            format!("Falta {}.", missing(problem).unwrap_or_default())
        }
        Problem::ManyRoots => "Hay más de una partición para /.".into(),
        Problem::RootFs => "/ tiene que ser BTRFS, EXT4 o XFS.".into(),
        Problem::RootTooSmall => "/ necesita 30 GB o más.".into(),
        Problem::RootNeedsFormat => "La partición de / hay que formatearla.".into(),
        Problem::ManyBoots => "Hay más de una partición para /boot.".into(),
        Problem::BootFs => "/boot tiene que ser FAT32.".into(),
        Problem::BootType => "La partición de /boot no es de tipo EFI: hay que crear otra.".into(),
        Problem::BootTooSmall => "/boot necesita 1 GB o más.".into(),
        Problem::BootBelowRecommended => "Para /boot se recomiendan 4 GB.".into(),
        Problem::BootIsWindows => "El arranque de Windows no se puede usar como /boot.".into(),
        Problem::HomeFs => "/home tiene que ser BTRFS, EXT4 o XFS.".into(),
        Problem::MountFs(path) => format!("{path} tiene que ser BTRFS, EXT4 o XFS."),
        Problem::DuplicateMount(path) => format!("{path} está repetido."),
        Problem::WindowsMountMustBeReadOnly { number, .. } => {
            format!("La partición {number} es de Windows: se va a montar solo para leer.")
        }
        Problem::InUse { disk, number } => {
            let disk = &draft.disks[*disk].disk;
            let mut parts = disk.table.partitions.iter();
            let part = number.and_then(|n| parts.find(|p| p.number == n));
            let (what, by) = match part {
                Some(part) => (
                    format!("La partición {} de {}", part.number, model(disk)),
                    &part.in_use,
                ),
                None => (model(disk).to_string(), &disk.in_use),
            };
            let by = in_use(by.as_deref().unwrap_or_default());
            let how = if by.starts_with("montada") {
                "Desmontala con m, o cerrala"
            } else {
                "Cerrala"
            };
            format!("{what} está en uso ({by}). {how} y leé los discos con F5.")
        }
        Problem::ReadOnly { disk, number } => {
            let disk = model(&draft.disks[*disk].disk);
            format!(
                "La partición {number} de {disk} está bloqueada en solo lectura: no se puede usar. \
                 Reiniciá, o elegí otra."
            )
        }
        Problem::BootKept => {
            "/boot se conserva: lo que ya tenga adentro sigue ocupando lugar.".into()
        }
        Problem::DiskFailing { disk } => {
            format!("{} está fallando.", model(&draft.disks[*disk].disk))
        }
    }
}

/// What stops the user first, warnings last.
pub fn problems(draft: &Draft) -> String {
    let problems = check(draft);
    let missing: Vec<_> = problems.iter().filter_map(missing).collect();
    let mut texts = Vec::new();
    if !missing.is_empty() {
        texts.push(format!("Falta: {}.", missing.join(", ")));
    }
    for severity in [Severity::Blocker, Severity::Warning] {
        let some = problems.iter().filter(|p| {
            p.severity() == severity && !matches!(p, Problem::NoRoot | Problem::NoBoot)
        });
        texts.extend(some.map(|p| problem(p, draft)));
    }
    if texts.is_empty() {
        return "Falta: nada.".into();
    }
    texts.join(" ")
}

pub fn peek_error(error: &PeekError) -> String {
    match error {
        PeekError::InUse => "Esa partición está en uso.".into(),
        PeekError::Unsupported => "Ese formato no se puede mirar.".into(),
        PeekError::Mount(detail) => format!("No se pudo abrir: {detail}"),
        PeekError::StillReadOnly(detail) => {
            format!("La partición quedó en solo lectura hasta reiniciar: {detail}")
        }
    }
}

pub fn progress(progress: &Progress) -> String {
    match progress {
        Progress::Checking => "Comparando los discos con lo que se vio".into(),
        Progress::BackedUp(backup) => {
            let file = backup.dump.display();
            format!("Copia de la tabla de {} en {file}", backup.path)
        }
        Progress::WritingTable { path } => format!("Escribiendo la tabla de {path}"),
        Progress::Verifying => "Comprobando las tablas escritas".into(),
        Progress::Formatting { node } => format!("Formateando {node}"),
    }
}

fn changed(error: &ApplyError) -> String {
    let disks = error.touched().join(", ");
    format!("Discos con la tabla cambiada: {disks}. No se formateó nada.")
}

/// What happened, and whether anything was written.
pub fn apply_error(error: &ApplyError) -> (String, String) {
    let nothing = "No se escribió nada en ningún disco.".to_string();
    match error {
        ApplyError::NotVirtual => (
            "Esta versión solo escribe en discos virtuales, dentro de una máquina virtual.".into(),
            nothing,
        ),
        ApplyError::DisksChanged { path } => (
            format!("{path} ya no es como se mostró. Volvé a leer los discos con F5."),
            nothing,
        ),
        ApplyError::InUse { node, by } => (
            format!("{node} está en uso ({}). Cerrala y leé los discos con F5.", in_use(by)),
            nothing,
        ),
        ApplyError::StaleKernel { path, written } => (
            format!(
                "Algo está usando {path} y el sistema no pudo tomar la tabla nueva. Reiniciá \
                 antes de volver a intentar."
            ),
            if written.is_empty() {
                nothing
            } else {
                changed(error)
            },
        ),
        ApplyError::Rejected { path, reason } => (format!("{path}: {reason}"), nothing),
        ApplyError::Table { path, reason, .. } => (
            format!("Falló la tabla de {path}: {reason}"),
            changed(error),
        ),
        ApplyError::KeptPartitionChanged { path, number, .. } => (
            format!("La partición {number} de {path} tenía que quedar igual y no quedó igual."),
            changed(error),
        ),
        ApplyError::Format { node, reason } => (
            format!("Falló el formato de {node}: {reason}"),
            "Ya se habían escrito las tablas y empezado los formatos: volver a la tabla anterior no recuperaría los datos.".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_loses_nothing() {
        assert_eq!(wrap("a corta", 10, 4), ["a corta"]);
        assert_eq!(wrap("uno dos tres", 8, 2), ["uno dos", "  tres"]);
        assert_eq!(wrap("abcdefghij", 4, 1), ["abcd", " efg", " hij"]);
        assert_eq!(wrap("      x", 3, 9).concat().trim(), "x");
        for width in 1..30 {
            let lines = wrap("  BORRAR  3  “una etiqueta larguísima”  Windows", width, 16);
            assert!(
                lines.iter().all(|l| l.chars().count() <= width),
                "{lines:?}"
            );
            let letters = |t: &str| t.replace(' ', "");
            let all = letters("  BORRAR  3  “una etiqueta larguísima”  Windows");
            assert_eq!(letters(&lines.concat()), all);
        }
    }
}
