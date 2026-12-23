# WSL2 and distro (G3)

*[Español](#wsl2-y-distro-g3)*

Shows every step needed to prepare WSL2 and a new distro. **Nothing is executed yet**: there is no executor, and the output says `"executable": false`.

```bash
cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile wsl-base --new-distro wwm-lab
```

It only runs read-only queries (`wsl.exe --version`, `--help`, `--list --verbose`, `--list --online` and the Windows version). `--list --online` downloads Microsoft's list of distros.

## Steps

| Step | What it would do | Recorded by |
|---|---|---|
| `wsl2` | Nothing if WSL is installed. Otherwise `wsl.exe --install --no-distribution`, with administrator rights and perhaps a restart; then detection runs again before planning the rest. | Host journal |
| `distro` | `wsl.exe --install Ubuntu-26.04 --name <new> --no-launch --version 2` | Host journal |
| `linux-user` | Opens the new distro in a visible window: you choose the user and password, which are never recorded. | Host journal, only the result |
| `wsl-conf` | Enables systemd with a managed block in `/etc/wsl.conf`, only if there is no `[boot]` section. | Durable core (G2) |
| `distro-restart` | `wsl.exe --terminate <new>`, only if the previous step wrote the file. | Host journal |

The plan has either steps or problems, never both. These block it: a name already in use, an unreliable distro list, WSL2 not proven to work, a WSL that cannot install named distros, or a release that is not offered.

Left out, with the reason in the output: `.wslconfig` (shared by every distro; applying it stops them all) and the distro backup (a new one has nothing to back up). The profile's tools belong to G4 and are listed as `laterComponents`.

## Decision: two journals

G2 restores files byte by byte. Installing WSL or creating a distro cannot be undone that way, so those steps do not go through it.

| | Durable core (G2) | Host journal (to be built) |
|---|---|---|
| Records | Files inside a distro | Windows steps |
| Runs in | The target distro | A Windows process |
| Location | One state directory per distro | `%LOCALAPPDATA%\WinWslManager\` (proposed) |
| Undo | Restores the original content | Declared for each step, or none |

The host journal lives in Windows because the distro may not exist yet, may be removed, and stops when Windows restarts. It will reuse G2's record format (checksummed, synced to disk) with these rules:

1. **Before**: record the observed state, the exact command and the consent, tied to the `planId`. Only then run it.
2. **After**: a step is done when its check passes, not when the command exits with 0. WSL also exits with 0 when a restart is still needed.
3. **After a crash or restart**: look at the real state first and never repeat a command blindly. A started step without a result is `uncertain`.
4. **Ownership**: a distro belongs to a run only if its Windows identifier (GUID) was recorded. If a crash happens before that, the user decides; it is not adopted or deleted.
5. **Undo**: only the distro recorded by that run can be removed, always after asking, because that deletes everything in it. WSL itself is not uninstalled.
6. **Order**: `wsl-conf` is a single `durable-core` entry in the host journal that points to the G2 run. Undo goes from the last step to the first.

## Limits

- Detection runs inside WSL, so it cannot see a Windows without WSL. That case is planned and tested with simulated data, but needs a Windows build of the engine.
- How the engine reaches the new distro, where G2 must run as root, is still open.
- `/etc/wsl.conf` is unknown until the distro exists. The preview shows the block that would be written and the condition.
- The image is not pinned to a version. WSL downloads the current one and checks its SHA-256 against Microsoft's list.
- WSL-03 (backup and test import) and `.wslconfig` remain pending in G3.

---

# WSL2 y distro (G3)

*[English](#wsl2-and-distro-g3)*

Muestra cada paso necesario para preparar WSL2 y una distro nueva. **Todavía no se ejecuta nada**: no existe un ejecutor y la salida indica `"executable": false`.

```bash
cargo run --offline --manifest-path engine/Cargo.toml --bin wwm-plan -- --profile wsl-base --new-distro wwm-lab
```

Solo hace consultas de lectura (`wsl.exe --version`, `--help`, `--list --verbose`, `--list --online` y la versión de Windows). `--list --online` descarga la lista de distros de Microsoft.

## Pasos

| Paso | Qué haría | Quién lo registra |
|---|---|---|
| `wsl2` | Nada si WSL está instalado. Si no, `wsl.exe --install --no-distribution`, con permisos de administrador y quizá un reinicio; después se vuelve a detectar antes de planificar el resto. | Registro de Windows |
| `distro` | `wsl.exe --install Ubuntu-26.04 --name <nueva> --no-launch --version 2` | Registro de Windows |
| `linux-user` | Abre la distro nueva en una ventana visible: eliges el usuario y la contraseña, que nunca se registran. | Registro de Windows, solo el resultado |
| `wsl-conf` | Activa systemd con un bloque gestionado en `/etc/wsl.conf`, solo si no hay una sección `[boot]`. | Núcleo durable (G2) |
| `distro-restart` | `wsl.exe --terminate <nueva>`, solo si el paso anterior escribió el archivo. | Registro de Windows |

El plan tiene pasos o problemas, nunca ambos. Lo bloquean: un nombre ya en uso, una lista de distros poco fiable, que no conste que WSL2 funciona, un WSL que no puede instalar distros con nombre propio o una versión de Ubuntu que no se ofrece.

Quedan fuera, con el motivo en la salida: `.wslconfig` (lo comparten todas las distros y aplicarlo las detiene) y la copia de la distro (una nueva no tiene nada que copiar). Las herramientas del perfil corresponden a G4 y aparecen en `laterComponents`.

## Decisión: dos registros

G2 restaura archivos byte a byte. Instalar WSL o crear una distro no se puede deshacer así, por lo que esos pasos no pasan por él.

| | Núcleo durable (G2) | Registro de Windows (por construir) |
|---|---|---|
| Registra | Archivos dentro de una distro | Pasos de Windows |
| Se ejecuta en | La distro de destino | Un proceso de Windows |
| Ubicación | Una carpeta de estado por distro | `%LOCALAPPDATA%\WinWslManager\` (propuesta) |
| Deshacer | Restaura el contenido original | Se declara en cada paso, o no existe |

El registro vive en Windows porque la distro puede no existir todavía, puede eliminarse y se detiene al reiniciar Windows. Reutilizará el formato de G2 (con suma de comprobación y sincronizado a disco) con estas reglas:

1. **Antes**: anotar el estado observado, el comando exacto y el consentimiento, ligado al `planId`. Solo entonces se ejecuta.
2. **Después**: un paso está hecho cuando pasa su comprobación, no cuando el comando termina con 0. WSL también termina con 0 cuando falta reiniciar.
3. **Tras un corte o reinicio**: mirar primero el estado real y no repetir nunca un comando a ciegas. Un paso empezado y sin resultado queda como `uncertain`.
4. **Propiedad**: una distro pertenece a una ejecución solo si se anotó su identificador de Windows (GUID). Si hay un corte antes de anotarlo, decide el usuario; no se adopta ni se borra.
5. **Deshacer**: solo se puede eliminar la distro anotada por esa ejecución, siempre tras preguntar, porque se borra todo su contenido. WSL no se desinstala.
6. **Orden**: `wsl-conf` es una sola entrada `durable-core` en el registro de Windows que apunta a la ejecución de G2. Se deshace del último paso al primero.

## Límites

- La detección se ejecuta dentro de WSL, así que no puede ver un Windows sin WSL. Ese caso está planificado y probado con datos simulados, pero necesita una versión del motor para Windows.
- Sigue abierto cómo llega el motor a la distro nueva, donde G2 debe ejecutarse como root.
- `/etc/wsl.conf` no se conoce hasta que existe la distro. La vista previa muestra el bloque que se escribiría y la condición.
- La imagen no está fijada a una versión. WSL descarga la actual y comprueba su SHA-256 con la lista de Microsoft.
- WSL-03 (copia e importación de prueba) y `.wslconfig` siguen pendientes en G3.
