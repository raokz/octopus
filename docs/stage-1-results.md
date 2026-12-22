# Resultados de la etapa 1: discos

Comprobado el 22/12/2026 en Arch sobre WSL2, con máquinas virtuales de `virtme-ng` (kernel 7.3.9 de Arch).

## Lo que se comprobó

| Qué | Resultado |
|---|---|
| Crear particiones al lado de Windows | Las cuatro de Windows y la de `/home` quedaron iguales byte por byte |
| Lo que conserva `sfdisk` | Número, inicio, tamaño, tipo, identificador, nombre y atributos |
| `--wipe-partitions always` | Destruye las particiones conservadas: la prueba falla si alguien lo cambia. Va siempre `never` |
| Mirar sin escribir | ext4, XFS y BTRFS con el registro interno pendiente no cambian. Un montaje común de solo lectura sí los cambia |
| `ntfs3` y FAT32 | Se miran sin cambiar un byte, y así se detecta Windows |
| Restaurar la tabla | Después de borrar la partición de Windows y restaurar, todo vuelve igual |
| Formatos | FAT32, ext4, BTRFS, XFS y swap se crean con etiqueta y se montan |
| Programa completo | Con el teclado: crear `/boot` y `/`, conservar `/home`, confirmar y escribir |
| Algo montado o en uso | Se avisa al elegir y se frena antes de escribir, aunque se haya montado después |
| El sistema no tomó la tabla nueva | Se nota comparando lo que cree el kernel con lo pedido, y no se formatea |
| `--dry-run` | Las tablas y las particiones quedan iguales |

## Lo que falta comprobar

- `sudo ./target/debug/octopus --dry-run` en la PC, desde CachyOS o su ISO: que aparezcan los dos discos con los candados en Windows y que `sudo sfdisk --dump` dé lo mismo antes y después. WSL no ve los discos físicos.
- Los datos de prueba de `lsblk` y `smartctl` están escritos a mano. Hay que compararlos con los de la PC.
- Una partición con BitLocker y una NTFS hibernada, de verdad.

## Para resolver antes de escribir en discos reales

- Las copias de las tablas quedan en `/run/octopus/tables`, que se pierde al reiniciar.
- Si se cierra la terminal mientras escribe, no queda dicho qué se llegó a cambiar.
- Un solo disco que no se puede leer impide abrir el programa.
- Si al arrancar una partición queda en solo lectura, no se avisa.
- Al volver a una tabla MBR quedan restos de la GPT. El código de arranque del MBR no entra en la copia.

## Límite de esta etapa

Solo escribe en `/dev/vd*` y dentro de una máquina virtual. En cualquier otro caso se niega antes de leer nada.
