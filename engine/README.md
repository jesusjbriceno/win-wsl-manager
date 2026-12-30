# Provisioning engine core — inventory, dry-run planner, and the G3 executor

A standalone, dependency-free Rust crate that inspects a Windows host through WSL interop, reports installed development tools from safe OS metadata, resolves built-in profiles into a read-only differential dry-run plan, and carries the executor for the WSL2-plus-new-distro steps (G3) together with the `wwm-guest` program that applies `/etc/wsl.conf` inside the new distro. A separate library module ([durable core](../docs/features/provisioning/durable-core.md)) applies recoverable file changes inside a distro. **Only `wwm-run` changes WSL**, and only with the identifier of a plan or removal shown before ([details](../docs/features/provisioning/wsl-provisioning.md)).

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

5. `wwm-run --profile <name> --new-distro <distro> --plan <planId>` runs that plan (**it changes WSL**); `--list`, `--resume`, `--close` and `--remove` manage its executions.
6. `wwm-guest <distro>` runs inside a distro and answers one line (`kept`, `applied <run-id>`, `review`, `error <code>`); it refuses a different distro than `WSL_DISTRO_NAME` before touching anything.

7. Run the focused public tests and fixtures:

   ```bash
   cargo test --offline --manifest-path engine/Cargo.toml
   ```

## Details

