# Octopus, etapa 2: instalación. Plan de implementación

> **Estado:** aprobado por el usuario el 22/12/2026, en su versión mínima y con ejecución directa. Ejecutado el mismo día: los resultados están en `docs/stage-2-results.md`.
>
> **Para quien lo ejecute:** SUB-SKILL REQUERIDA: `superpowers:executing-plans`. Los pasos usan casillas (`- [ ]`).

**Objetivo:** Octopus instala un Arch mínimo, con los repositorios de CachyOS y Mango, en una máquina virtual con UEFI; el sistema arranca, se puede entrar con el usuario elegido y las particiones conservadas quedan idénticas.

**Arquitectura:** `octopus-core` suma el plan completo (`InstallPlan`), los archivos de componentes y el texto de cada archivo de configuración, todo como funciones puras. `octopus-system` ejecuta nueve pasos repetibles sobre ese plan. `octopus` agrega las pantallas que faltan. Los discos siguen usando la lista de operaciones de la etapa 1.

**Tecnología:** lo de la etapa 1 más `toml` 1.2, `zeroize` 1.9 y `signal-hook` 0.4. Herramientas: `pacstrap` y `arch-chroot` (`arch-install-scripts`), `efibootmgr`, `systemd-inhibit`. Pruebas: `virtme-ng`, QEMU con OVMF, Python 3 sin dependencias.

**Diseño:** `docs/superpowers/specs/2026-12-22-octopus-design.md`, secciones 2, 4, 5 (`/home` y BTRFS), 6, 7, 8 y 9.

## Lo que pidió el usuario

