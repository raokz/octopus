# Octopus: diseño del instalador

Fecha: 22 de diciembre de 2026. Estado: **aprobado por el usuario el 22/12/2026**. El mismo día pidió cambiar la ISO propia por un comando de una línea; ese cambio está incorporado y aprobado (sección 8, "Cómo se abre"). También el 22/12/2026, al revisar el plan de la etapa 2, pidió una instalación mínima: Arch más los repositorios de CachyOS, sin sus agregados ni instantáneas (sección 6).

Proyecto aparte de la shell (`2026-12-22-smooty-shell-design.md`). Repositorio propio: `octopus`. Programa: `octopus`.

Nombre elegido por el usuario, como contra de Calamares: un pulpo frente a un calamar. No confundir con Octopi, el administrador gráfico de paquetes que trae CachyOS y que acá no se instala.

Marcas:

- **[Usuario]**: lo pidió la persona dueña del proyecto.
- **[Propuesta]**: decisión mía, corregible.
- **[Verificar]**: no comprobado todavía; se comprueba en la etapa indicada.

## 1. Intención

Un instalador de terminal que se abre con un solo comando desde la ISO oficial de CachyOS. Se eligen los discos y las particiones a mano, después el compositor y la shell, y el instalador arma un Arch mínimo con los repositorios de CachyOS. Al reiniciar, la PC entra a Smooty.

### Lo pedido [Usuario]

