# Octopus

```
    .---.
   ( o o )
  _/|/|\|\_
```

Instalador en la terminal de un Arch mínimo con los repositorios de CachyOS, con discos y particiones totalmente a mano. Se elige el compositor (Mango) y la shell (Smooty), y al reiniciar el sistema ya está listo.

**Estado: instala en una máquina virtual. Todavía no escribe en discos reales y no hay ninguna versión publicada.**

## Cómo se va a usar

Desde la ISO oficial de CachyOS:

```bash
curl -fsSL https://github.com/raokz/octopus/releases/latest/download/install.sh | bash
```

No escribe en ningún disco hasta que se confirma el resumen.

## Documentos

- [Diseño](docs/superpowers/specs/2026-12-22-octopus-design.md)
- [Plan de la etapa 1: discos](docs/superpowers/plans/2026-12-22-octopus-etapa-1-discos.md) y sus [resultados](docs/stage-1-results.md)
- [Plan de la etapa 2: instalación](docs/superpowers/plans/2026-12-22-octopus-etapa-2-instalacion.md) y sus [resultados](docs/stage-2-results.md)

## Para probarlo sin riesgo

`cargo run -p octopus -- --demo` recorre todas las pantallas con discos inventados y no escribe nada.

Es un proyecto personal, hecho para equipos AMD con UEFI. No tiene relación con CachyOS, Calamares ni Octopi.