| Topic | Decision |
|-------|----------|
| Public API | `detect() -> Inventory`, `detect_with(&SystemProbe)`, `Inventory::to_json()`, parsers `decode_windows_text`, `parse_windows_host`, `parse_wsl_version`, `parse_wsl_list`, `parse_dpkg_status`, `plan` module: `Catalog`, `ComponentDef`, `ProfileDef`, `Plan`, `plan_builtin()`, plus `backup` module: `plan`, `plan_with_limits`, `run`, `verified`, `Acl`, `AclLimits`, `ACL_SCRIPT`, and the `analysis` module: `groups()`, `analyse`, `other_program`, `Limits`, `Group`, `Analysis`, `AnalysisState`, `LoginShell`, `ToolResult`, `ToolState`, `parse_version`, `ANALYSIS_SCRIPT`. |
| Status model | Every probe is `Probe<T>`: `Present(value)`, `Absent` (confirmed missing), or `Unknown(reason)` (unsupported host, failed/timed-out probe, or unreadable metadata). |
| Windows host | Fixed `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` with `-NoLogo -NoProfile -NonInteractive -Command` and a constant read-only registry query for product, edition, display version, build/UBR, and architecture. |
| WSL | Fixed `/mnt/c/Windows/System32/wsl.exe` with `--version` and `--list --verbose`. Output is decoded as UTF-16LE with or without BOM, localized headers are skipped by shape, the rightmost column yields WSL1 vs WSL2, and localized state text is preserved verbatim. Stopped distros are only listed, never started. |
| Running distro | `WSL_DISTRO_NAME` identifies the current distro; its WSL version is matched against the verbose list. |
| Tools | Fixed catalog matched against Debian/Ubuntu `/var/lib/dpkg/status` metadata and fixed executables under `/usr/bin`, `/bin`, `/usr/local/bin`. Only metadata/path presence is read; discovered binaries are never executed. |
| Bounded probes | Fixed argv and fixed trusted paths, 5 s WSL, 10 s Linux/WSL interop PowerShell, 30 s Windows-native PowerShell version probe and Lxss registry listing, 10 s per-distro disk size and drive registry queries, 64 KiB command output cap, 16 MiB metadata read cap, process killed on timeout, no shell concatenation. |
| CLI | Existing `win-wsl-manager-engine` CLI is unchanged: `detect` prints JSON; `--help`/`-h` prints bilingual usage; invalid arguments exit `2` with usage on stderr. `wwm-plan --profile <name>` prints dry-run JSON; adding `--new-distro <distro>` prints the G3 steps instead; `wwm-plan --help` prints bilingual usage; invalid arguments, unknown profiles, and hostile profile text exit `2` with usage on stderr before any probe. `Cargo default-run` remains `win-wsl-manager-engine`. |
| Profiles | Built-in `wsl-base`, `cli`, and `devtop`; `cli` extends `wsl-base`, `devtop` extends `cli`. Includes base tools, CLI tools, language probes, and explicit unsupported `devtop` terminal/editor modules (`nerd-font`, `ghostty`, `gentle-shell-gpui`, `opencode`, `nvim-portable`, `nvim-devtop`). |
| Resolution | Strict profile/component IDs (lowercase ASCII, digits, hyphen), deterministic dependency closure, dedup, dependency-first order, and rejection of cycles, missing dependencies, and unrecognized/hostile input before probing. |
| Differential plan | Presence is `present`, `absent`, `unknown`, or `not-probed`; status is `present-compatible`, `planned`, `pending`, `conflict`, `unsupported`, or `blocked`. Unknown never becomes absent; absent components with unresolved pins or missing acceptance evidence stay `pending`; version constraints are enforced when a catalog supplies evidenced constraints (missing version evidence stays `pending`); WSL1 is a `conflict`; unready dependencies mark descendants `blocked`. |
| Output safety | Profile plan JSON is deterministic, read-only (`mode: "dry-run"`, `readOnly: true`), escapes inventory metadata, contains no executable commands/argv, writes nothing, and reads no secrets. The `--new-distro` JSON does show the exact commands (both guest commands included), but only `wwm-run` can run them, with its `planId`. |
| Host backend (`src/host.rs`) | `Host` trait: registry query (one constant read-only PowerShell script over `HKCU...Lxss`), attached runs without timeout, read-only runs and runs with bytes on stdin, both with a time limit, plus the backup's disk size (one constant read-only script from `BasePath` to the distro's `VhdFileName`, falling back to `ext4.vhdx`; an estimate, never an upper bound), the drive of that disk (from `BasePath`), free space (`GetDiskFreeSpaceExW`) and a cancellable export without time limit; hosts that do not implement them report them unavailable, never zero. `RealHost` is a field-level backend: the plan's program paths are translated and any other program is refused; arguments are always an array, never a shell. |
| Executor (`src/host.rs`) | Runs one consented `planId` behind a `Store`-backed journal: replans with fresh detection, refuses stale consent or blocked plans, records steps/commands/exit codes/consent/results (never output), owns the created distro by GUID before any check, and stops at the first failed check. States: `done`, `partial`, `cancelled`, `interrupted`, `uncertain`, `pending-restart`, `removal-incomplete`, `removed`, `closed`; `resume`, `close` and the removal flow recover. See the [feature doc](../docs/features/provisioning/wsl-provisioning.md#the-executor). |
| Guest (`src/guest.rs`) | `wwm-guest` runs inside the new distro as root, refuses a name mismatch before opening anything, settles its own interrupted durable-core run, and answers one fixed line; a `review` answer stops the run as `partial` without writing. |
| Backup (`src/backup.rs`) | `plan(host, destination, cancel)` previews every registered distro with an estimate of its copy's size (never an upper bound), the free space, the new folder and the exact export commands, and a `backupId` recomputed from the plan's contents (never sizes). `run` re-checks the plan id, the destination (never inside WSL, never relative) and the space, creates a folder that must not exist, exports each distro to `<name>.tar.partial` with no time limit (cancelling kills it and stops the reading), checks the copy streamed — checksums to the end marker, octal or base-256 sizes, pax records by declared length, pax and GNU long names, `etc/` entries — flushes it to disk and renames it, keeps finished copies on failure or cancellation, reports partials it could not remove, and writes the manifest last. `verified(folder, guid)` re-checks the manifest against the copy's size and SHA-256. While planning, every distro already running is searched for ACLs with one constant read-only script (`ACL_SCRIPT`, run as root through `wsl.exe -d <name> -u root --exec /bin/sh -c <script> sh /`, the name always an argument): 60 s per distro, 120 s altogether, never a stopped one, and cancelling stops the search (the `wsl.exe` child is killed, no further distro is asked, a cancelled one is never read as "none"); the result — none, in the logs, elsewhere or not checked, never paths — is not part of the `backupId` and a run never searches again. A search that cannot answer, even because its own error reader dies, is "not checked". Only a GNU `ls` is trusted to show the `+` mark (`gnuls` first, then `ls`): the uutils build marks any file with an extended attribute. [Details](../docs/features/provisioning/backup.md). |
| Analysis (`src/analysis.rs`) | `groups()` fixes the four component groups (basic, terminal, development, editor; only basic ticked by default) and `analyse(host, guid, ids, allow_start, limits, cancel)` walks ONE existing distro: it refuses unknown ids, an unknown GUID or a renamed distro before anything runs (E1), asks the running state right before entering, and enters a stopped distro only with consent (`needs-start` / `started`, N8) with one constant read-only script (`ANALYSIS_SCRIPT`) as the distro's default user — never `-u`, no password, it starts at `/` and writes nothing. The script asks the login shell once for its PATH and the commands it knows by name (greetings, hangs and failures cannot forge facts; Windows-drive entries never count, by `/mnt/<letter>` and the real mount list, E3/F7), checks known places (Homebrew, NVM, `~/.dotnet`, `~/.local/bin`, `~/go/bin`, `~/.cargo/bin`, `/opt`, `/usr/local`, snap), Ubuntu names (`fdfind`, `rg`), versions bounded 10 s and ended with KILL, reported as the number only from the first lines (`old` only where a minimum is agreed — none is yet, F2 — and an unreadable version is `not-checked`, never ready, F3/E5), origins as words (`apt` only confirmed by `dpkg -S`, merged folders included, F9), notes without values (git name/email, dotnet SDK), every other copy as an origin word in the JSON `copies` list (F6), commands known only by the shell as ready with `loaded-by-shell` (F5), Neovim configurations as generic folder names (N6), and nerd fonts in subfolders and `/usr/share/fonts` (F10); a root default user is reported; `other_program` marks Docker Desktop's distros (N2). With the login shell failed the standard folders are searched (ready there) and known-place or missing results are `not-checked` (F1); past the script's own budget the rest is not checked instead of losing the whole answer (F11). A cancelled, late, cut or unreadable answer is `not-checked`, never `missing` (N5); the JSON carries no paths or file contents (E2). Differs from `detect_tools` (Windows-side inventory) and `plan.rs` (building a new distro). [Details](../docs/features/provisioning/analysis.md). |
| Install (`src/install.rs`, `src/install_run.rs`) | `install::preview` simulates with apt, without changing anything, which missing tools the official archive offers, in which version and with what side effects; `install_run::run` repeats it, refuses if anything changed, opens a visible terminal through `Host::run_console` (Windows only) where Linux asks for the password, and takes the result from a new analysis. [Details](../docs/features/provisioning/install.md). |
| Tests | 403 tests, one of them only on request: 55 for the durable core, 15 for the G3 preview, 10 for the guest program, 58 for the executor and `wwm-run` against a simulated `wsl.exe`, 6 unit tests of the executor, 54 for the backup against a simulated host, 64 for the analysis against a simulated host that runs the real script with stand-in tools and shells, 46 for the install preview and 47 for the install run in the same way, 2 unit tests of the tar scanner and 1 of the hasher, 5 for the backup methods of `Host` and `RealHost`, 1 unit test that pins the `\\?\` prefix strip in the registry scripts, 1 unit test of the registry listing timeout and its bounded failures, 2 inventory tests pinning the Windows-native 30 s and Linux/WSL interop 10 s PowerShell version probe timeouts, and the earlier inventory/parser/CLI and planner/CLI suites. |

### Safety and limits

- `win-wsl-manager-engine` and `wwm-plan` are read-only and deliberately narrow: no installs, mutations, elevation, manual examples, config loading, credential access, arbitrary binary discovery, or executing plan steps. `wwm-run` runs the executor, which sends `wwm-guest` to the new distro; it has not been used with a real `wsl.exe` yet.
- The executor only ever touches the distro its run owns (by recorded GUID, still under the same name), and removal always requires the description shown to the user, plus a fresh check that the name still belongs to that GUID and that it is not the distro the engine runs in.
- Windows interop assumes the fixed system drive path `/mnt/c`. Other mount layouts are reported as `Unknown`, not guessed.
- Per-user installations (NVM, `~/.dotnet`, `~/.local/bin`, custom `/opt`) and non-Debian package databases are not inspected. Tools found only there stay `Unknown` when package metadata is unavailable, or `Absent` only when the inspected trusted sources succeeded and confirmed absence.
- Built-in recipes carry no invented release pins, hashes, or acceptance evidence; absent components therefore stay `pending` until a catalog provides resolved pins and acceptance evidence. Built-in tool components declare no tool version minima because the repository has no accepted version evidence; the resolver enforces constraints when supplied (tested) and enforces the evidenced WSL2 requirement.
- `devtop` lists representative unsupported terminal/editor modules honestly instead of claiming them installable. Optional profiles/modules from §1.2/§14 are not auto-included.
- The inventory and profile plan intentionally emit no usernames, home paths, environment dumps, configs, secrets, or commands. Tool versions come only from package metadata, not by running each tool. The host journal records exit codes and fixed results, never command output, user names or passwords.
- The backup's automated tests use a simulated host, and its tar checks prove a copy is readable, not that it can be imported. The application's window uses it (drive choice, preview, consent, progress, result). One real backup has been made with it on Windows; restoring a copy has not been proven yet.
- The analysis's automated tests run the real script with stand-in tools, shells and HOME; nothing has been run against a real distro or real Windows yet (the analysis feature doc lists exactly what stays unproven).
- Tool status and plan states are detection aids, not acceptance proof; verification still requires the recipe acceptance flow.

## Checklist

- [ ] `cargo test --offline --manifest-path engine/Cargo.toml` passes.
- [ ] `--help` documents `detect` in English and Spanish.
- [ ] `wwm-plan --help` documents `--profile` and the built-in profiles in English and Spanish.
- [ ] `cargo run --offline --manifest-path engine/Cargo.toml -- detect` still works through `default-run`.
- [ ] Live `wwm-plan --profile wsl-base` returns sanitized read-only JSON with no commands or secrets.
- [ ] Probe failures and unsupported hosts are reported as `Unknown`, never `Absent`; unknown or blocked plan entries are never reported ready.
- [ ] The executor never touches a distro its run does not own, and removal always needs its own consent.

## Next step

Build the Windows version, then try the executor on a new, disposable distro (T4). Installers and their acceptance remain separate gates.

---

## Español

# Núcleo del motor de aprovisionamiento — inventario, planificador dry-run y ejecutor de G3

Crate Rust independiente y sin dependencias que inspecciona un host Windows mediante la interoperabilidad de WSL, informa las herramientas de desarrollo instaladas a partir de metadatos seguros del sistema operativo, resuelve perfiles integrados en un plan dry-run diferencial de solo lectura y lleva el ejecutor de los pasos de WSL2 más distro nueva (G3) junto con el programa `wwm-guest` que aplica `/etc/wsl.conf` dentro de la distro nueva. Un módulo de biblioteca aparte ([núcleo durable](../docs/features/provisioning/durable-core.md#núcleo-durable-g2)) aplica cambios de archivos recuperables dentro de una distro. **Solo `wwm-run` modifica WSL**, y solo con el identificador de un plan o de una eliminación mostrados antes ([detalles](../docs/features/provisioning/wsl-provisioning.md)).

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

5. `wwm-run --profile <nombre> --new-distro <distro> --plan <planId>` ejecuta ese plan (**modifica WSL**); `--list`, `--resume`, `--close` y `--remove` gestionan sus ejecuciones.
6. `wwm-guest <distro>` corre dentro de una distro y responde una línea (`kept`, `applied <id>`, `review`, `error <código>`); se niega a correr en una distro distinta de `WSL_DISTRO_NAME` antes de tocar nada.

7. Ejecuta las pruebas públicas enfocadas y los fixtures:

   ```bash
   cargo test --offline --manifest-path engine/Cargo.toml
   ```

### Detalles

| Tema | Decisión |
|------|----------|
| API pública | `detect() -> Inventory`, `detect_with(&SystemProbe)`, `Inventory::to_json()`, parsers `decode_windows_text`, `parse_windows_host`, `parse_wsl_version`, `parse_wsl_list`, `parse_dpkg_status`, módulo `plan`: `Catalog`, `ComponentDef`, `ProfileDef`, `Plan`, `plan_builtin()`, más el módulo `backup`: `plan`, `plan_with_limits`, `run`, `verified`, `Acl`, `AclLimits`, `ACL_SCRIPT`, y el módulo `analysis`: `groups()`, `analyse`, `other_program`, `Limits`, `Group`, `Analysis`, `AnalysisState`, `LoginShell`, `ToolResult`, `ToolState`, `parse_version`, `ANALYSIS_SCRIPT`. |
| Modelo de estado | Cada sonda es `Probe<T>`: `Present(valor)`, `Absent` (ausencia confirmada) o `Unknown(motivo)` (host no soportado, sonda fallida/agotada o metadatos ilegibles). |
| Host Windows | Ruta fija `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` con `-NoLogo -NoProfile -NonInteractive -Command` y una consulta constante de solo lectura al registro para producto, edición, versión visible, build/UBR y arquitectura. |
| WSL | Ruta fija `/mnt/c/Windows/System32/wsl.exe` con `--version` y `--list --verbose`. La salida se decodifica como UTF-16LE con o sin BOM, las cabeceras localizadas se omiten por forma, la columna derecha indica WSL1 frente a WSL2 y el texto localizado del estado se conserva tal cual. Las distros detenidas solo se listan, nunca se arrancan. |
| Distro en ejecución | `WSL_DISTRO_NAME` identifica la distro actual; su versión WSL se empareja con la lista verbose. |
| Herramientas | Catálogo fijo contrastado con metadatos de `/var/lib/dpkg/status` en Debian/Ubuntu y ejecutables fijos en `/usr/bin`, `/bin`, `/usr/local/bin`. Solo se leen metadatos/presencia de rutas; nunca se ejecutan binarios detectados. |
| Sondas acotadas | argv fijo y rutas fijas confiables, tiempos máximos de 5 s para WSL, 10 s para PowerShell de interoperabilidad Linux/WSL, 30 s para la sonda de versión con PowerShell nativo de Windows y la lectura del registro Lxss, 10 s para las consultas de tamaño de disco y unidad del registro, límite de 64 KiB de salida de comando, límite de 16 MiB de lectura de metadatos, proceso terminado al agotar tiempo y sin concatenación de shell. |
| CLI | La CLI existente `win-wsl-manager-engine` no cambia: `detect` imprime JSON; `--help`/`-h` muestra ayuda bilingüe; argumentos inválidos salen con código `2` y la ayuda por stderr. `wwm-plan --profile <nombre>` imprime JSON dry-run; si se añade `--new-distro <distro>`, imprime en su lugar los pasos de G3; `wwm-plan --help` muestra ayuda bilingüe; argumentos inválidos, perfiles desconocidos y texto hostil salen con código `2` y la ayuda por stderr antes de sondear. `default-run` de Cargo sigue siendo `win-wsl-manager-engine`. |
| Perfiles | Integrados `wsl-base`, `cli` y `devtop`; `cli` extiende `wsl-base` y `devtop` extiende `cli`. Incluye herramientas base, herramientas CLI, sondas de lenguajes y módulos explícitos no soportados de terminal/editor en `devtop` (`nerd-font`, `ghostty`, `gentle-shell-gpui`, `opencode`, `nvim-portable`, `nvim-devtop`). |
| Resolución | IDs estrictos de perfil/componente (ASCII minúscula, dígitos, guion), cierre de dependencias determinista, deduplicación, orden con dependencias primero y rechazo de ciclos, dependencias ausentes y entrada no reconocida/hostil antes de sondear. |
| Plan diferencial | La presencia es `present`, `absent`, `unknown` o `not-probed`; el estado es `present-compatible`, `planned`, `pending`, `conflict`, `unsupported` o `blocked`. Lo desconocido nunca se convierte en ausente; los componentes ausentes con pins sin resolver o sin evidencia de aceptación quedan `pending`; las restricciones de versión se aplican cuando el catálogo aporta restricciones evidenciadas (sin versión evidenciada queda `pending`); WSL1 es `conflict`; dependencias no listas marcan descendientes como `blocked`. |
| Seguridad de salida | El JSON del plan de perfil es determinista, de solo lectura (`mode: "dry-run"`, `readOnly: true`), escapa metadatos del inventario, no contiene comandos/argv ejecutables, no escribe nada y no lee secretos. El JSON de `--new-distro` sí muestra los comandos exactos (incluidos los dos del invitado), pero solo `wwm-run` puede ejecutarlos, con su `planId`. |
| Backend de host (`src/host.rs`) | Trait `Host`: consulta al registro (un guion de PowerShell constante y de solo lectura sobre `HKCU...Lxss`), ejecuciones acopladas a la terminal sin límite de tiempo, ejecuciones de solo lectura y ejecuciones con bytes por stdin, ambas con límite de tiempo, más lo que la copia necesita: tamaño del disco (un guion constante y de solo lectura de `BasePath` al `VhdFileName` de la distro, con `ext4.vhdx` como alternativa; una estimación, nunca un máximo), la unidad de ese disco (de `BasePath`), espacio libre (`GetDiskFreeSpaceExW`) y una exportación cancelable sin límite de tiempo; los hosts que no las implementan las reportan como no disponibles, nunca cero. `RealHost` es un backend configurable por campos: traduce las rutas de los programas del plan y se niega ante cualquier otro; los argumentos van siempre como matriz, nunca por shell. |
| Ejecutor (`src/host.rs`) | Ejecuta un `planId` consentido sobre un diario respaldado por `Store`: replanifica con detección nueva, rechaza consentimiento obsoleto o planes bloqueados, anota pasos/comandos/códigos de salida/consentimiento/resultados (nunca salida), toma la propiedad de la distro creada por GUID antes de cualquier comprobación y se detiene en la primera comprobación que falla. Estados: `done`, `partial`, `cancelled`, `interrupted`, `uncertain`, `pending-restart`, `removal-incomplete`, `removed`, `closed`; `resume`, `close` y el flujo de eliminación lo recuperan. Véase el [documento de la función](../docs/features/provisioning/wsl-provisioning.md#el-ejecutor). |
| Invitado (`src/guest.rs`) | `wwm-guest` corre dentro de la distro nueva como root, se niega ante un nombre que no coincide antes de abrir nada, cierra su propia ejecución durable interrumpida y responde una línea fija; una respuesta `review` detiene la ejecución como `partial` sin escribir. |
| Copia (`src/backup.rs`) | `plan(host, destination, cancel)` muestra todas las distros registradas con una estimación del tamaño de su copia (nunca un máximo), el espacio libre, la carpeta nueva y los comandos exactos de exportación, y un `backupId` recalculado a partir del contenido del plan (nunca tamaños). `run` vuelve a comprobar el id del plan, el destino (nunca dentro de WSL, nunca relativo) y el espacio, crea una carpeta que no debe existir, exporta cada distro a `<name>.tar.partial` sin límite de tiempo (cancelar lo mata y detiene la lectura), comprueba la copia en streaming — sumas de comprobación hasta el marcador de final, tamaños en octal o base 256, registros pax por longitud declarada, nombres largos pax y GNU, entradas `etc/` — la pasa a disco y la renombra, conserva las copias terminadas ante fallo o cancelación, informa de los parciales que no pudo eliminar y escribe el manifiesto al final. `verified(folder, guid)` vuelve a comprobar el manifiesto contra el tamaño y el SHA-256 de la copia. Al planificar, cada distro ya en marcha se busca de ACL con un guion constante y de solo lectura (`ACL_SCRIPT`, ejecutado como root con `wsl.exe -d <nombre> -u root --exec /bin/sh -c <guion> sh /`, el nombre siempre como argumento): 60 s por distro, 120 s en total, nunca una detenida, y cancelar detiene la búsqueda (el hijo de `wsl.exe` muere, no se pregunta por ninguna distro más, una cancelada nunca se lee como "ninguno"); el resultado — ninguno, en los registros, en otro sitio o no comprobado, nunca rutas — no forma parte del `backupId` y una ejecución no vuelve a buscar. Una búsqueda que no puede responder, incluso porque su propio lector de errores muere, es «no comprobado». Solo un `ls` de GNU merece confianza para mostrar la marca `+` (primero `gnuls`, luego `ls`): la versión uutils marca cualquier archivo con un atributo extendido. [Detalles](../docs/features/provisioning/backup.md#copia-de-todas-las-distros-g3-t9). |
| Análisis (`src/analysis.rs`) | `groups()` fija los cuatro grupos de componentes (básico, terminal, desarrollo, editor; solo el básico marcado por defecto) y `analyse(host, guid, ids, allow_start, limits, cancel)` recorre UNA distro existente: rechaza ids desconocidos, un GUID desconocido o una distro renombrada antes de ejecutar nada (E1), pregunta el estado de marcha justo antes de entrar, y entra en una distro detenida solo con consentimiento (`needs-start` / `started`, N8) con un guion constante de solo lectura (`ANALYSIS_SCRIPT`) como usuario por defecto de la distro — nunca `-u`, sin contraseña, arranca en `/` y no escribe nada. El guion pregunta una vez al shell de inicio por su PATH y por los comandos que conoce por nombre (saludos, cuelgues y fallos no pueden forjar hechos; las entradas en discos de Windows nunca cuentan, por `/mnt/<letra>` y por la lista real de montajes, E3/F7), comprueba lugares conocidos (Homebrew, NVM, `~/.dotnet`, `~/.local/bin`, `~/go/bin`, `~/.cargo/bin`, `/opt`, `/usr/local`, snap), nombres de Ubuntu (`fdfind`, `rg`), versiones con límite de 10 s terminado con KILL, informadas solo como el número de las primeras líneas (`old` solo donde hay un mínimo acordado — aún no hay ninguno, F2 — y una versión ilegible es `not-checked`, nunca lista, F3/E5), orígenes como palabras (`apt` solo confirmado por `dpkg -S`, incluidas las carpetas fusionadas, F9), notas sin valores (nombre/correo de git, SDK de dotnet), cada otra copia como palabra de origen en la lista `copies` del JSON (F6), comandos que solo conoce el shell como listos con `loaded-by-shell` (F5), configuraciones de Neovim como nombres genéricos de carpeta (N6), y fuentes nerd en subcarpetas y `/usr/share/fonts` (F10); se informa el usuario por defecto root; `other_program` marca las distros de Docker Desktop (N2). Con el shell de inicio fallido se buscan las carpetas estándar (listas ahí) y los resultados de lugar conocido o ausencia quedan `not-checked` (F1); pasado el presupuesto propio del guion el resto queda no comprobado en vez de perder la respuesta entera (F11). Una respuesta cancelada, tardía, cortada o ilegible es `not-checked`, nunca `missing` (N5); el JSON no lleva rutas ni contenidos de archivos (E2). Difiere de `detect_tools` (inventario en Windows) y `plan.rs` (construir una distro nueva). [Detalles](../docs/features/provisioning/analysis.md#análisis-de-una-distro-existente-t5a). |
| Instalación (`src/install.rs`, `src/install_run.rs`) | `install::preview` simula con apt, sin cambiar nada, qué herramientas que faltan ofrece el archivo oficial, en qué versión y con qué efectos; `install_run::run` la repite, se niega si algo cambió, abre una terminal visible con `Host::run_console` (solo Windows) donde Linux pide la contraseña, y toma el resultado de un análisis nuevo. [Detalles](../docs/features/provisioning/install.md#instalar-las-herramientas-que-faltan-t5b-parte-del-motor). |
| Pruebas | 403 pruebas, una de ellas solo a petición: 55 del núcleo durable, 15 de la vista previa de G3, 10 del programa invitado, 58 del ejecutor y `wwm-run` contra un `wsl.exe` simulado, 6 unitarias del ejecutor, 54 de la copia contra un host simulado, 64 del análisis contra un host simulado que ejecuta el guion real con herramientas y shells suplentes, 46 de la vista previa de instalación y 47 de la instalación del mismo modo, 2 unitarias del analizador de tar y 1 del hasher, 5 de los métodos de copia de `Host` y `RealHost`, 1 unitaria que fija el recorte del prefijo `\\?\` en los guiones de registro, 1 unitaria del límite de tiempo de la lectura del registro y de sus fallos acotados, 2 pruebas de inventario que fijan los 30 s nativos de Windows y los 10 s de interoperabilidad Linux/WSL de la sonda de versión con PowerShell, y las suites anteriores de inventario/parsers/CLI y planificador/CLI. |

### Seguridad y límites

- `win-wsl-manager-engine` y `wwm-plan` son de solo lectura y deliberadamente acotados: sin instalaciones, mutaciones, elevación, ejemplos manuales, carga de configuraciones, acceso a credenciales, descubrimiento de binarios arbitrarios ni ejecución de pasos del plan. `wwm-run` lanza el ejecutor, que envía `wwm-guest` a la distro nueva; todavía no se ha usado con un `wsl.exe` real.
- El ejecutor solo toca la distro que su ejecución posee (por GUID anotado y aún con el mismo nombre), y la eliminación exige siempre la descripción mostrada al usuario, más una comprobación nueva de que el nombre aún pertenece a ese GUID y de que no es la distro donde corre el motor.
- La interoperabilidad Windows asume la ruta fija `/mnt/c`. Otras distribuciones de montajes se reportan como `Unknown`, sin adivinar.
- No se inspeccionan instalaciones por usuario (NVM, `~/.dotnet`, `~/.local/bin`, `/opt` personalizado) ni bases de paquetes que no sean Debian. Las herramientas presentes solo allí quedan como `Unknown` cuando faltan metadatos de paquetes, o como `Absent` solo cuando las fuentes confiables inspeccionadas tuvieron éxito y confirmaron la ausencia.
- Las recetas integradas no llevan pins, hashes ni evidencia de aceptación inventados; por eso los componentes ausentes quedan `pending` hasta que un catálogo aporte pins resueltos y evidencia de aceptación. Las herramientas integradas no declaran versiones mínimas porque el repositorio no tiene evidencia de versiones aceptadas; el resolutor aplica restricciones cuando se aportan (probado) y aplica el requisito evidenciado de WSL2.
- `devtop` enumera módulos representativos no soportados de terminal/editor con honestidad en lugar de afirmar que son instalables. Los perfiles/módulos opcionales de §1.2/§14 no se incluyen automáticamente.
- El inventario y el plan de perfil no emiten usuarios, rutas personales, volcados de entorno, configuraciones, secretos ni comandos. Las versiones de herramientas provienen solo de metadatos de paquetes, no de ejecutar cada herramienta. El registro de Windows anota códigos de salida y resultados fijos, nunca la salida de los comandos, nombres de usuario ni contraseñas.
- Las pruebas automáticas del análisis ejecutan el guion real con herramientas, shells y HOME suplentes; todavía no se ha ejecutado nada contra una distro real ni contra Windows real (el documento de la función lista exactamente lo que sigue sin probar).
- Las pruebas automáticas de la copia usan un host simulado, y sus comprobaciones del tar prueban que la copia es legible, no que se pueda importar. La ventana de la aplicación la usa (elección de unidad, vista previa, consentimiento, avance, resultado). Se ha hecho con ella una copia real en Windows; todavía no se ha probado a restaurar ninguna.
- El estado de las herramientas y del plan es una ayuda de detección, no una prueba de aceptación; la verificación sigue requiriendo el flujo de aceptación de la receta.

### Lista de comprobación

- [ ] `cargo test --offline --manifest-path engine/Cargo.toml` pasa.
- [ ] `--help` documenta `detect` en inglés y español.
- [ ] `wwm-plan --help` documenta `--profile` y los perfiles integrados en inglés y español.
- [ ] `cargo run --offline --manifest-path engine/Cargo.toml -- detect` sigue funcionando mediante `default-run`.
- [ ] `wwm-plan --profile wsl-base` en vivo devuelve JSON saneado de solo lectura sin comandos ni secretos.
- [ ] Los fallos de sonda y hosts no soportados se reportan como `Unknown`, nunca `Absent`; las entradas desconocidas o bloqueadas del plan nunca se reportan listas.
- [ ] El ejecutor nunca toca una distro que su ejecución no posee, y la eliminación exige siempre su propio consentimiento.

### Siguiente paso

Preparar la versión para Windows y después probar el ejecutor en una distro nueva y desechable (T4). Los instaladores y su aceptación siguen siendo puertas separadas.
