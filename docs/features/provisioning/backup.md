# Backup of every distro (G3, T9)

*[Español](#copia-de-todas-las-distros-g3-t9)*

Library part only, in `engine/src/backup.rs`: it previews and runs the backup of **every registered distro** (engine part B1-B8). There is no command and no window yet — offering it when removing a distro (S13) comes later, and running it needs the Windows engine (T8). **It has only been tested against a simulated host, never a real `wsl.exe`.**

## What it does

`plan(host, destination)` changes nothing and reports: every registered distro (GUID and name, from the registry), an estimate of the space each copy needs, the free space, the new folder, the exact export commands, and a `backupId` that covers the distros, the folder and the commands — not the sizes. The estimate is the size of the distro's virtual disk, read from its `Lxss` registry key (`BasePath` and `VhdFileName`) with one constant read-only PowerShell script. It is not a maximum: a tar can expand sparse files, so a copy may still run out of space; it then fails and is reported.

`run(host, plan, backupId, cancel, observe)` looks again at the distros (any difference is `authorization-stale`), measures the disks and the free space again (`not-enough-space`), creates a folder that **must not exist**, because WSL overwrites files, and then, for each distro:

1. checks that its name still belongs to the same GUID;
2. exports it to `<name>.tar.partial` — with no time limit, but cancelling kills the export process;
3. checks the copy streamed, never whole in memory: valid header checksums from the first header to the two zero end blocks, octal or base-256 size fields, pax and GNU long-name entries, and `etc/` entries inside; its size and SHA-256 are recorded;
4. renames it to `<name>.tar` only when the checks pass.

A failure or cancellation stops, keeps the finished copies, removes only the partial file the run created and reports which distros have no copy, what WSL said, and any partial file it could not remove. The manifest — a checksummed journal file, written last — makes the backup complete: without it, the backup is not complete. `verified(folder, guid)` is true only when the manifest is valid and the copy still matches its recorded size and SHA-256; removing a distro (T6) will require it unless the user explicitly chooses no backup.

## What the check proves and what it does not

The check proves that the copy is a tar that can be read from start to end with valid checksums and that it contains `etc/` entries. **It does not prove that the copy can be imported back into WSL** — that needs a real trial. The manifest and `verified` say the copy is still the one that was recorded, nothing more.

## Refusals

- **Inside WSL**: exporting stops every distro, so a backup cannot run from inside one (`inside-wsl`).
- **Existing folder**: WSL would overwrite the copies (`destination-exists`).
- **A folder inside a distro, or a relative folder**: also through a link or a mapped drive: removing the distro would delete the copies (`destination-inside-wsl`); only absolute folders are accepted (`invalid-path`).
- **Unreadable registry or no distros**: an error, never an empty backup (`registry-unreadable`, `no-distros`).
- **Unusable names**: distro names that Windows cannot use as a file name (reserved device names, trailing dots or spaces, separators, control characters) or that collide ignoring case are refused, not encoded (`bad-name`, `name-collision`).
- **Unknown sizes**: a disk size or free space that cannot be read is an error, never zero (`disk-size-unknown`, `space-unknown`).
- **Not enough space**: blocked at planning and checked again at the run (`not-enough-space`).
- **A changed set of distros or a wrong id**: `authorization-stale`; a distro that changes owner midway stops before its export (`distro-changed`).

## Limits

- Exports have no time limit; cancelling is the way to stop one.
- The disk size is an estimate: a copy that runs out of space fails and is reported, leaving the finished copies intact.
- The backup needs the Windows engine (T8): nothing here runs from inside WSL.
- Names are refused, not encoded, so a distro with an unusable name cannot be backed up until it is renamed.
- Everything has only been tested against a simulated host and fake exports.

---

# Copia de todas las distros (G3, T9)

*[English](#backup-of-every-distro-g3-t9)*

Parte de biblioteca, en `engine/src/backup.rs`: muestra y ejecuta la copia de seguridad de **todas las distros registradas** (parte de motor B1-B8). Todavía no hay comando ni ventana — ofrecerla al eliminar una distro (S13) vendrá después, y ejecutarla necesita el motor para Windows (T8). **Solo se ha probado con un host simulado, nunca con un `wsl.exe` real.**

## Qué hace

`plan(host, destination)` no cambia nada e informa: todas las distros registradas (GUID y nombre, del registro), una estimación del espacio que necesita cada copia, el espacio libre, la carpeta nueva, los comandos exactos de exportación y un `backupId` que cubre las distros, la carpeta y los comandos — no los tamaños. La estimación es el tamaño del disco virtual de la distro, leído de su clave `Lxss` del registro (`BasePath` y `VhdFileName`) con un guion de PowerShell constante y de solo lectura. No es un máximo: un tar puede expandir archivos dispersos, así que una copia aún puede quedarse sin espacio; entonces falla y se informa.

`run(host, plan, backupId, cancel, observe)` vuelve a mirar las distros (cualquier diferencia es `authorization-stale`), mide otra vez los discos y el espacio libre (`not-enough-space`), crea una carpeta que **no debe existir**, porque WSL sobrescribe los archivos, y luego, para cada distro:

1. comprueba que su nombre sigue perteneciendo al mismo GUID;
2. la exporta a `<name>.tar.partial` — sin límite de tiempo, pero cancelar mata el proceso de exportación;
3. comprueba la copia en streaming, nunca entera en memoria: sumas de comprobación válidas de la primera cabecera a los dos bloques cero del final, campos de tamaño en octal o base 256, entradas pax y de nombre largo GNU, y entradas `etc/` dentro; anota su tamaño y su SHA-256;
4. la renombra a `<name>.tar` solo cuando pasan las comprobaciones.

Un fallo o una cancelación detiene, conserva las copias terminadas, elimina solo el archivo parcial que creó esta ejecución e informa de qué distros no tienen copia, qué dijo WSL y si quedó algún archivo parcial que no pudo borrar. El manifiesto — un archivo de registros con suma de comprobación, escrito al final — completa la copia de seguridad: sin él, no está completa. `verified(folder, guid)` es verdadero solo cuando el manifiesto es válido y la copia sigue coincidiendo con el tamaño y el SHA-256 anotados; eliminar una distro (T6) lo exigirá, salvo que el usuario elija expresamente no hacer copia.

## Qué prueba la comprobación y qué no

La comprobación prueba que la copia es un tar legible de principio a fin con sumas de comprobación válidas y que contiene entradas `etc/`. **No prueba que la copia se pueda importar de vuelta en WSL** — eso necesita una prueba real. El manifiesto y `verified` dicen que la copia sigue siendo la que se anotó, nada más.

## Rechazos

- **Dentro de WSL**: exportar detiene todas las distros, así que una copia no puede ejecutarse desde dentro de una (`inside-wsl`).
- **Carpeta existente**: WSL sobrescribiría las copias (`destination-exists`).
- **Una carpeta dentro de una distro, o una carpeta relativa**: también a través de un enlace o una unidad de red: eliminar la distro borraría las copias (`destination-inside-wsl`); solo se aceptan rutas absolutas (`invalid-path`).
- **Registro ilegible o sin distros**: es un error, nunca una copia vacía (`registry-unreadable`, `no-distros`).
- **Nombres inutilizables**: los nombres de distro que Windows no puede usar como nombre de archivo (nombres de dispositivo reservados, puntos o espacios finales, separadores, caracteres de control) o que colisionan ignorando mayúsculas se rechazan, no se codifican (`bad-name`, `name-collision`).
- **Tamaños desconocidos**: un tamaño de disco o un espacio libre que no se puede leer es un error, nunca cero (`disk-size-unknown`, `space-unknown`).
- **Espacio insuficiente**: se bloquea al planificar y se vuelve a comprobar en la ejecución (`not-enough-space`).
- **Un conjunto de distros cambiado o un id equivocado**: `authorization-stale`; una distro que cambia de dueño a mitad detiene la ejecución antes de exportarla (`distro-changed`).

## Límites

- Las exportaciones no tienen límite de tiempo; cancelar es la forma de detenerlas.
- El tamaño del disco es una estimación: una copia que se quede sin espacio falla y se informa, dejando intactas las copias terminadas.
- La copia necesita el motor para Windows (T8): nada de esto se ejecuta desde dentro de WSL.
- Los nombres se rechazan, no se codifican, así que una distro con un nombre inutilizable no se puede copiar hasta que se renombre.
- Todo se ha probado solo con un host simulado y exportaciones falsas.
