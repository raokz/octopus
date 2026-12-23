//! Everything the user reads that depends on data.

use octopus_core::disk::{Content, Disk, DiskKind, FsKind, LockReason, TableKind};
use octopus_core::draft::{Draft, EditError};
use octopus_core::names::{NameError, PasswordError};
use octopus_core::rules::{Problem, Severity, check as check_draft};
use octopus_core::size::{GIB, SizeError, format_size};
use octopus_system::apply::{ApplyError, Progress};
use octopus_system::machine::Machine;
use octopus_system::peek::PeekError;
use octopus_system::preflight::PreflightError;
use octopus_system::runner::RunError;
use octopus_system::steps::{Step, StepError};

use crate::app::Restore;
use crate::installing::Installation;

pub const AGAIN: &str = "Falló una descarga. En unos segundos se prueba de nuevo.";
pub const PREVIEW: &str = "Por ahora Octopus instala solo en máquinas virtuales, en discos VirtIO (/dev/vda). Acá podés ver tus discos y comprobar todo.";
pub const UNKNOWN_STICK: &str = "No sé desde qué pendrive arrancaste: fijate de no elegirlo.";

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
        Problem::KeptSystem(path) => {
            format!("{path} tiene cosas de otro sistema: hay que formatearla o no montarla ahí.")
        }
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
            "/boot se conserva: si tiene un menú de arranque de Limine se renombra y se pone uno \
             nuevo; lo demás queda y sigue ocupando lugar."
                .into()
        }
        Problem::DiskFailing { disk } => {
            format!("{} está fallando.", model(&draft.disks[*disk].disk))
        }
    }
}

/// What stops the user first, warnings last.
pub fn problems(draft: &Draft) -> String {
    let problems = check_draft(draft);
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

pub fn language(locale: &str) -> String {
    let name = match locale {
        "es_AR.UTF-8" => "Español, Argentina",
        "es_ES.UTF-8" => "Español, España",
        "es_MX.UTF-8" => "Español, México",
        "en_US.UTF-8" => "Inglés, Estados Unidos",
        other => other,
    };
    name.into()
}

pub const UNSUPPORTED: &str = "Esta computadora arrancó sin UEFI, o su procesador no es de 64 bits. \
     Octopus no puede instalar así. Si la placa tiene UEFI, activalo en su configuración y volvé a \
     arrancar el pendrive.";

/// What this was not made for, though it may work.
pub fn machine_warnings(machine: &Machine) -> Vec<&'static str> {
    // the system never sees everything that is installed
    let little = machine.memory_bytes < 7 * GIB / 2;
    let warnings = [
        (
            !machine.amd_cpu,
            "El procesador no es AMD: puede faltar su microcódigo.",
        ),
        (
            !machine.amd_gpu,
            "No hay placa de video AMD: puede faltar su controlador.",
        ),
        (
            little,
            "Hay menos de 4 GB de memoria: la instalación puede fallar.",
        ),
    ];
    let shown = warnings.into_iter().filter(|(shown, _)| *shown);
    shown.map(|(_, text)| text).collect()
}

pub fn user_error(error: NameError) -> &'static str {
    match error {
        NameError::Empty => "Falta el nombre de usuario.",
        NameError::TooLong => "El nombre de usuario es muy largo: hasta 32 letras.",
        NameError::BadCharacter => {
            "El nombre de usuario lleva solo minúsculas sin acento, números, - y _."
        }
        NameError::BadStart => "El nombre de usuario tiene que empezar con una minúscula o _.",
        NameError::Taken => "Ese nombre lo usa el sistema: elegí otro.",
    }
}

pub fn hostname_error(error: NameError) -> &'static str {
    match error {
        NameError::Empty => "Falta el nombre del equipo.",
        NameError::TooLong => "El nombre del equipo es muy largo: hasta 63 letras.",
        NameError::BadCharacter => {
            "El nombre del equipo lleva solo letras sin acento, números y -."
        }
        NameError::BadStart => "El nombre del equipo no puede empezar ni terminar con -.",
        NameError::Taken => "Ese nombre no se puede usar para el equipo.",
    }
}

pub fn password_error(error: PasswordError) -> &'static str {
    match error {
        PasswordError::Empty => "Falta la contraseña.",
        PasswordError::Mismatch => "Las dos contraseñas no son iguales. F2 las muestra.",
        PasswordError::ControlCharacter => "La contraseña tiene un carácter que no se puede usar.",
    }
}

