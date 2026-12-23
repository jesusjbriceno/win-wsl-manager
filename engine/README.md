# Provisioning engine core — read-only inventory and dry-run profile planner

A standalone, dependency-free Rust crate that inspects a Windows host through WSL interop, reports installed development tools from safe OS metadata, and resolves built-in profiles into a read-only differential dry-run plan. A separate library module ([durable core](../docs/features/provisioning/durable-core.md)) applies recoverable file changes; no command uses it yet. The commands never install, write, elevate, start a stopped distro, load configs, read secrets, execute discovered tools, or execute plan steps.

## Quick path

1. Show the bilingual inventory CLI help:

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- --help
   ```

2. Run the read-only inventory (prints JSON):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- detect
   ```

3. Resolve a profile and print the dry-run plan JSON (separate `wwm-plan` binary; `default-run` keeps the `detect` command above unchanged):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile cli
   cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --help
   ```

4. Preview the steps for WSL2 and a new distro, without running any ([details](../docs/features/provisioning/wsl-provisioning.md)):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile wsl-base --new-distro wwm-lab
   ```

5. Run the focused public tests and fixtures:

   ```bash
   cargo test --offline --manifest-path engine/Cargo.toml
   ```

## Details

| Topic | Decision |
|-------|----------|
| Public API | `detect() -> Inventory`, `detect_with(&SystemProbe)`, `Inventory::to_json()`, parsers `decode_windows_text`, `parse_windows_host`, `parse_wsl_version`, `parse_wsl_list`, `parse_dpkg_status`, plus `plan` module: `Catalog`, `ComponentDef`, `ProfileDef`, `Plan`, `plan_builtin()`. |
| Status model | Every probe is `Probe<T>`: `Present(value)`, `Absent` (confirmed missing), or `Unknown(reason)` (unsupported host, failed/timed-out probe, or unreadable metadata). |
| Windows host | Fixed `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` with `-NoLogo -NoProfile -NonInteractive -Command` and a constant read-only registry query for product, edition, display version, build/UBR, and architecture. |
| WSL | Fixed `/mnt/c/Windows/System32/wsl.exe` with `--version` and `--list --verbose`. Output is decoded as UTF-16LE with or without BOM, localized headers are skipped by shape, the rightmost column yields WSL1 vs WSL2, and localized state text is preserved verbatim. Stopped distros are only listed, never started. |
| Running distro | `WSL_DISTRO_NAME` identifies the current distro; its WSL version is matched against the verbose list. |
| Tools | Fixed catalog matched against Debian/Ubuntu `/var/lib/dpkg/status` metadata and fixed executables under `/usr/bin`, `/bin`, `/usr/local/bin`. Only metadata/path presence is read; discovered binaries are never executed. |
| Bounded probes | Fixed argv and fixed trusted paths, 5 s WSL / 10 s PowerShell timeouts, 64 KiB command output cap, 16 MiB metadata read cap, process killed on timeout, no shell concatenation. |
| CLI | Existing `win-wsl-manager-engine` CLI is unchanged: `detect` prints JSON; `--help`/`-h` prints bilingual usage; invalid arguments exit `2` with usage on stderr. `wwm-plan --profile <name>` prints dry-run JSON; adding `--new-distro <distro>` prints the G3 steps instead; `wwm-plan --help` prints bilingual usage; invalid arguments, unknown profiles, and hostile profile text exit `2` with usage on stderr before any probe. `Cargo default-run` remains `win-wsl-manager-engine`. |
| Profiles | Built-in `wsl-base`, `cli`, and `devtop`; `cli` extends `wsl-base`, `devtop` extends `cli`. Includes base tools, CLI tools, language probes, and explicit unsupported `devtop` terminal/editor modules (`nerd-font`, `ghostty`, `gentle-shell-gpui`, `opencode`, `nvim-portable`, `nvim-devtop`). |
| Resolution | Strict profile/component IDs (lowercase ASCII, digits, hyphen), deterministic dependency closure, dedup, dependency-first order, and rejection of cycles, missing dependencies, and unrecognized/hostile input before probing. |
| Differential plan | Presence is `present`, `absent`, `unknown`, or `not-probed`; status is `present-compatible`, `planned`, `pending`, `conflict`, `unsupported`, or `blocked`. Unknown never becomes absent; absent components with unresolved pins or missing acceptance evidence stay `pending`; version constraints are enforced when a catalog supplies evidenced constraints (missing version evidence stays `pending`); WSL1 is a `conflict`; unready dependencies mark descendants `blocked`. |
| Output safety | Profile plan JSON is deterministic, read-only (`mode: "dry-run"`, `readOnly: true`), escapes inventory metadata, contains no executable commands/argv, writes nothing, and reads no secrets. The `--new-distro` JSON does show the exact commands, but nothing can run them (`executable: false`). |
| Tests | 102 tests: 55 for the durable core, 13 for the G3 preview, 16 existing inventory/parser/CLI tests and 18 public planner/CLI tests covering profile order/dedup, cycle/missing-dependency rejection, hostile input, differential presence, version constraints, resolved-pin planning, blocked descendants, unsupported modules, WSL1 handling, JSON escaping, bilingual help, and unchanged `detect` CLI. |

