# Durable core (G2)

*[Español](#núcleo-durable-g2)*

Changes managed files so that any change can be cancelled, resumed after a crash or undone. It is a library in `engine/` (`apply.rs`, `store.rs`): inside a new distro, `wwm-guest` uses it to change `/etc/wsl.conf` ([G3](wsl-provisioning.md)).

## Flow

1. `Workspace::open(root, state)`: `root` bounds every write; `state` holds private backups and the journal.
2. `preview(steps)`: computes the result and content for a diff. Writes nothing under `root`.
3. `authorize(replacing)`: consent for that exact preview. Replacing a whole existing file must be named.
4. `apply(...)`: lock, re-check the preview, back up, journal, then write and verify each step.
5. `resume(run)` or `rollback(run)`: finish or undo a recorded execution. `runs()` lists them.

Authorization comes before backup, as in Volume II §15.5.

## Guarantees

| Topic | Behavior |
|---|---|
| Backup | Content and permissions are stored, with a SHA-256 hash, before the first write. Directories are `0700` and files `0600`. |
| Journal | Each record has a checksum and is synced to disk. An unfinished last line is ignored; any other damage stops the operation. |
| Cancellation | Takes effect between steps. |
| Crash | The execution is `interrupted`. Nothing else can be applied until it is resumed or rolled back. |
| Second run | If everything already matches, nothing is written and no execution is recorded. |
| External edits | Checked before every write and kept: `external-change` is reported, with the path of the original copy if there was one. |
| Managed blocks | Only the marked block changes. A block edited by hand gives `block-edited`; damaged markers give `block-malformed`. |
| Permissions | A whole file gets exactly the requested permissions; the preview shows them before and after. A block keeps the file's. |
| Rollback | Undoes only what that execution wrote, newest step first. Conflicts give `rollback-incomplete`; a retry covers only what is left. |
| Several executions | A file changed by a newer execution gives `superseded`: roll back the newer one first. An execution can only be used with its own root (`wrong-root`). |
| Lock | One per state directory. A second operation fails with `locked`; it does not wait or kill anything. |
| Paths | Absolute paths, `..`, symbolic links, hard-linked, read-only or other users' files are refused. |

Final states: `done`, `partial`, `cancelled`, `rolled-back` and `rollback-incomplete`.

## Limits

- An edit landing between the last check and the replacement or removal of an existing file (normally microseconds) can be lost. Creating a new file does not have this gap.
- After a crash right after a write, a file you restored by hand to its original content looks unwritten, so resuming writes it again.
- A directory that still contains something when its execution is rolled back is kept, and stays even if it becomes empty later.
- An interrupted execution whose root no longer exists blocks its state directory.
- After a crash, or a failure to write the journal, right after creating a directory, that directory may stay, empty, after rollback.
- If the state directory is created inside one that is writable but not readable, the first use fails and later ones cannot make sure its entry reached the disk.
- Rollback only touches the very files and directories the execution created (inode and creation time). If they, or the directory of a file, were moved, deleted, recreated or copied, for example by exporting and importing the distro, it keeps what is there and normally reports `external-change`; that execution, and older ones on the same file, may then never finish rolling back.
- The root must be on a filesystem with creation times, such as WSL's own disk; `/mnt/c` gives `unsupported-filesystem`.
- Every parent directory must be readable; otherwise the step fails without writing.
- Blocks use LF line endings, also in files that use CRLF.
- ACLs, extended attributes, group and timestamps are not preserved.
- It only runs on Linux, that is, inside WSL. Elsewhere `Workspace::open` fails with `unsupported-platform` and creates nothing.
- Backups may contain private data and are never deleted automatically.
- The lock covers one state directory, so callers must use one per distro. Its final location is still open (D7).
- Only files are covered. Packages, services and restarts belong to later gates.

---

# Núcleo durable (G2)

*[English](#durable-core-g2)*

Modifica archivos gestionados de forma que cualquier cambio se pueda cancelar, reanudar tras un corte o deshacer. Es una biblioteca dentro de `engine/` (`apply.rs`, `store.rs`): dentro de una distro nueva, la usa `wwm-guest` para cambiar `/etc/wsl.conf` ([G3](wsl-provisioning.md#wsl2-y-distro-g3)).

## Flujo

1. `Workspace::open(root, state)`: `root` limita todas las escrituras; `state` guarda las copias privadas y el registro.
2. `preview(steps)`: calcula el resultado y el contenido para mostrar las diferencias. No escribe nada en `root`.
3. `authorize(replacing)`: consentimiento para esa vista previa exacta. Reemplazar un archivo entero existente exige nombrarlo.
4. `apply(...)`: bloquea, vuelve a comprobar la vista previa, copia, registra y después escribe y verifica cada paso.
5. `resume(run)` o `rollback(run)`: termina o deshace una ejecución registrada. `runs()` las lista.

La autorización va antes de la copia, como en el Volumen II §15.5.

## Garantías

| Tema | Comportamiento |
|---|---|
| Copia | El contenido y los permisos se guardan, con un hash SHA-256, antes de la primera escritura. Las carpetas usan `0700` y los archivos `0600`. |
| Registro | Cada entrada lleva una suma de comprobación y se sincroniza a disco. Se ignora una última línea incompleta; cualquier otro daño detiene la operación. |
| Cancelación | Se aplica entre pasos. |
| Corte | La ejecución queda como `interrupted`. No se puede aplicar nada más hasta reanudarla o revertirla. |
| Segunda ejecución | Si todo coincide, no se escribe nada ni se registra una ejecución. |
| Ediciones externas | Se comprueban antes de cada escritura y se conservan: se informa `external-change`, con la ruta de la copia original si la había. |
| Bloques gestionados | Solo cambia el bloque marcado. Un bloque editado a mano da `block-edited`; unas marcas dañadas dan `block-malformed`. |
| Permisos | Un archivo entero recibe exactamente los permisos pedidos; la vista previa muestra los de antes y después. Un bloque conserva los del archivo. |
| Reversión | Deshace solo lo que escribió esa ejecución, del último paso al primero. Los conflictos dan `rollback-incomplete`; un reintento solo cubre lo pendiente. |
| Varias ejecuciones | Un archivo cambiado por una ejecución más nueva da `superseded`: primero hay que revertir la más nueva. Una ejecución solo sirve con su propia raíz (`wrong-root`). |
| Bloqueo | Uno por carpeta de estado. Una segunda operación falla con `locked`; no espera ni cierra ningún proceso. |
| Rutas | Se rechazan rutas absolutas, `..`, enlaces simbólicos y archivos con varios enlaces físicos, de solo lectura o de otros usuarios. |

Estados finales: `done`, `partial`, `cancelled`, `rolled-back` y `rollback-incomplete`.

## Límites

- Se puede perder una edición que ocurra entre la última comprobación y el reemplazo o borrado de un archivo existente (normalmente microsegundos). Al crear un archivo nuevo no existe ese hueco.
- Tras un corte justo después de una escritura, un archivo que hayas devuelto a mano a su contenido original parece no escrito, así que al reanudar se vuelve a escribir.
- Una carpeta que todavía contiene algo cuando se revierte su ejecución se conserva, aunque después quede vacía.
- Una ejecución interrumpida cuya raíz ya no existe bloquea su carpeta de estado.
- Tras un corte, o un fallo al escribir el registro, justo después de crear una carpeta, esta puede quedar vacía después de revertir.
- Si la carpeta de estado se crea dentro de otra con permiso de escritura pero no de lectura, el primer uso falla y los siguientes no pueden asegurar que su entrada llegó al disco.
- Al deshacer solo se tocan los mismos archivos y carpetas que creó la ejecución (inodo y fecha de creación). Si estos, o la carpeta de un archivo, se movieron, borraron, recrearon o copiaron, por ejemplo al exportar e importar la distro, se conserva lo que haya y normalmente se informa `external-change`; esa ejecución, y las anteriores sobre el mismo archivo, pueden no terminar nunca de revertirse.
- La raíz debe estar en un sistema de archivos con fechas de creación, como el disco propio de WSL; `/mnt/c` da `unsupported-filesystem`.
- Todas las carpetas superiores deben tener permiso de lectura; si no, el paso falla sin escribir.
- Los bloques usan finales de línea LF, también en archivos con CRLF.
- No se conservan ACL, atributos extendidos, grupo ni fechas.
- Solo funciona en Linux, es decir, dentro de WSL. En otros sistemas `Workspace::open` falla con `unsupported-platform` y no crea nada.
- Las copias pueden contener datos privados y nunca se borran automáticamente.
- El bloqueo cubre una carpeta de estado, así que se debe usar una por distro. Su ubicación final sigue abierta (D7).
- Solo cubre archivos. Los paquetes, servicios y reinicios corresponden a fases posteriores.