El 22/12/2026, al revisar la primera versión de este plan: **la instalación es mínima, Arch más los [repositorios optimizados de CachyOS](https://wiki.cachyos.org/es/features/optimized_repos/)**. Nada de lo que la distribución agrega: ni `fish`, ni `zsh`, ni sus ajustes. Quedan los dos kernels de CachyOS, Mango mínimo y nada de instantáneas.

De CachyOS se instalan solo cuatro cosas: las llaves, las listas de servidores, los kernels y la versión de `pacman` que viene en su repositorio. El sistema se identifica como Arch Linux y la consola es `bash`.

## Para confirmar al aprobar

Cosas que el diseño no decía, o que cambian después de probarlas. Aprobar el plan las aprueba.

| Decisión | Motivo |
|---|---|
| Salen el cortafuegos, Bluetooth, los perfiles de energía, `git`, `base-devel`, los paquetes de 32 bits, Firefox y Thunar | No son mínimos. En la prueba no quedó ningún puerto abierto. Lo que necesite Smooty lo va a traer su paquete |
| El repositorio `multilib` queda apagado, como en Arch | Solo hace falta para programas de 32 bits, como Steam |
| Menú de arranque en un archivo fijo, sin las herramientas de CachyOS | Los kernels conservan el nombre de archivo al actualizarse. Un aviso de `pacman` renueva Limine |
| Se agregan `fuzzel` (lanzador de apps) y `xdg-desktop-portal-gtk` (ventanas para abrir archivos) | Sin Smooty no habría cómo abrir una app, y el portal de `wlr` solo cubre capturas |
| Octopus trae su propia configuración de Mango | La de fábrica abre `foot` y `rofi`, que no se instalan, y usa teclado de Estados Unidos |
| `/home` también espera 10 segundos, no 90 | Sigue siendo obligatorio. Sin el disco, la pantalla quedaba negra más de un minuto antes de la consola de emergencia |
| Si hay Windows, el reloj de la placa queda en hora local | Si no, Windows muestra la hora corrida |
| Si `/boot` se conserva y ya tiene un `limine.conf`, se renombra y se escribe uno nuevo | Quedarían entradas de un sistema que ya no existe |
| Sigue el límite de la etapa 1: solo `/dev/vd*` dentro de una máquina virtual | Se levanta en la etapa 5, con tu permiso. Tampoco se toca la placa fuera de una máquina virtual |

## Lo que ya se comprobó

El 22/12/2026 se hizo a mano la instalación mínima completa en imágenes descartables, con los paquetes de ese día. Los textos de configuración de este plan salen de ahí.

| Qué | Resultado |
|---|---|
| Tamaño | 377 paquetes, 1,1 GiB de descarga y 2,1 GiB ocupados en BTRFS comprimido. La versión anterior tenía 561 y 1,5 GiB. `pacstrap` tardó 55 segundos con todo bajado |
| Qué hay de CachyOS | `cachyos-keyring`, `cachyos-mirrorlist`, `cachyos-v4-mirrorlist`, `linux-cachyos` y `linux-cachyos-lts`. Ni `fish` ni `zsh` |
| Repositorios `znver4` | Se instalan y arrancan en una máquina virtual con `-cpu host` |
| Un servidor trabado | Corta toda la descarga si es el único de ese repositorio. Van tres por repositorio |
| `pacman.conf` del sistema nuevo | **Viene sin los repositorios de CachyOS.** Hay que escribirlo |
| Menú de arranque fijo | Arrancan los dos kernels. Al reinstalar el kernel y Limine con `pacman`, sus archivos en `/boot` se renuevan solos |
| Windows | La entrada `guid(PARTUUID):/EFI/Microsoft/Boot/bootmgfw.efi` arranca el programa de la otra partición. Se probó con un sustituto, no con Windows |
| Entrada de la placa | La de Limine queda primera y se conserva la de Windows |
| Escritorio | `tuigreet` en español, con y sin contraseña; Mango abre `kitty`; el sonido responde; ninguna unidad fallida |
| Sin `/home` | Consola de emergencia a los 10 segundos; acepta la contraseña de root |
| Sin un disco adicional | Arranca y se puede entrar |

## Restricciones generales

- Rama `stage-2-install`, en Linux. No en Windows.
- Código, comentarios, errores internos y commits en inglés. Textos de pantalla en español, solo en `crates/octopus/src/text.rs`. `docs/` en español.
- `octopus-core` no lee archivos en ejecución, no lanza procesos y no depende de `octopus-system`. Los componentes se incluyen al compilar.
- Comandos con argumentos separados. Nunca `sh -c`.
- Las contraseñas viajan solo por entrada estándar. No aparecen en `Debug`, registros, plan, errores ni argumentos.
- Lo que está dentro de la carpeta personal se toca solo con `arch-chroot -u <usuario>`: un enlace simbólico ajeno, seguido desde afuera, terminaría escribiendo en la ISO.
- Cada paso se puede repetir después de una falla o de un corte.
- Listas de paquetes y servicios en `components/*.toml`, no en el código. **No se agrega ningún paquete que no esté en este plan** sin preguntarle al usuario.
- El repositorio es público: sin contraseñas reales, series, correos ni rutas personales.
- No se copia código de CachyOS, Calamares, archinstall ni `raokz/smoothie`.

## Foco de revisión

Cada línea tiene su prueba en la tarea indicada.

1. Contraseña con `:`, comilla, espacio y ñ: se puede entrar con ella (tareas 8 y 13).
2. Carpeta personal conservada donde `.config` es un enlace simbólico absoluto: no se escribe fuera del sistema nuevo (tarea 9).
3. Se corta internet a mitad de la descarga y se reintenta: sigue, sin formatear de nuevo (tareas 10 y 13).
4. El nombre elegido ya es un usuario o un grupo del sistema (`http`, `video`): se rechaza en la pantalla, no a mitad de la instalación (tarea 3).
5. `/home` conservado y casi lleno: se avisa antes de tocar los discos (tarea 6).

## Archivos

| Archivo | Responsabilidad |
|---|---|
| `components/system.toml`, `mango.toml`, `smooty.toml` | Paquetes, servicios y componentes |
| `components/mango/config.conf` | Configuración inicial de Mango |
| `crates/octopus-core/src/component.rs` | Leer y validar esos archivos |
| `crates/octopus-core/src/plan.rs` | `InstallPlan`, elecciones y montajes |
| `crates/octopus-core/src/names.rs` | Validar usuario y nombre del equipo |
| `crates/octopus-core/src/config.rs` | Texto de cada archivo de configuración |
| `crates/octopus-system/src/secret.rs` | Contraseña que se borra y no se imprime |
| `crates/octopus-system/src/machine.rs` | UEFI, CPU, video y memoria |
| `crates/octopus-system/src/preflight.rs` | Red, paquetes y espacio, antes de tocar nada |
| `crates/octopus-system/src/steps/{mod,disks,base,configure,user,boot,desktop,verify}.rs` | Los nueve pasos |
| `crates/octopus-system/src/journal.rs` | Registro y memoria de por dónde iba |
| `crates/octopus/src/wizard.rs` | Orden de las pantallas y elecciones |
| `crates/octopus/src/screens/{locale,network,software,user,install}.rs` | Pantallas nuevas |
| `vm/install.sh`, `vm/boot.py`, `crates/octopus-system/tests/install.rs` | Instalar, arrancar y comprobar |

---

### Tarea 1: pendientes de la etapa 1 en los discos

**Archivos:** modificar `apply.rs`, `probe.rs`, `peek.rs` (`octopus-system`), `disk.rs`, `rules.rs` (`octopus-core`), `summary.rs`, `disks.rs`, `text.rs` (`octopus`).

**Produce:**

```rust
// probe.rs
pub struct Unreadable { pub path: String, pub reason: String }
pub struct Probe { pub disks: Vec<Disk>, pub hidden_boot_disk: Option<String>, pub unreadable: Vec<Unreadable> }
// disk.rs: Partition gains
pub read_only: bool,
// rules.rs: Problem gains, both Blocker and Warning respectively
ReadOnly { disk: usize, number: u32 },
BootKept,
// apply.rs
pub struct Backup { pub path: String, pub dump: PathBuf, pub head: PathBuf, pub tail: PathBuf } // first and last MiB
pub struct Applied { pub backups: Vec<Backup> }
pub fn write_disks(runner: &dyn CommandRunner, expected: &[Disk], ops: &[Operation], backup_dir: &Path, progress: &mut dyn FnMut(Progress)) -> Result<Applied, ApplyError>;
pub fn format_disks(runner: &dyn CommandRunner, draft: &Draft, ops: &[Operation], progress: &mut dyn FnMut(Progress)) -> Result<(), ApplyError>;
pub fn restore(runner: &dyn CommandRunner, backup: &Backup) -> Result<(), RunError>;
// peek.rs
pub fn release(runner: &dyn CommandRunner, node: &str) -> Result<(), RunError>;   // umount, never forced nor lazy
// app.rs: Effect gains
Release { disk: usize, number: u32 },
```

`apply` se parte en dos porque formatear se tiene que poder repetir solo. `format_disks` vuelve a leer los discos y se niega con `DisksChanged` si la tabla no es la que pide el borrador.

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn one_unreadable_disk_does_not_hide_the_others() { /* sfdisk --json fails with "Input/output error" on sdb: disks == [sda], unreadable[0].path == "/dev/sdb" */ }
#[test] fn a_read_only_partition_is_noticed() { /* blockdev --getro prints 1: read_only, and formatting it gives Problem::ReadOnly */ }
#[test] fn a_kept_boot_partition_is_a_warning() { /* existing FAT32 ESP kept at /boot: BootKept, can_continue */ }
#[test] fn formatting_can_be_repeated() { /* format_disks twice: same calls, both Ok */ }
#[test] fn formatting_refuses_another_table() { /* start of partition 6 differs: DisksChanged, no wipefs nor mkfs */ }
#[test] fn the_summary_survives_a_narrow_window() { for w in 1..=20 { render(&at_summary(ready()), w, 24); } }
#[test] fn a_mounted_partition_can_be_released() { /* key m on a partition mounted under /run/media: asks, then Effect::Release and Rescan; swap or a mount outside /run/media, /media and /mnt: only the notice */ }
#[test] fn a_whole_disk_filesystem_can_be_looked_at() { /* key v on a disk with content and no table: Effect::Peek { disk, number: 0 } */ }
```

En `tests/vm.rs`, `restoring_an_mbr_table_leaves_no_gpt()`: disco MBR con 446 bytes de código de arranque inventado; `write_disks` con tabla nueva; `restore`; el primer y el último MiB quedan iguales a los de antes y `wipefs --no-act` no nombra `gpt`.

- [ ] **Paso 2:** `cargo test --workspace`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Las copias del primer y último MiB se leen y escriben con `std::fs`, abriendo el disco con el mismo control de máquina virtual que `sfdisk`. `restore` escribe los dos extremos, luego la tabla con `sfdisk`, espera con `udevadm settle` y compara. Con `number: 0`, `peek` usa el nodo del disco entero. Los discos ilegibles se listan en la pantalla, en gris, con su motivo.
- [ ] **Paso 4:** `cargo test --workspace && vm/run.sh`. Esperado: todo pasa, incluidas las 8 pruebas de máquina virtual anteriores. Commit: `fix(system): finish the disk safety list`.

---

### Tarea 2: componentes

**Archivos:** crear `components/*`, `component.rs`. Agregar `toml` al espacio de trabajo.

**Produce:**

```rust
pub enum Kind { Compositor, Shell }
pub enum When { Always, Btrfs, Ext4, Xfs, Exfat, Ntfs }   // some mounted partition has that format
pub struct Group { pub name: String, pub when: When, pub packages: Vec<String> }
pub struct FileCopy { pub source: String, pub target: String }
pub struct Component {
    pub id: String, pub kind: Kind, pub name: String, pub description: String, pub available: bool,
    pub packages: Vec<String>, pub compositors: Vec<String>, pub user_services: Vec<String>,
    pub session_command: Option<String>, pub session_target: Option<String>, pub files: Vec<FileCopy>,
}
pub struct Catalog { pub groups: Vec<Group>, pub services: Vec<String>, pub components: Vec<Component>, /* private: file contents */ }
pub enum CatalogError { Syntax { file: String, reason: String }, Duplicate(String), MissingFile(String), BadTarget(String), UnknownCompositor { shell: String, compositor: String }, NoSession(String) }
impl Catalog {
    pub fn embedded() -> Result<Self, CatalogError>;                                    // include_str!
    pub fn parse(system: &str, components: &[(&str, &str)], files: &[(&str, &str)]) -> Result<Self, CatalogError>;
    pub fn component(&self, id: &str) -> Option<&Component>;
    pub fn file(&self, source: &str) -> Option<&str>;
}
```

- [ ] **Paso 1: escribir los archivos.** `system.toml`:

| Grupo | `when` | Paquetes |
|---|---|---|
| `base` | `always` | `base linux-firmware amd-ucode networkmanager sudo dosfstools nano` |
| `repositories` | `always` | `cachyos-keyring cachyos-mirrorlist` |
| `kernel` | `always` | `linux-cachyos linux-cachyos-lts` |
| `boot` | `always` | `limine efibootmgr` |
| `video` | `always` | `mesa vulkan-radeon` |
| `audio` | `always` | `pipewire pipewire-pulse wireplumber` |
| `desktop` | `always` | `polkit-gnome greetd greetd-tuigreet noto-fonts noto-fonts-emoji ttf-jetbrains-mono-nerd kitty fuzzel` |
| `btrfs`, `ext4`, `xfs`, `exfat`, `ntfs` | su formato | `btrfs-progs`; `e2fsprogs`; `xfsprogs`; `exfatprogs`; `ntfs-3g` |

Servicios: `NetworkManager systemd-timesyncd fstrim.timer greetd`. La lista de servidores `v3` o `v4` la agrega `packages()` según la CPU.

`mango.toml`: el del diseño, con `mangowm xorg-xwayland xdg-desktop-portal-wlr xdg-desktop-portal-gtk`. `smooty.toml`: `available = false`, `compositors = ["mango"]`, `user_services = ["smooty.service", "smooty-guard.service"]`, sin paquetes.

`mango/config.conf`, escrito desde cero: `xkb_rules_layout=@LAYOUT@`, `xkb_rules_variant=@VARIANT@`; `SUPER,Return` abre `kitty`; `SUPER,space` abre `fuzzel`; `SUPER,q` cierra; `SUPER+SHIFT,e` sale; `SUPER` con flechas mueve el foco; `SUPER,1` a `9` cambia de escritorio y con `SHIFT` lleva la ventana; `exec-once` del agente de `polkit-gnome`; última línea, `source_optional=./smooty.conf`.

- [ ] **Paso 2: pruebas que fallan**

```rust
#[test] fn the_shipped_files_are_valid() { let c = Catalog::embedded().unwrap(); assert_eq!(c.component("mango").unwrap().session_command.as_deref(), Some("mango")); assert!(!c.component("smooty").unwrap().available); }
#[test] fn mistakes_are_named() {
    // misspelt key, same id twice, file that does not exist, target "../x" and "/etc/x", shell for an unknown compositor, compositor without session_command
    for (files, expected) in bad_catalogs() { assert_eq!(parse(files).unwrap_err(), expected); }
}
#[test] fn nothing_extra_gets_in() { insta::assert_snapshot!(all_packages(&Catalog::embedded().unwrap())); }
#[test] fn every_program_in_the_mango_config_is_installed() { /* first word of each spawn is in: kitty, fuzzel */ }
```

- [ ] **Paso 3:** `cargo test -p octopus-core component`. Esperado: no compila.
- [ ] **Paso 4: implementar** con `deny_unknown_fields`. `available` vale `true` si falta.
- [ ] **Paso 5:** misma orden. Esperado: 4 pruebas pasan. Commit: `feat(core): components`.

---

### Tarea 3: el plan completo

**Archivos:** crear `plan.rs`, `names.rs`. Modificar `draft.rs`.

**Consume:** `Draft`, `Catalog`, `When`.

**Produce:**

```rust
pub enum CpuLevel { Base, V3, V4, Znver4 }
impl CpuLevel { pub fn mirrorlist(self) -> Option<&'static str>; }   // V3: cachyos-v3-mirrorlist; V4 and Znver4: cachyos-v4-mirrorlist
pub struct Keyboard { pub name: String, pub layout: String, pub variant: String, pub console: String }
pub fn keyboards() -> Vec<Keyboard>;   // Latinoamericano latam/la-latin1 first; España es/es; EE. UU. us/us; EE. UU. internacional us+intl/us-acentos
pub const LOCALES: [&str; 4];          // es_AR, es_ES, es_MX, en_US, all ".UTF-8"
pub struct SystemChoices { pub locale: String, pub keyboard: Keyboard, pub timezone: String, pub hostname: String }
pub struct Owner { pub uid: u32, pub gid: u32 }
pub struct UserChoices { pub name: String, pub autologin: bool, pub reuse: Option<Owner>, pub cache_on_root: bool }
pub struct InstallPlan { pub draft: Draft, pub cpu: CpuLevel, pub system: SystemChoices, pub user: UserChoices, pub compositor: String, pub shell: Option<String>, pub windows_boot: Option<String> } // PARTUUID
pub struct Mount { pub node: String, pub path: String, pub fs: FsKind, pub subvol: Option<String>, pub options: Vec<String>, pub required: bool }
impl InstallPlan {
    pub fn mounts(&self) -> Vec<Mount>;                              // parents first, swap last
    pub fn packages(&self, catalog: &Catalog) -> Vec<String>;        // sorted, no repeats
}
pub fn windows_boot(draft: &Draft) -> Option<String>;
pub fn cache_on_root(draft: &Draft) -> bool;                         // /home on an Hdd and / not
// names.rs
pub enum NameError { Empty, TooLong, BadCharacter, BadStart, Taken }
pub fn check_user(name: &str) -> Result<(), NameError>;
pub fn check_hostname(name: &str) -> Result<(), NameError>;
pub enum PasswordError { Empty, Mismatch, ControlCharacter }
pub fn check_password(first: &str, second: &str) -> Result<(), PasswordError>;
// draft.rs: PartDraft gains `pub subvol: Option<String>`, only for a kept BTRFS
pub fn set_subvol(&mut self, number: u32, subvol: Option<String>) -> Result<(), EditError>;
```

- [ ] **Paso 1: pruebas que fallan.** `plan()` usa `ready()` de la etapa 1.

```rust
#[test]
fn mounts_of_this_pc() {
    let got: Vec<_> = plan().mounts().iter().map(|m| (m.path.clone(), m.subvol.clone(), m.required)).collect();
    assert_eq!(got, [("/", Some("@"), true), ("/boot", None, true), ("/home", None, true), ("/root", Some("@root"), true), ("/srv", Some("@srv"), true),
        ("/var/cache", Some("@cache"), true), ("/var/log", Some("@log"), true), ("/var/tmp", Some("@tmp"), true)].map(owned));
}
#[test] fn home_is_a_subvolume_without_its_own_partition() { /* /home → @home, on the root node */ }
#[test] fn extra_mounts_are_optional() { /* /mnt/datos: required false, options contain "nofail" and "x-systemd.device-timeout=10s" */ }
#[test] fn home_waits_ten_seconds_but_is_required() { /* no nofail, has the timeout */ }
#[test] fn a_windows_partition_is_mounted_read_only() { /* locked NTFS at /mnt/windows: options contain "ro" */ }
#[test] fn packages_follow_the_choices() { /* no BTRFS: no btrfs-progs; exFAT mounted: exfatprogs; Znver4: cachyos-v4-mirrorlist and not v3; ready(): both kernels, mangowm once */ }
#[test] fn user_names() {
    for ok in ["ana", "_x", "a-b9"] { assert_eq!(check_user(ok), Ok(())); }
    for (bad, why) in [("", Empty), ("9a", BadStart), ("Ana", BadCharacter), ("ñ", BadCharacter), ("a b", BadCharacter), ("root", Taken), ("http", Taken), ("video", Taken), ("greeter", Taken), (&"a".repeat(33), TooLong)] { assert_eq!(check_user(bad), Err(why)); }
}
#[test] fn the_saved_plan_reads_back_equal() { /* serde_json round trip */ }
#[test] fn no_password_fits_in_the_plan() { /* JSON keys: none contains "pass" */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-core -- plan names`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Opciones BTRFS: `noatime,compress=zstd`. `/boot`: `umask=0077`. ext4 y XFS: `noatime`. NTFS se monta con `ntfs3`. `Taken` compara con los usuarios **y los grupos** del sistema, porque `useradd` crea un grupo con el mismo nombre: `adm alpm audio avahi bin clock daemon dbus disk empower floppy ftp games git greeter http input kmem kvm lock log lp mail mem network nobody optical pcscd polkitd power proc render rfkill root scanner seat sgx smmsp storage sys tss tty users utmp uucp uuidd video wheel`, y todo lo que empiece con `systemd-`. La lista se controla contra un sistema real en la tarea 13.
- [ ] **Paso 4:** `cargo test -p octopus-core`. Esperado: todo pasa. Commit: `feat(core): the whole install plan`.