### Safety and limits

- The commands are read-only and deliberately narrow: no installs, mutations, elevation, manual examples, config loading, credential access, arbitrary binary discovery, or executing plan steps.
- Windows interop assumes the fixed system drive path `/mnt/c`. Other mount layouts are reported as `Unknown`, not guessed.
- Per-user installations (NVM, `~/.dotnet`, `~/.local/bin`, custom `/opt`) and non-Debian package databases are not inspected. Tools found only there stay `Unknown` when package metadata is unavailable, or `Absent` only when the inspected trusted sources succeeded and confirmed absence.
- Built-in recipes carry no invented release pins, hashes, or acceptance evidence; absent components therefore stay `pending` until a catalog provides resolved pins and acceptance evidence. Built-in tool components declare no tool version minima because the repository has no accepted version evidence; the resolver enforces constraints when supplied (tested) and enforces the evidenced WSL2 requirement.
- `devtop` lists representative unsupported terminal/editor modules honestly instead of claiming them installable. Optional profiles/modules from §1.2/§14 are not auto-included.
- The inventory and profile plan intentionally emit no usernames, home paths, environment dumps, configs, secrets, or commands. Tool versions come only from package metadata, not by running each tool.
- Tool status and plan states are detection aids, not acceptance proof; verification still requires the recipe acceptance flow.

## Checklist

- [ ] `cargo test --offline --manifest-path engine/Cargo.toml` passes.
- [ ] `--help` documents `detect` in English and Spanish.
- [ ] `wwm-plan --help` documents `--profile` and the built-in profiles in English and Spanish.
- [ ] `cargo run --offline --manifest-path engine/Cargo.toml -- detect` still works through `default-run`.
- [ ] Live `wwm-plan --profile wsl-base` returns sanitized read-only JSON with no commands or secrets.
- [ ] Probe failures and unsupported hosts are reported as `Unknown`, never `Absent`; unknown or blocked plan entries are never reported ready.

## Next step

Build the host journal and the executor for G3, then try them on a new, disposable distro. Installers and their acceptance remain separate gates.

---

## Español

# Núcleo del motor de aprovisionamiento — inventario de solo lectura y planificador dry-run

