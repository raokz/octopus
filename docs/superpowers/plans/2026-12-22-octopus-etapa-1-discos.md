# Octopus, etapa 1: discos. Plan de implementación

> **Estado:** aprobado por el usuario el 22/12/2026, con ejecución directa. Terminado el mismo día en la rama `stage-1-disks`, en Arch sobre WSL2. Falta el control en la PC con `--dry-run`, desde CachyOS. Resultados: `docs/stage-1-results.md`.
>
> **Para quien lo ejecute:** SUB-SKILL REQUERIDA: `superpowers:executing-plans`. Los pasos usan casillas (`- [ ]`).

**Objetivo:** la pantalla de discos completa de Octopus, con reglas, candado de Windows, deshacer y resumen, que aplica los cambios en discos virtuales y se niega a tocar discos reales.

**Arquitectura:** `octopus-core` son funciones puras: convierte lo que hay en los discos y lo que se elige en una lista de operaciones. `octopus-system` lee discos y ejecuta esa lista. `octopus` son las pantallas. El resumen y el ejecutor reciben la misma lista.

**Tecnología:** Rust 1.100.1, `ratatui` 0.30.2, `crossterm` 0.29.0, `serde` 1, `serde_json` 1, `thiserror` 2, `clap` 4; en pruebas `proptest` 1.12, `insta` 1.49, `tempfile` 3. Herramientas: `sfdisk`, `lsblk`, `blkid`, `wipefs`, `smartctl`, `mkfs.*`, `virtme-ng`.

**Diseño:** `docs/superpowers/specs/2026-12-22-octopus-design.md`, secciones 4, 5, 7, 8 y 9.

## Restricciones generales

- Se ejecuta en Linux (CachyOS, o Arch en WSL2), en `~/octopus`, rama `stage-1-disks`. No en Windows.
- Todo el código en inglés: identificadores, comentarios, errores internos y commits. Los textos de la pantalla van en español, todos en `crates/octopus/src/text.rs`.
- `octopus-core` no lee archivos, no lanza procesos y no depende de `octopus-system`.
- Los comandos se lanzan con argumentos separados. Nunca `sh -c`.
- `sfdisk` se llama siempre con `--wipe never --wipe-partitions never`. El guion que recibe describe la tabla entera, así que para `sfdisk` todas las particiones son "nuevas": con `always` borraría también las que se conservan. Las firmas viejas se limpian aparte, con `wipefs`, y solo en particiones creadas o formateadas.
- En esta etapa `apply` solo acepta discos `/dev/vd*` dentro de una máquina virtual. No hay opción para saltearlo.
- Tamaños en GiB mostrados como "GB". Alineación de 1 MiB. Mínimos: `/` 30 GiB; `/boot` 1 GiB, con aviso por debajo de 4 GiB.
- No se copia código de CachyOS, Calamares ni archinstall.

## Foco de revisión

Lo que el diseño da por hecho y es más probable que falle en uso real. Cada línea tiene su prueba en la tarea indicada.

1. Nombres de partición con comillas, barras o acentos: se conservan idénticos al reescribir la tabla (tarea 5).
2. Discos con sectores de 4096 bytes: tamaños y alineación correctos (tarea 2).
3. Numeración con huecos o en distinto orden que en el disco: cada partición conserva su número (tarea 5).
4. El disco cambió entre la pantalla y la confirmación: no se escribe nada (tarea 8).
5. Dos discos del mismo modelo, o uno sin número de serie: la confirmación no puede ser ambigua (tarea 4).

## Archivos

| Archivo | Responsabilidad |
|---|---|
| `crates/octopus-core/src/size.rs` | Leer y mostrar tamaños |
| `crates/octopus-core/src/disk.rs` | Lo que hay: `Disk`, `Table`, `Partition`, `FsKind` |
| `crates/octopus-core/src/draft.rs` | Lo que se quiere: ediciones y espacio libre |
| `crates/octopus-core/src/history.rs` | Deshacer y rehacer |
| `crates/octopus-core/src/rules.rs` | Qué falta o está mal |
| `crates/octopus-core/src/confirm.rs` | Frase de confirmación |
| `crates/octopus-core/src/ops.rs` | Lista de operaciones y guion de `sfdisk` |
| `crates/octopus-core/src/fixtures.rs` | Discos de ejemplo, con la característica `fixtures` |
| `crates/octopus-system/src/runner.rs` | `CommandRunner`, real y falso |
| `crates/octopus-system/src/probe.rs` | Leer los discos |
| `crates/octopus-system/src/peek.rs` | Mirar adentro sin escribir; detectar Windows |
| `crates/octopus-system/src/apply.rs` | Ejecutar, comprobar y restaurar |
| `crates/octopus/src/{main,app,text}.rs` | Entrada, estado y textos |
| `crates/octopus/src/screens/{disks,dialogs,summary}.rs` | Dibujo |
| `vm/run.sh`, `crates/octopus-system/tests/vm.rs` | Pruebas en máquina virtual |

---

### Tarea 1: proyecto y tamaños

**Archivos:** crear `Cargo.toml`, `rust-toolchain.toml` (canal `1.100.1`), `justfile`, `.gitignore`, los tres crates, `crates/octopus-core/src/size.rs`.

**Produce:**

```rust
pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;
pub enum SizeSpec { Bytes(u64), Percent(u8), Rest }
pub enum SizeError { Empty, NotANumber, Zero, PercentOutOfRange, UnknownUnit }
pub fn parse_size(input: &str) -> Result<SizeSpec, SizeError>;
pub fn format_size(bytes: u64) -> String;
```

- [ ] **Paso 1: herramientas y repositorio**

```bash
sudo pacman -S --needed rustup just smartmontools dosfstools ntfs-3g ntfsprogs xfsprogs btrfs-progs qemu-base virtiofsd virtme-ng
rustup toolchain install 1.100.1
git clone https://github.com/raokz/octopus.git ~/octopus && cd ~/octopus
git switch -c stage-1-disks
```

Esperado: `git branch --show-current` imprime `stage-1-disks`. Todos están en los repositorios de Arch al 22/12/2026.

- [ ] **Paso 2: prueba que falla**, en `size.rs`:

```rust
#[test]
fn parses_sizes() {
    assert_eq!(parse_size("4G"), Ok(SizeSpec::Bytes(4_294_967_296)));
    assert_eq!(parse_size("1,5 GB"), Ok(SizeSpec::Bytes(1_610_612_736)));
    assert_eq!(parse_size("1.5g"), Ok(SizeSpec::Bytes(1_610_612_736)));
    assert_eq!(parse_size("512M"), Ok(SizeSpec::Bytes(536_870_912)));
    assert_eq!(parse_size("50%"), Ok(SizeSpec::Percent(50)));
    assert_eq!(parse_size("resto"), Ok(SizeSpec::Rest));
}
#[test]
fn rejects_bad_sizes() {
    assert_eq!(parse_size("  "), Err(SizeError::Empty));
    assert_eq!(parse_size("0G"), Err(SizeError::Zero));
    assert_eq!(parse_size("-1G"), Err(SizeError::NotANumber));
    assert_eq!(parse_size("120%"), Err(SizeError::PercentOutOfRange));
    assert_eq!(parse_size("4X"), Err(SizeError::UnknownUnit));
    assert_eq!(parse_size("4"), Err(SizeError::UnknownUnit)); // a bare number is ambiguous
}
#[test]
fn formats_like_windows() {
    assert_eq!(format_size(200 * MIB), "200 MB");
    assert_eq!(format_size(4 * GIB), "4 GB");
    assert_eq!(format_size(1_953_525_168 * 512), "931,5 GB");
}
```

- [ ] **Paso 3:** `cargo test -p octopus-core size`. Esperado: no compila, `parse_size` no existe.
- [ ] **Paso 4: implementar.** Unidades `M`, `MB`, `G`, `GB`, `T`, `TB`, sin distinguir mayúsculas, con coma o punto. Debajo de 1 GiB se muestra en MB sin decimales; desde ahí, un decimal que se omite si es cero.
- [ ] **Paso 5:** `cargo test -p octopus-core size`. Esperado: 3 pruebas pasan.
- [ ] **Paso 6:** `justfile` con `test` (`cargo test --workspace`), `lint` (`cargo clippy --workspace --all-targets -- -D warnings` y `cargo fmt --check`) y `vm` (`vm/run.sh`). `just lint` pasa. Crear `.github/workflows/test.yml`: en cada `push`, `ubuntu-latest`, instala la versión fijada de Rust y corre las mismas dos órdenes, con permisos `contents: read`. Commit: `feat(core): parse and format sizes`.

---

### Tarea 2: modelo de discos, espacio libre y ediciones

**Archivos:** crear `disk.rs`, `draft.rs`, `fixtures.rs`.

**Consume:** `SizeSpec`, `MIB`, `GIB`.

**Produce:**

```rust
// disk.rs: derive Clone, Debug, PartialEq, Eq, Serialize, Deserialize everywhere
pub enum FsKind { Btrfs, Ext4, Xfs, Vfat, Swap, Ntfs, Exfat, Other(String) }
pub enum DiskKind { Nvme, Ssd, Hdd }
pub enum Health { Good, Failing, Unknown }
pub enum TableKind { Gpt, Mbr, Missing }
pub enum LockReason { WindowsBoot, WindowsReserved, WindowsSystem, WindowsRecovery, Unreadable }
pub struct DiskId { pub model: String, pub serial: Option<String>, pub size_bytes: u64 }
pub struct Partition {
    pub number: u32, pub start: u64, pub size: u64,        // in sectors
    pub type_id: String, pub uuid: Option<String>, pub name: Option<String>, pub attrs: Option<String>,
    pub fs: Option<FsKind>, pub label: Option<String>, pub lock: Option<LockReason>,
}
pub struct Table { pub kind: TableKind, pub label_id: Option<String>, pub first_lba: u64, pub last_lba: u64, pub partitions: Vec<Partition> }
pub struct Disk { pub id: DiskId, pub path: String, pub sector_size: u64, pub kind: DiskKind, pub removable: bool, pub health: Health, pub table: Table }
pub const TYPE_ESP: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
pub const TYPE_LINUX: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
pub const TYPE_SWAP: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";

// draft.rs
pub enum Action { Keep, Format, Create }
pub struct PartDraft { pub part: Partition, pub action: Action, pub fs: Option<FsKind>, pub mount: Option<String>, pub label: Option<String> }
pub struct FreeSpace { pub start: u64, pub size: u64 }     // in sectors, aligned to 1 MiB
pub struct NewPart { pub size: SizeSpec, pub fs: FsKind, pub mount: Option<String>, pub label: Option<String> }
pub struct DiskDraft { pub disk: Disk, pub new_table: bool, pub parts: Vec<PartDraft>, pub deleted: Vec<Partition>, pub unlocked: BTreeSet<u32> }
pub struct Draft { pub disks: Vec<DiskDraft> }
pub enum EditError { Locked, NoSuchPartition, DoesNotFit, TooSmall, NeedsGpt, NotFormattable, BadMount, WrongPhrase }
impl Draft { pub fn from_disks(disks: Vec<Disk>) -> Self; }
impl DiskDraft {
    pub fn free_spaces(&self) -> Vec<FreeSpace>;
    pub fn create(&mut self, at: &FreeSpace, new: NewPart) -> Result<u32, EditError>; // returns the number
    pub fn edit_new(&mut self, number: u32, new: NewPart) -> Result<(), EditError>;    // only Action::Create
    pub fn delete(&mut self, number: u32) -> Result<(), EditError>;
    pub fn format(&mut self, number: u32, fs: FsKind, label: Option<String>) -> Result<(), EditError>;
    pub fn keep(&mut self, number: u32) -> Result<(), EditError>;
    pub fn set_mount(&mut self, number: u32, mount: Option<String>) -> Result<(), EditError>;
    pub fn replace_table(&mut self) -> Result<(), EditError>;
    pub fn unlock(&mut self, number: u32, phrase: &str) -> Result<(), EditError>;      // phrase: "WINDOWS"
}
```

- [ ] **Paso 1: discos de ejemplo.** `fixtures::windows_nvme()`: Corsair MP600, serie `TEST0001`, `/dev/nvme0n1`, sector 512, 1 953 525 168 sectores, `first_lba` 34, `last_lba` 1 953 525 134, y cuatro particiones con candado:

| N | Inicio | Tamaño | Formato | Candado |
|---|---|---|---|---|
| 1 | 2048 | 409600 | Vfat, tipo `TYPE_ESP` | `WindowsBoot` |
| 2 | 411648 | 32768 | ninguno | `WindowsReserved` |
| 3 | 444416 | 509607936 | Ntfs | `WindowsSystem` |
| 4 | 510052352 | 1843200 | Ntfs | `WindowsRecovery` |

`fixtures::home_hdd()`: ST1000LM014, `/dev/sda`, mismo tamaño, una partición Ext4 desde 2048 hasta 1 953 523 712.

- [ ] **Paso 2: pruebas que fallan**, en `draft.rs`:

```rust
#[test]
fn finds_free_space_after_windows() {
    let d = draft(windows_nvme());
    assert_eq!(d.free_spaces(), vec![FreeSpace { start: 511_895_552, size: 1_441_628_160 }]);
}
#[test]
fn creates_boot_and_root() {
    let mut d = draft(windows_nvme());
    let gap = d.free_spaces()[0].clone();
    assert_eq!(d.create(&gap, new("4G", FsKind::Vfat, "/boot")), Ok(5));
    let gap = d.free_spaces()[0].clone();
    assert_eq!(gap.start, 520_284_160);
    assert_eq!(d.create(&gap, new("resto", FsKind::Btrfs, "/")), Ok(6));
    assert_eq!(part(&d, 6).part.size, 1_433_239_552);
    assert_eq!(part(&d, 5).part.type_id, TYPE_ESP);
    assert!(d.free_spaces().is_empty());
}
#[test]
fn percent_is_of_the_chosen_gap() {
    let mut d = draft(windows_nvme());
    let gap = d.free_spaces()[0].clone();
    d.create(&gap, new("50%", FsKind::Ext4, "/")).unwrap();
    assert_eq!(part(&d, 5).part.size, 720_814_080);
}
#[test]
fn works_with_4k_sectors() {
    let mut d = draft(empty_4k_disk()); // 100 GiB, sector 4096, first_lba 6, last_lba 26_214_394
    let gap = d.free_spaces()[0].clone();
    assert_eq!(gap.start, 256);
    d.create(&gap, new("4G", FsKind::Vfat, "/boot")).unwrap();
    assert_eq!(part(&d, 1).part.size, 1_048_576);
}
#[test]
fn locked_partitions_resist() {
    let mut d = draft(windows_nvme());
    assert_eq!(d.delete(3), Err(EditError::Locked));
    assert_eq!(d.format(3, FsKind::Ext4, None), Err(EditError::Locked));
    assert_eq!(d.replace_table(), Err(EditError::Locked));
    assert_eq!(d.unlock(3, "windows"), Err(EditError::WrongPhrase));
    d.unlock(3, "WINDOWS").unwrap();
    assert_eq!(d.delete(3), Ok(()));
    assert_eq!(d.replace_table(), Err(EditError::Locked)); // 1, 2 and 4 are still locked
}
#[test]
fn existing_partitions_start_as_keep() {
    assert!(draft(windows_nvme()).parts.iter().all(|p| p.action == Action::Keep && p.mount.is_none()));
}
#[test]
fn deleting_a_new_partition_leaves_no_trace() {
    let mut d = draft(windows_nvme());
    let before = d.clone();
    let gap = d.free_spaces()[0].clone();
    let n = d.create(&gap, new("4G", FsKind::Vfat, "/boot")).unwrap();
    d.delete(n).unwrap();
    assert_eq!(d, before);
}
#[test]
fn a_new_partition_can_be_edited_in_place() {
    let mut d = draft(windows_nvme());
    let gap = d.free_spaces()[0].clone();
    let n = d.create(&gap, new("4G", FsKind::Ext4, "/")).unwrap();
    d.edit_new(n, new("40G", FsKind::Btrfs, "/")).unwrap();
    assert_eq!((part(&d, n).part.start, part(&d, n).part.size), (511_895_552, 83_886_080));
    assert_eq!(d.edit_new(n, new("900G", FsKind::Btrfs, "/")), Err(EditError::DoesNotFit));
    assert_eq!(part(&d, n).part.size, 83_886_080); // a failed edit changes nothing
    assert_eq!(d.edit_new(1, new("1G", FsKind::Vfat, "/boot")), Err(EditError::Locked));
}
#[test]
fn system_paths_are_rejected_as_mounts() {
    let mut d = draft(home_hdd());
    for bad in ["/etc", "/usr/share", "/dev", "/proc", "/sys", "/run", "home", "/a/../b", "/mnt/x y"] {
        assert_eq!(d.set_mount(1, Some(bad.into())), Err(EditError::BadMount), "{bad}");
    }
    assert_eq!(d.set_mount(1, Some("/mnt/datos".into())), Ok(()));
}
#[test]
fn mbr_disks_need_a_new_table_to_create() {
    let mut d = draft(mbr_disk()); // one ext4 partition, free space after it
    let gap = d.free_spaces()[0].clone();
    assert_eq!(d.create(&gap, new("10G", FsKind::Ext4, "/mnt/x")), Err(EditError::NeedsGpt));
}
```

- [ ] **Paso 3:** `cargo test -p octopus-core draft`. Esperado: no compila.
- [ ] **Paso 4: implementar.** El número nuevo es el menor libre desde 1. `edit_new` puede crecer hasta ocupar el hueco que tiene detrás, sin mover su inicio. Los huecos se redondean hacia adentro a 1 MiB y los menores de 1 MiB se descartan. El tipo sale del uso: `/boot` es `TYPE_ESP`, swap es `TYPE_SWAP`, el resto `TYPE_LINUX`; `set_mount` y `edit_new` lo recalculan solo en particiones nuevas. `NotFormattable` para Ntfs, Exfat y Other. Rutas prohibidas, ellas y lo que cuelga: `/etc /usr /bin /sbin /lib /lib64 /dev /proc /sys /run /root /tmp`. Una ruta válida empieza con `/` y usa solo letras, números, `.`, `_`, `-` y `/`, sin `..`. `/var`, `/opt` y `/srv` se permiten.
- [ ] **Paso 5:** `cargo test -p octopus-core draft`. Esperado: 10 pruebas pasan. Commit: `feat(core): model disks and draft edits`.

