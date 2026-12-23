# Octopus, etapa 3: el comando. Plan de implementación

> **Estado:** aprobado por el usuario el 22/12/2026, con ejecución directa.
>
> **Para quien lo ejecute:** SUB-SKILL REQUERIDA: `superpowers:executing-plans` o `superpowers:subagent-driven-development`. Los pasos usan casillas (`- [ ]`).

**Objetivo:** pegar `curl -fsSL https://github.com/raokz/octopus/releases/latest/download/install.sh | bash` en la ISO oficial de CachyOS abre Octopus, con un programa compilado y publicado por GitHub.

**Arquitectura:** `install.sh` comprueba, baja, verifica y abre; no sabe nada de discos. Una etiqueta `v*` hace que GitHub pruebe, compile un ejecutable único y publique tres archivos. Aparte se corrige lo que Octopus hace mal en la ISO real, y una prueba nueva arranca esa ISO y escribe el comando como una persona.

**Tecnología:** Bash y `shellcheck`, `x86_64-unknown-linux-musl`, GitHub Actions con `gh`, Python 3 sin dependencias, QEMU con OVMF, `tmux`. Solo para una prueba: Ventoy 1.1.19.

**Diseño:** `docs/superpowers/specs/2026-12-22-octopus-design.md`, secciones 5 (lo que se ve), 7, 8 (cómo se abre), 11 y 12.

## Para confirmar al aprobar

Aprobar el plan aprueba esta tabla.

| Decisión | Motivo |
|---|---|
| **En una PC real, la versión publicada abre siempre en modo prueba**: muestra los discos y comprueba todo, pero no instala. Se levanta en la etapa 5 | Hoy se puede llenar todo y recién al confirmar dice que no. Así el comando ya sirve para probar tu PC sin riesgo |
| Las herramientas que faltan las revisa el programa al abrir, no `install.sh` | La lista queda en un solo lugar, al lado del código que las usa. Para vos es igual: dice cuál falta antes de empezar |
| Si la descarga de un paquete falla, reintenta solo hasta dos veces | En un ensayo, un servidor recién actualizado no tenía `glibc` y la instalación se cortó |
| Para probar el arranque con Ventoy se baja `ventoy-1.1.19-linux.tar.gz` (20 MB) de su GitHub, a una carpeta de pruebas | Es como usás tu pendrive. No se instala en tu sistema ni entra al repositorio |
| La primera versión es `v0.1.0` | |

**Aprobar el plan no publica nada.** Antes de unir a `main` y antes de publicar `v0.1.0` se pregunta.

## Lo que ya se comprobó

El 22/12/2026 se arrancó la ISO oficial (`cachyos-desktop-linux-261123.iso`, con su suma verificada) en una máquina virtual, como pendrive USB, y se usó un borrador del comando.

| Qué | Resultado |
|---|---|
| `curl … \| bash` desde la consola y desde Konsole | Abre. `liveuser` tiene `sudo` sin contraseña y su consola es `bash` |
| Ejecutable único | Compila en 6 segundos, 3,7 MB, sin dependencias. Anda en la ISO |
| Instalar desde la ISO | Termina los nueve pasos en 105 segundos, con todo bajado de internet |
| **El pendrive de arranque aparece como un disco más** | Con memoria de sobra, la ISO se copia a la RAM y suelta el pendrive (`copytoram=auto`), así que `/run/archiso/bootmnt` no existe. En tu PC, con 64 GB, va a pasar siempre |
| **Termina "con problemas"** | `pacstrap -K` deja un `gpg-agent` con archivos abiertos en `/mnt`, y no se puede desmontar |
| **Una descarga con error 404 cortó un intento** | Faltaban `glibc`, `libgfortran` y `libstdc++` en `cdn77.cachyos.org`. En el siguiente siguió con otro servidor. No quedó registrado por qué el primero no pudo |
| **Las llaves de `pacman` tardan** | `pacman-init.service` sigue preparándolas cuando el escritorio ya está abierto |
| La ISO no trae | `tmux`, `socat` ni `expect`: la prueba tiene que escribir desde afuera |

## Restricciones generales

