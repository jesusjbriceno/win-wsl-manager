# Backup of every distro (G3, T9)

*[Español](#copia-de-todas-las-distros-g3-t9)*

Engine part in `engine/src/backup.rs`: it previews and runs the backup of **every registered distro** (engine part B1-B8). The window part (V1-V8) is in the application: the page offers a drive, shows the preview and the consent tick, and follows the run. **One real backup has been made on Windows with one distro: it finished, and an independent full read of the copy matched its manifest. Restoring it, cancelling a real run and the end-of-run notification have not been proven yet.**

## What it does

`plan(host, destination)` changes nothing and reports: every registered distro (GUID and name, from the registry), an estimate of the space each copy needs, the free space, the new folder, the exact export commands, and a `backupId` that covers the distros, the folder and the commands — not the sizes. The estimate is the size of the distro's virtual disk, read from its `Lxss` registry key (`BasePath` and `VhdFileName`) with one constant read-only PowerShell script. It is not a maximum: a tar can expand sparse files, so a copy may still run out of space; it then fails and is reported.

`run(host, plan, backupId, cancel, observe)` looks again at the distros (any difference is `authorization-stale`), measures the disks and the free space again (`not-enough-space`; cancelling here creates nothing), creates a folder that **must not exist**, because WSL overwrites files, and then, for each distro:

1. checks that its name still belongs to the same GUID;
2. exports it to `<name>.tar.partial` — with no time limit, but cancelling kills the export process;
3. checks the copy streamed, never whole in memory: valid header checksums from the first header to the two zero end blocks, octal or base-256 size fields, pax and GNU long-name entries, and `etc/` entries inside; its size and SHA-256 are recorded;
4. renames it to `<name>.tar` only when the checks pass.

A failure or cancellation stops, keeps the finished copies, removes only the partial file the run created and reports which distros have no copy, what WSL said, and any partial file it could not remove. A folder the run wrote nothing into is not left behind. The manifest — a checksummed journal file, written last — makes the backup complete: without it, the backup is not complete. `verified(folder, guid)` is true only when the manifest is valid and the copy still matches its recorded size and SHA-256; removing a distro (T6) will require it unless the user explicitly chooses no backup.

## What the check proves and what it does not

The check proves that the copy is a tar that can be read from start to end with valid checksums and that it contains `etc/` entries. **It does not prove that the copy can be imported back into WSL** — that needs a real trial. The manifest and `verified` say the copy is still the one that was recorded, nothing more.

## Extra permissions (ACLs)

Some folders carry extra permissions, called ACLs: permissions added on top of the normal ones, like the ones Linux sets under `/var/log/journal`. **The export that Windows makes does not keep them**: file contents, owners and normal permissions are kept. Also not kept, or not provable from the copy: sockets, file flags, project ids, and other mounted filesystems. The preview always states this in plain words.

While planning, every distro that is **already running** is searched for ACLs with one constant read-only script, as root, on its own disk only (`find / -xdev`, `ls -ldnb`, the `+` mark), with a time limit of 60 seconds per distro and 120 seconds altogether. A stopped distro is **not started** for this: right before each search WSL is asked again which distros are running (`--list --running --quiet`, names only, because the state word can be translated), and the result of a stopped one is "not checked". Only a distro that stops in the instant between that question and its search could be started again. Per distro the result is: none; a number under `/var/log/journal` (Linux normally sets those again); a number elsewhere; or not checked (stopped, time limit, no usable `ls`, any error). An unknown is never shown as "none". Only numbers travel to the page, never paths. The search never blocks or fails the backup and is **not part of the `backupId`**; a run recomputes the plan from what it already has and never searches again.

Only GNU's own `ls` is trusted to show the mark, in this order: `gnuls` when it is in `PATH` and its `--version` says GNU coreutils, then `ls` when its `--version` says GNU coreutils; otherwise the result is "not checked". The uutils build of coreutils marks any file that has any extended attribute — not only ACLs — so it is not trusted; a distro that ships it needs a GNU `ls` as `gnuls` in `PATH`. Files that vanish during the search are skipped. Any other error, or a search that listed nothing, means "not checked", unless an ACL outside the logs was already seen: that warning is still given. A file name with a newline or a `+` cannot change the count.

The page shows, per distro and before the consent tick: a warning when there are ACLs outside the system logs, mild notes for the ones in the logs and the not-checked ones, and nothing for a distro with none. The tick stays the only consent.

## The window (V1-V8)

The application offers "Back up all environments" when there is at least one distro. The user chooses among the fixed drives with their free space; drives away from the ones holding the distros come first, each group ordered by free space, and the first one is recommended and selected. There is no free-text path. The folder is `<drive>:\WinWslManager-backup-<local date and time>`, always new. When the drive of any distro could not be read, the drives are still offered and one is still selected, but none is presented as a recommendation and the page says so in plain words; what was read is used meanwhile, and the reading is tried again at most every half minute, not on every poll.

The preview shows the distros with the estimated size of each copy, the free space, the new folder, and four warnings: every distro will be stopped and unsaved work is lost; each copy is checked but not test-imported; anyone who can read that folder can read every file in the copies, keys included; and the export does not keep the extra permissions (ACLs) some folders carry, while contents, owners and normal permissions are kept. Under the distros and before the tick, each one with ACLs gets its own note: a warning when they are outside the system logs, a mild note for the ones in the logs, and a mild note when they could not be checked. Starting needs a tick on "I have saved my work" and sends the shown `backupId`. The plan stays in the program: the page only sends a drive letter and that id, never paths or names.

The run lives on its own thread, one at a time; the page polls the state (current distro, exporting or checking, bytes written so far, finished copies) once a second, and a reload returns to the same progress. The bytes come from the size of the partial file: the page shows them next to the estimated total, and between two copies it shows no bytes at all instead of a "0 B". Windows does not sleep meanwhile, the run can be cancelled, and the window refuses to close during a run — the page asks to cancel first. Signing out or shutting Windows down does interrupt it, and leaves a backup without a manifest, which is never taken as complete. A panic in the run thread ends as a failed result, never as a stuck "running". A cancel asked while the preview is still being computed discards it when it arrives.

The result names the copied and missing distros, the folder, any partial file that could not be removed, and what WSL said. Every error code has a plain sentence in Spanish and English. Requests that change something are `POST`, with a per-process token and never from another origin; `GET` stays read-only, so a page bug cannot start anything. Every name and message travels through the page as escaped JSON text and is inserted with `textContent`, never as HTML.

The end of the run (V9): the state carries the whole seconds since the run started, from the program's injected clock, and the result keeps the final value; the page shows it as "12 min 05 s" during the run and in the result, in Spanish and English, as plain text outside the live regions, so a screen reader does not repeat it every second. When the run ends in any way — done, failed, cancelled, refused by the engine at start, or a panic — the logic calls the window's notification exactly once, after the state shows the result and never while holding the state lock; a panic in the callback never changes the result. If the window is not in front, Windows then shows one notification with the plain result in the page's language — the page tells `"es"` or `"en"` once, with the start request; changing it later in the page may be ignored — and the taskbar button flashes. In front, the page itself already shows the result. The tray icon is removed when the window gets the focus or closes, and there is never a second one. Previews and refusals notify nothing, and the notification carries no distro names, paths or WSL messages. A notification that fails never changes the result.

The whole page conversation is checked from the repository with one command (`python3 tests/page/check.py`, inside `app/`): it serves the real page files with the real content policy and a fake API, and drives headless Chromium — found through the `WWM_BROWSER` variable or the Playwright cache — through all of it, in Spanish and English; it exits 0 only when every check passed, and 3 with a clear message when no browser is available. Only the window glue itself (`Shell_NotifyIconW`, `FlashWindowEx`, the tray icon, the flash) still needs a real Windows trial.

## Refusals

- **Inside WSL**: exporting stops every distro, so a backup cannot run from inside one (`inside-wsl`). A program whose own file is inside a distro (`\\wsl.localhost\...`) is refused before anything else (`program-inside-wsl`): the export would stop the distro that holds the running program (V6).
- **Existing folder**: WSL would overwrite the copies (`destination-exists`). A folder whose parent does not exist is refused before the preview (`parent-missing`).
- **A folder inside a distro, or a relative folder**: also through a link or a mapped drive: removing the distro would delete the copies (`destination-inside-wsl`); only absolute folders are accepted (`invalid-path`).
- **Unreadable registry or no distros**: an error, never an empty backup (`registry-unreadable`, `no-distros`).
- **Unusable names**: distro names that Windows cannot use as a file name (reserved device names, trailing dots or spaces, separators, control characters) or that collide ignoring case are refused, not encoded (`bad-name`, `name-collision`).
- **Unknown sizes**: a disk size or free space that cannot be read is an error, never zero (`disk-size-unknown`, `space-unknown`).
- **Not enough space**: blocked at planning and checked again at the run (`not-enough-space`).
- **A changed set of distros or a wrong id**: `authorization-stale`; a distro that changes owner midway stops before its export (`distro-changed`).

## Limits

- Exports have no time limit; cancelling is the way to stop one.
- The disk size is an estimate: a copy that runs out of space fails and is reported, leaving the finished copies intact.
- Only one real backup has been made, on one computer with one distro. Everything else (failures, cancelling, several distros, the refusal to close, the notification) is tested against a simulated host and fake exports.
- Names are refused, not encoded, so a distro with an unusable name cannot be backed up until it is renamed.

# Copia de todas las distros (G3, T9)

*[English](#backup-of-every-distro-g3-t9)*

Parte de motor en `engine/src/backup.rs`: muestra y ejecuta la copia de seguridad de **todas las distros registradas** (parte de motor B1-B8). La parte de ventana (V1-V8) está en la aplicación: la página ofrece una unidad, muestra la vista previa y la casilla de consentimiento, y sigue la ejecución. **Se ha hecho una copia real en Windows con una distro: terminó, y una lectura completa independiente coincidió con su manifiesto. Todavía no se ha probado a restaurarla, a cancelar una copia real ni la notificación final.**

## Qué hace

`plan(host, destination)` no cambia nada e informa: todas las distros registradas (GUID y nombre, del registro), una estimación del espacio que necesita cada copia, el espacio libre, la carpeta nueva, los comandos exactos de exportación y un `backupId` que cubre las distros, la carpeta y los comandos — no los tamaños. La estimación es el tamaño del disco virtual de la distro, leído de su clave `Lxss` del registro (`BasePath` y `VhdFileName`) con un guion de PowerShell constante y de solo lectura. No es un máximo: un tar puede expandir archivos dispersos, así que una copia aún puede quedarse sin espacio; entonces falla y se informa.

`run(host, plan, backupId, cancel, observe)` vuelve a mirar las distros (cualquier diferencia es `authorization-stale`), mide otra vez los discos y el espacio libre (`not-enough-space`; si se cancela aquí no se crea nada), crea una carpeta que **no debe existir**, porque WSL sobrescribe los archivos, y luego, para cada distro:

1. comprueba que su nombre sigue perteneciendo al mismo GUID;
2. la exporta a `<name>.tar.partial` — sin límite de tiempo, pero cancelar mata el proceso de exportación;
3. comprueba la copia en streaming, nunca entera en memoria: sumas de comprobación válidas de la primera cabecera a los dos bloques cero del final, campos de tamaño en octal o base 256, entradas pax y de nombre largo GNU, y entradas `etc/` dentro; anota su tamaño y su SHA-256;
4. la renombra a `<name>.tar` solo cuando pasan las comprobaciones.

Un fallo o una cancelación detiene, conserva las copias terminadas, elimina solo el archivo parcial que creó esta ejecución e informa de qué distros no tienen copia, qué dijo WSL y si quedó algún archivo parcial que no pudo borrar. Una carpeta en la que la ejecución no escribió nada no se deja atrás. El manifiesto — un archivo de registros con suma de comprobación, escrito al final — completa la copia de seguridad: sin él, no está completa. `verified(folder, guid)` es verdadero solo cuando el manifiesto es válido y la copia sigue coincidiendo con el tamaño y el SHA-256 anotados; eliminar una distro (T6) lo exigirá, salvo que el usuario elija expresamente no hacer copia.

## Qué prueba la comprobación y qué no

La comprobación prueba que la copia es un tar legible de principio a fin con sumas de comprobación válidas y que contiene entradas `etc/`. **No prueba que la copia se pueda importar de vuelta en WSL** — eso necesita una prueba real. El manifiesto y `verified` dicen que la copia sigue siendo la que se anotó, nada más.

## Permisos extra (ACL)

Algunas carpetas llevan permisos extra, llamados ACL: permisos añadidos además de los normales, como los que Linux pone en `/var/log/journal`. **La exportación que hace Windows no los guarda**: los archivos, sus dueños y los permisos normales sí se conservan. Tampoco se conservan, o no se puede probar desde la copia: los sockets, los indicadores de archivo, los identificadores de proyecto y los otros sistemas de archivos montados. La vista previa lo dice siempre en palabras llanas.

Al planificar, se buscan ACL en cada distro que **ya está en marcha** con un guion constante y de solo lectura, como root, solo en su propio disco (`find / -xdev`, `ls -ldnb`, la marca `+`), con un límite de 60 segundos por distro y 120 segundos en total. Una distro detenida **no se arranca** para esto: justo antes de cada búsqueda se vuelve a preguntar a WSL qué distros están en marcha (`--list --running --quiet`, solo nombres, porque la palabra del estado puede estar traducida), y el resultado de una detenida es «no comprobado». Solo podría volver a arrancarse una distro que se detenga en el instante entre esa pregunta y su búsqueda. Por distro el resultado es: ninguno; un número bajo `/var/log/journal` (Linux normalmente los vuelve a crear); un número en otro sitio; o no comprobado (detenida, sin tiempo, sin un `ls` utilizable, cualquier error). Un desconocido nunca se muestra como «ninguno». Solo números llegan a la página, nunca rutas. La búsqueda nunca bloquea ni hace fallar la copia y **no forma parte del `backupId`**; una ejecución recalcula el plan con lo que ya tiene y no vuelve a buscar.

Solo el `ls` propio de GNU merece confianza para mostrar la marca, en este orden: `gnuls` si está en `PATH` y su `--version` dice GNU coreutils, y luego `ls` si su `--version` dice GNU coreutils; si no, el resultado es «no comprobado». La versión uutils de coreutils marca cualquier archivo que tenga cualquier atributo extendido — no solo ACL — así que no es de confianza; una distro que la traiga necesita un `ls` de GNU como `gnuls` en `PATH`. Los archivos que desaparecen durante la búsqueda se saltan. Cualquier otro error, o una búsqueda que no listó nada, significa «no comprobado», salvo que ya se haya visto una ACL fuera de los registros: ese aviso se da igualmente. Un nombre de archivo con un salto de línea o un `+` no puede cambiar el recuento.

La página muestra, por distro y antes de la casilla: un aviso cuando hay ACL fuera de los registros del sistema, notas suaves para los de los registros y los no comprobados, y nada para una distro sin ACL. La casilla sigue siendo el único consentimiento.

## La ventana (V1-V8)

La aplicación ofrece "Respaldar todos los entornos" cuando hay al menos una distro. El usuario elige entre las unidades fijas con su espacio libre; las unidades alejadas de las que guardan las distros van primero, cada grupo ordenado por espacio libre, y la primera es la recomendada y la seleccionada. No hay rutas de texto libre. La carpeta es `<unidad>:\WinWslManager-backup-<fecha y hora locales>`, siempre nueva. Cuando no se pudo leer la unidad de alguna distro, las unidades se ofrecen igual y una sigue seleccionada, pero no se presenta ninguna como recomendada y la página lo dice en palabras llanas; lo que se pudo leer se usa mientras tanto, y la lectura se vuelve a intentar como máximo cada medio minuto, no en cada consulta.

La vista previa muestra las distros con el tamaño estimado de cada copia, el espacio libre, la carpeta nueva y cuatro avisos: todas las distros se detendrán y el trabajo sin guardar se perderá; cada copia se comprueba pero no se importa de prueba; quien pueda leer esa carpeta podrá leer todos los archivos de las copias, claves incluidas; y la exportación no guarda los permisos extra (ACL) que algunas carpetas llevan, mientras que los archivos, sus dueños y los permisos normales sí se conservan. Debajo de las distros y antes de la casilla, cada una con ACL lleva su propia nota: un aviso cuando están fuera de los registros del sistema, una nota suave para los de los registros, y una nota suave cuando no se pudieron comprobar. Empezar exige marcar "He guardado mi trabajo" y envía el `backupId` mostrado. El plan se queda en el programa: la página solo envía una letra de unidad y ese id, nunca rutas ni nombres.

La ejecución vive en su propio hilo, de una en una; la página consulta el estado (distro actual, exportando o comprobando, bytes escritos hasta ahora, copias terminadas) una vez por segundo, y una recarga vuelve al mismo avance. Los bytes vienen del tamaño del archivo parcial: la página los muestra junto al total estimado, y entre dos copias no muestra ningún byte en lugar de un "0 B". Windows no se duerme mientras tanto, la ejecución se puede cancelar, y la ventana se niega a cerrarse durante una ejecución — la página pide cancelar primero. Cerrar la sesión o apagar Windows sí la interrumpe, y deja una copia sin manifiesto, que nunca se da por completa. Un pánico en el hilo de ejecución acaba como resultado fallido, nunca como un "en marcha" atascado. Una cancelación pedida mientras la vista previa aún se calcula la descarta cuando llega.

El resultado nombra las distros copiadas y las que quedaron sin copia, la carpeta, cualquier archivo parcial que no se pudo borrar y qué dijo WSL. Cada código de error tiene una frase llana en español y en inglés. Las peticiones que cambian algo son `POST`, con una clave por proceso y nunca desde otro origen; `GET` sigue siendo de solo lectura, así que un fallo de la página no puede empezar nada. Cada nombre y mensaje llega a la página como texto JSON escapado y se inserta con `textContent`, nunca como HTML.

El final de la ejecución (V9): el estado lleva los segundos completos desde que empezó, del reloj inyectado del programa, y el resultado conserva el valor final; la página lo muestra como "12 min 05 s" durante la ejecución y en el resultado, en español y en inglés, como texto llano fuera de las regiones activas, así que un lector de pantalla no lo repite cada segundo. Cuando la ejecución termina de cualquier manera — bien, mal, cancelada, rechazada por el motor al empezar, o un pánico — la lógica llama a la notificación de la ventana exactamente una vez, después de que el estado muestra el resultado y nunca mientras guarda su cerrojo; un pánico en la llamada nunca cambia el resultado. Si la ventana no está delante, Windows muestra entonces una notificación con el resultado llano en el idioma de la página — la página dice `"es"` o `"en"` una vez, con la petición de empezar; cambiarlo después en la página puede ignorarse — y el botón de la barra de tareas parpadea. Si está delante, la propia página ya muestra el resultado. El icono de la bandeja se quita cuando la ventana recibe el foco o se cierra, y nunca hay un segundo. Las vistas previas y los rechazos no notifican nada, y la notificación no lleva nombres de distros, rutas ni mensajes de WSL. Una notificación que falla nunca cambia el resultado.

Toda la conversación de la página se comprueba desde el repositorio con un comando (`python3 tests/page/check.py`, dentro de `app/`): sirve los archivos reales de la página con la política de contenido real y una API falsa, y recorre Chromium sin cabeza — encontrado por la variable `WWM_BROWSER` o la caché de Playwright — todo ello, en español y en inglés; sale con 0 solo cuando todas las comprobaciones pasan, y con 3 y un mensaje claro cuando no hay navegador. Solo el pegamento de la propia ventana (`Shell_NotifyIconW`, `FlashWindowEx`, el icono de la bandeja, el parpadeo) necesita aún una prueba real en Windows.

## Rechazos

- **Dentro de WSL**: exportar detiene todas las distros, así que una copia no puede ejecutarse desde dentro de una (`inside-wsl`). Un programa cuyo propio archivo está dentro de una distro (`\\wsl.localhost\...`) se rechaza antes que nada (`program-inside-wsl`): la exportación detendría la distro que guarda el programa en ejecución (V6).
- **Carpeta existente**: WSL sobrescribiría las copias (`destination-exists`). Una carpeta cuya carpeta superior no existe se rechaza antes de la vista previa (`parent-missing`).
- **Una carpeta dentro de una distro, o una carpeta relativa**: también a través de un enlace o una unidad de red: eliminar la distro borraría las copias (`destination-inside-wsl`); solo se aceptan rutas absolutas (`invalid-path`).
- **Registro ilegible o sin distros**: es un error, nunca una copia vacía (`registry-unreadable`, `no-distros`).
- **Nombres inutilizables**: los nombres de distro que Windows no puede usar como nombre de archivo (nombres de dispositivo reservados, puntos o espacios finales, separadores, caracteres de control) o que colisionan ignorando mayúsculas se rechazan, no se codifican (`bad-name`, `name-collision`).
- **Tamaños desconocidos**: un tamaño de disco o un espacio libre que no se puede leer es un error, nunca cero (`disk-size-unknown`, `space-unknown`).
- **Espacio insuficiente**: se bloquea al planificar y se vuelve a comprobar en la ejecución (`not-enough-space`).
- **Un conjunto de distros cambiado o un id equivocado**: `authorization-stale`; una distro que cambia de dueño a mitad detiene la ejecución antes de exportarla (`distro-changed`).

## Límites

- Las exportaciones no tienen límite de tiempo; cancelar es la forma de detenerlas.
- El tamaño del disco es una estimación: una copia que se quede sin espacio falla y se informa, dejando intactas las copias terminadas.
- Solo se ha hecho una copia real, en un equipo con una distro. Todo lo demás (fallos, cancelación, varias distros, la negativa a cerrarse, la notificación) se prueba contra un host simulado y exportaciones falsas.
- Los nombres se rechazan, no se codifican, así que una distro con un nombre inutilizable no se puede copiar hasta que se renombre.