---

### Tarea 3: deshacer y rehacer

**Archivos:** crear `history.rs`.

**Consume:** `Draft`.

**Produce:**

```rust
pub struct History { /* private */ }
impl History {
    pub fn new(initial: Draft) -> Self;
    pub fn current(&self) -> &Draft;
    pub fn edit<T>(&mut self, f: impl FnOnce(&mut Draft) -> Result<T, EditError>) -> Result<T, EditError>;
    pub fn undo(&mut self) -> bool;
    pub fn redo(&mut self) -> bool;
}
```

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test]
fn undo_crosses_disks() {
    let mut h = History::new(Draft::from_disks(vec![windows_nvme(), home_hdd()]));
    let start = h.current().clone();
    h.edit(|d| d.disks[0].unlock(4, "WINDOWS")).unwrap();
    h.edit(|d| d.disks[1].set_mount(1, Some("/home".into()))).unwrap();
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
    h.edit(|d| d.disks[0].set_mount(1, Some("/home".into()))).unwrap();
    h.undo();
    h.edit(|d| d.disks[0].set_mount(1, Some("/mnt/datos".into()))).unwrap();
    assert!(!h.redo());
}
```

- [ ] **Paso 2:** `cargo test -p octopus-core history`. Esperado: no compila.
- [ ] **Paso 3: implementar** con dos pilas de copias completas de `Draft`. `edit` trabaja sobre una copia y la guarda solo si salió bien.
- [ ] **Paso 4:** misma orden. Esperado: 3 pruebas pasan. Commit: `feat(core): undo and redo`.

---

### Tarea 4: reglas y confirmación

**Archivos:** crear `rules.rs`, `confirm.rs`.

**Consume:** `Draft`, `Action`, `DiskId`.

**Produce:**

```rust
pub enum Severity { Blocker, Warning }
pub enum Problem {
    NoRoot, ManyRoots, RootFs, RootTooSmall,
    NoBoot, ManyBoots, BootFs, BootType, BootTooSmall, BootBelowRecommended, BootIsWindows,
    HomeFs, DuplicateMount(String), WindowsMountMustBeReadOnly { disk: usize, number: u32 },
    DiskFailing { disk: usize }, RootNeedsFormat,
}
impl Problem { pub fn severity(&self) -> Severity; }
pub fn check(draft: &Draft) -> Vec<Problem>;
pub fn can_continue(draft: &Draft) -> bool;               // no Blocker

pub struct Loss { pub disk: usize, pub number: u32, pub deleted: bool }
pub fn losses(draft: &Draft) -> Vec<Loss>;
pub fn confirmation_phrase(draft: &Draft) -> String;
```

- [ ] **Paso 1: pruebas que fallan.** `ready()` arma el caso de esta PC: `/boot` de 4 GiB y `/` en el resto del NVMe, `/home` conservado en el HDD.

```rust
#[test]
fn this_pc_is_ready() { assert_eq!(check(&ready()), vec![]); }

#[test]
fn each_rule_has_its_problem() {
    let cases: Vec<(&str, fn(&mut Draft), Problem)> = vec![
        ("no root", |d| drop_mount(d, "/"), Problem::NoRoot),
        ("two roots", |d| mount_home_as(d, "/"), Problem::ManyRoots),
        ("small root", |d| resize_root(d, "29G"), Problem::RootTooSmall),
        ("fat root", |d| refs_root(d, FsKind::Vfat), Problem::RootFs),
        ("no boot", |d| drop_mount(d, "/boot"), Problem::NoBoot),
        ("ext4 boot", |d| refs_boot(d, FsKind::Ext4), Problem::BootFs),
        ("tiny boot", |d| resize_boot(d, "900M"), Problem::BootTooSmall),
        ("small boot", |d| resize_boot(d, "2G"), Problem::BootBelowRecommended),
        ("windows boot", |d| use_windows_esp(d), Problem::BootIsWindows),
        ("failing disk", |d| d.disks[1].disk.health = Health::Failing, Problem::DiskFailing { disk: 1 }),
    ];
    for (name, change, expected) in cases {
        let mut d = ready();
        change(&mut d);
        assert!(check(&d).contains(&expected), "{name}: {:?}", check(&d));
    }
}
#[test]
fn keeping_an_old_root_is_blocked() { /* home_hdd partition kept and mounted at "/", no other root */
    assert!(check(&kept_root()).contains(&Problem::RootNeedsFormat));
}
#[test]
fn warnings_do_not_block() {
    let mut d = ready();
    resize_boot(&mut d, "2G");
    assert!(can_continue(&d));
}
#[test]
fn phrase_depends_on_what_is_lost() {
    assert_eq!(confirmation_phrase(&ready()), "INSTALAR");
    let mut d = ready();
    d.disks[1].format(1, FsKind::Ext4, None).unwrap();
    assert_eq!(confirmation_phrase(&d), "BORRAR ST1000LM014");
}
#[test]
fn phrase_is_never_ambiguous() {
    // same model twice: serials "ABCD1234" and "ABCD9876"; only the second loses data
    assert_eq!(confirmation_phrase(&twins()), "BORRAR ST1000LM014 9876");
    // same model twice, no serial numbers: fall back to the device name
    assert_eq!(confirmation_phrase(&twins_without_serial()), "BORRAR ST1000LM014 sdb");
}
```

- [ ] **Paso 2:** `cargo test -p octopus-core`. Esperado: no compila.
- [ ] **Paso 3: implementar.** `/home` acepta Btrfs, Ext4 y Xfs. Una NTFS con `WindowsSystem` montada da `WindowsMountMustBeReadOnly`, que es un aviso: se monta solo para leer. Son avisos ese, `BootBelowRecommended` y `DiskFailing`; el resto bloquea. Con varios discos afectados la frase los une con un espacio, en el orden de la pantalla. Un disco sin modelo usa su nombre de dispositivo.
- [ ] **Paso 4:** `cargo test -p octopus-core`. Esperado: 22 pruebas pasan. Commit: `feat(core): disk rules and confirmation`.

---

### Tarea 5: lista de operaciones

**Archivos:** crear `ops.rs`; prueba `crates/octopus-core/tests/properties.rs`; prueba `crates/octopus-core/tests/sfdisk_image.rs`.

**Consume:** `Draft`, `Disk`, `losses`.

**Produce:**

```rust
pub enum Operation {
    WriteTable { disk: DiskId, path: String, script: String, new_table: bool },
    WipeSignatures { path: String, number: u32 },
    Format { path: String, number: u32, fs: FsKind, label: Option<String> },
}
pub fn operations(draft: &Draft) -> Vec<Operation>;
pub fn table_script(disk: &DiskDraft) -> String;
pub fn partition_node(disk_path: &str, number: u32) -> String;
```

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test]
fn partition_nodes() {
    assert_eq!(partition_node("/dev/nvme0n1", 5), "/dev/nvme0n1p5");
    assert_eq!(partition_node("/dev/sda", 1), "/dev/sda1");
    assert_eq!(partition_node("/dev/vda", 2), "/dev/vda2");
}
#[test]
fn nothing_changed_means_no_operations() {
    assert_eq!(operations(&Draft::from_disks(vec![windows_nvme(), home_hdd()])), vec![]);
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
    assert!(matches!(&ops[0], Operation::WriteTable { path, new_table: false, .. } if path == "/dev/nvme0n1"));
}
#[test]
fn script_keeps_every_field() { insta::assert_snapshot!(table_script(&ready().disks[0])); }
#[test]
fn names_are_escaped() {
    let mut disk = home_hdd();
    disk.table.partitions[0].name = Some("dátos \"viejos\" \\ 1".into());
    assert!(table_script(&changed(disk)).contains(r#"name="dátos \x22viejos\x22 \x5c 1""#));
}
```