- Rama `stage-3-command`, en Linux. No en Windows.
- Código, comentarios, errores internos y commits en inglés. Textos para el usuario en español: en `crates/octopus/src/text.rs` y en `install.sh`. `docs/` en español.
- `install.sh` no toca discos ni instala nada en la ISO. Todo dentro de `main`, llamada en la última línea.
- Comandos con argumentos separados. Nunca `sh -c` desde Rust.
- El límite sigue: solo `/dev/vd*` dentro de una máquina virtual.
- No se agrega ningún paquete al sistema instalado.
- En los flujos de GitHub: permisos de solo lectura salvo el trabajo que publica, acciones fijadas por su `sha`, ninguna de terceros.
- El repositorio es público: sin contraseñas, series, correos ni rutas personales. La ISO y Ventoy no se suben.
- La ISO de prueba se lee de `$OCTOPUS_ISO` (por defecto `~/.cache/octopus-iso/cachyos.iso`) y se abre en solo lectura. Nunca se usa el pendrive del usuario.

## Foco de revisión

Cada línea tiene su prueba en la tarea indicada.

1. La descarga de `install.sh` se corta por la mitad: no se ejecuta nada (tarea 4).
2. Ventoy pone un dispositivo intermedio y además la ISO está en la RAM: el pendrive sigue sin aparecer (tareas 1 y 7).
3. Se pega el comando apenas aparece el escritorio, sin red o sin llaves todavía: espera o explica, no falla en el paso 3 (tareas 2 y 4).
4. Sale una versión nueva entre que se baja el guion y el programa: los dos son de la misma (tarea 4).
5. La ISO es vieja y no conoce las llaves nuevas: el error dice que hay que bajar una ISO actual (tarea 2).

## Archivos

| Archivo | Qué hace |
|---|---|
| `install.sh` | Lo que baja `curl`. En el repositorio dice `VERSION=dev` |
| `release/build.sh` | Arma `dist/`: guion con su versión, programa y sumas. Lo usan GitHub y las pruebas |
| `release/test_install.py` | Pruebas de `install.sh` con un servidor local y programas falsos |
| `release/check-tag.sh` | Dice si una etiqueta se puede publicar |
| `.github/workflows/test.yml` | Lo de ahora, más `shellcheck` y las pruebas del guion. Se puede llamar desde otro flujo |
| `.github/workflows/release.yml` | Con una etiqueta `v*`: prueba, compila y publica |
| `crates/octopus-system/src/live.rs` | Todo lo propio de correr en una ISO: pendrive de arranque, llaves, herramientas |
| `vm/iso.py` | Arranca la ISO oficial, escribe el comando e instala |

---

### Tarea 1: reconocer el pendrive de arranque

**Archivos:** crear `live.rs`; modificar `probe.rs`, `text.rs`, `screens/disks.rs`, `demo.rs`, `tests/screens.rs`.

**Produce:**

```rust
pub struct BootDisks { pub paths: Vec<String>, pub unknown: bool }        // unknown: a live system whose stick was not found
pub fn boot_disks(runner: &dyn CommandRunner) -> Result<BootDisks, RunError>;
// Probe: `hidden_boot_disk: Option<String>` becomes `boot: BootDisks`
```

Se prueban en orden y se usa la primera que encuentre algo:

1. El origen de `/run/archiso/bootmnt`, como ahora.
2. `cat /proc/cmdline`. El valor de `archisosearchuuid=` es el `UUID` de un `iso9660`; `img_dev=` y `archisodevice=` pueden ser `UUID=…`, `LABEL=…`, `/dev/disk/by-*/…` o un dispositivo; `archisolabel=` es una etiqueta. Se busca en `lsblk`, al que se le suman `UUID` y `PARTLABEL`. Cuentan **todos** los que coincidan.
3. Un disco extraíble con una partición de etiqueta `VTOYEFI`.

De cada uno se sube hasta el disco físico con `lsblk --inverse`, como ahora. Es una ISO si `findmnt /run/archiso/airootfs` da 0. `unknown` es verdadero si es una ISO y no se encontró nada.

- [ ] **Paso 1: pruebas que fallan** en `live.rs`, con `FakeRunner` y las salidas reales de la ISO:

```rust
#[test] fn found_where_it_is_mounted() { assert_eq!(boot(MOUNTED), ["/dev/sda"]); }
#[test] fn found_after_it_was_copied_to_memory() { assert_eq!(boot(COPIED), ["/dev/sda"]); }          // archisosearchuuid=2026-11-23-00-22-34-00
#[test] fn found_behind_ventoy() { assert_eq!(boot(VENTOY_COPIED), ["/dev/sda"]); }                   // /dev/mapper/ventoy over sda1
#[test] fn found_through_the_loopback_menu() { assert_eq!(boot(LOOPBACK), ["/dev/sda"]); }           // img_dev=UUID=… img_loop=/cachyos.iso
#[test] fn found_by_the_label_of_ventoy() { assert_eq!(boot(ONLY_LABEL), ["/dev/sda"]); }
#[test] fn a_fixed_disk_is_not_taken_for_ventoy() { assert!(boot(FIXED_WITH_LABEL).is_empty()); }
#[test] fn an_installed_system_has_no_stick() { assert_eq!(boot_disks(&installed()).unwrap(), BootDisks { paths: vec![], unknown: false }); }
#[test] fn it_says_when_it_does_not_know() { assert!(boot_disks(&live_without_stick()).unwrap().unknown); }
```

En `tests/screens.rs`: `the_disks_screen_says_when_the_stick_is_unknown`: con `unknown`, la pantalla 3 contiene `No sé desde qué pendrive arrancaste: fijate de no elegirlo`.

- [ ] **Paso 2:** `cargo test --workspace`. Esperado: no compila, falta `live`.
- [ ] **Paso 3:** implementar `boot_disks` y usarla en `probe`.
- [ ] **Paso 4:** `cargo test --workspace && vm/run.sh`. Esperado: todo pasa.
- [ ] **Paso 5:** commit `fix(system): know the boot stick after it is copied to memory`.

---

### Tarea 2: instalar bien desde la ISO

**Archivos:** modificar `live.rs`, `preflight.rs`, `steps/base.rs`, `steps/mod.rs`, `text.rs`, `main.rs`, `steps/tests.rs`.

**Produce:**

```rust
pub fn keys_ready(runner: &dyn CommandRunner) -> Result<(), RunError>;    // live.rs
// PreflightError::Keys(String)
pub fn unmount(runner, target)                                            // same signature; ends the agent first
```