---

### Tarea 4: archivos de configuración

**Archivos:** crear `config.rs`.

**Consume:** `InstallPlan`, `Mount`, `CpuLevel`.

**Produce:**

```rust
pub fn fstab(mounts: &[Mount], uuids: &BTreeMap<String, String>) -> Result<String, String>; // Err(node without uuid)
pub fn pacman_conf(packaged: &str, cpu: CpuLevel) -> Option<String>;   // for the new system; None if [core] is missing
pub fn live_pacman_conf(cpu: CpuLevel) -> String;                      // for pacstrap, with explicit servers
pub fn limine_conf(root_uuid: &str, root_fs: &FsKind, windows: Option<&str>) -> String;   // windows: PARTUUID
pub const LIMINE_HOOK: &str;                                           // etc/pacman.d/hooks/90-limine.hook
pub fn locale_gen(packaged: &str, locale: &str) -> String;             // uncomments the choice and en_US
pub fn greetd(session_command: &str, autologin: Option<&str>) -> String;
pub const SUDOERS: &str = "%wheel ALL=(ALL:ALL) ALL\n";
pub const ADJTIME_LOCAL: &str = "0.0 0 0.0\n0\nLOCAL\n";
pub fn fill(template: &str, keyboard: &Keyboard) -> String;            // @LAYOUT@, @VARIANT@
```