El guion esperado empieza así y sigue con una línea por partición, ordenadas por número:

```
label: gpt
label-id: <la del disco>
device: /dev/nvme0n1
unit: sectors
first-lba: 34
last-lba: 1953525134
sector-size: 512

/dev/nvme0n1p1 : start=2048, size=409600, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=<…>, name="<…>", attrs="<…>"
```

Los campos que no existen se omiten. Una tabla nueva omite `label-id`, `first-lba` y `last-lba`.

- [ ] **Paso 2: propiedad que falla**, en `properties.rs`, con 2000 casos. Genera un disco con hasta 12 particiones, con huecos en la numeración y orden distinto al del disco, y hasta 20 ediciones al azar:

```rust
proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]
    #[test]
    fn kept_partitions_are_never_touched((disk, edits) in disk_and_edits()) {
        let draft = apply_all(disk.clone(), edits);
        let ops = operations(&draft);
        for kept in draft.disks[0].parts.iter().filter(|p| p.action == Action::Keep) {
            let original = disk.table.partitions.iter().find(|p| p.number == kept.part.number).unwrap();
            prop_assert_eq!(&kept.part, original);
            prop_assert!(!touches(&ops, kept.part.number));          // no wipe, no format
            prop_assert!(script_line_matches(&ops, original));       // same start, size, uuid, name, attrs
        }
        prop_assert!(no_overlaps_and_inside_bounds(&draft.disks[0]));
        prop_assert!(new_partitions_are_aligned(&draft.disks[0]));
    }
}
```

- [ ] **Paso 3: prueba con `sfdisk` de verdad, sin ser root**, en `sfdisk_image.rs`. `sfdisk` trabaja sobre archivos comunes. Crea una imagen vacía de 64 GiB (`File::set_len`, no ocupa espacio), le escribe una tabla con las particiones 1, 2, 5 y 3 en ese orden físico, la 2 con nombre `dátos "viejos" \ 1` y la 3 con `attrs="RequiredPartition GUID:63"`. Lee la tabla con `sfdisk --json`, arma un `Draft`, crea una partición en el hueco, escribe el guion con `sfdisk --wipe never --wipe-partitions never <imagen>` y vuelve a leer.

```rust
assert_eq!(after.partitions_except(new_number), before.partitions);
assert_eq!(after.label_id, before.label_id);
assert_eq!(new_number, 4); // the free number, not the last one
```

- [ ] **Paso 4:** `cargo test -p octopus-core`. Esperado: no compila.
- [ ] **Paso 5: implementar.** Por disco: `WriteTable` solo si se creó, borró o reemplazó la tabla; después `WipeSignatures` y `Format` de cada partición creada o formateada. En nombres, `"`, `\` y los caracteres de control se escriben `\xHH`.
- [ ] **Paso 6:** `cargo insta review` y comparar el guion con el formato de arriba, línea por línea. `cargo test -p octopus-core`. Esperado: 30 pruebas pasan. Si el nombre no vuelve idéntico, el error está en el escape: se corrige hasta que `sfdisk` lo devuelva igual. Commit: `feat(core): derive disk operations`.

---

### Tarea 6: leer los discos

**Archivos:** crear `runner.rs`, `probe.rs`, `crates/octopus-system/tests/data/*.json`.

**Consume:** tipos de `disk.rs`.

**Produce:**

```rust
pub struct Cmd { pub program: String, pub args: Vec<String>, pub stdin: Option<Vec<u8>> }
pub struct Output { pub status: i32, pub stdout: String, pub stderr: String }
pub enum RunError { NotFound(String), Io(String), Failed { cmd: String, status: i32, stderr: String } }
pub trait CommandRunner: Send + Sync {
    fn run(&self, cmd: &Cmd) -> Result<Output, RunError>;            // any exit status is Ok
    fn check(&self, cmd: &Cmd) -> Result<Output, RunError>;          // non-zero is Failed; default method
}
pub struct RealRunner;                                               // sets LC_ALL=C
pub struct FakeRunner { /* scripted answers, records calls */ }