- `keys_ready`: si `systemctl cat pacman-init.service` da 0, `systemctl start pacman-init.service`, que espera a que termine. Sin esa unidad no hace nada. Se llama en `check()` de `main.rs`, después de `online`.
- El agente: `gpgconf --homedir <target>/etc/pacman.d/gnupg --kill all`, solo si esa carpeta existe, al final de `base`, al empezar `start_again` y en `unmount`. Que falle no detiene nada.
- Reintento: en `base`, si `pacstrap` falla y su salida contiene `failed retrieving file`, se repite desde `start_again`, hasta dos veces, avisando con `Tell`. La espera es de 10 segundos y se corta si se pidió detener. Otra falla no se repite.
- `text.rs`: de la salida de `pacman` se muestran solo los trozos `error: …`, sin el avance de las descargas. Si alguno contiene `PGP`, `unknown trust` o `invalid or corrupted package`, se agrega: `Puede que la ISO sea vieja y no conozca las llaves nuevas: bajá la actual de cachyos.org.`

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn waits_for_the_keys_of_the_live_system()        // order: `systemctl start pacman-init.service` before `pacman -Sy`
#[test] fn a_system_without_that_unit_goes_on()
#[test] fn nothing_is_left_open_in_the_new_system()       // the last `gpgconf … --kill all` is before `umount --recursive`
#[test] fn a_download_that_fails_is_tried_again()         // fails once with "failed retrieving file" → Ok, 2 × pacstrap
#[test] fn it_gives_up_after_three_tries()                // 3 × pacstrap, StepError::Run
#[test] fn other_failures_are_not_repeated()              // "conflicting files" → 1 × pacstrap
#[test] fn asking_to_stop_ends_the_wait()                 // less than one second
// text.rs
#[test] fn only_the_errors_of_pacman_are_shown()          // no "downloading...", every "error:" on its own line
#[test] fn an_old_iso_is_explained()                      // contains "bajá la actual"
```

`Context` suma dos campos: `retry_wait: Duration`, para no esperar en las pruebas, y `stop: &AtomicBool`, que hoy solo conoce `install`.

- [ ] **Paso 2:** `cargo test --workspace`. Esperado: fallan las nuevas.
- [ ] **Paso 3:** implementar.
- [ ] **Paso 4:** `cargo test --workspace && vm/install-all.sh`. Esperado: `all of them passed`.
- [ ] **Paso 5:** commit `fix(system): install from the official live system`.

---

### Tarea 3: herramientas y modo prueba en una PC real

**Archivos:** modificar `live.rs`, `main.rs`, `text.rs`, `screens/mod.rs`, `tests/screens.rs`.

**Produce:**

```rust
pub const TOOLS: &[&str];                                                // every program Octopus runs outside of the new system
pub fn missing_tools(path: &OsStr) -> Vec<&'static str>;                 // looks in each folder of $PATH
pub fn is_virtual_machine(runner: &dyn CommandRunner) -> bool;           // moved from apply.rs
// app.rs: Mode::Preview — like DryRun, chosen by the program because this is a real computer
```

- `main.rs`, salvo con `--demo`: si falta algo, termina con `faltan programas en este sistema: X, Y. ¿Es la ISO oficial de CachyOS?` antes de leer los discos. Si no es una máquina virtual y no se pidió `--dry-run`, el modo es `Preview`.
- `Preview` se comporta como `DryRun`. El encabezado dice ` · prueba, no escribe nada`, y la pantalla 1 agrega: `Por ahora Octopus instala solo en máquinas virtuales. Acá podés ver tus discos y comprobar todo.`

- [ ] **Paso 1: pruebas que fallan**

```rust
#[test] fn the_list_of_tools_is_complete()   // every Cmd::new("x") of octopus-system/src, up to #[cfg(test)], is in TOOLS; and mkfs.fat, mkfs.btrfs, mkfs.ext4, mkfs.xfs, mkswap, arch-chroot, gpgconf, systemd-inhibit
#[test] fn a_missing_tool_is_named()         // a folder with all but two → those two
#[test] fn a_real_computer_never_gets_to_install()   // Preview, valid plan, right phrase → no Effect::Install, and says why
#[test] fn the_first_screen_says_that_it_is_a_preview()
```

- [ ] **Paso 2:** ver que fallan. **Paso 3:** implementar.
- [ ] **Paso 4:** `cargo test --workspace`. Esperado: todo pasa.
- [ ] **Paso 5:** commit `feat: only look on a real computer, and name what is missing`.

---

### Tarea 4: `install.sh`

**Archivos:** crear `install.sh`, `release/build.sh`, `release/test_install.py`; modificar `justfile`, `.gitignore` (`dist/`).

**Produce:** `release/build.sh` deja en `dist/` exactamente `install.sh`, `octopus` y `SHA256SUMS` (de los otros dos). Toma la versión de `Cargo.toml` y reemplaza la línea `VERSION=dev`. Compila con `cargo build --release --locked -p octopus --target x86_64-unknown-linux-musl`; el destino se agrega a `rust-toolchain.toml`. Falla si `file` no dice `static`.

Orden de `main "$@"`, con `set -euo pipefail` adentro:

| Paso | Si no se cumple, termina con 1 y dice |
|---|---|
| Hay una terminal: `/dev/tty` se puede abrir | `Hace falta una terminal.` |
| `uname -m` es `x86_64` | `Octopus es solo para PC de 64 bits (x86-64).` |
| Sin `--demo`: existe `/run/archiso` | `Esto no parece la ISO de CachyOS. Octopus se usa desde ahí, para no tocar un sistema instalado. Para ver un ejemplo, agregá al final del comando: -s -- --demo` |
| Sin `--demo`: existe `/sys/firmware/efi` | `La PC arrancó en modo BIOS. Elegí la entrada UEFI del pendrive.` |
| Baja `SHA256SUMS` y `octopus` de la misma versión | `No se pudo bajar Octopus. ¿Hay internet?` y la dirección |
| `sha256sum --check` de `octopus` | `La descarga llegó dañada. Probá de nuevo.` y borra la carpeta |
| Abre: `sudo <carpeta>/octopus "$@" </dev/tty`; sin `sudo` si es root o con `--demo` | Devuelve el código del programa |

- Versión: `${OCTOPUS_VERSION:-$VERSION}`, con o sin `v`. Direcciones: `https://github.com/raokz/octopus/releases/download/v<versión>/<archivo>`. Nunca `latest`: así guion y programa son de la misma. Con `VERSION=dev` y sin variables, dice que se use la versión publicada.
- `curl --fail --silent --show-error --location --proto '=https' --retry 5 --retry-connrefused --retry-all-errors --max-time 120`. Los reintentos cubren la red que todavía no subió.
- Carpeta: `mktemp -d /tmp/octopus.XXXXXX`. Queda al salir. Al final: `Para volver a entrar: sudo /tmp/octopus.…/octopus`, salvo que el programa no haya llegado a abrir.
- Solo para las pruebas: `OCTOPUS_URL` reemplaza la dirección (y permite `http`), `OCTOPUS_ROOT` va delante de `/run/archiso` y `/sys/firmware/efi`.

