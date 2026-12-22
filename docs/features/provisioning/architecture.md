---
title: Provisioning engine — proposed Rust architecture
owner: TBD (project maintainers)
sources:
  - docs/11-aprovisionamiento.md
  - docs/installer-demo.md
  - src/lib.rs
  - src/main.rs
  - web/app.js
verified: TBD
status: draft
---

# Proposed provisioning engine architecture · Arquitectura propuesta del motor

## Shared diagram · Diagrama compartido

Proposed transaction lifecycle from Volume II §§15.4–15.6 (not current code). · Ciclo de vida propuesto de la transacción según Volumen II §§15.4–15.6 (no es código actual).

```mermaid
stateDiagram-v2
    [*] --> Detected: read-only detect
    Detected --> Planned: resolve profile + versions
    Planned --> Rejected: reject (zero writes)
    Planned --> Authorized: granular consent
    Authorized --> Applying: backup + journal, stages
    Applying --> Verifying: step exit + checks
    Verifying --> Applying: next dependency
    Verifying --> PendingReboot: restart required
    PendingReboot --> Detected: resume after reboot
    Verifying --> Partial: failure or pending
    Applying --> Partial: failure or cancel
    Partial --> Detected: resume or re-detect
    Partial --> RollingBack: rollback own steps
    RollingBack --> RolledBack: all restored
    RollingBack --> RollbackIncomplete: conflict or irreversible
    Verifying --> Done: mandatory acceptance green
    Rejected --> [*]
    Done --> [*]
    Cancelled --> [*]
    RolledBack --> [*]
    RollbackIncomplete --> [*]
```

## English

### Proposed Rust boundaries

Grounding: Volume II §15.4 (recipe schema/status), §15.5 (order/idempotency), §15.6 (process/security/storage), §15.7 (catalog/actions), §16.1 (acceptance), §17.1 (delivery order). Paths are **proposed** indicators; the current crate is `win-wsl-manager-demo` with `src/lib.rs` (plan/query/HTTP demo) and `src/main.rs` (loopback bind). Crate split is an open decision (D1 in [`gaps-and-decisions.md`](gaps-and-decisions.md)).