pub struct Probe { pub disks: Vec<Disk>, pub hidden_boot_disk: Option<String> }
pub fn probe(runner: &dyn CommandRunner) -> Result<Probe, RunError>;
```

- [ ] **Paso 1: datos reales.** Guardar en `tests/data/` la salida de estos comandos en esta PC, cambiando los números de serie por `TEST0001` y `TEST0002`:

```bash
lsblk --json --bytes --output NAME,PATH,TYPE,SIZE,MODEL,SERIAL,TRAN,ROTA,RM,LOG-SEC,PTTYPE,FSTYPE,LABEL,PKNAME
sudo sfdisk --json /dev/nvme0n1
sudo smartctl --json --health /dev/nvme0n1
```

Más dos a mano: `boot_ventoy.json`, la salida de `lsblk --json --inverse` para un dispositivo `dm` cuyo padre es `sdb1` y su abuelo `sdb`; y `boot_direct.json`, con `sdb1` y `sdb`.

- [ ] **Paso 2: pruebas que fallan**, con `FakeRunner`:

```rust
#[test] fn reads_this_pc() { /* two disks, models, sizes, partition numbers, starts and filesystems equal the recorded files */ }
#[test] fn hides_the_boot_stick_under_ventoy() { assert_eq!(probe_with("boot_ventoy.json").hidden_boot_disk.as_deref(), Some("/dev/sdb")); }
#[test] fn hides_the_boot_stick_written_directly() { assert_eq!(probe_with("boot_direct.json").hidden_boot_disk.as_deref(), Some("/dev/sdb")); }
#[test] fn skips_loop_zram_optical_and_card_readers_without_media() { /* sizes 0 and types loop, rom */ }
#[test] fn a_disk_without_table_is_missing_not_an_error() { /* sfdisk exits 1: TableKind::Missing, no partitions */ }
#[test] fn smart_failure_is_reported() { /* smart_status.passed == false: Health::Failing; no smartctl: Unknown */ }
```

- [ ] **Paso 3:** `cargo test -p octopus-system probe`. Esperado: no compila.
- [ ] **Paso 4: implementar.** El USB de arranque se busca con `findmnt --noheadings --output SOURCE /run/archiso/bootmnt` y subiendo con `lsblk --inverse` hasta el elemento de tipo `disk`. Si `findmnt` no encuentra nada, no se oculta ninguno. `smartctl` usa su código de salida como máscara de bits: se lee el JSON aunque no sea cero. Tablas `dos` son `Mbr`. `Missing` recibe `first_lba` y `last_lba` calculados para GPT.
- [ ] **Paso 5:** `cargo test -p octopus-system probe`. Esperado: 6 pruebas pasan. Commit: `feat(system): probe disks`.

---

### Tarea 7: mirar adentro y detectar Windows

**Archivos:** crear `peek.rs`.

**Consume:** `CommandRunner`, `Partition`, `partition_node`.

**Produce:**

```rust
pub struct PeekResult { pub entries: Vec<String>, pub used_bytes: u64, pub total_bytes: u64, pub is_windows: bool, pub has_microsoft_boot: bool }
pub enum PeekError { InUse, Unsupported, Mount(String), StillReadOnly(String) }
pub fn peek(runner: &dyn CommandRunner, node: &str, fs: &FsKind, mount_dir: &Path) -> Result<PeekResult, PeekError>;
pub fn detect_locks(runner: &dyn CommandRunner, disks: &mut [Disk], mount_dir: &Path);
```

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test]
fn mounts_without_replaying_the_journal() {
    for (fs, options) in [
        (FsKind::Ext4, "ro,nosuid,nodev,noexec,noload"),
        (FsKind::Xfs, "ro,nosuid,nodev,noexec,norecovery"),
        (FsKind::Btrfs, "ro,nosuid,nodev,noexec,rescue=nologreplay"),
        (FsKind::Vfat, "ro,nosuid,nodev,noexec"),
        (FsKind::Ntfs, "ro,nosuid,nodev,noexec"),
    ] {
        let calls = peek_calls(fs);
        assert_eq!(calls[1], "blockdev --getro /dev/vdb1");
        assert_eq!(calls[2], "blockdev --setro /dev/vdb1");
        assert!(calls[3].contains(options));
        assert_eq!(calls[calls.len() - 2..], ["umount /mnt/peek", "blockdev --setrw /dev/vdb1"]);
    }
}
#[test] fn a_mounted_partition_is_left_alone() { /* findmnt finds it: InUse, and blockdev is never called */ }
#[test] fn an_already_read_only_device_stays_read_only() { /* getro prints 1: no setrw at the end */ }
#[test] fn cleans_up_when_mount_fails() { /* mount exits 32: setrw still runs, error is Mount */ }
#[test] fn windows_partitions_get_locks() { /* the four locks of windows_nvme(), from type GUIDs and folders */ }
#[test] fn unreadable_ntfs_is_locked_too() { /* peek fails on NTFS or ESP: LockReason::Unreadable */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system peek`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Primero `findmnt --source <nodo>`. La limpieza va en un `Drop`. Tipos: reservada `E3C9E316-0B5C-4DB8-817D-F92DF00215AE`, recuperación `DE94BBA4-06D1-4D40-A16A-BFD50179D6AC`. `WindowsBoot` es una ESP con `EFI/Microsoft`; `WindowsSystem`, una NTFS con `Windows/System32`; la comparación ignora mayúsculas. Se listan hasta 200 entradas de la raíz, sin entrar en carpetas. El tipo NTFS se monta con `-t ntfs3`.
- [ ] **Paso 4:** misma orden. Esperado: 6 pruebas pasan. Commit: `feat(system): peek without writing and lock windows`.

---

### Tarea 8: aplicar los cambios

**Archivos:** crear `apply.rs`.

**Consume:** `Operation`, `Disk`, `probe`, `CommandRunner`.

**Produce:**

```rust
pub enum Progress { Checking, BackingUp { path: String }, WritingTable { path: String }, Formatting { node: String }, Verifying }
pub struct Applied { pub backups: Vec<(String, PathBuf)> }
pub enum ApplyError {
    NotVirtual, DisksChanged { path: String }, Rejected { path: String, reason: String },
    Table { path: String, reason: String, written: Vec<String> },
    Format { node: String, reason: String }, KeptPartitionChanged { path: String, number: u32 },
}
impl ApplyError { pub fn can_restore(&self) -> bool; }   // true only for Table and KeptPartitionChanged
pub fn apply(runner: &dyn CommandRunner, expected: &[Disk], ops: &[Operation], backup_dir: &Path, progress: &mut dyn FnMut(Progress)) -> Result<Applied, ApplyError>;
pub fn restore(runner: &dyn CommandRunner, path: &str, backup: &Path) -> Result<(), RunError>;
```