- [ ] **Paso 1: pruebas que fallan** en `release/test_install.py`. Levanta un servidor local, pone un `sudo` y un `octopus` falsos que anotan argumentos y si su entrada es una terminal, y corre `cat install.sh | bash -s -- <argumentos>` dentro de `pty.fork()`:

```python
def test_opens_with_the_keyboard_connected(): ...      # octopus got a tty, through sudo, exit 0
def test_passes_the_arguments_and_the_exit_code(): ... # --dry-run arrives; 7 comes back
def test_a_cut_script_runs_nothing(): ...              # for every line n, the first n lines: no request, no sudo
def test_a_damaged_download_is_not_run(): ...
def test_refuses(case): ...                            # no iso, bios, arm, no /dev/tty: its message, no request
def test_demo_works_anywhere_and_without_sudo(): ...
def test_script_and_program_are_the_same_version(): ...# requests only /v0.1.0/…, never latest
def test_an_older_version_can_be_asked_for(): ...      # OCTOPUS_VERSION=0.0.9 and v0.0.9
def test_waits_for_the_network(): ...                  # the server appears 3 s later
def test_offline_is_explained(): ...
def test_tells_how_to_come_back(): ...                 # that command works, and requests nothing
```

- [ ] **Paso 2:** `python3 release/test_install.py`. Esperado: falla, no existe `install.sh`.
- [ ] **Paso 3:** escribir `install.sh` y `release/build.sh`.
- [ ] **Paso 4:** `shellcheck install.sh release/*.sh vm/*.sh && python3 release/test_install.py && release/build.sh && (cd dist && sha256sum --check SHA256SUMS)`. Esperado: todo pasa.
- [ ] **Paso 5:** `just` suma `launcher` (pruebas del guion) y `dist`. Commit `feat: the command that opens Octopus`.

---

### Tarea 5: publicar desde GitHub

**Archivos:** modificar `.github/workflows/test.yml`; crear `.github/workflows/release.yml`.

- `test.yml`: `on: [push, workflow_call]`, y agrega `shellcheck` y `python3 release/test_install.py`. `push` no corre con etiquetas, para no probar dos veces. `actions/checkout` pasa a `3d3c42e5aac5ba805825da76410c181273ba90b1` (v7.0.1).
- `release.yml`, `on: push: tags: ['v*']`: trabajo `test` (el de arriba); trabajo `publish`, con `needs: test` y `permissions: contents: write`:
  1. Se detiene si la etiqueta no es `v` más la versión de `Cargo.toml`, o si el commit no está en `origin/main`.
  2. `release/build.sh` y `dist/octopus --version`, que tiene que decir la misma versión.
  3. `gh release create "$TAG" --draft --verify-tag --title "Octopus $TAG" --generate-notes dist/*`, y después `gh release edit "$TAG" --draft=false --latest`. Nadie ve una versión a medio subir.
- El nombre de la etiqueta entra por `env:`, nunca escrito dentro de un `run:`.

- [ ] **Paso 1:** la comprobación de versión y rama va en `release/check-tag.sh <etiqueta>`. Prueba en `release/test_install.py`, `test_only_a_tag_of_main_with_its_version_is_published`, en un repositorio temporal: `v0.1.0` en `main` pasa; `v0.1.1` y un commit de otra rama, no. Ver que falla y escribirlo.
- [ ] **Paso 2:** escribir los flujos.
- [ ] **Paso 3:** commit `ci: publish a version for each tag`. La prueba de verdad es la tarea 8: no se crean etiquetas antes.

---

### Tarea 6: la ISO oficial, de punta a punta

**Archivos:** crear `vm/iso.py`; modificar `justfile` y, si hace falta compartir algo, `vm/boot.py`.

**Usa:** `dist/`, de la tarea 4.

**Produce:** `vm/iso.py <carpeta> <caso>`. Sirve `dist/` en `10.0.2.2` (con `OCTOPUS_URL`), arranca la ISO como pendrive USB de solo lectura y entra como `liveuser` (sin contraseña) por una consola virtio (`hvc0`). `tmux` en la máquina de afuera muestra esa consola a 80×24, y ahí se escribe y se lee. Un guion de `systemd` por SMBIOS, como en `vm/boot.py`, informa desde adentro.