- [ ] **Paso 1: pruebas que fallan**, comparando el texto entero. Los que ya arrancaron:

```rust
#[test]
fn boot_menu() {
    assert_eq!(limine_conf("AAAA-1", &FsKind::Btrfs, Some("BBBB")), concat!(
        "timeout: 5\n",
        "\n/Arch Linux (linux-cachyos)\n    protocol: linux\n    path: boot():/vmlinuz-linux-cachyos\n",
        "    module_path: boot():/initramfs-linux-cachyos.img\n    cmdline: root=UUID=AAAA-1 rootflags=subvol=/@ rw quiet\n",
        "\n/Arch Linux (linux-cachyos-lts)\n    protocol: linux\n    path: boot():/vmlinuz-linux-cachyos-lts\n",
        "    module_path: boot():/initramfs-linux-cachyos-lts.img\n    cmdline: root=UUID=AAAA-1 rootflags=subvol=/@ rw quiet\n",
        "\n/Windows\n    protocol: efi\n    path: guid(BBBB):/EFI/Microsoft/Boot/bootmgfw.efi\n"));
}
#[test] fn boot_menu_for_ext4_has_no_rootflags() { /* same, without rootflags; None: no /Windows */ }
#[test]
fn limine_is_renewed_by_pacman() {
    assert_eq!(LIMINE_HOOK, concat!("[Trigger]\nOperation = Install\nOperation = Upgrade\nType = Package\nTarget = limine\n\n",
        "[Action]\nDescription = Updating Limine in /boot...\nWhen = PostTransaction\n",
        "Exec = /usr/bin/install -D /usr/share/limine/BOOTX64.EFI /boot/EFI/limine/limine_x64.efi\n"));
}
#[test]
fn login() {
    let base = "[terminal]\nvt = 1\n\n[default_session]\ncommand = \"tuigreet --time --remember --cmd mango\"\nuser = \"greeter\"\n";
    assert_eq!(greetd("mango", None), base);
    assert_eq!(greetd("mango", Some("ana")), format!("{base}\n[initial_session]\ncommand = \"mango\"\nuser = \"ana\"\n"));
}
#[test] fn new_system_repositories() {
    // from the packaged file: options kept, Architecture = x86_64 x86_64_v3 x86_64_v4, then in this order:
    // cachyos-znver4, cachyos-core-znver4, cachyos-extra-znver4 (cachyos-v4-mirrorlist), cachyos (cachyos-mirrorlist), core, extra (mirrorlist); multilib stays commented out, as packaged
    insta::assert_snapshot!(pacman_conf(PACKAGED, CpuLevel::Znver4).unwrap());
    assert!(!pacman_conf(PACKAGED, CpuLevel::Base).unwrap().contains("znver4"));
}
#[test] fn live_repositories_have_three_servers() { /* every repository has 3 Server lines; SigLevel = Required DatabaseOptional; ParallelDownloads = 10 */ }
#[test] fn fstab_of_this_pc() { insta::assert_snapshot!(fstab(&plan().mounts(), &uuids()).unwrap()); }
#[test] fn fstab_refuses_a_missing_uuid() { /* Err names the node */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-core config`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Niveles: V3 usa `cachyos-v3`, `cachyos-core-v3`, `cachyos-extra-v3` con `cachyos-v3-mirrorlist`; V4, lo mismo con `v4`; Base, solo `cachyos`. Servidores en vivo: `cdn77.cachyos.org`, `cdn.cachyos.org` y `mirror.cachyos.org`, en `/repo/x86_64_v4/$repo`, `/repo/x86_64_v3/$repo` o `/repo/x86_64/$repo`; para Arch, `geo.mirror.pkgbuild.com`, `mirrors.kernel.org/archlinux` y `mirror.rackspace.com/archlinux`, en `/$repo/os/$arch`. En `fstab`, la última columna es 1 para `/` en ext4, 2 para el resto de ext4 y FAT32, y 0 para BTRFS, XFS, NTFS, exFAT y swap.
- [ ] **Paso 4:** misma orden. Esperado: 8 pruebas pasan. Commit: `feat(core): configuration files`.