- [ ] **Paso 1: pruebas que fallan**, con `FakeRunner`:

```rust
#[test] fn refuses_outside_a_vm() { /* systemd-detect-virt --vm exits 1: NotVirtual, and it is the only call */ }
#[test] fn refuses_non_virtual_disks() { /* inside a vm but path /dev/nvme0n1: NotVirtual */ }
#[test] fn refuses_when_the_disk_changed() {
    // the second probe returns one partition more, another serial, or another start
    for changed in changed_probes() {
        let (result, calls) = apply_with(changed);
        assert!(matches!(result, Err(ApplyError::DisksChanged { .. })));
        assert!(calls.iter().all(|c| !writes(c)));
    }
}
#[test] fn every_script_is_tried_before_any_is_written() {
    // two disks, the second rejected by --no-act: nothing is written to the first
    let (result, calls) = apply_two_disks_second_rejected();
    assert!(matches!(result, Err(ApplyError::Rejected { .. })));
    assert!(calls.iter().all(|c| !writes(c)));
}
#[test] fn never_wipes_partitions_through_sfdisk() {
    for c in sfdisk_writes(&apply_ready().1) {
        assert!(c.contains("--wipe never --wipe-partitions never"), "{c}");
    }
}
#[test] fn formats_only_after_all_tables_are_verified() { /* order: tables, udevadm settle, re-probe, wipefs + mkfs */ }
#[test] fn restore_is_offered_only_before_formatting() {
    assert!(table_error().can_restore());
    assert!(!format_error().can_restore());
}
```

- [ ] **Paso 2:** `cargo test -p octopus-system apply`. Esperado: no compila.
- [ ] **Paso 3: implementar**, en este orden:

| Orden | Acción | Comando |
|---|---|---|
| 1 | Máquina virtual y rutas `/dev/vd` | `systemd-detect-virt --vm` |
| 2 | Volver a leer y comparar identidad y tabla | `probe` |
| 3 | Copia de cada tabla | `sfdisk --dump <disco>`, a `backup_dir` |
| 4 | Ensayo de todos los guiones | `sfdisk --no-act --wipe never --wipe-partitions never <disco>` |
| 5 | Escritura, un disco por vez | `sfdisk --lock=yes --wipe never --wipe-partitions never <disco>` |
| 6 | Espera y comprobación: lo conservado es idéntico | `udevadm settle`, `probe` |
| 7 | Limpieza y formato | `wipefs --all <nodo>` y la tabla de abajo |

| Formato | Comando |
|---|---|
| Vfat | `mkfs.fat -F 32 [-n ETIQUETA] <nodo>` |
| Ext4 | `mkfs.ext4 -q -F [-L etiqueta] <nodo>` |
| Btrfs | `mkfs.btrfs -q -f [-L etiqueta] <nodo>` |
| Xfs | `mkfs.xfs -q -f [-L etiqueta] <nodo>` |
| Swap | `mkswap [-L etiqueta] <nodo>` |

Una tabla nueva usa `--wipe always` en lugar de `never`, y sigue con `--wipe-partitions never`. En la prueba `never_wipes_partitions_through_sfdisk` no hay tabla nueva. Los guiones van por entrada estándar.

- [ ] **Paso 4:** `cargo test -p octopus-system`. Esperado: 19 pruebas pasan. Commit: `feat(system): apply operations to virtual disks`.

---

### Tarea 9: pantallas

**Archivos:** crear `main.rs`, `app.rs`, `text.rs`, `screens/*.rs`; pruebas en `crates/octopus/tests/screens.rs`.

**Consume:** todo lo anterior.

**Produce:**

```rust
pub enum Screen { Disks, Summary, Applying, Done, Failed }
pub enum Effect { Peek { disk: usize, number: u32 }, Rescan, Apply, Restore, OpenShell, Quit }
pub enum Msg { Key(KeyEvent), Mouse(MouseEvent), Peeked(Result<PeekResult, PeekError>), Rescanned(Result<Probe, RunError>), Progress(Progress), Applied(Result<Applied, ApplyError>) }
pub struct App { /* history, screen, focus, dialog */ }
impl App { pub fn new(probe: Probe) -> Self; pub fn update(&mut self, msg: Msg) -> Option<Effect>; }
pub fn draw(frame: &mut Frame, app: &App);
```

Teclas de la pantalla de discos:

| Tecla | Acción |
|---|---|
| Flechas, `hjkl` | Moverse; desde la tabla, `→` o `l` sigue si no falta nada |
| `Tab` | Pasar de discos a particiones |
| `n`, `e`, `d` | Nueva en el espacio libre elegido, editar, borrar |
| `v` | Mirar adentro |
| `t` | Tabla nueva, con confirmación |
| `L` | Quitar el candado, escribiendo `WINDOWS` |
| `u`, `r` | Deshacer, rehacer |
| `F5` | Volver a leer los discos; pierde los cambios y lo avisa |
| `F1`, `Esc` | Ayuda, volver |

- [ ] **Paso 1: pruebas que fallan.** Usan `ratatui::backend::TestBackend` e `insta`.

```rust
#[test] fn disks_at_80x24() { insta::assert_snapshot!(render(&app(), 80, 24)); }
#[test] fn disks_at_140x45() { insta::assert_snapshot!(render(&app(), 140, 45)); }
#[test] fn a_small_terminal_says_so() { assert!(render(&app(), 60, 15).contains("Agrandá la ventana")); }
#[test]
fn builds_this_pc_with_the_keyboard() {
    let mut a = app();
    keys(&mut a, "<Tab><End>n4G<Tab>FAT32<Tab>/boot<Enter>");
    keys(&mut a, "<End>nresto<Tab>BTRFS<Tab>/<Enter>");
    keys(&mut a, "<Tab><Down><Tab>e<Tab>/home<Enter>");
    assert_eq!(a.draft(), &ready());
}
#[test] fn cannot_continue_while_something_is_missing() { /* → on the initial app stays in Disks; the footer says "Falta" and names / and /boot */ }
#[test] fn summary_lists_every_operation() {
    let text = render(&at_summary(ready()), 140, 45);
    for expected in ["Corsair MP600", "TEST0001", "crear", "/boot", "BTRFS", "se conserva"] { assert!(text.contains(expected), "{expected}"); }
}
#[test] fn wrong_phrase_does_nothing() { assert_eq!(type_phrase(ready(), "instalar"), None); }
#[test] fn right_phrase_applies() { assert_eq!(type_phrase(ready(), "INSTALAR"), Some(Effect::Apply)); }
#[test] fn deleted_partitions_are_named_in_the_summary() { /* number, size, filesystem and label, styled red */ }
#[test] fn failure_offers_restore_only_when_possible() { /* Table error shows "Restaurar tabla"; Format error does not */ }
```

