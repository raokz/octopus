# Resultados de la etapa 2: instalación

Comprobado el 22/12/2026 en Arch sobre WSL2, con máquinas virtuales de `virtme-ng` y QEMU con UEFI (OVMF). Los paquetes son los de ese día.

## Lo que se comprobó

Cada instalación se hace en imágenes descartables, con la misma forma que esta PC en chico: un disco con cuatro particiones de tipo Windows y otro con un `/home` lleno.

| Qué | Resultado |
|---|---|
| Instalar al lado de Windows, con el `/home` que ya existía | Las cuatro particiones de Windows quedan iguales byte por byte, y `/home` igual archivo por archivo, con sus dueños y permisos |
| Tamaño | 377 paquetes. Ni `fish`, ni `zsh`, ni herramientas de instantáneas |
| Dos discos vacíos, `/` en ext4 y entrar sin contraseña | Mango se abre solo. Al cerrarlo, se vuelve a pedir la contraseña |
| Los dos kernels del menú | Arrancan, y ninguna unidad queda fallida |
| Entrada de Windows en el menú | Arranca el programa de la partición de Windows. Es un sustituto, no Windows |
| Entrar con una contraseña difícil (`Ñ`, `:`, comilla y espacio) y teclado latinoamericano | Funciona en la pantalla de entrada y en la consola de emergencia |
| Escritorio | Mango abre `kitty`, el sonido responde y no queda ningún puerto abierto |
| Arrancar sin el disco de `/home` | Consola de emergencia en menos de 30 segundos. Acepta la contraseña |
| Reinstalar los kernels y Limine con `pacman` | Sus archivos en `/boot` se renuevan solos y el sistema arranca |
| Cerrar el programa en cada uno de los pasos | Al volver a empezar, la instalación termina bien |
| Corte de internet a mitad de la descarga | Se detiene, lo dice, y reintentar termina la instalación |
| Disco lleno | Lo dice antes de desempaquetar |
| Un paquete que no existe | Se sabe antes de tocar los discos |
| Cerrar la terminal mientras escribe las tablas | Ninguna tabla queda a medias y queda anotado dónde se detuvo |
| Un `~/.cache` que apunta a una instalación anterior | Se rehace. Sin eso, ninguna aplicación se abría |
| Contraseñas | No aparecen en el registro, en el plan ni en `/etc` |
| Programa completo | Instala escribiendo en él las siete pantallas, a 80×24, con todos los paquetes bajados de internet: dos minutos y medio. El sistema arranca y Mango abre `kitty` |
| `--demo` en 80×24 | Las siete pantallas, hasta el final |
| Las pruebas ven los errores | Se rompió el código de 14 maneras, de a una: las 14 hacen fallar al menos una prueba |

## Lo que se resolvió de la etapa 1

- Las copias de las tablas quedan también en `/var/log/octopus/tables` del sistema nuevo.
- Si se cierra la terminal mientras instala, queda anotado en qué paso estaba y qué disco se había cambiado.
- Un disco que no se puede leer se muestra aparte y no impide abrir el programa.
- Una partición o un disco de solo lectura se avisa.
- Al volver a una tabla MBR no quedan restos de la GPT, y el código de arranque entra en la copia.

## Lo que falta comprobar

- Windows de verdad en el menú de arranque. El sustituto prueba que se llega a su partición, no que Windows arranque.
- La Radeon, el monitor a 144 Hz y la placa: una máquina virtual no los tiene.
- La ISO oficial de CachyOS. Estas pruebas corren sobre Arch, con las llaves de CachyOS agregadas a mano. Es la etapa 3.
- `sudo ./target/debug/octopus --dry-run` en la PC, como quedó pendiente en la etapa 1, con una partición BitLocker y una NTFS hibernada.

## Límite de esta etapa

Sigue escribiendo solo en `/dev/vd*` y dentro de una máquina virtual, y tampoco toca las entradas de la placa fuera de ella. Se levanta en la etapa 5, con permiso del usuario.

## Cómo se repite

| Comando | Qué hace |
|---|---|
| `just vm` | Las pruebas de discos |
| `just vm-install` | Siete instalaciones, una actualización del arranque y seis arranques, con tres máquinas a la vez: unos cinco minutos |
| `just vm-keyboard <carpeta>` | Instala con el programa real, escribiendo en él, y arranca el resultado. Baja todos los paquetes |
