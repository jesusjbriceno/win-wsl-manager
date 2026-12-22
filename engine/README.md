# Provisioning engine core — read-only host and tool inventory

A standalone, dependency-free Rust crate that inspects a Windows host through WSL interop and reports installed development tools from safe OS metadata. It never installs, writes, elevates, starts a stopped distro, loads configs, reads secrets, or executes discovered tools.

## Quick path

1. Show the bilingual CLI help:

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- --help
   ```

2. Run the read-only inventory (prints JSON):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- detect
   ```

3. Run the focused public tests and fixtures:

   ```bash
   cargo test --offline --manifest-path engine/Cargo.toml
   ```

## Details

| Topic | Decision |
|-------|----------|
| Public API | `detect() -> Inventory`, `detect_with(&SystemProbe)`, `Inventory::to_json()`, plus public parsers `decode_windows_text`, `parse_windows_host`, `parse_wsl_version`, `parse_wsl_list`, `parse_dpkg_status`. |
| Status model | Every probe is `Probe<T>`: `Present(value)`, `Absent` (confirmed missing), or `Unknown(reason)` (unsupported host, failed/timed-out probe, or unreadable metadata). |
| Windows host | Fixed `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` with `-NoLogo -NoProfile -NonInteractive -Command` and a constant read-only registry query for product, edition, display version, build/UBR, and architecture. |
| WSL | Fixed `/mnt/c/Windows/System32/wsl.exe` with `--version` and `--list --verbose`. Output is decoded as UTF-16LE with or without BOM, localized headers are skipped by shape, the rightmost column yields WSL1 vs WSL2, and localized state text is preserved verbatim. Stopped distros are only listed, never started. |
| Running distro | `WSL_DISTRO_NAME` identifies the current distro; its WSL version is matched against the verbose list. |
| Tools | Fixed catalog matched against Debian/Ubuntu `/var/lib/dpkg/status` metadata and fixed executables under `/usr/bin`, `/bin`, `/usr/local/bin`. Only metadata/path presence is read; discovered binaries are never executed. |
| Bounded probes | Fixed argv and fixed trusted paths, 5 s WSL / 10 s PowerShell timeouts, 64 KiB command output cap, 16 MiB metadata read cap, process killed on timeout, no shell concatenation. |
| CLI | `detect` prints JSON; `--help`/`-h` prints bilingual usage; invalid arguments exit `2` with usage on stderr. |
| Tests | 16 tests: fixture-based host/WSL/tool/status cases, UTF-16 and localization fixtures, failure/unknown cases, parser unit coverage, and CLI help/error integration tests. |

### Safety and limits

- The crate is read-only and deliberately narrow: no installs, mutations, elevation, manual examples, config loading, credential access, or discovery of arbitrary binaries.
- Windows interop assumes the fixed system drive path `/mnt/c`. Other mount layouts are reported as `Unknown`, not guessed.
- Per-user installations (NVM, `~/.dotnet`, `~/.local/bin`, custom `/opt`) and non-Debian package databases are not inspected. Tools found only there stay `Unknown` when package metadata is unavailable, or `Absent` only when the inspected trusted sources succeeded and confirmed absence.
- The inventory intentionally emits no usernames, home paths, environment dumps, configs, or secrets. Tool versions come only from package metadata, not by running each tool.
- Tool status is a detection aid, not acceptance proof; verification still requires the recipe acceptance flow.

## Checklist

- [ ] `cargo test --offline --manifest-path engine/Cargo.toml` passes.
- [ ] `--help` documents `detect` in English and Spanish.
- [ ] Live `detect` returns only sanitized, read-only metadata.
- [ ] Probe failures and unsupported hosts are reported as `Unknown`, never `Absent`.

## Next step (T2 recommendation)

Consume `Inventory`/`Probe` directly in the profile resolver: map required profile components to tool IDs, treat `Unknown` as an unresolved preflight item (never as absent), and use `WslVersion` to block WSL1 conversion paths. Extend the fixed tool catalog when new recipes are approved instead of adding arbitrary path scanning; any future per-user inventory should be a separate, explicitly authorized probe.

---

## Español

Núcleo del motor de aprovisionamiento — inventario de solo lectura del host y herramientas

Crate Rust independiente y sin dependencias que inspecciona un host Windows mediante la interoperabilidad de WSL e informa las herramientas de desarrollo instaladas a partir de metadatos seguros del sistema operativo. Nunca instala, escribe, eleva privilegios, arranca distros detenidas, carga configuraciones, lee secretos ni ejecuta herramientas detectadas.

### Ruta rápida