---

### Tarea 5: equipo, contraseñas y salida en vivo

**Archivos:** crear `secret.rs`, `machine.rs`. Modificar `runner.rs`.

**Produce:**

```rust
pub struct Secret(/* Zeroizing<String> */);
impl Secret { pub fn new(text: String) -> Self; pub fn expose(&self) -> &str; }   // Debug prints "Secret(…)"
impl Cmd { pub fn secret(self, parts: &[&str]) -> Self; }                          // stdin, wiped on drop, hidden in Debug
pub trait CommandRunner { /* plus */ fn stream(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output, RunError>; }
pub struct Machine { pub uefi: bool, pub x86_64: bool, pub cpu: CpuLevel, pub amd_cpu: bool, pub amd_gpu: bool, pub memory_bytes: u64 }
pub fn read_machine(root: &Path) -> Machine;                                       // reads root/sys and root/proc
```

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn secrets_are_not_printed() { let c = Cmd::new("chpasswd", &[]).secret(&["ana:", "hunter2", "\n"]); assert!(!format!("{c:?} {c}").contains("hunter2")); }
#[test] fn stream_gives_lines_as_they_come() { /* printf 'a\nb\rc': lines a, b, c; stdout and stderr mixed; a non-zero exit is Failed with the last 20 lines */ }
#[test] fn children_ignore_the_closing_terminal() { /* the child's process group differs from ours */ }
#[test] fn knows_this_cpu() { /* family 26 + avx512f: Znver4; family 25 + avx512f: Znver4; Intel with full v4 flags: V4; avx2 without avx512: V3; none: Base */ }
#[test] fn finds_an_amd_card() { /* class 0x030000 and vendor 0x1002 among several PCI devices */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system -- machine secret runner`. Esperado: no compila.
- [ ] **Paso 3: implementar.** `\r` también termina una línea: así llega el avance de `pacman`. `process_group(0)` en todos los procesos. V4 pide `avx512f avx512bw avx512cd avx512dq avx512vl`; V3, `avx2 bmi1 bmi2 fma f16c movbe` y `abm`.
- [ ] **Paso 4:** `cargo test -p octopus-system`. Esperado: todo pasa. Commit: `feat(system): machine checks, secrets and live output`.

---

### Tarea 6: comprobaciones previas

**Archivos:** crear `preflight.rs`.

**Consume:** `live_pacman_conf`, `InstallPlan`, `Catalog`.

**Produce:**

```rust
pub struct Sources { pub config: PathBuf, pub shared_cache: Option<PathBuf> }   // shared_cache only in tests
pub struct Resolved { pub packages: usize, pub download_bytes: u64 }
pub enum PreflightError { Offline, Servers(String), MissingPackages(Vec<String>), NoSpace { mount: String, free_bytes: u64, needed_bytes: u64 }, Run(RunError) }
pub fn online(runner: &dyn CommandRunner) -> bool;
pub fn prepare_sources(dir: &Path, cpu: CpuLevel) -> std::io::Result<Sources>;
pub fn resolve(runner: &dyn CommandRunner, sources: &Sources, packages: &[String], dir: &Path) -> Result<Resolved, PreflightError>;
pub fn check_space(runner: &dyn CommandRunner, plan: &InstallPlan, mount_dir: &Path) -> Result<(), PreflightError>;
```

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn all_missing_packages_are_named() { /* two "error: target not found: x": MissingPackages(["x", "y"]) */ }
#[test] fn adds_up_the_download() { /* lines "extra/kitty 100", "core/base 50": packages 2, download_bytes 150 */ }
#[test] fn broken_servers_are_not_missing_packages() { /* "failed to synchronize": Servers */ }
#[test] fn works_in_its_own_folder() { /* every pacman call has --config and --dbpath inside dir */ }
#[test] fn a_full_home_is_noticed() { /* kept /home with 200 MiB free: NoSpace { mount: "/home", needed_bytes: 1 GiB } */ }
#[test] fn a_kept_boot_needs_room_for_two_kernels() { /* 300 MiB free: NoSpace { mount: "/boot", needed_bytes: 512 MiB } */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system preflight`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Red: `curl --silent --fail --head --location --max-time 8` a `https://cdn77.cachyos.org/repo/x86_64/cachyos/cachyos.db` y, si falla, a `https://geo.mirror.pkgbuild.com/core/os/x86_64/core.db`. La raíz de esos sitios responde 404: no sirve para probar. Resolver: `pacman -Sy` y `pacman -Sp --print-format "%r/%n %s"`. El espacio de lo conservado se lee con `peek`. Lo que se crea o formatea ya cumple los mínimos de la etapa 1.
- [ ] **Paso 4:** misma orden. Esperado: 6 pruebas pasan. Commit: `feat(system): check everything before touching disks`.

---

### Tarea 7: pasos 1 a 3, hasta el sistema base

**Archivos:** crear `steps/mod.rs`, `steps/disks.rs`, `steps/base.rs`.

**Consume:** tareas 1 a 6.

**Produce:**

```rust
pub enum Step { Partitions, Mount, Base, Configure, User, Boot, Compositor, Shell, Check }
pub const STEPS: [Step; 9];
pub struct Context<'a> { pub runner: &'a dyn CommandRunner, pub plan: &'a InstallPlan, pub catalog: &'a Catalog, pub password: &'a Secret, pub sources: &'a Sources, pub target: &'a Path, pub state: &'a Path }
pub enum Event { Started(Step), Line(String), Disk(Progress), Finished(Step) }
pub enum StepError { NotVirtual, Disk(ApplyError), Run(RunError), Io { path: String, reason: String }, Unexpected(String) }
pub struct Failed { pub label: String, pub detail: String }                        // a final check that did not pass
pub fn run_step(ctx: &Context, step: Step, tell: &mut dyn FnMut(Event)) -> Result<Vec<Failed>, StepError>; // empty except in Check
pub fn unmount(ctx: &Context) -> Result<(), RunError>;
```

- [ ] **Paso 1: pruebas que fallan**, con `FakeRunner` y una carpeta temporal como destino:

```rust
#[test] fn every_step_refuses_outside_a_vm() { for step in STEPS { /* NotVirtual, and systemd-detect-virt is the only call */ } }
#[test] fn mounts_this_pc_in_order() {
    // mkfs, mount root, "btrfs subvolume create" for @ @root @srv @cache @tmp @log, umount, then the eight mounts of mounts()
}
#[test] fn mounting_again_starts_clean() { /* target already mounted: umount --recursive comes first; no subvolume left from before */ }
#[test] fn the_console_keyboard_exists_before_pacstrap() { /* when pacstrap is called, etc/vconsole.conf and etc/locale.conf exist; etc/fstab does not */ }
#[test] fn base_uses_only_our_servers() { /* pacstrap -K -C <config>; -c only with shared_cache */ }
#[test] fn base_can_be_repeated() { /* leftover var/lib/pacman/db.lck is removed; packages are asked again with --needed */ }
#[test] fn table_backups_reach_the_new_disk() { /* after Mount, var/log/octopus/tables has the files of state/tables */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system steps`. Esperado: no compila.
- [ ] **Paso 3: implementar.** `Mount` formatea con `format_disks` y monta; repetirlo vuelve a formatear solo lo que el plan manda formatear, y no se ofrece después de `Base`. Antes de `pacstrap` se escriben `etc/vconsole.conf` y `etc/locale.conf`, porque la imagen de arranque toma de ahí el teclado. `fstab` no: el paquete `filesystem` lo dejaría como `.pacnew`. Los identificadores se leen con `blkid --probe`. En una partición BTRFS conservada se monta el subvolumen elegido y no se crea ninguno.
- [ ] **Paso 4:** misma orden. Esperado: 7 pruebas pasan. Commit: `feat(system): partition, mount and base system`.

---

### Tarea 8: pasos 4 a 6, hasta que arranca

**Archivos:** crear `steps/configure.rs`, `steps/user.rs`, `steps/boot.rs`.

**Consume:** `Context`, `config.rs`.

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn configures_the_new_system() { /* fstab, pacman.conf, hostname, locale.gen, localtime link, sudoers 0440, greetd; locale-gen in chroot; systemctl --root enable with catalog.services */ }
#[test] fn local_clock_only_with_windows() { /* windows_boot Some: etc/adjtime == ADJTIME_LOCAL; None: no file */ }
#[test] fn configuring_twice_gives_the_same_files() {}
#[test] fn a_new_user() { /* useradd --create-home --groups wheel --shell /bin/bash ana */ }
#[test] fn an_existing_folder_keeps_its_owner() { /* groupadd --gid 1234 and useradd --no-create-home --uid 1234 --gid 1234; chown is never called */ }
#[test] fn a_user_left_by_a_failed_try_is_reused() { /* getent finds it: usermod instead of useradd */ }
#[test] fn the_password_only_travels_by_stdin() {
    let calls = user_step("a:b'c ñ");
    let chpasswd = calls.iter().find(|c| c.args.contains(&"chpasswd".into())).unwrap();
    assert_eq!(chpasswd.stdin_text(), "ana:a:b'c ñ\nroot:a:b'c ñ\n");
    assert!(calls.iter().all(|c| !c.to_string().contains("a:b'c")));
}
#[test] fn cache_moves_to_the_fast_disk() { /* cache_on_root: var/cache/home-ana, 0700, owned by the user; ~/.cache absent or a dangling link: linked; a real folder: untouched */ }
#[test] fn boot_writes_the_menu() { /* limine.conf, hook, BOOTX64.EFI copied to EFI/limine/limine_x64.efi and EFI/BOOT/BOOTX64.EFI, then efibootmgr --create --label Limine on the /boot partition */ }
#[test] fn boot_twice_has_one_firmware_entry() { /* an entry with this PARTUUID and path already exists: not created again, only put first; the others keep their order */ }
#[test] fn an_old_menu_is_set_aside() { /* kept /boot with limine.conf: renamed to limine.conf.before-octopus, never over an earlier one */ }
#[test] fn boot_fails_if_a_kernel_file_is_missing() { /* no initramfs-linux-cachyos-lts.img: Unexpected names it, and the menu is not written */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system steps`. Esperado: fallan las 12 nuevas.
- [ ] **Paso 3: implementar.** Dentro del sistema nuevo, todo con `arch-chroot <destino> …`. La carpeta `/var/cache/home-<usuario>` se crea como root; el enlace, con `arch-chroot -u`. `arch-chroot` monta su propio `/tmp`: no sirve para pasar archivos. Antes de `chpasswd` se comprueba que el usuario exista.
- [ ] **Paso 4:** misma orden. Esperado: todo pasa. Commit: `feat(system): configure, create the user and boot`.

---

### Tarea 9: pasos 7 a 9, escritorio y comprobación

**Archivos:** crear `steps/desktop.rs`, `steps/verify.rs`.

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn the_compositor_config_is_the_users() { /* written with arch-chroot -u ana, layout latam */ }
#[test] fn an_earlier_mango_config_is_renamed() { /* mango.bak-20261222-1930; a second try does not rename ours again */ }
#[test] fn a_linked_config_folder_cannot_escape() { /* home/ana/.config → /outside: nothing is created in /outside on the host; every write goes through arch-chroot -u */ }
#[test] fn without_shell_the_step_does_nothing() {}
#[test] fn each_check_can_fail() {
    // start from a good system, break one thing, expect exactly that label
    for (break_it, label) in [(drop_fstab_device, "fstab"), (drop_lts_entry, "kernels"), (drop_lts_image, "kernels"), (drop_cachyos_repository, "repositories"), (wrong_root_uuid, "boot options"), (drop_nvram_entry, "firmware"), (drop_windows_nvram, "windows"),
        (empty_shadow, "user"), (wrong_home_owner, "user"), (disable_greetd, "services"), (bad_mango, "mango"), (drop_package, "packages"), (move_kept_partition, "kept partitions")] {
        assert_eq!(labels(&verify_after(break_it)), [label]);
    }
}
#[test] fn a_check_that_cannot_run_did_not_pass() { /* efibootmgr missing: label "firmware", not silence */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system steps`. Esperado: fallan las 6 nuevas.
- [ ] **Paso 3: implementar.** El archivo pasa por entrada estándar a `arch-chroot -u <usuario> <destino> tee <ruta>`, después de `mkdir --parents`. La fecha sale de `date +%Y%m%d-%H%M`. Que la configuración es nuestra se sabe por su primera línea, `# Octopus`. `mango -c <ruta> -p` corre en el sistema nuevo. La entrada de Windows en la placa se exige solo si estaba antes de instalar. Lo conservado se compara con `probe` contra el borrador.
- [ ] **Paso 4:** misma orden. Esperado: todo pasa. Commit: `feat(system): desktop and final checks`.

---

### Tarea 10: ejecutor, registro y cortes

**Archivos:** crear `journal.rs`. Modificar `steps/mod.rs`.

**Produce:**

