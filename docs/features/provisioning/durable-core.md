# Durable core (G2)

*[Español](#núcleo-durable-g2)*

Changes managed files so that any change can be cancelled, resumed after a crash or undone. It is a library in `engine/` (`apply.rs`, `store.rs`): no command or installer uses it yet.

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
| Rollback | Undoes only its own steps, newest first. Conflicts give `rollback-incomplete`; it can be retried once they are settled. |
| Lock | One per state directory. A second operation fails with `locked`; it does not wait or kill anything. |
| Paths | Absolute paths, `..`, symbolic links, hard-linked, read-only or other users' files are refused. |

Final states: `done`, `partial`, `cancelled`, `rolled-back` and `rollback-incomplete`.

## Limits

- An edit landing between the last check and the atomic replacement of an existing file (normally microseconds) can be lost. Creating a new file does not have this gap.
- ACLs, extended attributes, group and timestamps are not preserved.
- Tested on Linux only. Windows builds do not restrict the state directory's permissions yet.
- Backups may contain private data and are never deleted automatically.
- The lock covers one state directory, so callers must use one per distro. Its final location is still open (D7).
- Only files are covered. Packages, services and restarts belong to later gates.

---

# Núcleo durable (G2)

*[English](#durable-core-g2)*

Modifica archivos gestionados de forma que cualquier cambio se pueda cancelar, reanudar tras un corte o deshacer. Es una biblioteca dentro de `engine/` (`apply.rs`, `store.rs`): todavía no la usa ningún comando ni instalador.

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
| Reversión | Deshace solo sus propios pasos, del último al primero. Los conflictos dan `rollback-incomplete`; se puede reintentar al resolverlos. |
| Bloqueo | Uno por carpeta de estado. Una segunda operación falla con `locked`; no espera ni cierra ningún proceso. |
| Rutas | Se rechazan rutas absolutas, `..`, enlaces simbólicos y archivos con varios enlaces físicos, de solo lectura o de otros usuarios. |

Estados finales: `done`, `partial`, `cancelled`, `rolled-back` y `rollback-incomplete`.

## Límites

- Se puede perder una edición que ocurra entre la última comprobación y el reemplazo atómico de un archivo existente (normalmente microsegundos). Al crear un archivo nuevo no existe ese hueco.
- No se conservan ACL, atributos extendidos, grupo ni fechas.
- Solo se ha probado en Linux. En Windows todavía no se restringen los permisos de la carpeta de estado.
- Las copias pueden contener datos privados y nunca se borran automáticamente.
- El bloqueo cubre una carpeta de estado, así que se debe usar una por distro. Su ubicación final sigue abierta (D7).
- Solo cubre archivos. Los paquetes, servicios y reinicios corresponden a fases posteriores.