1. Muestra la ayuda bilingüe de la CLI:

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- --help
   ```

2. Ejecuta el inventario de solo lectura (imprime JSON):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- detect
   ```

3. Ejecuta las pruebas públicas enfocadas y los fixtures:

   ```bash
   cargo test --offline --manifest-path engine/Cargo.toml
   ```

### Detalles

| Tema | Decisión |
|------|----------|
| API pública | `detect() -> Inventory`, `detect_with(&SystemProbe)`, `Inventory::to_json()`, además de los parsers públicos `decode_windows_text`, `parse_windows_host`, `parse_wsl_version`, `parse_wsl_list`, `parse_dpkg_status`. |
| Modelo de estado | Cada sonda es `Probe<T>`: `Present(valor)`, `Absent` (ausencia confirmada) o `Unknown(motivo)` (host no soportado, sonda fallida/agotada o metadatos ilegibles). |
| Host Windows | Ruta fija `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` con `-NoLogo -NoProfile -NonInteractive -Command` y una consulta constante de solo lectura al registro para producto, edición, versión visible, build/UBR y arquitectura. |
| WSL | Ruta fija `/mnt/c/Windows/System32/wsl.exe` con `--version` y `--list --verbose`. La salida se decodifica como UTF-16LE con o sin BOM, las cabeceras localizadas se omiten por forma, la columna derecha indica WSL1 frente a WSL2 y el texto localizado del estado se conserva tal cual. Las distros detenidas solo se listan, nunca se arrancan. |
| Distro en ejecución | `WSL_DISTRO_NAME` identifica la distro actual; su versión WSL se empareja con la lista verbose. |
| Herramientas | Catálogo fijo contrastado con metadatos de `/var/lib/dpkg/status` en Debian/Ubuntu y ejecutables fijos en `/usr/bin`, `/bin`, `/usr/local/bin`. Solo se leen metadatos/presencia de rutas; nunca se ejecutan binarios detectados. |
| Sondas acotadas | argv fijo y rutas fijas confiables, tiempos máximos de 5 s para WSL / 10 s para PowerShell, límite de 64 KiB de salida de comando, límite de 16 MiB de lectura de metadatos, proceso terminado al agotar tiempo y sin concatenación de shell. |
| CLI | `detect` imprime JSON; `--help`/`-h` muestra ayuda bilingüe; argumentos inválidos salen con código `2` y la ayuda por stderr. |
| Pruebas | 16 pruebas: casos con fixtures de host/WSL/herramientas/estados, fixtures UTF-16 y de localización, casos de fallo/desconocido, cobertura de parsers y pruebas de integración de ayuda/error de CLI. |

### Seguridad y límites

- El crate es de solo lectura y deliberadamente acotado: sin instalaciones, mutaciones, elevación, ejemplos manuales, carga de configuraciones, acceso a credenciales ni descubrimiento de binarios arbitrarios.
- La interoperabilidad Windows asume la ruta fija `/mnt/c`. Otras distribuciones de montajes se reportan como `Unknown`, sin adivinar.
- No se inspeccionan instalaciones por usuario (NVM, `~/.dotnet`, `~/.local/bin`, `/opt` personalizado) ni bases de paquetes que no sean Debian. Las herramientas presentes solo allí quedan como `Unknown` cuando faltan metadatos de paquetes, o como `Absent` solo cuando las fuentes confiables inspeccionadas tuvieron éxito y confirmaron la ausencia.
- El inventario no emite usuarios, rutas personales, volcados de entorno, configuraciones ni secretos. Las versiones de herramientas provienen solo de metadatos de paquetes, no de ejecutar cada herramienta.
- El estado de las herramientas es una ayuda de detección, no una prueba de aceptación; la verificación sigue requiriendo el flujo de aceptación de la receta.

### Lista de comprobación

- [ ] `cargo test --offline --manifest-path engine/Cargo.toml` pasa.
- [ ] `--help` documenta `detect` en inglés y español.
- [ ] `detect` en vivo devuelve solo metadatos de solo lectura saneados.
- [ ] Los fallos de sonda y hosts no soportados se reportan como `Unknown`, nunca como `Absent`.

### Siguiente paso (recomendación para T2)

Consumir `Inventory`/`Probe` directamente en el resolvedor de perfiles: mapear los componentes requeridos del perfil a IDs de herramientas, tratar `Unknown` como elemento de preflight sin resolver (nunca como ausente) y usar `WslVersion` para bloquear rutas de conversión WSL1. Ampliar el catálogo fijo de herramientas cuando se aprueben nuevas recetas en lugar de añadir escaneo de rutas arbitrarias; cualquier inventario futuro por usuario debe ser una sonda separada y autorizada explícitamente.