```rust
pub struct Journal { /* private */ }
pub struct Unfinished { pub step: Step, pub touched: Vec<String>, pub backups: Vec<Backup> }
impl Journal {
    pub fn open(state: &Path) -> std::io::Result<Self>;
    pub fn unfinished(state: &Path) -> Option<Unfinished>;
    pub fn line(&mut self, text: &str);
    pub fn copy_to(&self, target: &Path) -> std::io::Result<()>;          // var/log/octopus: install.log, plan.json, tables/
}
pub enum Outcome { Installed, WithProblems(Vec<Failed>), Stopped { step: Step, error: StepError }, Interrupted { step: Step } }
pub fn install(ctx: &Context, from: Step, journal: &mut Journal, stop: &AtomicBool, tell: &mut dyn FnMut(Event)) -> Outcome;
```

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn stops_at_the_first_failure_and_resumes_there() { /* Base fails: Stopped { step: Base }; install(from Base): no sfdisk, no mkfs */ }
#[test] fn closing_the_terminal_ends_the_current_step_and_no_more() { /* stop set during Partitions: Interrupted { step: Mount }, everything unmounted */ }
#[test] fn an_unfinished_install_is_remembered() { /* after Interrupted, unfinished() names the step, the disks and the backups */ }
#[test] fn a_finished_install_leaves_nothing_pending() {}
#[test] fn the_log_has_every_command_and_no_password() { /* pacstrap line present; the password absent from every file under state and target */ }
#[test] fn problems_are_not_success() { /* a failed check: WithProblems, never Installed */ }
```

- [ ] **Paso 2:** `cargo test -p octopus-system -- journal steps`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Cada línea del registro se escribe y se asegura en disco (`sync_data`) antes de lanzar el comando que nombra. `stop` lo activan `SIGHUP`, `SIGTERM` y `SIGINT` con `signal_hook::flag`. `unfinished` sirve para avisar, no para seguir solo: si el programa se cerró, las elecciones y la contraseña ya no están. Al volver a abrirlo se cuenta qué pasó y se empieza de nuevo, con las particiones ya creadas a la vista. Reintentar sin cerrar sí sigue desde el paso que falló. Mientras instala corre `systemd-inhibit --what=sleep:shutdown:idle --who=Octopus --why=Installing sleep infinity`, que se detiene al terminar.
- [ ] **Paso 4:** `cargo test --workspace`. Esperado: todo pasa. Commit: `feat(system): resumable installer`.

---

### Tarea 11: pantallas de elección

**Archivos:** crear `wizard.rs`, `screens/{locale,network,software,user}.rs`. Modificar `app.rs`, `form.rs`, `text.rs`, `screens/disks.rs`, `peek.rs`.

**Consume:** `keyboards`, `LOCALES`, `check_user`, `check_password`, `Machine`, `Catalog`.

**Produce:**

```rust
pub enum Screen { Locale, Network, Disks, Software, User, Summary, Installing, Finished }
pub enum Effect { /* plus */ CheckNetwork, OpenNmtui, ReadHomes, ListSubvolumes { disk: usize, number: u32 }, Install { from: Step }, Reboot }
pub struct Wizard { pub system: SystemChoices, pub compositor: String, pub shell: Option<String>, pub user_name: String, pub hostname: String, pub autologin: bool, /* passwords: Zeroizing<String> */ }
impl App { pub fn new(probe: Probe, machine: Machine, catalog: Catalog, timezones: Vec<String>) -> Self; pub fn plan(&self) -> Option<InstallPlan>; }
// peek.rs
pub struct HomeFolder { pub name: String, pub owner: Owner }
pub fn read_homes(runner: &dyn CommandRunner, node: &str, fs: &FsKind, subvol: Option<&str>, mount_dir: &Path) -> Result<Vec<HomeFolder>, PeekError>;
pub fn list_subvolumes(runner: &dyn CommandRunner, node: &str, mount_dir: &Path) -> Result<Vec<String>, PeekError>;
```

- [ ] **Paso 1: pruebas que fallan**, en `tests/screens.rs`. Imagen de cada pantalla nueva a 80×24 y 140×45, más:

```rust
#[test] fn walks_the_seven_screens_and_back() { /* Esc returns to each one with its choices intact; the header says 1/7 … 7/7 */ }
#[test] fn without_uefi_it_does_not_start() { /* message, only quitting works */ }
#[test] fn other_hardware_is_only_a_warning() { /* Intel, no AMD card, 2 GiB: three warnings, can continue */ }
#[test] fn offline_cannot_continue() { /* Network says it, offers nmtui and F5 to try again */ }
#[test] fn smooty_is_shown_but_cannot_be_chosen() { /* "todavía no disponible"; "Sin shell" is selected */ }
#[test] fn f2_shows_the_password_while_typing() { /* hidden, visible, hidden */ }
#[test] fn a_different_iso_keyboard_is_mentioned() { /* localectl says us, chosen latam: warning on Locale and User */ }
#[test] fn an_existing_home_folder_asks() { /* "ana" owned by 1234: use it or another name; using it gives reuse == Some(Owner { uid: 1234, gid: 1234 }) */ }
#[test] fn a_home_folder_of_the_system_cannot_be_used() { /* owner 0 or 999: only another name */ }
#[test] fn a_kept_btrfs_home_lets_you_pick_a_subvolume() { /* list with "(raíz)" and "@home" */ }
#[test] fn passwords_are_wiped_when_leaving() { /* after quitting or installing, both fields are empty */ }
```

- [ ] **Paso 2:** `cargo test -p octopus`. Esperado: no compila.
- [ ] **Paso 3: implementar.** Zonas horarias con `timedatectl list-timezones`; la lista se filtra escribiendo. El teclado de la ISO sale de `localectl status`; si no se puede leer, no se avisa nada. `read_homes` y `list_subvolumes` usan el montaje sin escrituras de `peek`.
- [ ] **Paso 4:** `cargo insta review` y `cargo test -p octopus`. Esperado: todo pasa, incluidas las 30 anteriores. Commit: `feat(tui): choose language, network, desktop and user`.

---

### Tarea 12: resumen, instalación y final

**Archivos:** crear `screens/install.rs`. Modificar `screens/summary.rs`, `app.rs`, `main.rs`, `text.rs`. Borrar `screens/progress.rs`, que queda reemplazado.

**Consume:** `install`, `Outcome`, `Event`, `Journal`, `resolve`, `check_space`.

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn the_summary_has_everything() { /* disks as before, plus: es_AR, latam, user and groups, "root recibe la misma contraseña", Mango, "Sin shell", 377 packages and 1,1 GB, services, Windows entry, local clock */ }
#[test] fn the_summary_tells_what_happens_to_home() { /* reused folder, mango.bak-…, ~/.cache link */ }
#[test] fn nothing_is_written_until_the_checks_pass() { /* the phrase starts the checks; an error returns to the summary: "No se tocó ningún disco" */ }
#[test] fn steps_show_done_current_and_pending() { insta::assert_snapshot!(render(&installing_at(Step::Base), 80, 24)); }
#[test] fn a_failure_offers_what_makes_sense() {
    // retry, shell, log, quit in every step; restore the table only before Mount; "terminar sin shell" only in Shell
}
#[test] fn done_only_when_everything_passed() { /* WithProblems: title "Instalado con problemas" and the list; never "Listo" */ }
#[test] fn an_unfinished_install_is_told_at_the_start() { /* step, disks changed, where the backups are */ }
```