| Proposed boundary | Responsibility (EN) | Manual anchor | Current repo |
|---|---|---|---|
| `catalog` (`catalog/**`, `src/engine/catalog.rs`) | Load/validate versioned recipes, profiles, action and shortcut catalogs; reject unknown IDs; untrusted imported profiles may only reference approved recipes; no scripts from JSON | §§15.4, 15.7, 17.1 | Absent; demo plan is hardcoded `ES_ITEMS`/`EN_ITEMS` |
| `detect` (`src/engine/detect.rs`) | Read-only probes for Windows host, WSL status/list, distro, user, mounts, WSLg, binaries, versions, providers, paths, free space; never installs, writes or runs untrusted nvim config | §§15.5 step 1, 15.6, 16.1 MGR-01 | Absent |
| `plan` (`src/engine/plan.rs`) | Resolve profile/mode (replica/compatible/update), acyclic dependency graph, pinned versions/hashes, files/diffs, permissions, estimate, rollback notes, acceptance IDs; unresolved `null` is a preflight error | §1.1, §15.4, §15.5 steps 2–3, §16.1 MGR-02 | Demo `build_plan` only toggles item copy/minutes |
| `authz` (`src/engine/authz.rs`) | Bind plan hash to granular consent scopes (terminal vs Windows cleanup/privacy/services/resources vs UAC/sudo); invalidation on any plan change; never stores passwords | §15.5 step 4, §15.7 | Web checkbox invalidates on preference change; no scopes/hash |
| `store` (`src/engine/store.rs`, `journal.rs`, `lock.rs`) | Durable journal (`executionId`, `componentId`, `stepId`, state, summary I/O, timestamps, `backupRef`, `prevHash`/`newHash`, `exitCode`, `errorCode`, `rollbackResult`), resumable states, redaction, lock per distro+operation type, local paths under Known Folders/XDG | §15.6 | Absent; demo state is in-memory browser state |
| `backup` (`src/engine/backup.rs`) | Private backup before first write with content hash, metadata, permissions, type, absent/present, provider/version, after-hash; authorized roots only, no traversal; file backup ≠ distro export ≠ Windows restore point | §15.3, §3.4, §2.2 | Absent |
| `exec` (`src/engine/exec.rs`) | Explicit executable + argv on Windows; `wsl.exe` with validated distro/user/path and constant reviewed Bash runner with separated args; PTY for interactive commands; timeouts, size caps, cancellation, exit codes, redaction; quoting tests for spaces/quotes/Unicode/metacharacters/UNC | §15.6, §16.1 MGR-06 | Demo never spawns a process |
| `verify` (`src/engine/verify.rs`) | Per-step verification by exit code plus component detection/acceptance check, not mere directory existence; dependency failure blocks descendants; doctor reports skipped servers/parsers | §15.5 steps 7–8, §16.1 | Absent |
| `rollback` (`src/engine/rollback.rs`) | Restore backups atomically with external-change conflict (merge/export/cancel), delete created files only when hash matches and was absent, directories entry by entry, declare irreversible changes before execution, honest `rollback-incomplete` | §15.3, §15.5, §16.3 | Absent |
| `security` (`src/engine/security.rs`) | Validate catalog IDs/paths, pinned official sources + integrity/signature before extract, safe extraction (no traversal/symlink escape), project scripts only in trusted repos, interactive logins visible, secrets only OS credential store, no secrets in settings/journal/logs/backups/exports | §15.2, §15.6, §5.4 | Absent; demo serves only embedded allowlisted assets |
| `ui_adapter` (existing `src/lib.rs` + `web/**`, future widget) | Thin access layer: wizard/widget/panel consumes plan/journal/catalog; never elevated; real status only after verification; unsupported action explains cause; offline guides/shortcuts | §§15.1, 15.7 | Uncommitted demo: five-step web wizard, EN/ES, avatar, themes, simulated install, settings/reset |

Dependency direction: `ui_adapter → plan/detect/authz/backup/verify/rollback/diagnostics → catalog/exec/store/security`. Execution never talks to the UI directly; UI reads durable state. · Dirección de dependencias: la interfaz consume plan/diagnóstico y estado durable; la ejecución no habla directamente con la UI.

### Failure, recovery and idempotency

- Journal entry is durable **before** the first write of a step; cancellation is checked between steps and inside bounded processes.
- A failed dependency blocks its descendants; the run ends as `partial`, never `done`, until every mandatory acceptance check is green.
- Re-detection runs before resume after widget close or Windows reboot; a lock per distro and operation type prevents concurrent APT/Mason/NVM/Lazy writes; no third-party processes are killed to release a lock.
- Second run of the same profile/version with no external change performs zero config writes, zero duplicate installs and zero reboots (hash/version comparison first).
- Managed config uses identified blocks; full custom files are not replaced without an authorized diff; external edits after backup trigger merge/export/cancel, never overwrite.
- Failure paths mirror §16.3: WSL1 conversion, WSLg/GPUI launch, missing D:, alias loss, Telescope/LspAttach failure, Treesitter runtimepath, clipboard provider, Roslyn/frontend setup order, formatter, debugger DLL/breakpoint, test discovery, manager interruption.

### Trust and authorization

- The widget/UI is never permanently elevated; elevation happens through visible OS mechanisms only for the named operation, and passwords are never captured or stored.
- Consent is granular and independent per scope; accepting a terminal install does not authorize cleanup, privacy, service, telemetry or WSL resource changes. Authorization binds to the resolved plan; any change invalidates it (the demo already resets `authorized` on preference/distro change).
- Imported profiles are untrusted data: they reference installed/approved recipe IDs only and cannot override the catalog or supply arbitrary scripts.
- Process invocation uses argument arrays and validated identifiers; user/profile text, usernames and paths never enter shell literals.
- Downloads use pinned official sources with integrity checks before extraction; user-supplied URLs are not piped; archives are checked for traversal/symlink escape and writes stay under authorized roots.
- Project scripts (`npm`, MSBuild) execute code; run only on repositories the user trusts. Interactive logins (AI providers, Git/SSH) stay in visible flows; secrets live in the OS credential store and never in dotfiles, settings, logs, backups or exported diagnostics.
- Security controls (Defender, firewall, Windows Update, TPM/Hello, drivers, virtualization platform, authentication) are never modified.