| Caso | Qué hace | Qué tiene que pasar |
|---|---|---|
| `install` | 12 GB de RAM. Pega el comando apenas aparece el escritorio, instala en `vda` y `vdb`, `q` | El pendrive no aparece; dice `Listo`; `/mnt` queda libre; muestra cómo volver a entrar. Después, `vm/boot.py <carpeta> normal` |
| `small` | 5 GB de RAM: la ISO no se copia. Hasta la pantalla 3 | El pendrive no aparece |
| `konsole` | Ctrl+Alt+T en el escritorio y el comando con el teclado de la máquina | Abre en Konsole con color real. Deja una imagen para mirar |
| `published` | `install`, con la dirección real y sin `OCTOPUS_URL` | Lo mismo |

- [ ] **Paso 1:** escribir `install` y correrlo con la tarea 1 y la 2 revertidas en una copia: tiene que fallar en `el pendrive no aparece` y en `Listo`. Es la prueba de que ve los dos errores.
- [ ] **Paso 2:** con el código actual, `install`, `small` y `konsole` a la vez. Esperado: `ok` en los tres, en menos de cinco minutos. Mirar la imagen.
- [ ] **Paso 3:** `just vm-iso`. Commit `test(vm): the command in the official live system`.

---

### Tarea 7: con Ventoy

**Archivos:** modificar `vm/iso.py`.

Caso `ventoy`: arma una imagen de 8 GB con `Ventoy2Disk.sh -i` sobre un dispositivo `loop` propio, copia la ISO adentro y arranca **desde esa imagen**. Comprueba antes que el destino sea un `loop` de ese archivo. Ventoy se baja con su suma `7eaa775fc5ecaef75ee81b5f0e98c976560db8e1d4032190ea8d70144da1e4a9`, a `~/.cache/octopus-iso`.

- [ ] **Paso 1:** armar la imagen y guardar lo que dicen, dentro de la ISO, `cat /proc/cmdline`, `lsblk --json` y `findmnt`, en modo normal y en modo GRUB2.
- [ ] **Paso 2:** si difieren de los datos de la tarea 1, reemplazarlos por los reales, ver fallar la prueba y corregir `boot_disks`.
- [ ] **Paso 3:** `vm/iso.py <carpeta> ventoy` con 12 GB. Esperado: el pendrive no aparece y se llega a la pantalla 4.
- [ ] **Paso 4:** commit `test(vm): boot the live system from Ventoy`. Si no arranca en QEMU por algo de Ventoy, queda anotado como pendiente para la PC real, no se inventa un resultado.

---

### Tarea 8: publicar y comprobar

- [ ] **Paso 1:** todo junto: `just lint`, `just test`, `just launcher`, `just vm`, `just vm-install`, `just vm-iso`. Revisión independiente y sus correcciones.
- [ ] **Paso 2:** `docs/stage-3-results.md`, `README.md` (el comando, `OCTOPUS_VERSION`, qué pasa en una PC real), `CLAUDE.md` y el diseño: sección 5 (pendrive), 7 (reintento), 8 (herramientas, modo prueba) y 12.
- [ ] **Paso 3: preguntar** antes de subir la rama y abrir el PR. **Preguntar** antes de unirlo.
- [ ] **Paso 4: preguntar** antes de publicar. Con el sí: etiqueta `v0.1.0` sobre `main`, y esperar el flujo.
- [ ] **Paso 5:** `vm/iso.py <carpeta> published`, con el comando tal cual está en el diseño. Esperado: `ok`. Anotarlo en los resultados.

## Lo que queda para vos

En tu PC, arrancando la ISO desde el pendrive, pegás el comando. No escribe nada. Hay que mirar:

- que aparezcan el NVMe y el HDD, con el candado en las particiones de Windows, y que el pendrive no esté;
- que llegue al resumen y la comprobación diga que está todo bien;
- que `sudo sfdisk --dump` de cada disco dé lo mismo antes y después.

Con eso se cierra lo que quedó pendiente de la etapa 1.

## Fuera de esta etapa

Escribir en discos reales (etapa 5), el paquete de Smooty (etapa 4), firmar las versiones y los cinco errores menores anotados en `docs/stage-2-results.md`.
