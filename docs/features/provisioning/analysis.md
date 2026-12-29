# Analysis of an existing distro (T5a)

*[Español](#análisis-de-una-distro-existente-t5a)*

`engine/src/analysis.rs` looks at **one existing distro**, only for the components the user ticked, and says for each one its state, version, origin, notes and other copies. It installs and changes nothing. **Nothing here has been run against a real distro or a real Windows yet.**

## What it does

`groups()` gives the components in four groups; only the first one is ticked by default:

| Group | Components |
|---|---|
| basic | `bash`, `git`, `curl`, `wget`, `jq` |
| terminal | `ripgrep`, `fd`, `fzf`, `zoxide`, `eza`, `starship`, `lazygit`, `delta`, `fastfetch`, `ghostty`, `nerd-font` |
| development | `node`, `npm`, `python3`, `pip3`, `go`, `dotnet`, `opencode` |
| editor | `neovim` |

`analyse(host, guid, ids, allow_start, limits, cancel)`:

1. Refuses an empty list, an unknown component, an unknown GUID or a renamed distro before entering anything.
2. Asks WSL which distros are running right before entering. A stopped one gives `needs-start`; it is started only with `allow_start`, and the result says so (`started`).
3. Enters as the distro's **default user**, never `-u root`, so no password is asked. If that user is root the result says so (`defaultUserRoot`).
4. Runs one constant script with `/bin/sh`, starting at `/` so that `git` does not read a repository's settings.

## States

| State | Meaning |
|---|---|
| `ready` | The terminal finds it and it gives its version |
| `old` | Below an agreed minimum. **None is agreed yet**, so nothing is old today |
| `not-found-by-terminal` | Installed in a known folder, but the terminal does not find it |
| `missing` | Found nowhere |
| `not-checked` | Error, time limit, cancelled, unreadable answer or version. Never shown as missing |

## How each answer is found

- **The user's PATH.** Their own login shell is asked once, so Homebrew, NVM and user folders are seen as in a real terminal. **This runs the user's start-up files**, such as `.bashrc`, and the page must say so. Greetings do not matter: only the text between markers is read. A shell that hangs is ended after about 12 seconds, and a program it leaves behind cannot hold the answer. Only a whole answer counts. Without the `timeout` command the shell is not asked and versions are not checked.
- **If the shell fails** (`loginShell: failed`), the standard folders are searched instead. What is found there is ready; the rest is not checked, because calling it missing would be a guess.
- **Commands loaded by the shell.** NVM is often a function that loads `node` on first use. The same question asks the shell which commands it knows by name; a function in front of NVM's own `node` or `npm` is ready, with the note `loaded-by-shell`. Any other function or alias with no program found in the PATH is `not-checked`, with the same note: the name alone does not prove that it works. In front of a program that is in the PATH, the note warns that the terminal may use another version than the one shown. If the shell names a file, directly or through an alias to a path with the tool's own name, that file is the one used.
- **Windows programs never count** as installed in Linux: entries under `/mnt/<letter>` or in a `9p`, `drvfs` or `virtiofs` mount are left out, also after following links.
- **Known folders**: Homebrew, NVM, `~/.local/bin`, `~/bin`, `~/.cargo/bin`, `~/go/bin`, `~/.dotnet`, `~/.opencode/bin`, `~/.fzf/bin`, `/opt`, `/usr/local` (also `/usr/local/go/bin`), snap, `/usr/bin` and `/bin`.
- **Origin**, as a word and never a path: `apt` only when `dpkg` confirms the file; otherwise Homebrew, NVM, user folder, `/opt`, `/usr/local`, snap or system. `copies` lists the origins of other copies of the same tool.
- **Version**: each tool is asked with its own version option, with its own folder in the PATH (NVM's `npm` needs the `node` next to it). Only the number is kept.
- **Names**: `rg` is `ripgrep`, `nvim` is `neovim`, and Ubuntu's `fdfind` is `fd`.
- **Notes**: `git-no-name`, `git-no-email`, `dotnet-no-sdk`, `nvim-configs`. Neovim lists the folder names under `~/.config` that hold an `init.lua` or `init.vim`; none is assumed.
- **Nerd Fonts**: by font file names in the user's and the system's font folders.

`other_program(name)` marks Docker Desktop's distros so that the page does not offer them by default. No other name is special.

The JSON for the page carries no paths and no file contents. An answer with any unexpected line is rejected whole.

`detect_tools` (`lib.rs`) and `plan.rs` are older and different: they read the package list and fixed folders, and do not see Homebrew, NVM or user folders. They are unchanged because other commands use them.

## The window part (`app/src/analysis_ui.rs`)

The window part carries requests between the page and `analyse`, and nothing else: the groups, the script and every fact stay in the engine. The page polls `GET /api/analysis/state` (the phase, the groups with the engine's own ids and defaults, the result or the error code); `GET /api/analysis/environments` gives the registered environments with their GUIDs and marks those of other programs (Docker's, `other_program`), so the page keeps them apart and offers them never; an unreadable registry is said, never guessed. `POST /api/analysis/start` takes only a GUID, component ids the state itself showed and one `allowStart` flag, and runs `analyse` on its own thread; `POST /api/analysis/cancel` stops it. Only an empty GUID, an empty list and unknown ids are refused before any thread starts; an unknown environment is refused by the engine on its thread.

- The page opens on the real state (checking, no WSL2, WSL2 without distros, with distros, unreadable with "check again") and offers "review an environment" next to "back up all environments" only where there are environments; creating one and installing what is missing are said as text that they are not available yet, never as dead buttons (W1).
- The chooser shows each environment with its state word and its default mark; the components are the engine's four groups, one tick per component and "all / none" per group; the chooser and the ticks are rebuilt only when their data changes, so a redraw never undoes what the user is choosing (W2).
- Before starting, the page says that nothing is installed or changed, that a session is opened with the environment's own user who runs their start-up files, and that it can take up to two minutes (W3).
- A stopped environment comes back as `needs-start`, with the components the user chose still in it, so the consent request can resend exactly them: the page explains it and asks; only the next request carries `allowStart`, for that GUID and that one time — nothing is stored, so the request after that asks again. The environment may stay running afterwards; this program never stops it (W4).
- The result shows one word and one sign per state, never colour alone; version, origin and other copies in plain words; every engine note as a sentence; a summary count; and the whole state of the environment: that it was started, that its default user is root, and when its login shell could not be used. "Could not be checked" always says why it is not "missing" (W5).
- Cancel returns to the chooser without a result or an error — also when it arrives after the result is already shown; one analysis runs at a time and never together with a backup or its preparation: both parts claim one busy place, decided under one lock, so two requests at the same moment cannot both start; a panic ends as an error, never as a stuck "checking" (W6). Closing the window during an analysis is allowed: the page's program ends with the window, and whether the Linux side stops at once is not proven; the script the program runs writes nothing itself, but the user's start-up files may.
- Same safety as the backup: POST with the per-process token and the page's own origin, a body far bigger than any page request is refused, the page sends only the GUID, known ids and the consent, and the error detail never travels — only the code, whose plain words live in the page. Names are text, never HTML; the answer carries no paths and no WSL messages (W7).
- Spanish and English everywhere, keyboard and focus kept, 420 px, reduced motion; checked by `check.py` in both languages (W8).

`app/tests/analysis_ui.rs` runs the window part against a fake host on any system: needs-start and the consent of one request for one GUID, cancel and panic, the busy refusal in both directions and with eight requests at the same moment, wrong token, origin, method and size, unknown ids and GUIDs, a result full of notes with no path in the answer, and the environments list with Docker's marked. The page checks (`app/tests/page/check.py`) drive the whole conversation — offered by the real state, chooser, promise, consent, result words, signs and summary, the words of every code and note, what the start request carries, and 420 px — in Spanish and in English.

## What the tests prove and what they do not

64 tests (`engine/tests/analysis.rs`) use a simulated host, and run the real script with `/bin/sh` on an invented HOME with stand-in tools and shells. The machine's own programs do not count, except the standard folders when the shell fails. They cover the refusals, the states, the shell's failures, lazy NVM, copies, forged names, cancelling and damaged answers.

They do not prove: real start-up files with bash, zsh or fish; real Homebrew, NVM, `dpkg` and snap; Windows mounts outside `/mnt` and the `apt` question for merged folders, checked only by reading; the answer and timing of a real `wsl.exe`; or that starting a distro this way works as expected. The window part is proved only against the fake host and the fake page API: **a real window with a real distro has not been run yet.**

## Limits

- 10 seconds per question to WSL; 120 for the script, which stops asking 30 seconds before so that its answer is never lost. The rest is `not-checked`.
- The script writes nothing itself. The start-up files, or a tool when asked for its version, may write their own logs or caches; they are told not to where they have an option for it.
- It runs programs found in the user's folders, as that user, only to ask their version.

# Análisis de una distro existente (T5a)

*[English](#analysis-of-an-existing-distro-t5a)*

`engine/src/analysis.rs` examina **una distro existente**, solo para los componentes que el usuario ha marcado, y dice de cada uno su estado, versión, origen, notas y otras copias. No instala ni cambia nada. **Nada de esto se ha ejecutado aún contra una distro real ni en un Windows real.**

## Qué hace

`groups()` da los componentes en cuatro grupos; solo el primero viene marcado:

| Grupo | Componentes |
|---|---|
| básico | `bash`, `git`, `curl`, `wget`, `jq` |
| terminal | `ripgrep`, `fd`, `fzf`, `zoxide`, `eza`, `starship`, `lazygit`, `delta`, `fastfetch`, `ghostty`, `nerd-font` |
| desarrollo | `node`, `npm`, `python3`, `pip3`, `go`, `dotnet`, `opencode` |
| editor | `neovim` |

`analyse(host, guid, ids, allow_start, limits, cancel)`:

1. Rechaza una lista vacía, un componente desconocido, un GUID desconocido o una distro que ha cambiado de nombre antes de entrar en ninguna.
2. Pregunta a WSL qué distros están en marcha justo antes de entrar. Una detenida da `needs-start`; solo se arranca con `allow_start`, y el resultado lo dice (`started`).
3. Entra como el **usuario predeterminado** de la distro, nunca con `-u root`, así que no se pide contraseña. Si ese usuario es root, el resultado lo dice (`defaultUserRoot`).
4. Ejecuta un único guion constante con `/bin/sh`, empezando en `/` para que `git` no lea la configuración de un repositorio.

## Estados

| Estado | Significado |
|---|---|
| `ready` | La terminal lo encuentra y da su versión |
| `old` | Por debajo de un mínimo acordado. **Todavía no hay ninguno**, así que hoy nada es antiguo |
| `not-found-by-terminal` | Instalado en una carpeta conocida, pero la terminal no lo encuentra |
| `missing` | No está en ningún sitio |
| `not-checked` | Error, límite de tiempo, cancelación, o respuesta o versión ilegible. Nunca se muestra como que falta |

## Cómo se obtiene cada respuesta

- **El PATH del usuario.** Se pregunta una vez a su propia shell de inicio, así que Homebrew, NVM y las carpetas del usuario se ven como en una terminal real. **Esto ejecuta sus archivos de inicio**, como `.bashrc`, y la página debe decirlo. Los saludos no importan: solo se lee el texto entre marcas. Una shell bloqueada se termina a los 12 segundos, más o menos, y un programa que deje atrás no puede retener la respuesta. Solo cuenta una respuesta entera. Sin la orden `timeout` no se pregunta a la shell y las versiones quedan sin comprobar.
- **Si la shell falla** (`loginShell: failed`), se buscan las carpetas estándar. Lo que está ahí está listo; el resto queda sin comprobar, porque decir que falta sería adivinar.
- **Comandos que carga la shell.** NVM suele ser una función que carga `node` al usarlo por primera vez. En la misma pregunta, la shell dice qué comandos conoce por su nombre; una función delante del `node` o el `npm` del propio NVM está lista, con la nota `loaded-by-shell`. Cualquier otra función o alias sin un programa encontrado en el PATH queda en `not-checked`, con la misma nota: el nombre por sí solo no demuestra que funcione. Delante de un programa que sí está en el PATH, la nota avisa de que la terminal puede usar otra versión distinta de la mostrada. Si la shell indica un archivo, directamente o con un alias a una ruta con el nombre de la herramienta, se usa ese archivo.
- **Los programas de Windows nunca cuentan** como instalados en Linux: se descartan las entradas bajo `/mnt/<letra>` o en un montaje `9p`, `drvfs` o `virtiofs`, también después de seguir enlaces.
- **Carpetas conocidas**: Homebrew, NVM, `~/.local/bin`, `~/bin`, `~/.cargo/bin`, `~/go/bin`, `~/.dotnet`, `~/.opencode/bin`, `~/.fzf/bin`, `/opt`, `/usr/local` (también `/usr/local/go/bin`), snap, `/usr/bin` y `/bin`.
- **Origen**, como palabra y nunca como ruta: `apt` solo cuando `dpkg` confirma el archivo; si no, Homebrew, NVM, carpeta del usuario, `/opt`, `/usr/local`, snap o sistema. `copies` lista los orígenes de otras copias de la misma herramienta.
- **Versión**: se pregunta a cada herramienta con su propia opción de versión y con su propia carpeta en el PATH (el `npm` de NVM necesita el `node` que tiene al lado). Solo se conserva el número.
- **Nombres**: `rg` es `ripgrep`, `nvim` es `neovim` y el `fdfind` de Ubuntu es `fd`.
- **Notas**: `git-no-name`, `git-no-email`, `dotnet-no-sdk`, `nvim-configs`. De Neovim se listan los nombres de las carpetas de `~/.config` que tienen un `init.lua` o `init.vim`; no se da ninguna por supuesta.
- **Nerd Fonts**: por el nombre de los archivos en las carpetas de fuentes del usuario y del sistema.

`other_program(name)` marca las distros de Docker Desktop para que la página no las ofrezca de entrada. Ningún otro nombre es especial.

El JSON para la página no lleva rutas ni contenido de archivos. Una respuesta con cualquier línea inesperada se rechaza entera.

`detect_tools` (`lib.rs`) y `plan.rs` son anteriores y distintos: leen la lista de paquetes y carpetas fijas, y no ven Homebrew, NVM ni las carpetas del usuario. No han cambiado, porque otros comandos los usan.

## La parte de la ventana (`app/src/analysis_ui.rs`)

La parte de la ventana solo lleva las peticiones entre la página y `analyse`: los grupos, el guion y todos los hechos se quedan en el motor. La página consulta `GET /api/analysis/state` (la fase, los grupos con los identificadores y los valores por defecto del motor, el resultado o el código del error); `GET /api/analysis/environments` da los entornos registrados con sus identificadores y marca los de otros programas (los de Docker, `other_program`), para que la página los separe y no los ofrezca nunca; un registro ilegible se dice, nunca se adivina. `POST /api/analysis/start` lleva solo un identificador de entorno, identificadores de componentes que el propio estado mostró y una marca `allowStart`, y ejecuta `analyse` en su propio hilo; `POST /api/analysis/cancel` la detiene. Solo un identificador vacío, una lista vacía e identificadores desconocidos se rechazan antes de arrancar cualquier hilo; un entorno desconocido lo rechaza el motor en su hilo.

- La página abre en el estado real (comprobando, sin WSL2, WSL2 sin entornos, con entornos, ilegible con «Comprobar de nuevo») y ofrece «revisar un entorno» junto a «respaldar todos los entornos» solo donde hay entornos; crear uno e instalar lo que falte se dice con texto de que todavía no está disponible, nunca como un botón muerto (W1).
- El selector muestra cada entorno con su palabra de estado y su marca de predeterminado; los componentes son los cuatro grupos del motor, una marca por componente y «todos / ninguno» por grupo; el selector y las marcas solo se vuelven a dibujar cuando cambian sus datos, así que un redibujado nunca deshace lo que el usuario está eligiendo (W2).
- Antes de empezar, la página dice que nada se instala ni se cambia, que se abre una sesión con el propio usuario del entorno, que ejecuta sus archivos de inicio, y que puede tardar hasta dos minutos (W3).
- Un entorno detenido vuelve como `needs-start`, con los componentes que el usuario eligió dentro, así que la petición de consentimiento puede reenviar exactamente esos: la página lo explica y pregunta; solo la petición siguiente lleva `allowStart`, para ese entorno y esa vez — nada se guarda, así que la petición siguiente vuelve a preguntar. El entorno puede quedarse en marcha después; este programa nunca lo detiene (W4).
- El resultado muestra una palabra y un signo por estado, nunca solo color; versión, origen y otras copias en palabras llanas; cada nota del motor como una frase; un recuento resumen; y el estado entero del entorno: que se arrancó, que su usuario predeterminado es root, y cuándo su terminal de inicio no se pudo usar. «No se pudo comprobar» dice siempre por qué no es «falta» (W5).
- Cancelar vuelve al selector sin resultado ni error — también cuando llega cuando el resultado ya se muestra; hay un análisis cada vez y nunca junto a una copia o su preparación: las dos partes reclaman un mismo lugar de ocupado, decidido bajo una cerradura, así que dos peticiones del mismo momento no pueden empezar las dos (W6); un pánico acaba en error, nunca en un «analizando» atascado. Cerrar la ventana durante un análisis está permitido: el programa de la página termina con la ventana, y si el lado de Linux se detiene enseguida no está probado; el guion que el programa ejecuta no escribe nada por sí mismo, pero los archivos de inicio del usuario pueden.
- La misma seguridad que la copia: POST con la clave por proceso y el origen de la propia página, un cuerpo mucho mayor que cualquier petición de la página se rechaza, la página envía solo el identificador, identificadores conocidos y el consentimiento, y el detalle del error nunca viaja — solo el código, cuyas palabras llanas viven en la página. Los nombres son texto, nunca HTML; la respuesta no lleva rutas ni mensajes de WSL (W7).
- Español e inglés en todo, teclado y foco conservados, 420 px, movimiento reducido; comprobado por `check.py` en los dos idiomas (W8).

`app/tests/analysis_ui.rs` ejecuta la parte de la ventana contra un host falso en cualquier sistema: needs-start y el consentimiento de una petición para un entorno, cancelación y pánico, el rechazo de ocupado en las dos direcciones y con ocho peticiones del mismo momento, clave, origen, método y tamaño equivocados, identificadores y entornos desconocidos, un resultado lleno de notas sin ninguna ruta en la respuesta, y la lista de entornos con los de Docker marcados. Las comprobaciones de la página (`app/tests/page/check.py`) recorren toda la conversación — ofrecida por el estado real, selector, promesa, consentimiento, palabras, signos y recuento del resultado, las palabras de cada código y nota, lo que lleva la petición de empezar, y 420 px — en español y en inglés.

## Qué demuestran las pruebas y qué no

64 pruebas (`engine/tests/analysis.rs`) usan un host simulado y ejecutan el guion real con `/bin/sh` sobre un HOME inventado, con herramientas y shells de imitación. Los programas de este equipo no cuentan, salvo los de las carpetas estándar cuando falla la shell. Cubren los rechazos, los estados, los fallos de la shell, NVM con carga diferida, las copias, los nombres falsificados, la cancelación y las respuestas dañadas.

No demuestran: archivos de inicio reales con bash, zsh o fish; Homebrew, NVM, `dpkg` y snap reales; los montajes de Windows fuera de `/mnt` y la pregunta a `apt` por las carpetas unidas, comprobados solo leyendo el código; la respuesta y los tiempos de un `wsl.exe` real; ni que arrancar una distro así funcione como se espera. La parte de la ventana se demuestra solo contra el host falso y la API falsa de la página: **todavía no se ha ejecutado una ventana real con una distro real.**

## Límites

- 10 segundos por pregunta a WSL; 120 para el guion, que deja de preguntar 30 segundos antes para no perder nunca su respuesta. El resto queda en `not-checked`.
- El guion en sí no escribe nada. Los archivos de inicio, o una herramienta al preguntarle la versión, pueden escribir sus propios registros o cachés; se les pide que no lo hagan cuando tienen una opción para ello.
- Ejecuta programas de las carpetas del usuario, como ese usuario, solo para preguntarles la versión.