### Acceptance gates (before mutating work continues)

| Gate | Scope | Required evidence (manual IDs) |
|---|---|---|
| G0 | Traceability + repo baseline (this deliverable) | Matrix covers §§0–17 incl. subsections; EN/ES parity; truthful working-tree labels (TR-* rows, S1–S3) |
| G1 | Read-only `detect` + profile resolution + dry-run plan + rejection path | MGR-01, MGR-02, MGR-06 (hostile args/redaction); no writes on reject |
| G2 | Durable core: backup, journal, lock, cancel, resume, idempotency, rollback | MGR-03, MGR-04, MGR-05 with induced failure + external-change conflict fixtures |
| G3 | WSL2 + distro + adaptive resources + `/etc/wsl.conf` + distro backup | WIN-01, WSL-01, WSL-02, WSL-03 (private export + lab import) |
| G4 | Linux base/CLI/Bash/FZF/Git templates, Ghostty/Nerd Font/assistants, portable Neovim isolated profile, modules | CLI-01..03, GUI-01..03, NV-01..07 (Ghostty and GPUI separately) |
| G5 | .NET/frontend/formatters/DAP/tests + reproducible labs | CS-01..05, WEB-01..06 |
| G6 | Widget/tray/offline help/shortcut catalog over verified actions; optional §14 modules as separate iterations | MGR-07, MGR-08; compatibility matrix published with pass/fail/skip/pending + redacted evidence |

Every recipe has `acceptanceIds`; a recipe without passing tests is shown pending, not productively installable. CI Linux does not replace Windows 11 + WSLg acceptance (clean VM plus existing machine).

## Español

### Límites Rust propuestos

Base: Volumen II §15.4 (esquema/estado de receta), §15.5 (orden/idempotencia), §15.6 (procesos/seguridad/almacenamiento), §15.7 (catálogo/acciones), §16.1 (aceptación), §17.1 (orden de entrega). Las rutas son indicadores **propuestos**; el crate actual es `win-wsl-manager-demo` con `src/lib.rs` (demo de plan/consulta/HTTP) y `src/main.rs` (bind loopback). La división en crates es una decisión abierta (D1 en [`gaps-and-decisions.md`](gaps-and-decisions.md)).