pub fn preflight_error(error: &PreflightError) -> String {
    let said = match error {
        PreflightError::Servers(reason) => Some(reason.clone()),
        PreflightError::Run(error) => Some(error.reason()),
        _ => None,
    };
    if let Some(said) = said.filter(|said| has_unknown_key(said)) {
        return format!("Los repositorios no se pudieron comprobar. {OLD_ISO}\n{said}");
    }
    match error {
        PreflightError::Offline => "No hay internet.".into(),
        PreflightError::NotVirtual => apply_error(&ApplyError::NotVirtual),
        PreflightError::Keys(reason) => {
            format!("Las llaves de pacman de esta ISO no están listas: {reason}")
        }
        PreflightError::Servers(reason) => format!("Los servidores no responden: {reason}"),
        PreflightError::MissingPackages(names) => {
            format!(
                "Estos paquetes no están en los repositorios: {}",
                names.join(", ")
            )
        }
        PreflightError::NoSpace {
            mount,
            free_bytes,
            needed_bytes,
        } => {
            let (free, needed) = (format_size(*free_bytes), format_size(*needed_bytes));
            format!("{mount} se conserva y le quedan {free} libres: hacen falta {needed}.")
        }
        PreflightError::Closed { mount, reason } => {
            format!("La partición de {mount} no se puede abrir: {reason}")
        }
        PreflightError::Run(error) => format!("No se pudo comprobar: {error}"),
    }
}

pub fn step(step: Step) -> &'static str {
    match step {
        Step::Partitions => "Particiones",
        Step::Mount => "Formato y montaje",
        Step::Base => "Sistema base",
        Step::Configure => "Configuración",
        Step::User => "Usuario",
        Step::Boot => "Arranque",
        Step::Compositor => "Compositor",
        Step::Shell => "Shell",
        Step::Check => "Comprobación",
    }
}

/// The checks at the end, by the name the code gives them.
pub fn check(label: &str) -> &str {
    match label {
        "fstab" => "Los discos que se montan al arrancar",
        "kernels" => "Los dos kernels en /boot y en el menú",
        "boot options" => "Las opciones con que arranca cada kernel",
        "firmware" => "La entrada de arranque en la placa",
        "windows" => "La entrada de Windows",
        "repositories" => "Los repositorios de CachyOS",
        "packages" => "Los paquetes elegidos",
        "user" => "El usuario, su contraseña y su carpeta",
        "services" => "Los servicios que arrancan solos",
        "login" => "La pantalla para entrar",
        "mango" => "La configuración de Mango",
        "kept partitions" => "Las particiones que se conservan",
        "closing" => "Guardar todo y desmontar",
        other => other,
    }
}

const OLD_ISO: &str =
    "Puede que la ISO sea vieja y no conozca las llaves nuevas: bajá la actual de cachyos.org.";

fn has_unknown_key(said: &str) -> bool {
    let signs = ["PGP signature", "unknown trust", "marginal trust"];
    signs.iter().any(|sign| said.contains(sign))
}

/// Only what went wrong: it comes mixed with how each download was going.
fn pacman_errors(said: &str) -> Option<String> {
    const SHOWN: usize = 8;
    let mark = "error: ";
    let mut found: Vec<&str> = Vec::new();
    for line in said.lines() {
        let starts = line.match_indices(mark).map(|(at, _)| at);
        // "The requested URL returned error: 404" is not another one
        let mut starts = starts.filter(|at| !line[..*at].ends_with("returned "));
        let mut next = starts.next();
        while let Some(start) = next {
            next = starts.next();
            let text = &line[start + mark.len()..next.unwrap_or(line.len())];
            let text = text.split("warning: ").next().unwrap_or(text).trim();
            if !found.contains(&text) {
                found.push(text);
            }
        }
    }
    let last = *found.last()?;
    let mut text = "No se pudieron instalar los paquetes:".to_string();
    let shown = if found.len() > SHOWN {
        SHOWN - 1
    } else {
        found.len() - 1
    };
    for error in &found[..shown] {
        text += &format!("\n• {error}");
    }
    let hidden = found.len() - 1 - shown;
    if hidden > 0 {
        text += &format!("\n  … y {hidden} más");
    }
    text += &format!("\n• {last}");
    if has_unknown_key(said) {
        text += &format!("\n{OLD_ISO}");
    }
    Some(text)
}

pub fn step_error(error: &StepError) -> String {
    match error {
        StepError::NotVirtual => apply_error(&ApplyError::NotVirtual),
        StepError::Disk(error) => apply_error(error),
        StepError::Run(RunError::Failed { cmd, stderr, .. }) if cmd.starts_with("pacstrap ") => {
            pacman_errors(stderr).unwrap_or_else(|| error.to_string())
        }
        StepError::Run(error) => error.to_string(),
        StepError::Io { path, reason } => format!("No se pudo escribir {path}: {reason}"),
        StepError::Unexpected(reason) => reason.clone(),
    }
}

/// How the disks are after a step that stopped.
pub fn what_was_written(installation: &Installation) -> String {
    let disks = installation.touched().join(", ");
    match installation.step {
        _ if installation.nothing_written() => match installation.restore {
            Restore::Finished(_) => "No se formateó nada y se puede volver a empezar.".into(),
            _ => "No se escribió nada en ningún disco.".into(),
        },
        _ if !installation.formatted() => {
            format!("Discos con la tabla cambiada: {disks}. No se formateó nada.")
        }
        Step::Mount => "Las tablas ya están escritas y se empezó a formatear: volver a la tabla \
             anterior no recuperaría los datos. Reintentar formatea de nuevo."
            .into(),
        _ => "Los discos ya están listos. Reintentar repite solo este paso y lo que falta.".into(),
    }
}

