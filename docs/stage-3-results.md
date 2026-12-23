# Resultados de la etapa 3: el comando

Comprobado el 22/12/2026 con la ISO oficial `cachyos-desktop-linux-261123.iso`, con su suma verificada, en máquinas virtuales de QEMU con UEFI (OVMF). La ISO entra como pendrive USB y una consola de 80×24 hace de persona: escribe el comando y toca las teclas.

## Lo que se comprobó

| Qué | Resultado |
|---|---|
| Pegar el comando apenas aparece el escritorio e instalar en dos discos vacíos | Termina con "Listo" en entre un minuto y medio y tres minutos, con todo bajado de internet. `/mnt` queda libre y el sistema nuevo arranca |
| La ISO copiada a la memoria, que es lo que hace con 8 GB o más | El pendrive no aparece en la lista |
| Con 5 GB, donde sigue montada | Tampoco aparece |
| La ISO dentro de un pendrive con Ventoy 1.1.19, en su modo normal | El pendrive no aparece. Instala y arranca |
| Lo mismo en el modo GRUB2 de Ventoy | El pendrive no aparece |
| En Konsole, desde el escritorio | Se abre, con color real |
| La prueba ve los errores | Con el código de antes, falla porque el pendrive está en la lista y porque termina "con problemas" |
| `install.sh` cortado en cada línea, y letra por letra al final | No pide ni ejecuta nada |
| Descarga dañada, sin internet, sin terminal, BIOS, otro procesador, un sistema ya instalado | Lo dice, y no ejecuta nada |
| La red aparece unos segundos después | Espera |
| Sale una versión nueva justo en el medio | El guion y el programa son siempre de la misma versión |
| `v0.1.0`, publicada el 22/12/2026 por GitHub al crear la etiqueta: el comando real, con su dirección de internet | Baja, instala, termina con "Listo" en 81 segundos y el sistema nuevo arranca |
| Las pruebas de la etapa 2 | Siguen pasando todas |

## Qué se corrigió en el programa

- **El pendrive de arranque aparecía como un disco más.** La ISO se copia a la memoria y lo suelta, así que ahora se lo reconoce por la línea de arranque. Si no se puede saber cuál es, la pantalla de discos lo avisa.
- **Terminaba "con problemas".** `pacstrap` dejaba abierto un programa de llaves dentro del sistema nuevo. Ahora se cierra antes de desmontar.
- **Una descarga que fallaba cortaba la instalación.** Ahora reintenta hasta dos veces. Los demás errores no se repiten.
- **Las llaves de `pacman` tardan en estar listas** en la ISO. Ahora se las espera.
- Los errores de `pacman` se muestran sin el ruido de las descargas.
- Si falta un programa en el sistema, dice cuál antes de leer los discos.
- **En una PC real solo mira**: muestra los discos y comprueba todo, y no instala.

## Lo que encontró la revisión independiente

No encontró ninguna forma de que escriba en un disco real. Corregido, cada cosa del programa con una prueba que fallaba antes:

- Con una ISO vieja, la comprobación previa decía "Los servidores no responden". Ahora dice que hay que bajar la ISO actual.
- En una máquina virtual sin discos VirtIO, como las de VirtualBox, dejaba llenar todo y recién al final decía que no. Ahora abre en modo prueba.
- Un pendrive con un menú propio, y poca memoria, se mostraba sin aviso.
- El guion que arma la imagen de Ventoy tenía una protección que no frenaba nada.

## Queda anotado, sin corregir

- Dos casos de prueba de la ISO (`small` y `ventoy_grub2`) pasarían también si la lista de discos estuviera vacía. Los otros usan los discos y sí lo verían.
- Un menú propio que nombra el pendrive con `img_label=` no se entiende: en vez de ocultarlo, avisa que no sabe cuál es.
- Una versión que no existe en `OCTOPUS_VERSION`, o estar sin internet, tarda medio minuto en decirlo.

## Lo que falta comprobar

- El comando en la PC, en modo prueba: que los dos discos y los candados de Windows sean los correctos, que el pendrive no aparezca y que `sudo sfdisk --dump` dé lo mismo antes y después.
- Una ISO realmente vieja. El mensaje se probó con el error que da `pacman` cuando no conoce la llave.

## Cómo se repite

| Comando | Qué hace |
|---|---|
| `just launcher` | Las pruebas de `install.sh`, medio minuto |
| `just dist` | Compila y deja en `dist/` los tres archivos de una versión |
| `just vm-iso <carpeta>` | Los cinco casos con la ISO oficial, unos seis minutos y 24 GB de memoria |
| `sudo vm/ventoy.sh <carpeta>` | Arma antes el pendrive con Ventoy, en un archivo |
| `vm/iso.py <carpeta> published` | Lo mismo que `install`, con el comando real de internet |

La ISO se lee de `~/.cache/octopus-iso/cachyos.iso`, o de `$OCTOPUS_ISO`.

Para publicar: subir la versión en `Cargo.toml`, unir a `main` y crear la etiqueta `v` más esa versión. GitHub prueba, compila y publica; si la etiqueta no coincide o el commit no está en `main`, no publica nada.
