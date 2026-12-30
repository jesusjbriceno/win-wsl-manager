# win-wsl-manager

Read-only Windows and WSL inventory engine. This release publishes only `engine/`, a standalone, dependency-free Rust crate that reports the Windows host, WSL installation, current distro, and a fixed catalog of development tools using read-only probes. The in-progress installer and other components are not included.

## English

### Requirements

- Rust toolchain with Cargo (edition 2021).
- For live `detect`: Windows 10 or 11 with WSL installed and WSL interop enabled, executed inside a WSL distro with the Windows system drive mounted at `/mnt/c`. The fixed paths `/mnt/c/Windows/System32/wsl.exe` and `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` must exist.
- Tests and builds need no live Windows or WSL access; the test suite uses fake probes.

### Quick path

1. Run the tests:

   ```bash
   cargo test --locked --offline --manifest-path engine/Cargo.toml
   ```

2. Show the bilingual CLI help:

   ```bash
   cargo run --locked --offline --manifest-path engine/Cargo.toml -- --help
   ```

3. Run the read-only inventory from inside WSL (prints JSON):

   ```bash
   cargo run --locked --offline --manifest-path engine/Cargo.toml -- detect
   ```

   Each probe reports `present`, `absent`, or `unknown` with a reason.

### Limits and privacy

| Topic | Behavior |
|-------|----------|
| Read-only probes | Fixed `/mnt/c` interop paths, one constant read-only PowerShell registry query, `wsl.exe --version` and `--list --verbose` (stopped distros are listed, never started), `/var/lib/dpkg/status` metadata, and fixed checks under `/usr/bin`, `/bin`, and `/usr/local/bin`. |
| Not inspected | Per-user installs (NVM, `~/.dotnet`, `~/.local/bin`, custom `/opt`), non-Debian package databases, and other mount layouts; results stay `unknown` when trusted sources cannot confirm. Tool versions come from package metadata, and detected executables are never run. |
| Privacy | The inventory emits no usernames, home paths, environment dumps, configs, or secrets. |
| Bounds | 5 s WSL / 10 s PowerShell timeouts, 64 KiB command output cap, 16 MiB metadata read cap; timed-out processes are killed. |
| Scope | Tool status is a detection aid only, not proof that a tool works. No installs, writes, elevation, config loading, or credential access. |

See [`engine/README.md`](engine/README.md) for the public API and parser details. Licensed under MIT; see [`LICENSE`](LICENSE).

## Español

Motor de inventario de solo lectura para Windows y WSL. Esta entrega publica solo `engine/`, un crate Rust independiente y sin dependencias que informa el host Windows, la instalación de WSL, la distro actual y un catálogo fijo de herramientas de desarrollo mediante sondas de solo lectura. El instalador en curso y otros componentes no están incluidos.

### Requisitos

- Cadena de herramientas Rust con Cargo (edición 2021).
- Para `detect` en vivo: Windows 10 u 11 con WSL instalado e interoperabilidad habilitada, ejecutado dentro de una distro WSL con la unidad del sistema Windows montada en `/mnt/c`. Deben existir las rutas fijas `/mnt/c/Windows/System32/wsl.exe` y `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe`.
- Las pruebas y compilaciones no necesitan Windows ni WSL en vivo; la suite usa sondas falsas.

### Ruta rápida

1. Ejecuta las pruebas:

   ```bash
   cargo test --locked --offline --manifest-path engine/Cargo.toml
   ```

2. Muestra la ayuda bilingüe de la CLI:

   ```bash
   cargo run --locked --offline --manifest-path engine/Cargo.toml -- --help
   ```

3. Ejecuta el inventario de solo lectura desde WSL (imprime JSON):

   ```bash
   cargo run --locked --offline --manifest-path engine/Cargo.toml -- detect
   ```

   Cada sonda informa `present`, `absent` o `unknown` con un motivo.

### Límites y privacidad

| Tema | Comportamiento |
|------|----------------|
| Sondas de solo lectura | Rutas fijas de interoperabilidad en `/mnt/c`, una consulta constante de solo lectura al registro mediante PowerShell, `wsl.exe --version` y `--list --verbose` (las distros detenidas se listan, nunca se arrancan), metadatos de `/var/lib/dpkg/status` y comprobaciones fijas en `/usr/bin`, `/bin` y `/usr/local/bin`. |
| No se inspecciona | Instalaciones por usuario (NVM, `~/.dotnet`, `~/.local/bin`, `/opt` personalizado), bases de paquetes que no sean Debian y otras distribuciones de montajes; el resultado queda `unknown` cuando las fuentes confiables no pueden confirmar. Las versiones provienen de metadatos de paquetes y los ejecutables detectados nunca se ejecutan. |
| Privacidad | El inventario no emite usuarios, rutas personales, volcados de entorno, configuraciones ni secretos. |
| Límites | Tiempos máximos de 5 s para WSL / 10 s para PowerShell, límite de 64 KiB de salida de comando y 16 MiB de lectura de metadatos; los procesos agotados se terminan. |
| Alcance | El estado de las herramientas es solo una ayuda de detección, no prueba de que funcionen. Sin instalaciones, escrituras, elevación, carga de configuraciones ni acceso a credenciales. |

Consulta [`engine/README.md`](engine/README.md) para la API pública y los detalles de los parsers. Licencia MIT; ver [`LICENSE`](LICENSE).