fn apply_error(error: &ApplyError) -> String {
    match error {
        ApplyError::NotVirtual => {
            "Esta versión solo escribe en discos VirtIO (/dev/vda, /dev/vdb…) de una máquina virtual.".into()
        }
        ApplyError::DisksChanged { path } => {
            format!("{path} ya no es como se mostró. Volvé a leer los discos con F5.")
        }
        ApplyError::InUse { node, by } => {
            format!(
                "{node} está en uso ({}). Cerrala y leé los discos con F5.",
                in_use(by)
            )
        }
        ApplyError::StaleKernel { path, .. } => format!(
            "Algo está usando {path} y el sistema no pudo tomar la tabla nueva. Reiniciá antes de \
             volver a intentar."
        ),
        ApplyError::Rejected { path, reason } => format!("{path}: {reason}"),
        ApplyError::Table { path, reason, .. } => format!("Falló la tabla de {path}: {reason}"),
        ApplyError::KeptPartitionChanged { path, number, .. } => {
            format!("La partición {number} de {path} tenía que quedar igual y no quedó igual.")
        }
        ApplyError::Format { node, reason } => format!("Falló el formato de {node}: {reason}"),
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

    const PACMAN: &str = ":: Retrieving packages...\n attr-2.6.0-1.1-x86_64_v4 downloading...error: failed retrieving file 'glibc-2.44-2-x86_64_v4.pkg.tar.zst' from cdn77.cachyos.org : The requested URL returned error: 404error: failed retrieving file 'libgcc-16-2.pkg.tar.zst' from cdn77.cachyos.org : The requested URL returned error: 404warning: too many errors from cdn77.cachyos.org, skipping for the remainder of this transaction\n pipewire-1:1.6.12-1-x86_64 downloading...\nerror: failed to commit transaction (failed to retrieve some files)\nErrors occurred, no packages were upgraded.\n==> ERROR: Failed to install packages to new root";
    fn stopped(program: &str, stderr: &str) -> StepError {
        StepError::Run(RunError::Failed {
            cmd: format!("{program} -K /mnt base"),
            status: 1,
            stderr: stderr.into(),
        })
    }

    #[test]
    fn only_the_errors_of_pacman_are_shown() {
        assert_eq!(
            step_error(&stopped("pacstrap", PACMAN)),
            "No se pudieron instalar los paquetes:\n\
             • failed retrieving file 'glibc-2.44-2-x86_64_v4.pkg.tar.zst' from cdn77.cachyos.org : The requested URL returned error: 404\n\
             • failed retrieving file 'libgcc-16-2.pkg.tar.zst' from cdn77.cachyos.org : The requested URL returned error: 404\n\
             • failed to commit transaction (failed to retrieve some files)"
        );
        // nothing to pick: all of it
        assert!(step_error(&stopped("pacstrap", "Killed")).contains("Killed"));
        assert!(step_error(&stopped("mount", "error: x")).starts_with("mount -K"));
        // a server that is down could fill the screen
        let many: String = (0..300).map(|n| format!("error: package {n}\n")).collect();
        let text = step_error(&stopped("pacstrap", &many));
        assert_eq!(text.lines().count(), 10);
        assert!(text.contains("… y 292 más\n• package 299"), "{text}");
    }
    #[test]
    fn an_old_iso_is_explained_before_touching_the_disks() {
        let said = "error: cachyos: key \"0123456789ABCDEF\" is unknown\nerror: failed to synchronize all databases (invalid or corrupted database (PGP signature))";
        let run = RunError::Failed {
            cmd: "pacman -Sp".into(),
            status: 1,
            stderr: said.into(),
        };
        for error in [
            PreflightError::Servers(said.into()),
            PreflightError::Run(run),
        ] {
            let text = preflight_error(&error);
            assert!(text.contains("bajá la actual de cachyos.org"), "{text}");
            assert!(!text.contains("no responden"), "{text}");
            assert!(text.contains("is unknown"), "{text}");
        }
        let down = preflight_error(&PreflightError::Servers("timeout".into()));
        assert_eq!(down, "Los servidores no responden: timeout");
    }
    #[test]
    fn an_old_iso_is_explained() {
        for error in [
            "error: glibc: signature from \"A <a@b.c>\" is unknown trust\n",
            "error: failed to commit transaction (invalid or corrupted package (PGP signature))\n",
        ] {
            let text = step_error(&stopped("pacstrap", error));
            assert!(text.contains("bajá la actual de cachyos.org"), "{text}");
        }
        let damaged =
            "error: failed to commit transaction (invalid or corrupted package (checksum))\n";
        assert!(!step_error(&stopped("pacstrap", damaged)).contains("bajá la actual"));
    }
}
