# Installing missing tools (T5b, engine part)

*[Español](#instalar-las-herramientas-que-faltan-t5b-parte-del-motor)*

`engine/src/install.rs` builds the read-only preview (J1-J3, J5, J7, J8, J12) and
`engine/src/install_run.rs` opens the visible console and reports its result (J4-J11).
Only tools a fresh analysis calls `missing`, ticked by the user, and offered by the
distro's own official archive are candidates; the page sends tool ids, never package
names (J1, J2). The window and the real trial in a disposable distro are later slices.

## Source check: scope and limits

The preview and the post-update check of the install script share ONE fail-closed
classifier. Each `Inst` package and version that apt actually plans to install —
selected tools, dependencies and upgrades — is classified from ALL its source lines in
`apt-cache policy` for that exact version, using `apt-get indextargets` index records
(Origin exactly `Ubuntu` or `Debian`, with the matching list file downloaded). A version
is accepted only when it has at least one official source and no downloadable
non-official source; a vendor source rejects it even when an official source also offers
the same version. `/var/lib/dpkg/status` is the local installed state, never a
downloadable source and never official by itself. Unmatched sources, failed commands and
incomplete answers fail closed: preview shows `unknown`, and the post-update check exits
13 before the real `apt-get install`.

The outer visible-console wrapper prints the translated password notice and validates
sudo once. The actual body then runs in ONE privileged context — the same shell when the
default user is root, or one `sudo /bin/sh` when sudo is needed — so `apt-get update`,
the post-update simulation/source checks and the installation share the same UID and
effective APT configuration/environment; only parseable reads use `LC_ALL=C`, while
`apt-get install` keeps the user's language. The fixed body is passed as code and the
validated arguments as argv; no page or user string is evaluated as code. If sudo
refuses to start the privileged shell after validation, the wrapper fails closed with
exit 10; if the privileged shell cannot finish after starting, it fails closed with exit
14. It never falls back to installing as the default user.

The classifier accepts an index target whose Origin is exactly `Ubuntu` or `Debian`
independently of which guest distro it is: this is a pre-existing advisory, not proof of
guest identity or authenticity.

This check reads apt's metadata; it does **not** prove the bytes downloaded, their
integrity or signature, nor the absence of concurrent external changes (for example
repositories, pins, proxy or trust configuration changed after the check or between the
check and the install). It never filters or rewrites the user's APT preferences,
repositories, trust configuration or sources; a vendor source makes the tool not offered
or refuses the install instead of being hidden. The install body runs `apt-get update`
and then `apt-get install --no-remove` **without** `-y`, so the user sees apt's final list
and answers in their own language; no source is added and no `apt-get upgrade`,
autoremove or purge is run (apt may update a shared-library dependency a package needs,
J7).

## Español

`engine/src/install.rs` construye la vista previa de solo lectura (J1-J3, J5, J7, J8, J12)
y `engine/src/install_run.rs` abre la consola visible e informa del resultado (J4-J11).
Solo son candidatas las herramientas que un análisis nuevo llama `missing`, marcadas por
el usuario y ofrecidas por el archivo oficial de la propia distro; la página envía ids de
herramienta, nunca nombres de paquete (J1, J2). La ventana y la prueba real en una distro
desechable son cortes posteriores.

### Comprobación de origen: alcance y límites

La vista previa y la comprobación posterior a `apt-get update` del script de instalación
comparten UN único clasificador que falla cerrado. Cada paquete y versión `Inst` que apt
planea instalar de verdad —herramientas elegidas, dependencias y actualizaciones— se
clasifica desde TODAS sus líneas de origen en `apt-cache policy` para esa versión exacta,
usando los registros de índice de `apt-get indextargets` (Origin exactamente `Ubuntu` o
`Debian`, con el archivo de listas correspondiente descargado). Una versión solo se acepta
si tiene al menos un origen oficial y ningún origen descargable no oficial; un origen de
terceros la rechaza aunque otro origen oficial ofrezca la misma versión.
`/var/lib/dpkg/status` es el estado local instalado, nunca un origen descargable ni
oficial por sí mismo. Los orígenes no reconocidos, los comandos fallidos y las respuestas
incompletas fallan cerrado: la vista previa muestra `unknown` y la comprobación posterior
sale con 13 antes del `apt-get install` real.

El envoltorio exterior de la consola visible muestra el aviso traducido de contraseña y
valida sudo una vez. El cuerpo real se ejecuta después en UN único contexto con
privilegios —la misma shell cuando el usuario por defecto es root, o un único
`sudo /bin/sh` cuando hace falta sudo— para que `apt-get update`, la simulación y las
comprobaciones de origen posteriores y la instalación compartan el mismo UID y la misma
configuración/entorno efectivos de APT; solo las lecturas que se parsean usan
`LC_ALL=C`, mientras que `apt-get install` conserva el idioma del usuario. El cuerpo fijo
viaja como código y los argumentos validados como argv; ninguna cadena de la página o del
usuario se evalúa como código. Si sudo se niega a iniciar la shell con privilegios después
de la validación, el envoltorio falla cerrado con salida 10; si la shell con privilegios
no puede terminar después de arrancar, falla cerrado con salida 14. Nunca recurre a
instalar como el usuario por defecto.

El clasificador acepta un objetivo de índice cuyo Origin sea exactamente `Ubuntu` o
`Debian` independientemente de qué distro sea el invitado: es un aviso preexistente, no
una prueba de identidad del invitado ni de autenticidad.

Esta comprobación lee metadatos de apt; **no** demuestra qué bytes se descargaron, su
integridad o firma, ni la ausencia de cambios externos concurrentes (por ejemplo,
repositorios, fijaciones, proxy o configuración de confianza cambiados después de la
comprobación o entre la comprobación y la instalación). Nunca filtra ni reescribe las
preferencias, repositorios, configuración de confianza o fuentes APT del usuario; un
origen de terceros hace que la herramienta no se ofrezca o que la instalación se rechace,
en lugar de ocultarse. El cuerpo ejecuta `apt-get update` y después `apt-get install
--no-remove` **sin** `-y`, para que el usuario vea la lista final de apt y responda en su
idioma; no añade orígenes y no ejecuta `apt-get upgrade`, autoremove ni purge (apt puede
actualizar una biblioteca compartida que un paquete necesita, J7).
