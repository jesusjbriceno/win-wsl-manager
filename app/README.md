# Win WSL Manager (Windows application)

*[Español](#win-wsl-manager-aplicación-de-windows)*

Native window that shows the Windows version, WSL and the Linux environments already on the computer, and can back up **every environment** to a folder the user chooses. It does not install or change anything else.

- The page is embedded in the executable and opens no network port.
- The backup part: the user chooses a fixed drive (the recommended one is preselected, away from the distros), reads the preview with its three warnings, ticks "I have saved my work", and the run exports and checks every distro with no time limit; it can be cancelled, the window refuses to close during a run, and the result names the copies, the missing ones and what WSL said. Requests that change something are POST, with a per-process token and never from another origin; GET stays read-only.
- All the backup logic (state machine, routes, drive ordering, folder name, token and origin check, JSON) is in `src/backup_ui.rs` and `src/lib.rs`, tested on any system against a fake host; `src/window.rs` is only the Windows glue: the drawing thread, close handling, the keep-awake switch, the fixed drive list and the local time.
- The copy itself is the engine part of T9: see [the feature document](../docs/features/provisioning/backup.md). It has only been tested against simulated hosts and fake exports; only the earlier read-only window has run on Windows.
- The executable is not signed yet: Smart App Control blocks it. To back up, copy its folder to Windows first: a program inside an environment would lose its own file when that environment stops.
- It needs Microsoft Edge WebView2, included in Windows 11, and `WebView2Loader.dll` next to the executable.

```bash
cd app
cargo test                      # logic, on any system
python3 package.py <folder>     # needs mingw-w64 (gcc and windres)
```

`package.py` builds the application and gathers the executable, the DLL and the licenses in an empty folder. `cargo build` alone leaves the DLL out, and the executable does not start without it.

---

# Win WSL Manager (aplicación de Windows)

*[English](#win-wsl-manager-windows-application)*

Ventana nativa que muestra la versión de Windows, WSL y los entornos de Linux que ya hay en el equipo, y puede copiar **todos los entornos** a una carpeta que el usuario elige. No instala ni cambia nada más.

- La página va dentro del ejecutable y no abre ningún puerto de red.
- La parte de copia: el usuario elige una unidad fija (la recomendada va preseleccionada, lejos de las distros), lee la vista previa con sus tres avisos, marca "He guardado mi trabajo", y la ejecución exporta y comprueba todas las distros sin límite de tiempo; se puede cancelar, la ventana se niega a cerrarse durante una ejecución, y el resultado nombra las copias, las que faltaron y qué dijo WSL. Las peticiones que cambian algo son POST, con una clave por proceso y nunca desde otro origen; GET sigue siendo de solo lectura.
- Toda la lógica de la copia (máquina de estados, rutas, orden de unidades, nombre de carpeta, comprobación de clave y origen, JSON) está en `src/backup_ui.rs` y `src/lib.rs`, probada en cualquier sistema contra un host falso; `src/window.rs` es solo el pegamento de Windows: el hilo de dibujo, el cierre, el interruptor de no dormir, la lista de unidades fijas y la hora local.
- La copia en sí es la parte de motor de T9: véase [el documento de la función](../docs/features/provisioning/backup.md). Solo se ha probado contra hosts simulados y exportaciones falsas; en Windows solo se ha ejecutado la ventana anterior, de solo lectura.
- El ejecutable aún no está firmado: el Control inteligente de aplicaciones lo bloquea. Para respaldar, copia antes su carpeta a Windows: un programa dentro de un entorno perdería su propio archivo cuando ese entorno se detuviera.
- Necesita Microsoft Edge WebView2, incluido en Windows 11, y `WebView2Loader.dll` junto al ejecutable.

```bash
cd app
cargo test                      # lógica, en cualquier sistema
python3 package.py <carpeta>    # necesita mingw-w64 (gcc y windres)
```

`package.py` compila la aplicación y reúne el ejecutable, la DLL y las licencias en una carpeta vacía. `cargo build` por sí solo no incluye la DLL, y el ejecutable no arranca sin ella.
