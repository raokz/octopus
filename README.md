# Octopus

```
    .---.
   ( o o )
  _/|/|\|\_
```

Instalador en la terminal de un Arch mínimo con los repositorios de CachyOS, con discos y particiones totalmente a mano. Se elige el compositor (Mango) y la shell (Smooty), y al reiniciar el sistema ya está listo.

**Estado: instala en una máquina virtual con discos VirtIO. En una PC real muestra los discos y comprueba todo, pero todavía no instala.**

## Cómo se usa

Se arranca con la ISO oficial de CachyOS, en modo UEFI. Se abre una terminal con Ctrl+Alt+T y se pega:

```bash
curl -fsSL https://github.com/raokz/octopus/releases/latest/download/install.sh | bash
```

No escribe en ningún disco hasta que se confirma el resumen, y no instala nada en la ISO. Al salir dice cómo volver a entrar.

- Para ver un ejemplo con discos inventados, en cualquier Linux: el mismo comando terminado en `| bash -s -- --demo`.
- Para usar una versión anterior: terminado en `| OCTOPUS_VERSION=0.1.0 bash`.

## Documentos

- [Diseño](docs/superpowers/specs/2026-12-22-octopus-design.md)
- [Plan de la etapa 1: discos](docs/superpowers/plans/2026-12-22-octopus-etapa-1-discos.md) y sus [resultados](docs/stage-1-results.md)
- [Plan de la etapa 2: instalación](docs/superpowers/plans/2026-12-22-octopus-etapa-2-instalacion.md) y sus [resultados](docs/stage-2-results.md)
- [Plan de la etapa 3: el comando](docs/superpowers/plans/2026-12-22-octopus-etapa-3-comando.md) y sus [resultados](docs/stage-3-results.md)

## Para probarlo sin riesgo

`cargo run -p octopus -- --demo` recorre todas las pantallas con discos inventados y no escribe nada.

Es un proyecto personal, hecho para equipos AMD con UEFI. No tiene relación con CachyOS, Calamares ni Octopi.