| Límite propuesto | Responsabilidad (ES) | Anclaje manual | Repo actual |
|---|---|---|---|
| `catalog` (`catalog/**`, `src/engine/catalog.rs`) | Cargar/validar recetas versionadas, perfiles, catálogos de acciones y atajos; rechazar IDs desconocidos; perfiles importados no confiables solo referencian recetas aprobadas; sin scripts desde JSON | §§15.4, 15.7, 17.1 | Ausente; el plan demo está fijo en `ES_ITEMS`/`EN_ITEMS` |
| `detect` (`src/engine/detect.rs`) | Sondas de solo lectura de host Windows, estado/lista WSL, distro, usuario, mounts, WSLg, binarios, versiones, proveedores, rutas, espacio; nunca instala, escribe ni ejecuta config nvim no confiable | §§15.5 paso 1, 15.6, 16.1 MGR-01 | Ausente |
| `plan` (`src/engine/plan.rs`) | Resolver perfil/modo (réplica/compatible/actualizar), grafo acíclico, versiones/hashes fijados, archivos/diffs, permisos, estimación, notas de rollback, acceptanceIds; `null` sin resolver es error de preflight | §1.1, §15.4, §15.5 pasos 2–3, §16.1 MGR-02 | `build_plan` demo solo alterna textos/minutos |
| `authz` (`src/engine/authz.rs`) | Vincular hash del plan a consentimientos granulares (terminal vs limpieza/privacidad/servicios/recursos de Windows vs UAC/sudo); invalidar ante cualquier cambio; nunca guarda contraseñas | §15.5 paso 4, §15.7 | Checkbox web invalida al cambiar preferencias; sin scopes/hash |
| `store` (`src/engine/store.rs`, `journal.rs`, `lock.rs`) | Journal durable (`executionId`, `componentId`, `stepId`, estado, resumen I/O, timestamps, `backupRef`, `prevHash`/`newHash`, `exitCode`, `errorCode`, `rollbackResult`), estados reanudables, redacción, lock por distro+tipo de operación, rutas locales Known Folders/XDG | §15.6 | Ausente; el estado demo vive en memoria del navegador |
| `backup` (`src/engine/backup.rs`) | Backup privado antes de la primera escritura con hash, metadatos, permisos, tipo, ausente/presente, proveedor/versión y hash posterior; solo raíces autorizadas, sin traversal; backup de archivos ≠ export de distro ≠ punto Windows | §15.3, §3.4, §2.2 | Ausente |
| `exec` (`src/engine/exec.rs`) | Ejecutable + argv explícitos en Windows; `wsl.exe` con distro/usuario/ruta validados y runner Bash constante revisado con argumentos separados; PTY para comandos interactivos; timeouts, límites de tamaño, cancelación, códigos de salida, redacción; pruebas de quoting con espacios/comillas/Unicode/metacaracteres/UNC | §15.6, §16.1 MGR-06 | La demo no lanza procesos |
| `verify` (`src/engine/verify.rs`) | Verificación por paso con código de salida y detección/aceptación del componente, no solo existencia de directorio; fallo de dependencia bloquea descendientes; doctor informa servidores/parsers omitidos | §15.5 pasos 7–8, §16.1 | Ausente |
| `rollback` (`src/engine/rollback.rs`) | Restaurar backups atómicamente con conflicto ante cambio externo (merge/export/cancelar), retirar archivos creados solo si el hash coincide y estaba ausente, directorios entrada a entrada, declarar cambios irreversibles antes de ejecutar, `rollback-incomplete` honesto | §15.3, §15.5, §16.3 | Ausente |
| `security` (`src/engine/security.rs`) | Validar IDs/rutas del catálogo, fuentes oficiales fijadas + integridad/firma antes de extraer, extracción segura (sin traversal/escape de symlink), scripts de proyecto solo en repos confiables, logins interactivos visibles, secretos solo en almacén del SO, sin secretos en settings/journal/logs/backups/exportes | §15.2, §15.6, §5.4 | Ausente; la demo sirve solo assets embebidos en lista blanca |
| `ui_adapter` (`src/lib.rs` + `web/**` actual, futuro widget) | Capa de acceso fina: asistente/widget/panel consume plan/journal/catálogo; nunca elevado; estado real solo tras verificar; acción no soportada explica causa; guías/atajos offline | §§15.1, 15.7 | Demo sin commit: asistente web de 5 pasos, EN/ES, avatar, temas, instalación simulada, ajustes/reinicio |

Dirección de dependencias: `ui_adapter → plan/detect/authz/backup/verify/rollback/diagnostics → catalog/exec/store/security`. La ejecución nunca habla directamente con la UI; la UI lee estado durable. · Dependency direction: the UI reads plan/diagnostics and durable state; execution never talks directly to the UI.

### Fallo, recuperación e idempotencia

- La entrada del journal es durable **antes** de la primera escritura del paso; la cancelación se comprueba entre pasos y dentro de procesos acotados.
- Una dependencia fallida bloquea sus descendientes; la ejecución termina en `partial`, nunca `done`, hasta que toda aceptación obligatoria esté en verde.
- Se redetecta antes de reanudar tras cerrar el widget o reiniciar Windows; el lock por distro y tipo de operación evita escrituras concurrentes de APT/Mason/NVM/Lazy; no se matan procesos de terceros para liberar un lock.
- La segunda ejecución del mismo perfil/versión sin cambio externo no escribe configuración, no duplica instalaciones y no reinicia (comparar hash/versión primero).
- La configuración gestionada usa bloques identificados; no se reemplazan archivos personalizados completos sin diff autorizado; ediciones externas posteriores al backup provocan merge/export/cancelar, nunca sobrescritura.
- Los caminos de fallo reflejan §16.3: conversión WSL1, arranque WSLg/GPUI, falta D:, pérdida de alias, fallo Telescope/LspAttach, runtimepath Treesitter, proveedor de portapapeles, orden Roslyn/frontend, formateador, DLL/breakpoint de depurador, descubrimiento de tests, interrupción del manager.

