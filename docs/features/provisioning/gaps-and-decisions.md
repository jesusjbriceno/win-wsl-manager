---
title: Provisioning — gaps, contradictions, safe resolutions and open decisions
owner: TBD (project maintainers)
sources:
  - docs/11-aprovisionamiento.md
  - docs/installer-demo.md
  - src/lib.rs
  - src/main.rs
  - web/index.html
  - web/app.js
  - design/installer/handoffs.json
verified: TBD
status: draft
---

# Gaps, contradictions and decisions · Lagunas, contradicciones y decisiones

## English

### Actual vs proposed (short)

Actual: an uncommitted single-crate Rust demo (`win-wsl-manager-demo`) serves embedded web assets on loopback and computes a hardcoded simulated plan (`GET /api/plan`), with a five-step bilingual wizard (Welcome → Personalize → Review → Simulated install → Done) plus settings/reset, four avatars, three web themes, and a client-side authorization checkbox that is invalidated on preference changes. It detects nothing, executes nothing, writes nothing, persists nothing, and has no journal/backup/rollback/lock. Proposed: the engine boundaries, state flow, trust model and acceptance gates in [`architecture.md`](architecture.md) and the recipe IDs in [`traceability.md`](traceability.md).

### Gaps and contradictions (actual vs manual) with safe resolution

