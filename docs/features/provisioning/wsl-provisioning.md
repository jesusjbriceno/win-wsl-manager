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
4. **Ownership**: a distro belongs to a run only when `--install` exited with 0 and the name now belongs to a GUID that did not exist before; that GUID is recorded before any check, and compared again before every command or check that uses the distro. If a distro with the planned name appeared in any other case, the run is `uncertain`: nothing is adopted, changed or removed, and only `close` settles it.
5. **Removal**: `removal(run)` describes exactly what would be deleted (the owned distro, still under the same name, never one that existed before, never the distro the engine runs in), and `remove(run, consent)` needs that consent. A failed removal is `removal-incomplete` and can be retried.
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

- Detection runs inside WSL, so it cannot see a Windows without WSL. That case is planned and tested with simulated data (including the `pending-restart` mechanics, driven by a crafted journal in the unit tests); a Windows build of the engine is needed for the real path.
- The executor has only been tested against a simulated `wsl.exe`, never a real one, and has not been compiled for Windows.
- If another program changes the distros between the ownership check and the next command (normally milliseconds), the executor cannot notice.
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
4. **Propiedad**: una distro pertenece a una ejecución solo cuando `--install` terminó con 0 y el nombre pertenece a un GUID que no existía antes; ese GUID se anota antes de cualquier comprobación y se vuelve a comparar antes de cada comando o consulta que use la distro. Si en cualquier otro caso apareció una distro con el nombre previsto, la ejecución queda `uncertain`: no se adopta, no se cambia y no se elimina, y solo `close` la cierra.
5. **Eliminación**: `removal(run)` describe exactamente qué se borraría (la distro propia, aún con el mismo nombre, nunca una que existía antes, nunca la distro donde corre el motor), y `remove(run, consent)` necesita ese consentimiento. Una eliminación fallida queda `removal-incomplete` y se puede reintentar.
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

- La detección se ejecuta dentro de WSL, así que no puede ver un Windows sin WSL. Ese caso está planificado y probado con datos simulados (incluida la mecánica de `pending-restart`, probada con un registro construido a mano); hace falta una versión del motor para Windows para el camino real.
- El ejecutor solo se ha probado con un `wsl.exe` simulado, nunca con uno real, y no se ha compilado para Windows.
- Si otro programa cambia las distros entre la comprobación de propiedad y el comando siguiente (normalmente milisegundos), el ejecutor no puede detectarlo.
- El contenido de `wwm-guest` no forma parte del `planId`: el comando que ejecute el plan debe aportar su propia copia.
- `/etc/wsl.conf` no se conoce hasta que existe la distro. La vista previa muestra el bloque que se escribiría y la condición.
- La imagen no está fijada a una versión. WSL descarga la actual y comprueba su SHA-256 con la lista de Microsoft.
- Un registro dañado bloquea las ejecuciones nuevas. El error indica cuál es; hay que sacar su carpeta de `runs` a mano.
- WSL-03 (copia e importación de prueba) y `.wslconfig` siguen pendientes en G3.