1. Instalador en terminal (TUI), en lugar de Calamares, con todo el recorrido de instalación.
2. Discos totalmente a mano: elegir un disco, crear particiones, pasar a otro disco y crear más.
3. Con los discos listos, elegir qué instalar: compositor (por ahora solo Mango) y shell (Smooty).
4. Primero se instala el sistema y después se aplica Smooty.
5. Al salir de la ISO y reiniciar, el sistema arranca con Smooty sobre CachyOS.
6. Es solo para su uso.
7. Vive en un repositorio de GitHub y se ejecuta con `curl -fsSL … | bash`.
8. Instalación mínima: Arch más los [repositorios optimizados de CachyOS](https://wiki.cachyos.org/es/features/optimized_repos/). Nada de más de lo que trae la distribución, como `fish` o `zsh`.

### Sería un fracaso si

- Se pierde un dato que no figuraba como borrado en el resumen.
- Windows deja de arrancar.
- Dice "listo" y el sistema no arranca.
- Falla a mitad de camino y deja sin saber en qué estado quedó el disco.

### Fuera de alcance de la primera versión [Propuesta]

- **Achicar, agrandar o mover particiones existentes.** Calamares lo permite; acá no. Es la operación más riesgosa y tu NVMe ya tiene unos 687 GB libres. Se puede agregar después.
- Cifrado, RAID y LVM. Lo que exista se muestra y se conserva, pero no se crea ni se usa.
- NVIDIA, Intel, portátiles, BIOS antiguo y Secure Boot.
- Instalar sin internet y armar una ISO propia. La oficial de CachyOS ya trae todas las herramientas necesarias. Se puede agregar después.
- Otros idiomas y actualizar una instalación existente.

## 2. Equipo de destino

Ryzen 7 9850X3D (Zen 5), Radeon AI PRO R9700, 64 GB de RAM, UEFI con Secure Boot apagado, red por cable. NVMe Corsair MP600 con Windows en las particiones 1 a 4, y HDD ST1000LM014 con una partición Linux de 931 GB cuyo contenido no se conoce.

El instalador comprueba al empezar: x86-64 con UEFI, CPU y GPU AMD y al menos 4 GB de RAM. Sin UEFI no sigue. Lo demás es un aviso.

## 3. Enfoques considerados

| Enfoque | A favor | En contra |
|---|---|---|
| **Instalador propio en Rust** (recomendado) | El recorrido exacto que pediste, comprobaciones propias, el mismo lenguaje que la shell | Hay que escribir y probar la parte de discos |
| Modificar el de CachyOS (`New-Cli-Installer`) | Ya instala CachyOS | C++23, menús de otro estilo, GPL-3.0, seguir sus cambios |
| Interfaz propia que le pasa un archivo al de CachyOS | Menos código | Su modo automático pide un solo disco, que según su documentación se borra entero |

El usuario respondió a la propuesta del instalador propio con "solo para mí, escribí el diseño completo"; aprobó este documento el 22/12/2026.

Se consulta el código de CachyOS para saber qué pasos hace y en qué orden. No se copia.

## 4. Recorrido

Siete pantallas. Se puede volver atrás desde cualquiera hasta confirmar el resumen. Hasta ese momento no se escribe nada en ningún disco.

| Pantalla | Qué se elige | Valor inicial |
|---|---|---|
| 1. Idioma y teclado | Idioma del sistema, teclado, zona horaria. Campo para probar el teclado | `es_AR.UTF-8`, `latam`, `America/Argentina/Buenos_Aires` |
| 2. Red | Muestra si hay internet. Con cable no hay que hacer nada; para Wi-Fi abre `nmtui` | automática |
| 3. Discos | Sección 5 | sin cambios |
| 4. Compositor y shell | Mango; Smooty o "Sin shell" | Mango y Smooty |
| 5. Usuario | Nombre de usuario, contraseña dos veces, nombre del equipo, entrar sin contraseña | equipo `smooty`; entrar sin contraseña: no |
| 6. Resumen | Todo lo que se va a hacer, disco por disco. Confirmación escrita | |
| 7. Instalación | Avance por pasos, registro a la vista | |

El teclado se guarda como un par: el nombre para el escritorio (`latam`) y el de la consola (`la-latin1`), que es el que usa la pantalla de entrada. Octopus no cambia el teclado de la ISO: si es distinto del elegido lo avisa, hay un campo para probarlo y `F2` muestra la contraseña mientras se escribe.

No se detecta la ubicación por internet. El instalador va en español **[Propuesta]** y su código en inglés **[Usuario]**.

Teclas: flechas o `hjkl` para moverse, `Enter` para elegir, `Tab` para cambiar de zona, `Esc` para volver, `F1` para la ayuda. También funciona con mouse. Las acciones de cada pantalla están siempre escritas abajo.

**Cómo se ve [Propuesta].** Corre en la terminal de la ISO oficial (Konsole), con color real, letra nítida en 4K y mouse. También funciona en una consola común, con 16 colores y bordes simples.

## 5. Discos

### Lo que se ve

```
 Octopus                                             3/7 Discos
┌ Discos ──────────────────┐┌ Corsair MP600 · 931,5 GB · GPT ─────────────────┐
│▸ Corsair MP600    NVMe   ││ N  Tamaño    Formato  Montaje  Acción           │
│  931,5 GB                ││ 1  200 MB    FAT32    —        conservar        │
│  ST1000LM014      HDD    ││ 2  16 MB     —        —        conservar        │
│  931,5 GB                ││ 3  243,2 GB  NTFS     —        conservar        │
│                          ││ 4  0,9 GB    NTFS     —        conservar        │
│                          ││ 5  4 GB      FAT32    /boot    crear            │
│                          ││ 6  683 GB    BTRFS    /        crear            │
└──────────────────────────┘└─────────────────────────────────────────────────┘
 Falta: nada. 2 particiones nuevas, 0 borradas.
 n nueva  e editar  d borrar  t tabla nueva  u deshacer  r rehacer  → seguir
```

Arriba de la tabla va una barra proporcional con el disco. La lista de discos muestra modelo, tipo, tamaño y número de serie. El USB desde el que se arrancó no aparece: se busca el disco físico que está detrás, porque Ventoy presenta la ISO como otro dispositivo. Si la ISO se copió a la memoria y ya lo soltó, se lo reconoce por la línea de arranque; si no se puede saber cuál es, se avisa. Los demás discos extraíbles se muestran con un aviso.

### Lo que se puede hacer

| Acción | Detalle |
|---|---|
| Crear | En cualquier espacio libre: tamaño (`4G`, `50%` o el resto), formato, montaje, etiqueta |
| Editar | Una nueva: todo. Una existente: montaje, y elegir entre conservar o formatear |
| Borrar | Marca la partición y muestra el espacio que quedaría libre |
| Tabla nueva | Vacía el disco entero y crea una tabla GPT |
| Deshacer y rehacer | Sin límite, en todos los discos |

Formatos: BTRFS, ext4, XFS, FAT32 y swap. Una partición NTFS o exFAT existente se puede montar conservándola, en una ruta propia y nunca como `/home`. Las NTFS con Windows, solo en modo lectura. Jamás se fuerza el montaje de una que Windows dejó hibernada. Un disco con tabla MBR se puede montar conservando sus particiones; para crear hace falta una tabla nueva.

Montajes sugeridos: `/`, `/boot`, `/home`, swap y ninguno. Se puede escribir otro, por ejemplo `/mnt/datos`. No se aceptan rutas del sistema como `/etc`, `/usr`, `/dev`, `/proc`, `/sys` o `/run`.

Los tamaños se calculan en GiB y se muestran como "GB", igual que Windows. Las particiones se alinean a 1 MiB.

### Reglas que se controlan mientras se edita

- Exactamente un `/`, en BTRFS, ext4 o XFS, de 30 GB o más.
- Exactamente un `/boot`: FAT32, tipo EFI, de 1 GB o más. Con menos de 4 GB avisa, que es lo que pide CachyOS para Limine.
- `/home` y las rutas del sistema van en un formato de Linux.
- Dos particiones no comparten montaje.
- Sin cumplir esto no se puede seguir, y la línea de abajo dice qué falta.

### Protección de Windows y de los datos

- Una partición de Windows aparece con candado: la de arranque con archivos de Microsoft, la reservada, las NTFS con Windows y la de recuperación. Para borrarla o formatearla hay que quitar el candado con `L` y escribir `WINDOWS`. Es posible, pero no por accidente. "Tabla nueva" no se puede usar en un disco mientras tenga una partición con candado.
- Nunca se usa el arranque de Windows como `/boot`. Smooty lleva el suyo.
- Al elegir una partición existente se puede mirar adentro con `v`: bloquea la partición contra escritura (`blockdev --setro`), la monta en modo lectura sin aplicar cambios pendientes del registro interno (`noload`, `norecovery` o `rescue=nologreplay`, según el formato), muestra carpetas y espacio usado, desmonta y quita el bloqueo. Un montaje de solo lectura común puede escribir. La detección de Windows y de contenido usa el mismo método. Sirve para decidir qué hacer con el HDD.
- El formato de una partición existente arranca siempre en "conservar".

### `/home` que ya existe

Es el caso del HDD, así que tiene reglas propias:

- Si dentro ya hay una carpeta con el nombre de usuario elegido, se muestra y se pregunta: usarla o elegir otro nombre.
- Si se usa, el usuario nuevo recibe el mismo número de usuario que el dueño de la carpeta, y su grupo principal el mismo número de grupo, para que los archivos sigan siendo suyos. Si el dueño es root o un número menor que 1000, no se permite usarla.
- No se pisa ningún archivo: solo se agregan los que faltan. Si ya hay una configuración de Mango, se renombra a `mango.bak-AAAAMMDD-HHMM` antes de poner la nueva, y el resumen lo avisa.
- Otras carpetas de usuario quedan como están.
- Si `/home` está en un disco mecánico, `~/.cache` va en el NVMe: un enlace a `/var/cache/home-<usuario>`, como en la guía de instalación. Al reinstalar ese enlace queda apuntando a algo que ya no existe, así que el instalador vuelve a crear el destino, aunque `/home` ahora esté en un disco rápido: sin él no se abre ninguna aplicación. Si `~/.cache` es una carpeta común, no la toca.

### BTRFS

Con `/` en BTRFS se usan los subvolúmenes de CachyOS: `@`, `@root`, `@srv`, `@cache`, `@tmp`, `@log`, y `@home` solo si `/home` no tiene partición propia. Opciones: `compress=zstd`, `noatime`. No se instalan herramientas de instantáneas **[Usuario]**; los subvolúmenes quedan listos por si se quieren agregar después.

Un BTRFS existente se conserva montando su raíz o el subvolumen que se elija de una lista. No se puede usar como `/` sin formatear.

## 6. Qué se instala

### Archivos de componentes

Cada opción de la pantalla 4 es un archivo del repositorio de Octopus. Agregar otro compositor es agregar un archivo, sin tocar el instalador:

```toml
id = "mango"
kind = "compositor"          # compositor | shell
name = "Mango"
description = "Compositor Wayland liviano"
packages = ["mangowm", "xorg-xwayland", "xdg-desktop-portal-wlr"]
session_command = "mango"
session_target = "mango-session.target"

[[files]]                    # copied into the user's home
source = "mango/config.conf"
target = ".config/mango/config.conf"
```

Una shell agrega `compositors = ["mango"]`, sus servicios de usuario y las líneas que suma a la configuración del compositor. Un archivo mal escrito impide sacar una versión nueva, no se descubre instalando.

### Contenido [Usuario: mínimo]

| Grupo | Paquetes principales |
|---|---|
| Base | `base`, `linux-firmware`, `amd-ucode`, `networkmanager`, `sudo`, `dosfstools`, `nano`, y las herramientas de cada formato que se use: `btrfs-progs`, `e2fsprogs`, `xfsprogs`, `exfatprogs`, `ntfs-3g` |
| Repositorios | Llaves y listas de servidores de CachyOS |
| Kernel | `linux-cachyos` y `linux-cachyos-lts`, para tener uno de repuesto en el menú de arranque |
| Arranque | `limine`, `efibootmgr` |
| Video | `mesa`, `vulkan-radeon` |
| Audio | `pipewire`, `pipewire-pulse`, `wireplumber` |
| Escritorio | Mango, portales, `polkit-gnome`, `greetd`, `greetd-tuigreet`, letras Noto y JetBrains Mono Nerd, `kitty`, `fuzzel` |
| Shell | `smooty`, o nada |

Repositorios: el instalador detecta la CPU y activa los de CachyOS que corresponden; en esta PC, los `znver4`, que cubren Zen 4 y 5. Servicios activos: NetworkManager, hora automática, `fstrim.timer` y `greetd`. No se instalan los ajustes de CachyOS, ni otra consola además de `bash`, ni SSH, cortafuegos, Bluetooth, navegador o administrador de archivos. Lo que necesite Smooty lo trae su paquete.

El usuario administra con `sudo` y su contraseña. `root` recibe la misma contraseña: si estuviera bloqueada y un disco fallara al arrancar, la consola de emergencia no dejaría entrar a arreglarlo.

**Si falla un disco al arrancar.** Los montajes adicionales son opcionales (`nofail`, 10 segundos de espera) y el sistema arranca sin ellos. `/`, `/boot` y `/home` son obligatorios: sin `/home`, el escritorio abriría vacío y guardaría archivos en el lugar equivocado. En ese caso aparece la consola de emergencia y pide la contraseña.

### Smooty

- Es un paquete de Arch (`smooty-*.pkg.tar.zst`) publicado en las versiones del repositorio de la shell en GitHub, con su suma SHA-256. La receta (`PKGBUILD`) vive en ese repositorio y se escribe al cerrar su fase 3. Octopus lo baja y lo comprueba **antes** de tocar los discos.
- Se instala **después** de que el sistema esté completo y arrancable **[Usuario]**.
- El paquete declara sus servicios de usuario, `smooty.service` y `smooty-guard.service`, que arrancan con `mango-session.target`.
- En la configuración de Mango agrega la línea `source_optional=./smooty.conf`, como dice el diseño de la shell.
- **Smooty todavía no existe.** Mientras no haya un paquete publicado, la pantalla 4 la muestra como "todavía no disponible" y queda elegida "Sin shell": Mango con la configuración base de la fase 0.
- Se actualiza instalando con `pacman -U` el paquete de la versión nueva.

### Entrada al sistema

`greetd` con `tuigreet`: pide la contraseña y abre Mango con Smooty. Si se activó "entrar sin contraseña", la primera sesión después de encender entra directo; al cerrarla, vuelve a pedirla.

## 7. Instalación

### Antes de tocar los discos

Todo lo que puede fallar sin riesgo se prueba primero:

1. Hay internet y los servidores responden.
2. Se bajan las listas de paquetes y se resuelven **todas** las dependencias, en una carpeta temporal. Si falta un paquete, se sabe acá.
3. El espacio alcanza para lo elegido.
4. Se vuelven a leer los discos y se comparan con lo que se vio en la pantalla 3, por modelo, número de serie y tabla de particiones. Si algo cambió, no sigue.
5. Se guarda una copia de cada tabla de particiones que se va a modificar.

### Confirmación

El resumen lista cada disco por modelo y número de serie, y cada partición con su antes y su después. Lo que se borra va en rojo y con su contenido detectado.

- Si no se pierde nada: escribir `INSTALAR`.
- Si se borra o formatea algo existente: escribir `BORRAR` seguido del modelo de cada disco afectado, por ejemplo `BORRAR ST1000LM014`.

### Pasos

| Paso | Qué hace | Si falla |
|---|---|---|
| 1. Particiones | `sfdisk`, un disco por vez. Las particiones que se conservan mantienen número, inicio, tamaño e identificador | Se detiene. Muestra qué disco se llegó a modificar y ofrece restaurar su tabla. Reintentar, solo después de restaurarla |
| 2. Formato y montaje | `mkfs`, subvolúmenes y montaje en `/mnt` | Reintentar |
| 3. Sistema base | `pacstrap` con los repositorios de Arch y de CachyOS. Antes escribe el teclado y el idioma de la consola | Si fue una descarga, reintenta solo hasta dos veces. Después, reintentar; no baja de nuevo lo que ya tiene. Al terminar bien, borra lo bajado |
| 4. Configuración | `fstab` por UUID, idioma, teclado, hora, nombre del equipo, servicios | Reintentar |
| 5. Usuario | Cuenta, grupos, contraseña, carpeta personal. En una carpeta existente, `useradd -M` y copia solo de lo que falta | Reintentar |
| 6. Arranque | Limine en su propia partición, un menú fijo con los dos kernels (`root=UUID=…` y, con BTRFS, `rootflags=subvol=/@`) y entrada en la placa. Si detecta Windows, lo suma al menú | Reintentar |
| 7. Compositor | Mango y su configuración | Reintentar |
| 8. Shell | Smooty y sus servicios | Reintentar, o terminar sin shell |
| 9. Comprobación | Lista de abajo | Muestra qué no pasó |

Solo puede haber un Octopus abierto. Si se cierra su terminal, termina el paso en marcha, desmonta y se cierra.

Restaurar la tabla solo se ofrece si todavía no se formateó nada: después ya no recuperaría los datos, y se dice así.

Cada paso se puede repetir sin arruinar lo anterior. Ante una falla se puede reintentar, abrir una terminal, ver el registro o salir dejando todo desmontado. No hay modo que siga de largo ante un error.

### Comprobación final

Antes de decir "listo", comprueba en el sistema recién instalado:

- cada línea de `fstab` apunta a una partición que existe;
- los dos kernels y sus imágenes de arranque están en `/boot` y en el menú de Limine, y sus opciones apuntan al identificador y subvolumen correctos;
- la placa tiene la entrada de arranque nueva y conserva la de Windows;
- el usuario existe, tiene contraseña y es dueño de su carpeta;
- los servicios están activados y los repositorios de CachyOS, configurados;
- la configuración de Mango pasa `mango -c <archivo> -p`;
- los paquetes elegidos están instalados;
- las particiones conservadas tienen el mismo inicio, tamaño e identificador que antes.

Si algo no pasa, dice "Instalado con problemas" y los lista. Después desmonta todo y ofrece reiniciar.

### Registro y contraseñas

El registro completo queda en `/var/log/octopus/` del sistema nuevo, junto con las copias de las tablas de particiones. Las contraseñas se pasan por entrada estándar, no aparecen en registros, en el plan ni en la lista de procesos, y se borran de la memoria al terminar.

## 8. Arquitectura

| Crate | Responsabilidad | Toca el sistema |
|---|---|---|
| `octopus-core` | Modelo de discos, plan, reglas, deshacer, componentes, cálculo de cambios | No: funciones puras |
| `octopus-system` | Leer discos (`lsblk`, `sfdisk --json`, `blkid`) y ejecutar los pasos | Sí, es el único |
| `octopus` | Pantallas con `ratatui` 0.30 y `crossterm` 0.29 | A través del anterior |

```
discos reales ──lectura──▸ DiskSnapshot ─┐
                                         ├─▸ InstallPlan ─▸ lista de operaciones ─▸ ejecutor
elecciones de las pantallas ─────────────┘        │
                                            reglas y resumen
```

- **El resumen y el ejecutor usan la misma lista de operaciones.** No hay forma de que se ejecute algo que el resumen no mostró.
- La interfaz corre en un hilo y los pasos en otro; se comunican con mensajes.
- Los comandos se lanzan con argumentos separados, nunca armando un texto para la consola. Todo pasa por una interfaz `CommandRunner`, que en las pruebas se reemplaza por una falsa.
- El plan se puede guardar en un archivo, sin contraseñas, para repetir una instalación en las pruebas.

### Cómo se abre [Usuario]

Se arranca con la ISO oficial de CachyOS, se abre una terminal y se pega:

```bash
curl -fsSL https://github.com/raokz/octopus/releases/latest/download/install.sh | bash
```

Revisado el 22/12/2026: la ISO de escritorio incluye `arch-install-scripts`, `smartmontools`, `efibootmgr`, las llaves y listas de servidores de CachyOS y las herramientas de todos los formatos, y su usuario tiene `sudo` sin contraseña.

`install.sh` solo prepara y abre; no toca discos ni instala nada en la ISO:

1. Todo el guion va dentro de una función que se llama en la última línea. Si la descarga se corta, no se ejecuta una mitad.
2. Comprueba x86-64, UEFI, internet y que esté corriendo desde una ISO. En un sistema ya instalado se niega, salvo con `--demo`, que usa discos inventados.
3. Baja el programa a una carpeta temporal y compara su suma SHA-256. Si no coincide, no lo ejecuta.
4. Lo abre con `sudo` y la entrada conectada a `/dev/tty`. Sin eso el teclado no funcionaría, porque con `curl | bash` la entrada estándar es el propio guion.
5. Al salir muestra el comando para volver a entrar sin bajar todo de nuevo.

**Hasta la etapa 5, en una PC real abre siempre en modo prueba**: muestra los discos y comprueba todo, pero no instala. Lo mismo en una máquina virtual sin discos VirtIO.

El programa es un solo ejecutable, sin dependencias (`x86_64-unknown-linux-musl`). Lo compila GitHub Actions al marcar una versión, y solo si pasan todas las pruebas. Guion, programa, componentes y sumas salen de la misma versión. `OCTOPUS_VERSION` permite pedir una anterior.

**El repositorio tiene que ser público**: `curl` no puede leer uno privado sin una clave. No contiene contraseñas, números de serie ni datos personales. La suma detecta descargas dañadas, pero no protege si alguien entra a la cuenta de GitHub; para eso, verificación en dos pasos en la cuenta.

En la ISO hay un escritorio en marcha, así que Octopus impide que la PC se suspenda mientras instala. Si una partición quedó montada por el explorador de archivos, la muestra "en uso" y ofrece desmontarla.

## 9. Pruebas

Ninguna prueba automática toca discos reales. El ejecutor de pruebas solo acepta discos virtuales, y se niega si no está dentro de una máquina virtual.

| Nivel | Qué cubre |
|---|---|
| Reglas | Cada regla de la sección 5, tamaños, alineación, deshacer, planes generados al azar que nunca pueden tocar una partición conservada |
| Pantallas | Imágenes de texto de cada pantalla, a 80×24 y a tamaño completo |
| Discos virtuales | Copia de esta PC en chico: un disco con cuatro particiones de tipo Windows y otro con `/home` lleno de archivos |
| Instalación completa | En QEMU con UEFI: instala, reinicia, entra con el usuario y comprueba que Mango y la shell estén activos |
| Fallas provocadas | Corte de internet, disco lleno, paquete inexistente, cierre en cada paso, arranque sin el disco de `/home` y sin un disco adicional |
| Mirar sin tocar | `v` sobre particiones con cambios pendientes: el contenido queda idéntico, byte por byte |

**La prueba que manda:** después de cada instalación completa se compara el contenido de las particiones conservadas, byte por byte, con el de antes. Una sola diferencia es un error que frena todo. `/home` conservado se compara archivo por archivo, porque montarlo cambia datos internos.

Límite conocido: una máquina virtual no prueba la Radeon, el monitor a 144 Hz ni la placa. Eso se ve recién en la PC.

## 10. Orden de trabajo

| Etapa | Qué queda al terminar | Necesita |
|---|---|---|
| 1. Discos | La pantalla de discos completa, aplicando cambios en discos virtuales | Un Linux donde programar |
| 2. Instalación | Instala Arch con los repositorios de CachyOS y Mango en una máquina virtual, y arranca | Etapa 1 |
| 3. Comando | El comando abre Octopus desde la ISO oficial, con versiones compiladas por GitHub | Etapa 2 |
| 4. Smooty | Smooty se baja, se instala y está activa en el primer arranque | Fase 3 de la shell, que trae el bloqueo de pantalla |
| 5. PC real | Instalación en esta PC, con respaldo previo | Etapas 1 a 4 |

**Relación con la shell [Propuesta].** Para programar cualquiera de los dos hace falta un Linux, así que la primera instalación de esta PC sigue siendo con Calamares, con la guía ya escrita. Después: fase 1 de la shell, etapas 1 a 3 del instalador, fases 2 y 3 de la shell y etapa 4. La etapa 5 significa reinstalar esta PC: el sistema se reemplaza y `/home`, en el HDD, se conserva.

Cada etapa tiene su propio plan.

## 11. Riesgos

| Riesgo | Respuesta |
|---|---|
| Un error borra datos | Partición conservada comprobada byte por byte, candado de Windows, confirmación escrita, respaldo previo |
| CachyOS cambia nombres de paquetes | Se resuelven todos antes de tocar los discos; las listas están en archivos, no en el código |
| La placa pierde la entrada de arranque de Windows | Se crea una entrada nueva sin borrar las otras y se comprueba al final |
| El HDD está fallando | Se lee su estado SMART y se avisa en la pantalla de discos |
| Cambia la ISO oficial y falta una herramienta | El programa las comprueba todas antes de leer los discos y dice cuál falta |
| Un servidor recién actualizado no tiene un paquete | La descarga se reintenta sola hasta dos veces |
| GitHub no responde | No se tocó ningún disco: se intenta más tarde |

## 12. Queda por verificar

- Etapa 1: que `sfdisk` conserve los identificadores al agregar particiones.
- Etapa 2: que Limine arranque Windows desde su menú. Funciona con un programa sustituto en una máquina virtual; falta con Windows.
- Etapa 3: el comando publicado funciona en la ISO oficial, en una máquina virtual. Con Ventoy se comprobó antes de publicar. Falta en la PC real.
- Etapa 4: que `mango-session.target` arranque los servicios de Smooty.

## 13. Queda a criterio de quien construye

Estructura interna de los crates, nombres de tipos, formato del plan guardado, colores exactos y textos de ayuda.