| ID | Gap or contradiction | Safe resolution |
|---|---|---|
| G-01 | Demo plan is hardcoded (`ES_ITEMS`/`EN_ITEMS`) and its commands are not manual recipes: `winget install Ghostty.Terminal`, `CascadiaCode.Font`, `mason ensure lua_ls pyright ts_ls`, `chezmoi apply`, `apt install docker.io postgresql`. Manual installs Ghostty via APT inside WSL (§5.1), uses JetBrainsMono Nerd Font (§5.2), core LSP is Roslyn/vtsls (§§11.2–11.3), uses templates/managed blocks instead of chezmoi (§§6.2, 7.2), and keeps Docker/DB as P opt-in (§14). | Treat current plan items as UI placeholders. Do not promote them to catalog recipes until each has ID/version, official source, checksum policy, dependencies, tests and `acceptanceIds` (§15.4, NS.2/NS.5). Label or replace ungrounded products in the review screen in a later authorized UI task. |
| G-02 | Distro mismatch: demo offers Ubuntu 24.04 LTS, Debian 12, Fedora 41; manual reference is Ubuntu 26.04.1 LTS and recipes are APT-based; Fedora has no validated recipe path. | Resolve distro catalog from detection/resolved profile; support only distros with accepted recipes; mark others unsupported/preview; never hardcode labels as validated (§3.1, §15.4, §15.5). |
| G-03 | Option model mismatch: demo has four booleans (`stack`, `terminal`, `dotfiles`, `containers`); manual defines profile IDs with dependency graph, optional components list and `excludedComponents: ["herdr"]`; demo "containers" implies Docker + PostgreSQL ready though §14 marks them P. | Derive UI options from catalog/profile schema; hide/disable unavailable recipes; keep §14 modules opt-in and explicitly pending; exclude Herdr. |
| G-04 | Authorization too coarse: demo has one client-side checkbox for a whole simulated plan; manual requires separate consent scopes (Windows cleanup/privacy/services/resources vs terminal/install vs UAC/sudo), never password capture, widget never elevated (§15.5 step 4, §15.7). | Engine-issued plan hash bound to explicit scope list; per-scope approval; invalidate on any change (preserve the demo's existing invalidation pattern); elevation only through visible OS prompt; UI adapter never elevated. |
| G-05 | Demo success is guaranteed animation and fixed simulated minutes; manual forbids marking success without verification and requires failure states (`partial`, `pending-reboot`, `rolled-back`, `rollback-incomplete`) and restart resume (§15.5, §16.3). | Treat minutes as estimates labeled simulated; drive UI state from verify/journal; do not animate success before verification; implement failure/reboot/resume states before real execution. |
| G-06 | Demo has no persistence, journal, lock, backup, idempotency or conflict handling; manual §§15.5–15.6 require durable resumable journal, lock per distro/operation, backups and redaction. | Build store/journal/lock/backup/rollback boundaries (Gate G2) before any mutating recipe. Keep the current demo server simulation-only until then. |
| G-07 | Repo requirement doc `docs/11-aprovisionamiento.md` is Spanish-only and summarizes intent; it lacks manual contracts (recipe schema, V/C/P evidence labels, journal, trust boundaries, acceptance matrix). Wizard order there lists backup (7) before authorization (8), while Volume II §15.5 orders authorize (4) then backup within the authorized scope (5). | Keep `docs/11-aprovisionamiento.md` as product summary and link this bilingual set; follow Volume II §15.5 order in the engine; reconcile `docs/11` wording in a separate authorized edit (outside this task's allowed surface). |
| G-08 | Manual V evidence is owner-reported; Volume II states its examples passed only static syntax/parse checks and were not executed end to end. Repo has no acceptance run for any §16.1 ID. | Never present V as certification; label matrix validation separately; require §16.1 runs in a Windows 11 VM and existing machine with redacted evidence before claiming verified recipes; no invented hashes. |
| G-09 | Working tree is uncommitted: `HEAD b21d103` has only `README.md`; demo/web/docs/design are intent-to-add or unstaged. | Label all demo evidence as uncommitted working tree/handoff record; no verified commit hash; commit/PR decisions belong to the parent. |
| G-10 | Distribution tree from §15.1 is mostly absent: no `profiles/`, `catalog/`, `recipes/`, `templates/`, `tests/`, `LICENSE`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`; avatars are only PNGs without `avatar.json`, `preview.png`, `animations/` states; the §15.1 layout also lists `docs/DEVTOP-SETUP.md`/`DEVTOP-PROVISIONING.md` while the volumes are private local files. | Add structure incrementally when authorized; derive sanitized templates/docs from manual chapters without copying private volumes or personal data; publish license/security/changelog before announcing a product; validate avatar pose names and fallback to idle. |
| G-11 | Architecture divergence risk: repo has one demo crate; manual §15.1 suggests `src/{ui,core,platform,catalog}` and §17.2 says map existing implementation and avoid duplicate systems. | Keep the demo crate as UI/prototype adapter; introduce engine boundaries as modules or crates per decision D1; one owner per responsibility; never duplicate planner/policy in the demo. |
| G-12 | Manual keeps several claims deliberately pending/qualified: GPUI software-render launcher is a machine-specific workaround (§5.5); posix bash flag was not proven as cause (§6.2); browser DAP on Windows is unverified (§13.1); Neotest adapter compatibility pending (§12.4); Razor/net8 and §14 modules pending; §17.2 lists decisions requiring review. | Preserve the qualification in recipes and docs; implement variants as explicit options with tests; never convert C/P to V without acceptance evidence. |

### Open decisions (not made by this docs task)

| ID | Decision needed | Options / note |
|---|---|---|
| D1 | Rust layout | Single package with `src/engine/*` modules vs workspace crates; keep/rename `win-wsl-manager-demo`; no source change authorized here |
| D2 | UI runtime | Keep loopback web demo as prototype or adopt native desktop widget/tray (manual leaves frontend tech open); wizard vs widget relationship |
| D3 | Initial distro matrix | Ubuntu 26.04 reference vs demo 24.04; Debian; Fedora only after dnf recipes exist; default mode replica vs compatible |
| D4 | Catalog/profile format | JSON schema v1 from §15.4 as files under `profiles/`/`catalog/` vs compiled constants; versioning/signing strategy |
| D5 | Elevation mechanism | Windows UAC helper/process API design; Linux sudo interactive flow without password capture |
| D6 | Credential storage | Which OS credential store/provider and Git helper integration; redaction scope and test vectors |
| D7 | Lock/journal location | Exact Known Folders/XDG resolution and whether resolved locks are shareable templates or local-only state. Windows steps get their own journal on the Windows side ([G3](wsl-provisioning.md)) |
| D8 | §14 first module | Which of SQL/HTTP/Docker/Kubernetes/languages is first; whether demo `containers` option stays visible as pending |
| D9 | `docs/11` reconciliation | Owner decides whether to update Spanish summary/order and add links from repo README (outside allowed surface) |
| D10 | Acceptance environment | Windows 11 VM availability, existing-machine test data, redacted evidence storage/location |
| D11 | First slice approval | Approve the staged first vertical slice below (detect/plan/template recipe) vs starting with WSL2 mutation |
| D12 | §17.2 policy items | Confirm 20/4 GiB policy, .NET/frontend split, vtsls/roslyn choice, per-project formatters, leader `a`/`t` reservation, multi-target DAP pending, §14 opt-in |

### Staged first vertical slice (proposal)

Ordered to satisfy §17.1 ("detect/import first; backup/journal/cancel/resume/idempotency/security/rollback before mutating installers") and gates G1→G2→G3:

1. **Slice 1a — read-only baseline (G1).** `mgr.detect` probes Windows host + selected WSL distro using controlled argv (read-only) and `mgr.profile-resolve` resolves the `devtop`/minimal profile intent with explicit `null` → preflight error for missing versions. UI displays detected state and plan differences. Zero writes. Tests: MGR-01, MGR-02 rejection, MGR-06 argument/redaction fixtures; no manual examples executed.
2. **Slice 1b — durable core on one template recipe (G2).** Add `authz`, `store/journal/lock`, `backup`, `verify`, `rollback` and apply the lowest-risk template recipe (`bash-devtop` managed block or a file template) to an authorized fixture path: prove second run is a zero-write no-op (MGR-03), induced failure/cancel/reboot resumes or rolls back (MGR-04), external edit conflict offers merge/export/cancel (MGR-05). No package installs, no WSL mutation.
3. **Slice 2 — WSL2 stage (G3).** `wsl2`, `ubuntu`, `wsl-resources`, `wsl-conf`, `distro-backup` behind explicit scope consent; WIN-01, WSL-01..03 evidence (private distro export + lab import).
4. **Slice 3 — Linux/CLI/GUI/editor (G4).** `linux-base`, `cli-devtop`, `bash-devtop`, `fzf-devtop`, `git-devtop` + templates, `ghostty`, `nerd-font`, `gentle-shell-gpui` (or accepted subset), `nvim-portable`, `nvim-devtop` with selected modules; CLI/GUI/NV acceptance in VM with WSLg.
5. **Slice 4 — language modules and widget (G5–G6).** Opt-in dotnet/frontend/DAP/tests and labs; widget/tray/offline help/shortcut catalog over verified actions; §14 modules as separate iterations.

## Español

### Actual vs propuesto (resumen)

Actual: demo Rust de un solo crate sin commit (`win-wsl-manager-demo`) que sirve assets web embebidos en loopback y calcula un plan simulado fijo (`GET /api/plan`), con asistente bilingüe de cinco pasos (Bienvenida → Personaliza → Revisión → Instalación simulada → Listo) más ajustes/reinicio, cuatro avatares, tres temas web y una casilla de autorización del cliente que se invalida al cambiar preferencias. No detecta nada, no ejecuta nada, no escribe nada, no persiste nada y no tiene journal/backup/rollback/lock. Propuesto: los límites del motor, flujo de estados, modelo de confianza y puertas de aceptación de [`architecture.md`](architecture.md) y los IDs de receta de [`traceability.md`](traceability.md).

### Lagunas y contradicciones (actual vs manual) con resolución segura

| ID | Laguna o contradicción | Resolución segura |
|---|---|---|
| G-01 | El plan demo está fijo (`ES_ITEMS`/`EN_ITEMS`) y sus comandos no son recetas del manual: `winget install Ghostty.Terminal`, `CascadiaCode.Font`, `mason ensure lua_ls pyright ts_ls`, `chezmoi apply`, `apt install docker.io postgresql`. El manual instala Ghostty vía APT en WSL (§5.1), usa JetBrainsMono Nerd Font (§5.2), el LSP central es Roslyn/vtsls (§§11.2–11.3), usa plantillas/bloques gestionados en vez de chezmoi (§§6.2, 7.2) y mantiene Docker/BD como P opt-in (§14). | Tratar los ítems actuales como marcadores de UI. No promoverlos a recetas de catálogo sin ID/versión, fuente oficial, política de checksum, dependencias, tests y `acceptanceIds` (§15.4, NS.2/NS.5). Etiquetar o sustituir productos no justificados en la revisión en una tarea de UI autorizada posterior. |
| G-02 | Desajuste de distros: la demo ofrece Ubuntu 24.04 LTS, Debian 12, Fedora 41; la referencia del manual es Ubuntu 26.04.1 LTS y las recetas son APT; Fedora no tiene receta validada. | Resolver el catálogo de distros desde la detección/perfil resuelto; soportar solo distros con recetas aceptadas; marcar el resto no soportado/preview; no fijar etiquetas como validadas (§3.1, §15.4, §15.5). |
| G-03 | Modelo de opciones distinto: la demo tiene cuatro booleanos (`stack`, `terminal`, `dotfiles`, `containers`); el manual define perfiles con grafo de dependencias, componentes opcionales y `excludedComponents: ["herdr"]`; "containers" implica Docker + PostgreSQL listos aunque §14 los marca P. | Derivar opciones de UI del catálogo/esquema de perfil; ocultar/deshabilitar recetas no disponibles; mantener módulos §14 opt-in y claramente pendientes; excluir Herdr. |
| G-04 | Autorización demasiado amplia: una casilla del cliente autoriza todo el plan simulado; el manual exige consentimientos separados (limpieza/privacidad/servicios/recursos Windows vs terminal/instalación vs UAC/sudo), sin capturar contraseñas, widget nunca elevado (§15.5 paso 4, §15.7). | Hash de plan emitido por el motor ligado a lista explícita de ámbitos; aprobación por ámbito; invalidar ante cualquier cambio (conservar el patrón de invalidación existente de la demo); elevación solo por diálogo visible del SO; adaptador UI nunca elevado. |
| G-05 | El éxito demo es animación garantizada y minutos simulados fijos; el manual prohíbe marcar éxito sin verificar y exige estados de fallo (`partial`, `pending-reboot`, `rolled-back`, `rollback-incomplete`) y reanudación tras reinicio (§15.5, §16.3). | Tratar minutos como estimación etiquetada simulada; derivar estado de UI de verify/journal; no animar éxito antes de verificar; implementar fallo/reinicio/reanudación antes de ejecución real. |
| G-06 | La demo no persiste, no tiene journal, lock, backup, idempotencia ni conflictos; el manual §§15.5–15.6 exige journal durable reanudable, lock por distro/operación, backups y redacción. | Construir límites store/journal/lock/backup/rollback (puerta G2) antes de cualquier receta que mute. Mantener el servidor demo actual solo como simulación hasta entonces. |
| G-07 | El documento de requisitos `docs/11-aprovisionamiento.md` es solo español y resume intención; le faltan contratos del manual (esquema de receta, etiquetas V/C/P, journal, límites de confianza, matriz de aceptación). Su asistente lista backup (7) antes de autorización (8), mientras el Volumen II §15.5 ordena autorizar (4) y luego backup dentro del ámbito autorizado (5). | Mantener `docs/11-aprovisionamiento.md` como resumen de producto y enlazar este conjunto bilingüe; seguir el orden del Volumen II §15.5 en el motor; reconciliar la redacción de `docs/11` en una edición autorizada aparte (fuera de la superficie permitida de esta tarea). |
| G-08 | La evidencia V del manual es aportada por el propietario; el Volumen II declara que sus ejemplos solo pasaron comprobaciones estáticas de sintaxis/parseo y no se ejecutaron extremo a extremo. El repo no tiene ninguna ejecución de aceptación §16.1. | Nunca presentar V como certificación; etiquetar la validación por separado en la matriz; exigir ejecuciones §16.1 en VM Windows 11 y equipo existente con evidencia redactada antes de afirmar recetas verificadas; sin hashes inventados. |
| G-09 | El árbol de trabajo está sin commit: `HEAD b21d103` solo tiene `README.md`; demo/web/docs/diseño están intent-to-add o sin stage. | Etiquetar toda evidencia de demo como árbol de trabajo sin commit/registro handoff; sin hash de commit verificado; las decisiones de commit/PR pertenecen al padre. |
| G-10 | Falta casi toda la estructura de distribución de §15.1: sin `profiles/`, `catalog/`, `recipes/`, `templates/`, `tests/`, `LICENSE`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`; avatares solo PNG sin `avatar.json`, `preview.png`, `animations/` ni estados; el árbol §15.1 además cita `docs/DEVTOP-SETUP.md`/`DEVTOP-PROVISIONING.md` mientras los volúmenes son archivos locales privados. | Añadir estructura de forma incremental cuando se autorice; derivar plantillas/docs saneados de capítulos del manual sin copiar volúmenes privados ni datos personales; publicar licencia/seguridad/changelog antes de anunciar producto; validar nombres de poses y usar idle como fallback. |
| G-11 | Riesgo de divergencia arquitectónica: el repo tiene un crate demo; el manual §15.1 sugiere `src/{ui,core,platform,catalog}` y §17.2 pide mapear la implementación existente sin duplicar sistemas. | Mantener el crate demo como adaptador UI/prototipo; introducir límites del motor como módulos o crates según decisión D1; un dueño por responsabilidad; no duplicar planificador/políticas en la demo. |
| G-12 | El manual mantiene afirmaciones pendientes/matizadas: el lanzador GPUI con render software es workaround de esa máquina (§5.5); el flag posix de Bash no se demostró como causa (§6.2); DAP de navegador en Windows sin verificar (§13.1); compatibilidad de adaptador Neotest pendiente (§12.4); Razor/net8 y módulos §14 pendientes; §17.2 lista decisiones a revisar. | Preservar la matización en recetas y documentos; implementar variantes como opciones explícitas con pruebas; nunca convertir C/P en V sin evidencia de aceptación. |

### Decisiones abiertas (no tomadas por esta tarea documental)

| ID | Decisión necesaria | Opciones / nota |
|---|---|---|
| D1 | Estructura Rust | Paquete único con módulos `src/engine/*` vs workspace de crates; conservar/renombrar `win-wsl-manager-demo`; sin cambio de código autorizado aquí |
| D2 | Runtime de UI | Mantener la demo web loopback como prototipo o adoptar widget/bandeja de escritorio nativo (el manual deja abierta la tecnología de interfaz); relación asistente vs widget |
| D3 | Matriz inicial de distros | Referencia Ubuntu 26.04 vs 24.04 de la demo; Debian; Fedora solo con recetas dnf; modo por defecto réplica vs compatible |
| D4 | Formato de catálogo/perfiles | JSON schema v1 de §15.4 como archivos en `profiles/`/`catalog/` vs constantes compiladas; estrategia de versionado/firma |
| D5 | Mecanismo de elevación | Diseño de helper UAC/API de procesos en Windows; flujo sudo interactivo en Linux sin capturar contraseña |
| D6 | Almacén de credenciales | Proveedor del almacén del SO y helper de Git; alcance de redacción y vectores de prueba |
| D7 | Ubicación de lock/journal | Resolución exacta Known Folders/XDG y si locks resueltos son plantillas compartibles o estado solo local. Los pasos de Windows tienen su propio registro en Windows ([G3](wsl-provisioning.md#wsl2-y-distro-g3)) |
| D8 | Primer módulo §14 | Cuál de SQL/HTTP/Docker/Kubernetes/lenguajes va primero; si la opción demo `containers` sigue visible como pendiente |
| D9 | Reconciliación de `docs/11` | El propietario decide si actualiza resumen/orden en español y añade enlaces desde README (fuera de la superficie permitida) |
| D10 | Entorno de aceptación | Disponibilidad de VM Windows 11, datos de prueba en equipo existente, ubicación de evidencia redactada |
| D11 | Aprobación del primer corte | Aprobar el primer corte vertical por etapas de abajo (detectar/plan/receta de plantilla) vs empezar mutando WSL2 |
| D12 | Ítems de política §17.2 | Confirmar política 20/4 GiB, separación .NET/frontend, elección vtsls/roslyn, formateadores por proyecto, reserva de leader `a`/`t`, DAP multi-target pendiente, §14 opt-in |

### Primer corte vertical por etapas (propuesta)

Ordenado para cumplir §17.1 ("detectar/importar primero; backup/journal/cancelación/reanudación/idempotencia/seguridad/rollback antes de instaladores que muten") y puertas G1→G2→G3:

1. **Slice 1a — base de solo lectura (G1).** `mgr.detect` sondea host Windows + distro WSL seleccionada con argv controlado (solo lectura) y `mgr.profile-resolve` resuelve la intención `devtop`/minimal con `null` explícito → error de preflight si falta versión. La UI muestra estado detectado y diferencias del plan. Cero escrituras. Pruebas: MGR-01, rechazo MGR-02, fixtures MGR-06 de argumentos/redacción; sin ejecutar ejemplos del manual.
2. **Slice 1b — núcleo durable sobre una receta de plantilla (G2).** Añadir `authz`, `store/journal/lock`, `backup`, `verify`, `rollback` y aplicar la receta de plantilla de menor riesgo (bloque gestionado `bash-devtop` o una plantilla de archivo) a una ruta fixture autorizada: demostrar que la segunda ejecución es no-op sin escrituras (MGR-03), que fallo inducido/cancelación/reinicio reanuda o revierte (MGR-04), que el conflicto por edición externa ofrece merge/export/cancelar (MGR-05). Sin instalar paquetes ni mutar WSL.
3. **Slice 2 — etapa WSL2 (G3).** `wsl2`, `ubuntu`, `wsl-resources`, `wsl-conf`, `distro-backup` tras consentimiento explícito de ámbito; evidencia WIN-01, WSL-01..03 (export privado de distro + import de laboratorio).
4. **Slice 3 — Linux/CLI/GUI/editor (G4).** `linux-base`, `cli-devtop`, `bash-devtop`, `fzf-devtop`, `git-devtop` + plantillas, `ghostty`, `nerd-font`, `gentle-shell-gpui` (o subconjunto aceptado), `nvim-portable`, `nvim-devtop` con módulos seleccionados; aceptación CLI/GUI/NV en VM con WSLg.
5. **Slice 4 — módulos de lenguaje y widget (G5–G6).** dotnet/frontend/DAP/tests y laboratorios opt-in; widget/bandeja/ayuda offline/catálogo de atajos sobre acciones verificadas; módulos §14 como iteraciones separadas.
