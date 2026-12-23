# Octopus

Instalador en la terminal de un Arch mínimo con los repositorios de CachyOS. Rust con `ratatui`. Se abre con `curl … | bash` desde la ISO oficial de CachyOS.

- Diseño: `docs/superpowers/specs/2026-12-22-octopus-design.md`
- Plan de la etapa 1: `docs/superpowers/plans/2026-12-22-octopus-etapa-1-discos.md`
- Plan de la etapa 2, aprobado el 22/12/2026 con ejecución directa: `docs/superpowers/plans/2026-12-22-octopus-etapa-2-instalacion.md`
- Plan de la etapa 3, aprobado el 22/12/2026 con ejecución directa: `docs/superpowers/plans/2026-12-22-octopus-etapa-3-comando.md`
- Resultados de la etapa 1: `docs/stage-1-results.md`
- Resultados de la etapa 2 y lo que falta antes de escribir en discos reales: `docs/stage-2-results.md`
- Resultados de la etapa 3, y cómo se publica una versión: `docs/stage-3-results.md`

## Reglas

- Responder en español rioplatense. Cuando hay varias opciones, ofrecerlas como opciones seleccionables.
- Todo el código en inglés: identificadores, comentarios, mensajes internos y commits. Los textos de la pantalla y `docs/` van en español.
- Nunca probar escrituras en discos reales. Las pruebas usan imágenes o la máquina virtual (`just vm`, `just vm-install`, `just vm-iso`).
- El repositorio es público: nada de contraseñas, números de serie, correos ni rutas personales. Los datos de prueba usan series inventadas.
- Instalación mínima, por decisión del usuario (22/12/2026): Arch más los repositorios de CachyOS. No agregar paquetes que no estén en el diseño sin preguntar.
- Se escribe desde cero, por decisión del usuario (22/12/2026): no copiar código de `raokz/smoothie`, CachyOS, Calamares ni archinstall.