- [ ] **Paso 2:** `cargo test -p octopus`. Esperado: fallan las 7 nuevas.
- [ ] **Paso 3: implementar.** `main` abre el diario antes que la terminal. `--dry-run` recorre todo, incluidas las comprobaciones previas, y se detiene ahí. `--demo` simula los nueve pasos. Reiniciar desmonta antes y llama a `systemctl reboot`. La terminal que se abre ante una falla recibe el destino ya montado y dice cómo entrar: `arch-chroot /mnt`.
- [ ] **Paso 4:** `cargo test --workspace && just lint`. Esperado: todo pasa. Recorrer `cargo run -p octopus -- --demo` en 80×24. Commit: `feat(tui): summary and installation`.

---

### Tarea 13: instalar, arrancar y comprobar en máquina virtual

**Archivos:** crear `vm/install.sh`, `vm/boot.py`, `crates/octopus-system/tests/install.rs`. Modificar `justfile` (`vm-install`).

**Cómo funciona.** `install.sh` crea las imágenes y una copia de `OVMF_VARS.4m.fd`, y corre `tests/install.rs` dentro de `virtme-ng` con `--disable-microvm`, `--network user` y OVMF por `--qemu-opts` (así `efivarfs` es real). Después `boot.py` arranca esas mismas imágenes y variables en QEMU, con `snapshot=on` para que cada arranque parta de lo mismo. Escribe con `send-key` por QMP. Los controles entran como unidad de `systemd` por SMBIOS tipo 11 (`io.systemd.credential.binary:systemd.extra-unit.…`), así el sistema probado no se modifica. La respuesta vuelve por el segundo puerto serie.

Los paquetes se guardan en `~/.cache/octopus-vm`, fuera del repositorio: solo la primera vez se bajan 1,1 GB. Hasta tres máquinas a la vez, de 6 GB cada una. No corre en GitHub.

- [ ] **Paso 1: instalaciones**

| Nombre | Caso |
|---|---|
| `this_pc` | Cuatro particiones de Windows con un sustituto de `bootmgfw.efi` en la primera y su entrada en la placa; `/boot` y `/` BTRFS en el mismo disco; `/home` ext4 conservado en otro, con `ana` (1234:1234), una configuración de Mango vieja, `.cache` como enlace roto y otra carpeta `beto`. `cache_on_root` activo. Contraseña `Ñu:1'2 x` |
| `one_disk` | `/` ext4 sin `/home` aparte, un disco XFS en `/mnt/datos`, entrar sin contraseña |

Cada una exige `Outcome::Installed`, lo conservado igual byte por byte, y en `/home` los mismos archivos con el mismo contenido y dueño, salvo los que el resumen anuncia. `this_pc` además controla que ningún nombre de `etc/passwd` ni de `etc/group` falte en la lista de `check_user`, que los paquetes instalados sean exactamente los que resolvió `resolve`, y que la contraseña no esté en ningún archivo de `/var/log`, `/etc` (salvo su resumen cifrado en `shadow`) ni `/run/octopus`.

- [ ] **Paso 2: arranques**

| Arranque | Se exige |
|---|---|
| `this_pc`, escribiendo usuario y contraseña | `mango` corre como `ana`, `mango-session.target` activo, ninguna unidad fallida, `linux-cachyos` en uso, ningún puerto abierto, `pacman -Syup` resuelve, `SUPER+Return` abre `kitty` |
| `this_pc`, segunda entrada | Arranca `linux-cachyos-lts` |
| `this_pc`, Windows | Aparece el texto del sustituto |
| `this_pc`, después de reinstalar los kernels y Limine con `pacman` | Arranca igual, con los archivos de `/boot` renovados |
| `this_pc` sin el disco de `/home` | Consola de emergencia en menos de 30 segundos; acepta la contraseña |
| `one_disk` sin el disco adicional | Mango abierto sin escribir nada; al salir, pide contraseña |

- [ ] **Paso 3: fallas provocadas**

| Falla | Se exige |
|---|---|
| Red cortada durante `Base` (`ip link set eth0 down`), y vuelta | `Stopped { step: Base }`; reintentar termina en `Installed` sin `mkfs` nuevos |
| Paquete inexistente | Falla antes de tocar los discos: imágenes idénticas |
| `/` llena durante `Base` | `Stopped`, se nombra el motivo, todo desmontado al salir |
| Proceso terminado con `SIGKILL` al empezar cada paso | `unfinished` nombra el paso; `install` desde ahí, con el mismo plan, termina en `Installed` |
| `SIGHUP` durante `Partitions` | La tabla queda completa y la copia existe |

- [ ] **Paso 4:** `just vm-install`. Esperado: 2 instalaciones, 6 arranques y 5 fallas pasan. Anotar cuánto tarda.
- [ ] **Paso 5: comprobar que las pruebas ven los errores.** Uno por vez y deshaciéndolo: sacar `rootflags` del menú; no escribir `pacman.conf`; agregar `fish` a la lista; montar `/home` sin `x-systemd.device-timeout`; formatear una partición conservada. Cada uno tiene que hacer fallar al menos una prueba.
- [ ] **Paso 6: con el teclado.** El programa real, en `tmux` dentro de la máquina virtual con UEFI, recorriendo las siete pantallas para el caso `this_pc`, y un arranque del resultado. Commit: `test(vm): install, boot and break`.

---

### Tarea 14: cierre

- [ ] **Paso 1:** `docs/stage-2-results.md`, con el mismo formato que el de la etapa 1: qué se comprobó, qué no y qué falta antes de la PC real.
- [ ] **Paso 2:** pasar al diseño las decisiones de "Para confirmar al aprobar" y lo verificado en su sección 12. Actualizar `CLAUDE.md`, `README.md` y el estado de este plan.
- [ ] **Paso 3:** `just lint && cargo test --workspace`, `just vm` y `just vm-install`. Todo pasa. `cargo tree -p octopus-core` no nombra `octopus-system`. `grep -rn '"sh"\|"bash"' crates/*/src` no encuentra nada. Commit: `docs: stage 2 results`.
- [ ] **Paso 4:** revisión independiente de toda la rama contra el diseño y este plan, con el foco de revisión incluido. Corregir lo importante con una prueba que falle primero.

## Límites de esta etapa

- No escribe en discos reales. Lo que quede pendiente para la PC va a `docs/stage-2-results.md`.
- Una máquina virtual no prueba la Radeon, el monitor, la placa ni un Windows verdadero.
- Si se corta la luz mientras se escriben las tablas, la copia se pierde: está en memoria hasta que se monta el disco nuevo, unos segundos después. Los datos conservados no se tocan en ese paso. Por eso la etapa 5 empieza con un respaldo.
- El comando `curl … | bash` y la versión compilada son la etapa 3. Smooty, la 4.