### Confianza y autorización

- El widget/UI nunca está permanentemente elevado; la elevación ocurre por mecanismos visibles del SO solo para la operación nombrada, y las contraseñas nunca se capturan ni almacenan.
- El consentimiento es granular e independiente por ámbito; aceptar instalar Ghostty no autoriza limpieza, privacidad, servicios, telemetría ni cambios de recursos WSL. La autorización se vincula al plan resuelto; cualquier cambio la invalida (la demo ya reinicia `authorized` al cambiar preferencias/distro).
- Los perfiles importados son datos no confiables: solo referencian IDs de recetas instaladas/aprobadas y no pueden sobrescribir el catálogo ni aportar scripts arbitrarios.
- La invocación de procesos usa arrays de argumentos e identificadores validados; texto del usuario/perfil, usuarios y rutas nunca entran en literales de shell.
- Las descargas usan fuentes oficiales fijadas con comprobación de integridad antes de extraer; no se canalizan URLs del usuario; se revisan traversal/escape de symlink en archivos y las escrituras quedan bajo raíces autorizadas.
- Los scripts de proyecto (`npm`, MSBuild) ejecutan código; lanzar solo en repositorios de confianza. Los logins interactivos (proveedores IA, Git/SSH) quedan en flujos visibles; los secretos viven en el almacén del SO y nunca en dotfiles, settings, logs, backups o diagnósticos exportados.
- Los controles de seguridad (Defender, firewall, Windows Update, TPM/Hello, drivers, plataforma de virtualización, autenticación) nunca se modifican.

### Puertas de aceptación (antes de continuar con trabajo que mute)

| Puerta | Alcance | Evidencia requerida (IDs del manual) |
|---|---|---|
| G0 | Trazabilidad + base del repo (esta entrega) | Matriz cubre §§0–17 con subsecciones; paridad EN/ES; etiquetas honestas del árbol de trabajo (filas TR-*, S1–S3) |
| G1 | `detect` solo lectura + resolución de perfil + plan dry-run + rechazo | MGR-01, MGR-02, MGR-06 (argumentos hostiles/redacción); rechazo sin escrituras |
| G2 | Núcleo durable: backup, journal, lock, cancelación, reanudación, idempotencia, rollback | MGR-03, MGR-04, MGR-05 con fallo inducido + fixtures de conflicto por cambio externo |
| G3 | WSL2 + distro + recursos adaptativos + `/etc/wsl.conf` + backup de distro | WIN-01, WSL-01, WSL-02, WSL-03 (export privado + import de laboratorio) |
| G4 | Base Linux/CLI/Bash/FZF/Git, plantillas, Ghostty/Nerd Font/asistentes, Neovim portable aislado, módulos | CLI-01..03, GUI-01..03, NV-01..07 (Ghostty y GPUI por separado) |
| G5 | .NET/frontend/formateadores/DAP/tests + laboratorios reproducibles | CS-01..05, WEB-01..06 |
| G6 | Widget/bandeja/ayuda offline/catálogo de atajos sobre acciones verificadas; módulos opcionales §14 como iteraciones separadas | MGR-07, MGR-08; matriz de compatibilidad publicada con pass/fail/skip/pending + evidencia redactada |

Cada receta tiene `acceptanceIds`; una receta sin pruebas aprobadas se muestra pendiente y no es instalable en producción. La CI Linux no sustituye la aceptación en Windows 11 + WSLg (VM limpia más equipo existente).
