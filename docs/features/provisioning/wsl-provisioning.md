# WSL2 and distro (G3)

*[Español](#wsl2-y-distro-g3)*

Shows every step needed to prepare WSL2 and a new distro (`wwm-plan`) and runs them (`wwm-run`). **It has not been used with a real `wsl.exe` yet.**

```bash
cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile wsl-base --new-distro wwm-lab
```

`wwm-plan` only runs read-only queries (`wsl.exe --version`, `--help`, `--list --verbose`, `--list --online` and the Windows version). `--list --online` downloads Microsoft's list of distros.

## Steps

| Step | What it would do | Recorded by |
|---|---|---|
| `wsl2` | Nothing if WSL is installed. Otherwise `wsl.exe --install --no-distribution`, with administrator rights and perhaps a restart; then detection runs again before planning the rest. | Host journal |
| `distro` | `wsl.exe --install Ubuntu-26.04 --name <new> --no-launch --version 2` | Host journal |
| `linux-user` | Opens the new distro in a visible window: you choose the user and password, which are never recorded. | Host journal, only the result |
| `wsl-conf` | Sends the `wwm-guest` program to the distro over stdin, installs it and runs it there as root; it enables systemd with a managed block in `/etc/wsl.conf`, only if there is no `[boot]` section, through the durable core. | `wwm-guest` (G2) + host journal (the fixed answer) |
| `distro-restart` | `wsl.exe --terminate <new>`, only if the guest wrote the file in this run. | Host journal |

The plan has either steps or problems, never both. These block it: a name already in use, an unreliable distro list, WSL2 not proven to work, a WSL that cannot install named distros, or a release that is not offered.

Left out, with the reason in the output: `.wslconfig` (shared by every distro; applying it stops them all) and the distro backup (a new one has nothing to back up). The profile's tools belong to G4 and are listed as `laterComponents`.

## Native Windows preview and apply (library)

`prepare_windows(catalog, profile, inventory, facts, registered, name)` in `engine/src/provision.rs` plans the same steps on native Windows, where `running_distro` is absent. `preview_windows(host, catalog, profile, name)` and `Executor::apply_windows(...)` in `engine/src/host.rs` are the opt-in native API: both take fresh detection (`detect_with`), then host facts, then the host's authoritative registry read fresh after the probes, and call `prepare_windows`. The registry read after probing is what is recorded as the pre-existing GUIDs; a registry error or absent WSL never uses the registry fallback to invent an old-WSL diagnostic. `wwm-plan`, `wwm-run` and `Executor::apply` keep their Linux/WSL path unchanged, and no GUI entry point or real elevation is wired to this API yet.

The registry list (`Probe<Vec<Registered>>`, GUID and name) is authoritative evidence. Duplicate GUIDs after ignoring letter case and surrounding braces, duplicate names in any letter case, or unreadable/absent registry evidence block with `registry-unreadable`. A name already registered is refused (`distro-exists`, any letter case). The WSL list must be known (`Present`), have unique names in any letter case, at most one default that is registered, and agree with the registry; otherwise it blocks with `distro-list-unknown`. The native wrapper normalizes a reliably empty fresh registry with a failed `wsl --list` only when WSL itself is present; `prepare_windows` never infers empty from an unknown or absent list, and an absent WSL with an unreadable registry reports `registry-unreadable` without a misleading old-WSL fallback.

Matching, duplicate detection, defaults and target collisions share one comparison rule: the proven ASCII case-insensitive rule, with non-ASCII case variants such as `Ä`/`ä` or `ß`/`SS` grouped only to detect ambiguity and fail closed (`distro-list-unknown`, or `distro-exists` for an ambiguous target collision). Exact non-ASCII matches remain allowed; this does not claim Windows Unicode equivalence. The accepted new-distro name syntax and Linux behavior are unchanged.

- A listed WSL2 distro proves WSL2; `wsl --version` alone never does. A non-empty list with no WSL2 distro stays blocked (`wsl2-unproven`).
- A reliably empty known list (empty registry plus a known empty list) plans the first distro and adds a non-blocking `warnings` entry with code `wsl2-unproven`: virtualization is not proven from `--version` alone. Blocker and warning are explicit separately: `problems` only blocks and `warnings` only advises (same public `Problem` shape). Warnings appear in the JSON only when present and are covered by `planId`.
- The default distro, when listed, stays in the `distro` check: a default change fails that check and is not restored; two listed defaults block.
- Without WSL installed, the plan still has only the `wsl2` platform step (`--install --no-distribution`, administrator, possible restart), with `replanAfter` true; an unreadable registry blocks (`registry-unreadable`) and registered distros without WSL are contradictory and block (`wsl-unknown`) without proposing that global install. When WSL itself is unknown, `wsl-unknown` is still reported alongside invalid registry evidence, a registered target (`distro-exists`) and other safe blockers. Windows restarts and replanning are manual.
- Native apply needs the shown `planId`: it replans with fresh read-only detection and host facts, then the fresh authoritative registry. Fresh detection itself is not a refusal; contradictions, occupied names, late arrivals seen during probing, missing or unreadable registration evidence, any blocked plan (`plan-blocked`) or a changed plan (`authorization-stale`) are refused before a run or any command that changes state. It records the existing GUIDs read after probing before the first command, and before every install attempt (including retries and resumes) it re-reads the registry after the progress callback and durably adds any newly seen GUID as a prior exclusion in the journal before running the command. It keeps the same ownership rules: the default distro, when known, is checked to stay the same and is not restored, only a GUID not recorded before the install and created by a clean install is owned, and no recorded pre-existing or prior substituted GUID is adopted when detected. GUID identity ignores letter case and braces; duplicate names or duplicate GUIDs, or a prior registered GUID substituted after installation, fail closed as `registry-unreadable` or `distro-unowned`/`distro-changed` as applicable and are never adopted. Every later step, `resume`, `removal` and `remove` revalidate the authoritative registry after progress callbacks and before naming, starting or removing a distro, including immediately before `--unregister` (`registry-unreadable` or `distro-changed`). These checks are not an OS lock; see Limits for concurrent external registration races.
- On native Windows, `linux-user` opens the existing visible console (`run_console`), not plain attached stdio; the user types the name and password there and the application never reads or records them. Without WSL the native plan has only the `wsl2` platform step and never cascades into creating a distro: a restart leaves the run `pending-restart`, resuming only checks again, and creating a distro needs a fresh preview and consent after the manual restart/replan.

## Decision: two journals

G2 restores files byte by byte. Installing WSL or creating a distro cannot be undone that way, so those steps do not go through it.

| | Durable core (G2) | Host journal |
|---|---|---|
| Records | Files inside a distro | Windows steps |
| Runs in | The target distro | A Windows process |
| Location | One state directory per distro | A private state directory on the Windows side |
| Undo | Restores the original content | Removes the owned distro, always after asking |

The host journal lives in Windows because the distro may not exist yet, may be removed, and stops when Windows restarts. It reuses G2's record format (checksummed, synced to disk) with these rules:

1. **Before**: record the observed state, the exact command and the consent, tied to the `planId`. Only then run it.
2. **After**: a step is done when its machine-readable check passes, not when the command exits with 0. WSL also exits with 0 when a restart is still needed.
3. **After a crash or restart**: look at the real state first and never repeat a command blindly. A started step is checked first and only run again when its check fails; the distro install only runs again while the name is still absent.
4. **Ownership**: a distro belongs to a run only when `--install` exited with 0 and the name now belongs to a GUID that did not exist before; that GUID is recorded before any check, and compared again before every command or check that uses the distro. When consistent registry evidence shows a unique non-owned distro under the planned name during the install/ownership check (a changed or prior GUID), the run is `uncertain` (`distro-unowned`): nothing is adopted, changed or removed, and only `close` settles it; a later ownership check that finds the name under a different GUID stops as `partial` with `distro-changed`. Before each install attempt (first attempt, retry or resume), after any progress callback, the executor re-reads the registry and durably records every current GUID as a prior exclusion in the journal before issuing the command, so a distro registered after an earlier failed install cannot be adopted on retry; commands for the first user, guest and terminate steps revalidate ownership after their progress callback before running. Duplicate names, duplicate GUIDs after ignoring case and braces, or unreadable/absent registry evidence are not this mismatch: registry validation fails as `registry-unreadable`, stopping as `partial` before any install or once a distro is owned, and becoming `uncertain` only if an install had already started without an owner. This check is not atomic with the outside world: if another process registers a same-name replacement with a new GUID after a clean install and before the post-install registry read, that replacement can be adopted as if this run had created it. Avoid concurrent external registration changes; what is detected and what is not is listed in Limits.
5. **Removal**: `removal(run)` describes exactly what would be deleted (the owned distro, still under the same name, never one that existed before, never the distro the engine runs in), and `remove(run, consent)` needs that consent. A failed removal is `removal-incomplete` and can be retried. After the removal progress callback, the executor validates the registry identity again immediately before `--unregister <name>`: if the name no longer belongs to the owned GUID, removal stops as `distro-changed` without unregistering, and a same-name replacement is not deleted; if the owned GUID is already gone and no replacement uses the name, it records removal as done without a command. Even with this check, the guard is not atomic with the command: if another process replaces the owned distro with another under the same name after that guard and before unregistering, the replacement can be deleted and, when the recorded GUID is absent afterwards, the removal is reported as done. Avoid concurrent external registration changes.
6. **Undo of the file step**: unregistering the distro deletes the durable core's journal inside it too, so `wsl-conf` is not rolled back separately — removing the whole distro is the undo. The guest's fixed answer (`applied <G2 run id>`) is recorded in the host journal as the pointer to that run.

## The executor

The executor is `engine/src/host.rs`, and its command `engine/src/run_cli.rs`. `wwm-guest` (`engine/src/guest.rs`) is the small program it sends to the new distro.

- **Command**: `wwm-run --profile <p> --new-distro <new> --plan <planId>` runs the plan with that identifier; `--list`, `--resume <run>` and `--close <run>` manage executions. `--remove <run>` only shows what would be deleted and the identifier that confirms it; nothing is deleted without `--confirm <identifier>`. It needs `wwm-guest` next to it, and records executions in `%LOCALAPPDATA%\WinWslManager` or, on Linux, `~/.local/state/win-wsl-manager`.
- **Time limits**: checks stop after 60 seconds and commands that receive data, or remove a distro, after 10 minutes. The windows the user sees have none. After a timeout the real state decides.
- **Apply** plans again with fresh detection, refuses when the consented `planId` no longer matches (`authorization-stale`) or the plan is blocked (`plan-blocked`), refuses a name that is registered even if the list does not show it, refuses while another run is unsettled, and then records everything (plan, checks, GUIDs that already existed) before the first command.
- **States**: `done`, `partial` (a step's check failed), `cancelled`, `interrupted` (the process died), `uncertain` (an unowned distro with the planned name appeared, or the run stopped during the installation without being able to rule it out), `pending-restart` (the platform needs a Windows restart; resuming only checks again), `removal-incomplete`, `removed`, `closed`. Interrupted, pending-restart, uncertain and removal-incomplete runs block a new apply until they are settled with `resume`, `close` or `remove`.
- **The guest** answers one fixed line: `kept`, `applied <G2 run id>`, `review` (the run stops as partial without writing), or `error <code>`. It refuses to run in a different distro than the one given as argument, and repeats the applied answer after a crash.
- **Settlement**: `close(run)` ends an unsettled run without touching anything; the user resolves `uncertain` or `pending-restart` systems by hand first.
- Read-only checks never run as root; only the guest commands do. The journal records steps, commands, exit codes, the consent and fixed results — never command output, user names or passwords.

## Limits

- Native Windows detection, `prepare_windows`, `preview_windows` and `Executor::apply_windows` exist as a library API, but no command or window exposes them: `wwm-plan` and `wwm-run` keep the Linux/WSL path. The host journal records and resumes the console mode, while real elevation, an embedded `wwm-guest`, progress and the trial on Windows belong to later slices.
- The executor has only been tested against a simulated `wsl.exe`, never a real one, and has not been compiled for Windows.
- Fresh registry checks reject duplicates, late arrivals and prior-GUID substitutions **seen at a boundary**, but they are not an OS lock: concurrent external registration changes are outside the executor's control. In particular, a same-name replacement registered with a new GUID after a clean install and before the post-install read can be adopted, and a same-name replacement registered after the final removal guard (including after its post-progress recheck) and before `--unregister <name>` can be deleted and reported as removed when the recorded GUID is absent. Other checks can also race between the last registry read and the next command (normally milliseconds). Avoid concurrent external registration changes; detected mismatches fail closed (`registry-unreadable`/`distro-changed`) or leave `distro-unowned` as `uncertain`, but not every external race leaves `uncertain`.
- The contents of `wwm-guest` are not part of the `planId`: whatever command runs the plan must supply its own copy.
- `/etc/wsl.conf` is unknown until the distro exists. The preview shows the block that would be written and the condition.
- The image is not pinned to a version. WSL downloads the current one and checks its SHA-256 against Microsoft's list.
- A damaged journal blocks new executions. The error names the execution; its folder has to be moved out of `runs` by hand.
- WSL-03 (backup and test import) and `.wslconfig` remain pending in G3.

---

# WSL2 y distro (G3)

*[English](#wsl2-and-distro-g3)*

Muestra cada paso necesario para preparar WSL2 y una distro nueva (`wwm-plan`) y los ejecuta (`wwm-run`). **Todavía no se ha usado con un `wsl.exe` real.**

```bash
cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile wsl-base --new-distro wwm-lab
```

`wwm-plan` solo hace consultas de lectura (`wsl.exe --version`, `--help`, `--list --verbose`, `--list --online` y la versión de Windows). `--list --online` descarga la lista de distros de Microsoft.

## Pasos

| Paso | Qué haría | Quién lo registra |
|---|---|---|
| `wsl2` | Nada si WSL está instalado. Si no, `wsl.exe --install --no-distribution`, con permisos de administrador y quizá un reinicio; después se vuelve a detectar antes de planificar el resto. | Registro de Windows |
| `distro` | `wsl.exe --install Ubuntu-26.04 --name <nueva> --no-launch --version 2` | Registro de Windows |
| `linux-user` | Abre la distro nueva en una ventana visible: eliges el usuario y la contraseña, que nunca se registran. | Registro de Windows, solo el resultado |
| `wsl-conf` | Envía el programa `wwm-guest` a la distro por stdin, lo instala y lo ejecuta allí como root; activa systemd con un bloque gestionado en `/etc/wsl.conf`, solo si no hay una sección `[boot]`, mediante el núcleo durable. | `wwm-guest` (G2) + registro de Windows (la respuesta fija) |
| `distro-restart` | `wsl.exe --terminate <nueva>`, solo si el invitado escribió el archivo en esta ejecución. | Registro de Windows |

El plan tiene pasos o problemas, nunca ambos. Lo bloquean: un nombre ya en uso, una lista de distros poco fiable, que no conste que WSL2 funciona, un WSL que no puede instalar distros con nombre propio o una versión de Ubuntu que no se ofrece.

Quedan fuera, con el motivo en la salida: `.wslconfig` (lo comparten todas las distros y aplicarlo las detiene) y la copia de la distro (una nueva no tiene nada que copiar). Las herramientas del perfil corresponden a G4 y aparecen en `laterComponents`.

## Vista previa y ejecución nativas en Windows (biblioteca)

`prepare_windows(catalog, profile, inventory, facts, registered, name)` en `engine/src/provision.rs` planifica los mismos pasos en Windows nativo, donde `running_distro` no existe. `preview_windows(host, catalog, profile, name)` y `Executor::apply_windows(...)` en `engine/src/host.rs` son la API nativa opcional: ambos usan detección nueva (`detect_with`), después los datos del host y después el registro autoritativo del host leído de nuevo tras las sondas, y llaman a `prepare_windows`. Ese registro leído tras las sondas es el que se anota como GUID existentes; un error de registro o un WSL ausente nunca usa el respaldo del registro para inventar un diagnóstico de WSL antiguo. `wwm-plan`, `wwm-run` y `Executor::apply` conservan su camino Linux/WSL sin cambios, y esta API todavía no tiene punto de entrada en la ventana ni elevación real.

La lista del registro (`Probe<Vec<Registered>>`, GUID y nombre) es la evidencia autoritativa. GUID duplicados tras ignorar mayúsculas y llaves, nombres duplicados sin distinguir mayúsculas o evidencia de registro ilegible/ausente bloquean con `registry-unreadable`. Un nombre ya registrado se rechaza (`distro-exists`, sin distinguir mayúsculas). La lista de WSL debe ser conocida (`Present`), tener nombres únicos sin distinguir mayúsculas, como mucho una distro predeterminada que esté registrada y coincidir con el registro; si no, bloquea con `distro-list-unknown`. La capa nativa normaliza un registro nuevo fiablemente vacío con un `wsl --list` fallido solo cuando WSL está presente; `prepare_windows` nunca deduce vacío de una lista desconocida o ausente, y un WSL ausente con un registro ilegible informa `registry-unreadable` sin un respaldo engañoso de WSL antiguo.

La coincidencia, la detección de duplicados, las distros predeterminadas y las colisiones de nombres comparten una sola regla: la comparación sin distinguir mayúsculas ASCII ya probada, y las variantes de mayúsculas no ASCII como `Ä`/`ä` o `ß`/`SS` solo se agrupan para detectar ambigüedad y fallar cerrado (`distro-list-unknown`, o `distro-exists` ante una colisión ambigua del nombre nuevo). Las coincidencias exactas no ASCII siguen permitidas; no se afirma equivalencia Unicode de Windows. La sintaxis aceptada para el nombre nuevo y el comportamiento en Linux no cambian.

- Una distro WSL2 listada demuestra WSL2; `wsl --version` por sí solo nunca lo hace. Una lista no vacía sin ninguna distro WSL2 sigue bloqueada (`wsl2-unproven`).
- Una lista conocida fiablemente vacía (registro vacío más lista vacía conocida) planifica la primera distro y añade un aviso no bloqueante en `warnings` con código `wsl2-unproven`: la virtualización no queda demostrada solo por `--version`. Bloqueo y aviso quedan separados de forma explícita: `problems` solo bloquea y `warnings` solo avisa (misma forma pública `Problem`). Los avisos aparecen en el JSON solo si existen y quedan cubiertos por `planId`.
- La distro predeterminada, si está listada, se conserva en la comprobación de `distro`: un cambio de predeterminada hace fallar esa comprobación y no se restaura; dos distros predeterminadas listadas bloquean.
- Sin WSL instalado, el plan sigue teniendo solo el paso de plataforma `wsl2` (`--install --no-distribution`, administrador, posible reinicio), con `replanAfter` verdadero; un registro ilegible bloquea (`registry-unreadable`) y distros registradas sin WSL son contradictorias y bloquean (`wsl-unknown`) sin proponer esa instalación global. Cuando WSL es desconocido, `wsl-unknown` se sigue informando junto a evidencia de registro inválida, un objetivo ya registrado (`distro-exists`) y otros bloqueos seguros. El reinicio de Windows y volver a planificar son manuales.
- La ejecución nativa necesita el `planId` mostrado: vuelve a planificar con detección nueva de solo lectura y datos del host, y después con el registro autoritativo nuevo. La detección nueva por sí sola no es un rechazo; las contradicciones, los nombres ocupados, las llegadas tardías vistas durante las sondas, la evidencia de registro ausente o ilegible y cualquier plan bloqueado (`plan-blocked`) o cambiado (`authorization-stale`) se rechazan antes de crear una ejecución o de lanzar cualquier comando que cambie el estado. Anota los GUID existentes leídos tras las sondas antes del primer comando y, antes de cada intento de instalación (incluidos reintentos y reanudaciones), vuelve a leer el registro tras la llamada de progreso y añade de forma durable cualquier GUID nuevo como exclusión previa en el registro antes de lanzar el comando. Conserva las mismas reglas de propiedad: la distro predeterminada, cuando se conoce, se comprueba para que siga igual y no se restaura; solo se posee un GUID no anotado antes de la instalación y creado por una instalación limpia, y no se adopta ningún GUID previo anotado o sustituido cuando se detecta. La identidad del GUID ignora mayúsculas y llaves; nombres duplicados, GUID duplicados o un GUID registrado antes sustituido tras la instalación fallan cerrado como `registry-unreadable` o `distro-unowned`/`distro-changed` según corresponda y nunca se adoptan. Cada paso posterior, `resume`, `removal` y `remove` vuelven a validar el registro autoritativo tras las llamadas de progreso y antes de nombrar, iniciar o eliminar una distro, incluido justo antes de `--unregister` (`registry-unreadable` o `distro-changed`). Estas comprobaciones no son un bloqueo del sistema operativo; los límites describen las carreras externas de registro concurrentes.
- En Windows nativo, `linux-user` abre la consola visible existente (`run_console`), no stdio adjunto normal; el usuario escribe allí el nombre y la contraseña y la aplicación nunca los lee ni los anota. Sin WSL, el plan nativo solo tiene el paso de plataforma `wsl2` y nunca encadena la creación de una distro: un reinicio deja la ejecución `pending-restart`, al reanudar solo se vuelve a comprobar, y crear una distro necesita una vista previa y un consentimiento nuevos tras el reinicio y la replanificación manuales.

## Decisión: dos registros

G2 restaura archivos byte a byte. Instalar WSL o crear una distro no se puede deshacer así, por lo que esos pasos no pasan por él.

| | Núcleo durable (G2) | Registro de Windows |
|---|---|---|
| Registra | Archivos dentro de una distro | Pasos de Windows |
| Se ejecuta en | La distro de destino | Un proceso de Windows |
| Ubicación | Una carpeta de estado por distro | Una carpeta de estado privada en el lado de Windows |
| Deshacer | Restaura el contenido original | Elimina la distro propia, siempre tras preguntar |

El registro vive en Windows porque la distro puede no existir todavía, puede eliminarse y se detiene al reiniciar Windows. Reutiliza el formato de G2 (con suma de comprobación y sincronizado a disco) con estas reglas:

1. **Antes**: anotar el estado observado, el comando exacto y el consentimiento, ligado al `planId`. Solo entonces se ejecuta.
2. **Después**: un paso está hecho cuando pasa su comprobación legible por máquina, no cuando el comando termina con 0. WSL también termina con 0 cuando falta reiniciar.
3. **Tras un corte o reinicio**: mirar primero el estado real y no repetir nunca un comando a ciegas. Un paso empezado se comprueba primero y solo se repite si su comprobación falla; la instalación de la distro solo se repite mientras el nombre siga ausente.
4. **Propiedad**: una distro pertenece a una ejecución solo cuando `--install` terminó con 0 y el nombre pertenece a un GUID que no existía antes; ese GUID se anota antes de cualquier comprobación y se vuelve a comparar antes de cada comando o consulta que use la distro. Cuando la evidencia consistente del registro muestra una única distro no poseída con el nombre previsto durante la instalación o la comprobación de propiedad (un GUID cambiado o previo), la ejecución queda `uncertain` (`distro-unowned`): no se adopta, no se cambia y no se elimina, y solo `close` la cierra; una comprobación posterior de propiedad que encuentra el nombre con otro GUID se detiene como `partial` con `distro-changed`. Antes de cada intento de instalación (primer intento, reintento o reanudación), después de cualquier llamada de progreso, el ejecutor vuelve a leer el registro y anota de forma durable todos los GUID actuales como exclusiones previas en el diario antes de lanzar el comando, de modo que una distro registrada tras un intento fallido anterior no puede adoptarse en el reintento; los comandos de primer usuario, invitado y terminación vuelven a validar la propiedad tras su llamada de progreso antes de ejecutarse. Los nombres duplicados, los GUID duplicados tras ignorar mayúsculas y llaves o la evidencia de registro ilegible/ausente no son esa discrepancia: la validación del registro falla como `registry-unreadable`, deteniéndose como `partial` antes de cualquier instalación o cuando ya se posee una distro, y pasa a `uncertain` solo si una instalación ya había empezado sin dueño. Esta comprobación no es atómica con el exterior: si otro proceso registra un reemplazo con el mismo nombre y un GUID nuevo después de una instalación limpia y antes de la lectura posterior del registro, ese reemplazo puede adoptarse como si esta ejecución lo hubiera creado. Hay que evitar cambios externos de registro concurrentes; los límites separan lo que se detecta de lo que no.
5. **Eliminación**: `removal(run)` describe exactamente qué se borraría (la distro propia, aún con el mismo nombre, nunca una que existía antes, nunca la distro donde corre el motor), y `remove(run, consent)` necesita ese consentimiento. Una eliminación fallida queda `removal-incomplete` y se puede reintentar. Después de la llamada de progreso de eliminación, el ejecutor valida de nuevo la identidad en el registro justo antes de `--unregister <nombre>`: si el nombre ya no pertenece al GUID poseído, la eliminación se detiene como `distro-changed` sin desregistrar y no se borra un reemplazo con el mismo nombre; si el GUID poseído ya falta y ningún reemplazo usa el nombre, anota la eliminación como terminada sin lanzar un comando. Aun con esta comprobación, la guarda no es atómica con el comando: si otro proceso sustituye la distro poseída por otra con el mismo nombre después de esa guarda y antes de desregistrar, el reemplazo puede borrarse y, si el GUID anotado falta después, la eliminación se informa como terminada. Hay que evitar cambios externos de registro concurrentes.
6. **Deshacer el paso de archivo**: al desregistrar la distro se borra también el registro del núcleo durable que había dentro, así que `wsl-conf` no se revierte por separado: eliminar la distro entera es el deshacer. La respuesta fija del invitado (`applied <id de ejecución de G2>`) queda en el registro de Windows como puntero a esa ejecución.

## El ejecutor

El ejecutor es `engine/src/host.rs`, y su comando `engine/src/run_cli.rs`. `wwm-guest` (`engine/src/guest.rs`) es el programa pequeño que envía a la distro nueva.

- **Comando**: `wwm-run --profile <p> --new-distro <nueva> --plan <planId>` ejecuta el plan con ese identificador; `--list`, `--resume <ejecución>` y `--close <ejecución>` gestionan las ejecuciones. `--remove <ejecución>` solo muestra qué se borraría y el identificador que lo confirma; nada se borra sin `--confirm <identificador>`. Necesita `wwm-guest` a su lado y anota las ejecuciones en `%LOCALAPPDATA%\WinWslManager` o, en Linux, en `~/.local/state/win-wsl-manager`.
- **Límites de tiempo**: las comprobaciones se detienen a los 60 segundos, y los comandos que reciben datos o eliminan una distro, a los 10 minutos. Las ventanas que ve el usuario no tienen límite. Tras agotarse el tiempo decide el estado real.
- **Apply** vuelve a planificar con detección nueva, se niega cuando el `planId` consentido ya no coincide (`authorization-stale`) o el plan está bloqueado (`plan-blocked`), se niega ante un nombre registrado aunque la lista no lo muestre, se niega mientras otra ejecución esté sin cerrar, y solo entonces anota todo (plan, comprobaciones, GUIDs que ya existían) antes del primer comando.
- **Estados**: `done`, `partial` (falló la comprobación de un paso), `cancelled`, `interrupted` (murió el proceso), `uncertain` (apareció una distro con el nombre previsto sin dueño, o la ejecución se detuvo durante la instalación sin poder descartarlo), `pending-restart` (la plataforma pide reiniciar Windows; al reanudar solo se vuelve a comprobar), `removal-incomplete`, `removed`, `closed`. Las ejecuciones interrupted, pending-restart, uncertain y removal-incomplete bloquean un nuevo apply hasta cerrarse con `resume`, `close` o `remove`.
- **El invitado** responde una línea fija: `kept`, `applied <id de G2>`, `review` (la ejecución se detiene como partial sin escribir) o `error <código>`. Se niega a correr en una distro distinta de la dada como argumento y repite la respuesta aplicada tras un corte.
- **Cierre**: `close(run)` termina una ejecución sin cerrar sin tocar nada; el usuario resuelve a mano el estado del sistema antes en los casos `uncertain` o `pending-restart`.
- Las comprobaciones de solo lectura nunca corren como root; solo los comandos del invitado. El registro anota pasos, comandos, códigos de salida, el consentimiento y resultados fijos — nunca la salida de los comandos, nombres de usuario ni contraseñas.

## Límites

- La detección nativa en Windows, `prepare_windows`, `preview_windows` y `Executor::apply_windows` existen como API de biblioteca, pero ningún comando ni ventana los expone: `wwm-plan` y `wwm-run` mantienen el camino Linux/WSL. El registro del host anota y reanuda el modo consola, mientras que la elevación real, un `wwm-guest` embebido, el progreso y la prueba en Windows pertenecen a cortes posteriores.
- El ejecutor solo se ha probado con un `wsl.exe` simulado, nunca con uno real, y no se ha compilado para Windows.
- Las comprobaciones nuevas del registro rechazan duplicados, llegadas tardías y sustituciones de GUID previos **vistas en un límite**, pero no son un bloqueo del sistema operativo: los cambios externos de registro concurrentes quedan fuera del control del ejecutor. En particular, un reemplazo con el mismo nombre y GUID nuevo registrado después de una instalación limpia y antes de la lectura posterior puede adoptarse, y un reemplazo con el mismo nombre registrado después de la guarda final de eliminación (incluida su recomprobación posterior al progreso) y antes de `--unregister <nombre>` puede borrarse y darse por eliminado si el GUID anotado falta. Otras comprobaciones también pueden competir entre la última lectura del registro y el comando siguiente (normalmente milisegundos). Hay que evitar cambios externos de registro concurrentes; las discrepancias detectadas fallan cerrado (`registry-unreadable`/`distro-changed`) o dejan `distro-unowned` como `uncertain`, pero no toda carrera externa deja `uncertain`.
- El contenido de `wwm-guest` no forma parte del `planId`: el comando que ejecute el plan debe aportar su propia copia.
- `/etc/wsl.conf` no se conoce hasta que existe la distro. La vista previa muestra el bloque que se escribiría y la condición.
- La imagen no está fijada a una versión. WSL descarga la actual y comprueba su SHA-256 con la lista de Microsoft.
- Un registro dañado bloquea las ejecuciones nuevas. El error indica cuál es; hay que sacar su carpeta de `runs` a mano.
- WSL-03 (copia e importación de prueba) y `.wslconfig` siguen pendientes en G3.