- [ ] **Paso 2:** `cargo test -p octopus`. Esperado: no compila.
- [ ] **Paso 3: implementar.** `update` no lee discos ni dibuja; los efectos corren en otro hilo y vuelven como `Msg`. Arriba de la tabla va la barra proporcional del disco. Los discos extraíbles y los que fallan llevan su aviso. Colores: borrado en rojo, creado en amarillo, conservado sin color; cada uno también lleva su palabra. Sin color real (`COLORTERM` ausente), los 16 básicos. La terminal se restaura también ante un pánico. `main` acepta `--dry-run` (muestra las operaciones y no aplica) y `--demo` (usa los discos de ejemplo). Al empezar exige ser root, salvo con `--demo`.
- [ ] **Paso 4:** `cargo insta review`, comparando con la maqueta del diseño, y `cargo test -p octopus`. Esperado: 10 pruebas pasan.
- [ ] **Paso 5:** `cargo run -p octopus -- --demo` y recorrer a mano: crear, borrar, deshacer, candado, resumen. Commit: `feat(tui): disk and summary screens`.

---

### Tarea 10: prueba en máquina virtual

**Archivos:** crear `vm/run.sh`, `crates/octopus-system/tests/vm.rs`.

**Consume:** `probe`, `detect_locks`, `peek`, `operations`, `apply`, `restore`.

- [ ] **Paso 1: el lanzador.** `vm/run.sh` crea tres imágenes vacías en una carpeta temporal (64 GiB, 40 GiB y 8 GiB, sin ocupar ese espacio), compila con `cargo test -p octopus-system --test vm --no-run --message-format=json` y ejecuta el binario resultante adentro:

```bash
vng --run --systemd --user root --memory 4G --disk "$dir/a.img" --disk "$dir/b.img" --disk "$dir/c.img" -- "$test_bin" --ignored --test-threads=1
```

Termina con error si alguna prueba falla y borra solo la carpeta que creó.

- [ ] **Paso 2: las pruebas**, todas con `#[ignore = "runs only inside vm/run.sh"]`. Cada una arma sus discos desde cero: `/dev/vda` imita el NVMe (EFI con `EFI/Microsoft/Boot/bootmgfw.efi`, reservada, NTFS con `Windows/System32`, recuperación) y `/dev/vdb` tiene un ext4 con 200 archivos.

```rust
#[test] #[ignore] fn kept_partitions_are_byte_identical() {
    let before = hashes(&["/dev/vda1", "/dev/vda2", "/dev/vda3", "/dev/vda4", "/dev/vdb1"]);
    apply_this_pc_layout();                       // /boot 4 GiB, / the rest, /home kept
    assert_eq!(hashes(&["/dev/vda1", "/dev/vda2", "/dev/vda3", "/dev/vda4", "/dev/vdb1"]), before);
    assert_eq!(blkid_type("/dev/vda5"), "vfat");
    assert_eq!(blkid_type("/dev/vda6"), "btrfs");
}
#[test] #[ignore] fn peeking_a_dirty_filesystem_writes_nothing() {
    // copy a mounted ext4, xfs and btrfs with dd so the journal is pending, then peek
    for fs in ["ext4", "xfs", "btrfs"] {
        let before = dirty_copy_hash(fs, "/dev/vdc1");
        peek_node("/dev/vdc1", fs);
        assert_eq!(hash("/dev/vdc1"), before, "{fs}");
    }
}
#[test] #[ignore] fn windows_is_detected() { /* the four locks on /dev/vda */ }
#[test] #[ignore] fn restoring_the_table_brings_everything_back() { /* write a table without partition 3, restore, hashes equal */ }
#[test] #[ignore] fn every_filesystem_formats_and_mounts() { /* vfat, ext4, btrfs, xfs, swap */ }
#[test] #[ignore] fn a_new_table_replaces_the_old_one() { /* /dev/vdb: old uuid gone, one new partition */ }
```

- [ ] **Paso 3:** `just vm`. Esperado: `test result: ok. 6 passed`.
- [ ] **Paso 4: comprobar que la prueba que manda sirve.** Cambiar a mano `--wipe-partitions never` por `always` en `apply.rs` y correr `just vm`: `kept_partitions_are_byte_identical` tiene que fallar. Volver atrás y correr de nuevo: pasa. Si no falla con el cambio, la prueba no protege nada y hay que corregirla antes de seguir.
- [ ] **Paso 5:** Commit: `test(vm): prove kept partitions stay intact`.

---

## Queda para la etapa 2

Del diseño, sección 5, dependen de tener un sistema que montar y no entran acá: elegir el subvolumen de un BTRFS que se conserva, crear los subvolúmenes de `/`, reutilizar una carpeta de usuario que ya existe en `/home`, y el enlace de `~/.cache`. Las pantallas de idioma, red, compositor, usuario e instalación, también.

## Cierre

- [ ] `just lint` sin avisos. `just test`: 59 pruebas pasan. `just vm`: 6 pasan.
- [ ] `cargo tree -p octopus-core` no muestra `octopus-system`, `ratatui` ni `crossterm`.
- [ ] `grep -rn "sh -c\|\"bash\"" crates/` no encuentra nada.
- [ ] En la PC, fuera de la máquina virtual, `sudo ./target/debug/octopus --dry-run` muestra los dos discos reales con los candados en Windows y no escribe nada: `sudo sfdisk --dump` de ambos es igual antes y después.
- [ ] Anotar en `docs/stage-1-results.md` lo que se comprobó: si `sfdisk` conservó identificadores, nombres y atributos, y si `ntfs3` permitió mirar una NTFS sin escribir.