Crate Rust independiente y sin dependencias que inspecciona un host Windows mediante la interoperabilidad de WSL, informa las herramientas de desarrollo instaladas a partir de metadatos seguros del sistema operativo y resuelve perfiles integrados en un plan dry-run diferencial de solo lectura. Un módulo de biblioteca aparte ([núcleo durable](../docs/features/provisioning/durable-core.md#núcleo-durable-g2)) aplica cambios de archivos recuperables; ningún comando lo usa todavía. Los comandos nunca instalan, escriben, elevan privilegios, arrancan distros detenidas, cargan configuraciones, leen secretos, ejecutan herramientas detectadas ni ejecutan pasos del plan.

### Ruta rápida

1. Muestra la ayuda bilingüe de la CLI de inventario:

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- --help
   ```

2. Ejecuta el inventario de solo lectura (imprime JSON):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml -- detect
   ```

3. Resuelve un perfil e imprime el JSON del plan dry-run (binario separado `wwm-plan`; `default-run` mantiene intacto el comando `detect` anterior):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile cli
   cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --help
   ```

4. Muestra los pasos para WSL2 y una distro nueva, sin ejecutar ninguno ([detalles](../docs/features/provisioning/wsl-provisioning.md#wsl2-y-distro-g3)):

   ```bash
   cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile wsl-base --new-distro wwm-lab
   ```

5. Ejecuta las pruebas públicas enfocadas y los fixtures:

   ```bash
   cargo test --offline --manifest-path engine/Cargo.toml
   ```

### Detalles

| Tema | Decisión |
|------|----------|
| API pública | `detect() -> Inventory`, `detect_with(&SystemProbe)`, `Inventory::to_json()`, parsers `decode_windows_text`, `parse_windows_host`, `parse_wsl_version`, `parse_wsl_list`, `parse_dpkg_status`, más el módulo `plan`: `Catalog`, `ComponentDef`, `ProfileDef`, `Plan`, `plan_builtin()`. |
| Modelo de estado | Cada sonda es `Probe<T>`: `Present(valor)`, `Absent` (ausencia confirmada) o `Unknown(motivo)` (host no soportado, sonda fallida/agotada o metadatos ilegibles). |
| Host Windows | Ruta fija `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` con `-NoLogo -NoProfile -NonInteractive -Command` y una consulta constante de solo lectura al registro para producto, edición, versión visible, build/UBR y arquitectura. |
| WSL | Ruta fija `/mnt/c/Windows/System32/wsl.exe` con `--version` y `--list --verbose`. La salida se decodifica como UTF-16LE con o sin BOM, las cabeceras localizadas se omiten por forma, la columna derecha indica WSL1 frente a WSL2 y el texto localizado del estado se conserva tal cual. Las distros detenidas solo se listan, nunca se arrancan. |
| Distro en ejecución | `WSL_DISTRO_NAME` identifica la distro actual; su versión WSL se empareja con la lista verbose. |
| Herramientas | Catálogo fijo contrastado con metadatos de `/var/lib/dpkg/status` en Debian/Ubuntu y ejecutables fijos en `/usr/bin`, `/bin`, `/usr/local/bin`. Solo se leen metadatos/presencia de rutas; nunca se ejecutan binarios detectados. |
| Sondas acotadas | argv fijo y rutas fijas confiables, tiempos máximos de 5 s para WSL / 10 s para PowerShell, límite de 64 KiB de salida de comando, límite de 16 MiB de lectura de metadatos, proceso terminado al agotar tiempo y sin concatenación de shell. |
| CLI | La CLI existente `win-wsl-manager-engine` no cambia: `detect` imprime JSON; `--help`/`-h` muestra ayuda bilingüe; argumentos inválidos salen con código `2` y la ayuda por stderr. `wwm-plan --profile <nombre>` imprime JSON dry-run; si se añade `--new-distro <distro>`, imprime en su lugar los pasos de G3; `wwm-plan --help` muestra ayuda bilingüe; argumentos inválidos, perfiles desconocidos y texto hostil salen con código `2` y la ayuda por stderr antes de sondear. `default-run` de Cargo sigue siendo `win-wsl-manager-engine`. |
| Perfiles | Integrados `wsl-base`, `cli` y `devtop`; `cli` extiende `wsl-base` y `devtop` extiende `cli`. Incluye herramientas base, herramientas CLI, sondas de lenguajes y módulos explícitos no soportados de terminal/editor en `devtop` (`nerd-font`, `ghostty`, `gentle-shell-gpui`, `opencode`, `nvim-portable`, `nvim-devtop`). |
| Resolución | IDs estrictos de perfil/componente (ASCII minúscula, dígitos, guion), cierre de dependencias determinista, deduplicación, orden con dependencias primero y rechazo de ciclos, dependencias ausentes y entrada no reconocida/hostil antes de sondear. |
| Plan diferencial | La presencia es `present`, `absent`, `unknown` o `not-probed`; el estado es `present-compatible`, `planned`, `pending`, `conflict`, `unsupported` o `blocked`. Lo desconocido nunca se convierte en ausente; los componentes ausentes con pins sin resolver o sin evidencia de aceptación quedan `pending`; las restricciones de versión se aplican cuando el catálogo aporta restricciones evidenciadas (sin versión evidenciada queda `pending`); WSL1 es `conflict`; dependencias no listas marcan descendientes como `blocked`. |
| Seguridad de salida | El JSON del plan de perfil es determinista, de solo lectura (`mode: "dry-run"`, `readOnly: true`), escapa metadatos del inventario, no contiene comandos/argv ejecutables, no escribe nada y no lee secretos. El JSON de `--new-distro` sí muestra los comandos exactos, pero nada puede ejecutarlos (`executable: false`). |
| Pruebas | 102 pruebas: 55 del núcleo durable, 13 de la vista previa de G3, 16 existentes de inventario/parsers/CLI y 18 públicas de planificador/CLI que cubren orden/deduplicación de perfiles, rechazo de ciclos/dependencias ausentes, entrada hostil, presencia diferencial, restricciones de versión, plan con pins resueltos, descendientes bloqueados, módulos no soportados, WSL1, escape JSON, ayuda bilingüe y CLI `detect` sin cambios. |

### Seguridad y límites

- Los comandos son de solo lectura y deliberadamente acotados: sin instalaciones, mutaciones, elevación, ejemplos manuales, carga de configuraciones, acceso a credenciales, descubrimiento de binarios arbitrarios ni ejecución de pasos del plan.
- La interoperabilidad Windows asume la ruta fija `/mnt/c`. Otras distribuciones de montajes se reportan como `Unknown`, sin adivinar.
- No se inspeccionan instalaciones por usuario (NVM, `~/.dotnet`, `~/.local/bin`, `/opt` personalizado) ni bases de paquetes que no sean Debian. Las herramientas presentes solo allí quedan como `Unknown` cuando faltan metadatos de paquetes, o como `Absent` solo cuando las fuentes confiables inspeccionadas tuvieron éxito y confirmaron la ausencia.
- Las recetas integradas no llevan pins, hashes ni evidencia de aceptación inventados; por eso los componentes ausentes quedan `pending` hasta que un catálogo aporte pins resueltos y evidencia de aceptación. Las herramientas integradas no declaran versiones mínimas porque el repositorio no tiene evidencia de versiones aceptadas; el resolutor aplica restricciones cuando se aportan (probado) y aplica el requisito evidenciado de WSL2.
- `devtop` enumera módulos representativos no soportados de terminal/editor con honestidad en lugar de afirmar que son instalables. Los perfiles/módulos opcionales de §1.2/§14 no se incluyen automáticamente.
- El inventario y el plan de perfil no emiten usuarios, rutas personales, volcados de entorno, configuraciones, secretos ni comandos. Las versiones de herramientas provienen solo de metadatos de paquetes, no de ejecutar cada herramienta.
- El estado de las herramientas y del plan es una ayuda de detección, no una prueba de aceptación; la verificación sigue requiriendo el flujo de aceptación de la receta.

### Lista de comprobación

- [ ] `cargo test --offline --manifest-path engine/Cargo.toml` pasa.
- [ ] `--help` documenta `detect` en inglés y español.
- [ ] `wwm-plan --help` documenta `--profile` y los perfiles integrados en inglés y español.
- [ ] `cargo run --offline --manifest-path engine/Cargo.toml -- detect` sigue funcionando mediante `default-run`.
- [ ] `wwm-plan --profile wsl-base` en vivo devuelve JSON saneado de solo lectura sin comandos ni secretos.
- [ ] Los fallos de sonda y hosts no soportados se reportan como `Unknown`, nunca `Absent`; las entradas desconocidas o bloqueadas del plan nunca se reportan listas.

### Siguiente paso

Construir el registro de Windows y el ejecutor de G3, y después probarlos en una distro nueva y desechable. Los instaladores y su aceptación siguen siendo puertas separadas.
