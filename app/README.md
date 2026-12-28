# Win WSL Manager (Windows application)

*[Español](#win-wsl-manager-aplicación-de-windows)*

Native window that shows the Windows version, WSL and the Linux environments already on the computer, and can back up **every environment** to a folder the user chooses. It does not install or change anything else.

- The page is embedded in the executable and opens no network port.
- The backup part: the user chooses a fixed drive (the recommended one is preselected, away from the distros; when the drives of the distros cannot be read, nothing is marked as recommended and the page says so), reads the preview with its four warnings — stopped distros, the check not proving an import, who can read the folder, and that Windows' export does not keep the extra permissions (ACLs) some folders carry — and the note of each environment about them (a warning when they are outside the system logs, mild notes otherwise), ticks "I have saved my work", and the run exports and checks every distro with no time limit; the preparation and the run can both be cancelled, the window refuses to close during a run, and the result names the copies, the missing ones and what WSL said. The elapsed time of the run is shown while it runs and kept in the result, as plain text that a screen reader does not repeat every second. When the run ends — done, failed, cancelled, refused by the engine at start, or a panic — Windows shows one notification with the plain result in the page's language (told once with the start request), and the taskbar button flashes while the window is not in front; the tray icon is removed when the window gets the focus or closes, and there is never a second one. Nothing is notified for previews or refusals, and the notification carries no distro names, paths or WSL messages. A failure to notify never changes the result. Requests that change something are POST, with a per-process token and never from another origin; GET stays read-only.
- All the backup logic (state machine, routes, drive ordering, folder name, token and origin check, JSON) is in `src/backup_ui.rs` and `src/lib.rs`, tested on any system against a fake host; `src/window.rs` is only the Windows glue: the drawing thread, close handling, the keep-awake switch, the fixed drive list, the local time and the notification when a run ends.
- The copy itself is the engine part of T9: see [the feature document](../docs/features/provisioning/backup.md). One real backup has been made on Windows with one distro; restoring it and the end-of-run notification have not been proven yet.
- The executable is not signed yet: Smart App Control blocks it. To back up, copy its folder to Windows first: a program inside an environment would lose its own file when that environment stops.
- It needs Microsoft Edge WebView2, included in Windows 11, and `WebView2Loader.dll` next to the executable.

```bash
cd app
cargo test                      # logic, on any system
python3 tests/page/check.py     # page checks in headless Chromium (WWM_BROWSER picks the browser)
python3 package.py <folder>     # needs mingw-w64 (gcc and windres)
```

`package.py` builds the application and gathers the executable, the DLL and the licenses in an empty folder. `cargo build` alone leaves the DLL out, and the executable does not start without it. It also replaces the folders of the computer that builds it by neutral names, and stops if any of them is still in the executable.

The page checks (`tests/page/check.py`, Python standard library only) serve the real page files with the real content policy and a fake API, and drive headless Chromium — found through `WWM_BROWSER` or in the Playwright cache — through the whole backup conversation in Spanish and English; they exit 0 only when every check passed, and 3 with a message when no browser is found. `cargo test` runs 39 tests against a fake host on any system; the page check runs 17 checks in each language.

---

# Win WSL Manager (aplicación de Windows)

*[English](#win-wsl-manager-windows-application)*

Ventana nativa que muestra la versión de Windows, WSL y los entornos de Linux que ya hay en el equipo, y puede copiar **todos los entornos** a una carpeta que el usuario elige. No instala ni cambia nada más.

- La página va dentro del ejecutable y no abre ningún puerto de red.
- La parte de copia: el usuario elige una unidad fija (la recomendada va preseleccionada, lejos de las distros; cuando no se pueden leer las unidades de las distros, no se marca ninguna como recomendada y la página lo dice), lee la vista previa con sus cuatro avisos — distros detenidas, que la comprobación no prueba una importación, quién puede leer la carpeta, y que la exportación de Windows no guarda los permisos extra (ACL) que algunas carpetas llevan — y la nota de cada entorno sobre ellos (un aviso cuando están fuera de los registros del sistema, notas suaves en los demás casos), marca "He guardado mi trabajo", y la ejecución exporta y comprueba todas las distros sin límite de tiempo; la preparación y la ejecución se pueden cancelar, la ventana se niega a cerrarse durante una ejecución, y el resultado nombra las copias, las que faltaron y qué dijo WSL. El tiempo transcurrido de la ejecución se muestra mientras corre y se conserva en el resultado, como texto llano que un lector de pantalla no repite cada segundo. Cuando la ejecución termina — bien, mal, cancelada, rechazada por el motor al empezar, o un pánico — Windows muestra una notificación con el resultado llano en el idioma de la página (dicho una vez con la petición de empezar), y el botón de la barra de tareas parpadea mientras la ventana no esté delante; el icono de la bandeja se quita cuando la ventana recibe el foco o se cierra, y nunca hay un segundo. No se notifica nada por vistas previas ni rechazos, y la notificación no lleva nombres de distros, rutas ni mensajes de WSL. Que la notificación falle nunca cambia el resultado. Las peticiones que cambian algo son POST, con una clave por proceso y nunca desde otro origen; GET sigue siendo de solo lectura.
- Toda la lógica de la copia (máquina de estados, rutas, orden de unidades, nombre de carpeta, comprobación de clave y origen, JSON) está en `src/backup_ui.rs` y `src/lib.rs`, probada en cualquier sistema contra un host falso; `src/window.rs` es solo el pegamento de Windows: el hilo de dibujo, el cierre, el interruptor de no dormir, la lista de unidades fijas, la hora local y la notificación al terminar una copia.
- La copia en sí es la parte de motor de T9: véase [el documento de la función](../docs/features/provisioning/backup.md). Se ha hecho una copia real en Windows con una distro; todavía no se ha probado a restaurarla ni la notificación final.
- El ejecutable aún no está firmado: el Control inteligente de aplicaciones lo bloquea. Para respaldar, copia antes su carpeta a Windows: un programa dentro de un entorno perdería su propio archivo cuando ese entorno se detuviera.
- Necesita Microsoft Edge WebView2, incluido en Windows 11, y `WebView2Loader.dll` junto al ejecutable.

```bash
cd app
cargo test                      # lógica, en cualquier sistema
python3 tests/page/check.py     # comprobaciones de la página en Chromium sin cabeza (WWM_BROWSER elige el navegador)
python3 package.py <carpeta>    # necesita mingw-w64 (gcc y windres)
```

`package.py` compila la aplicación y reúne el ejecutable, la DLL y las licencias en una carpeta vacía. `cargo build` por sí solo no incluye la DLL, y el ejecutable no arranca sin ella. También sustituye por nombres neutros las carpetas del equipo que compila, y se detiene si alguna sigue en el ejecutable.

Las comprobaciones de la página (`tests/page/check.py`, solo la biblioteca estándar de Python) sirven los archivos reales de la página con la política de contenido real y una API falsa, y recorren Chromium sin cabeza — encontrado por `WWM_BROWSER` o en la caché de Playwright — toda la conversación de la copia en español y en inglés; salen con 0 solo cuando todas pasan, y con 3 y un mensaje cuando no hay navegador. `cargo test` ejecuta 39 pruebas contra un host falso en cualquier sistema; la comprobación de la página ejecuta 17 comprobaciones en cada idioma.
