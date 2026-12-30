# Installing the missing tools (T5b, engine part)

*[Español](#instalar-las-herramientas-que-faltan-t5b-parte-del-motor)*

After the [analysis](analysis.md), the engine can install the tools an **existing distro** lacks: first a preview that changes nothing, then the installation in a terminal window the user sees. The application window now offers both steps. **Nothing has been INSTALLED in a real distro yet**, and the terminal window has not been tried on a real Windows: the preview was only tried against the real apt in simulation mode.

## What is offered

Only tools that a fresh analysis calls `missing` and that the **official Ubuntu or Debian archive** offers. The rest are shown with the reason.

| Answer | Meaning |
|---|---|
| `offered` | The official archive has it; the exact version is shown |
| `not-offered` | No package (`no-package`), not in the archive (`not-in-archive`), or only from another program's repository (`third-party`) |
| `unknown` | apt gave no reliable answer. It is never read as "not available" |

A source is official by its **origin** (`Ubuntu` or `Debian`), not by its label, which any repository can choose. If another repository offers the same version too, the tool is not offered: apt could take either.

The preview also says how many packages would be added, updated, downgraded or removed.

## What happens when installing

1. The preview is made again. If anything changed, it stops and the user has to look at the new one.
2. It refuses if apt would remove or downgrade something, or bring packages from other repositories.
3. A terminal window opens. **If the default user is root, it runs as administrator without asking for a password. Otherwise Linux may ask for the password there (sudo may remember it for a few minutes); it is not shown while typing and the application never sees it.**
4. With the same permissions and settings: `apt-get update`, a new simulation with the same checks, and `apt-get install --no-remove` with the exact versions of the preview. apt may ask before going on.
5. When the window closes, a new analysis says which tools are really installed. The exit code only explains why it ended.

It never adds repositories, upgrades the whole system, cleans up packages or uninstalls anything, and the application never ends an installation that has started.

| Code | Reason |
|---|---|
| 0 | Finished |
| 10 | Wrong password or no permission; nothing was installed |
| 11 | The package lists could not be updated, or there is no `apt-get`; nothing was installed |
| 12 | The user answered no, or apt failed |
| 13 | After updating the lists the plan changed; nothing was installed |
| 14 | Interrupted: it is not known how far it got |

## Limits

- One repository of another program that no longer answers can make `apt-get update` fail, and then nothing is installed.
- The checks read what apt says about each source. They do not replace apt's own signature check, nor see changes made by someone else during the installation.
- If the default user is root, reading the preview may refresh apt's own cache.
- The preview takes about 10 seconds on the development machine.

## What is not proven

Checked with imitations of `sudo`, `apt-get` and `wsl.exe`, and with the real apt only in simulation mode. A trial in a disposable distro must still prove the terminal window (that it opens, asks for the password and receives the script intact), a real installation, and Debian and older versions of apt.

---

# Instalar las herramientas que faltan (T5b, parte del motor)

*[English](#installing-the-missing-tools-t5b-engine-part)*

Tras el [análisis](analysis.md#análisis-de-una-distro-existente-t5a), el motor puede instalar las herramientas que le faltan a una **distro existente**: primero una vista previa que no cambia nada y después la instalación en una ventana de terminal que el usuario ve. La ventana de la aplicación ya ofrece los dos pasos. **Todavía no se ha INSTALADO nada en una distro real**, y la ventana de terminal no se ha probado en un Windows real: la vista previa solo se probó con el apt real en modo simulación.

## Qué se ofrece

Solo las herramientas que un análisis nuevo marca como `missing` y que están en el **archivo oficial de Ubuntu o Debian**. Las demás se muestran con el motivo.

| Respuesta | Significado |
|---|---|
| `offered` | El archivo oficial la tiene; se muestra la versión exacta |
| `not-offered` | No tiene paquete (`no-package`), no está en el archivo (`not-in-archive`) o solo la ofrece el repositorio de otro programa (`third-party`) |
| `unknown` | apt no dio una respuesta fiable. Nunca se interpreta como «no disponible» |

Una fuente es oficial por su **origen** (`Ubuntu` o `Debian`), no por su etiqueta, que cualquier repositorio puede elegir. Si otro repositorio ofrece también la misma versión, la herramienta no se ofrece: apt podría usar cualquiera de los dos.

La vista previa dice además cuántos paquetes se añadirían, se actualizarían, bajarían de versión o se quitarían.

## Qué ocurre al instalar

1. Se repite la vista previa. Si algo ha cambiado, se detiene y el usuario tiene que revisar la nueva.
2. Se niega si apt fuera a quitar algo, a bajar de versión o a traer paquetes de otros repositorios.
3. Se abre una ventana de terminal. **Si el usuario predeterminado es root, se ejecuta como administrador sin pedir contraseña. Si no, Linux puede pedirla ahí (sudo puede recordarla unos minutos); no se ve mientras se escribe y la aplicación nunca la ve.**
4. Con los mismos permisos y ajustes: `apt-get update`, una nueva simulación con las mismas comprobaciones y `apt-get install --no-remove` con las versiones exactas de la vista previa. apt puede preguntar antes de seguir.
5. Al cerrarse la ventana, un análisis nuevo dice qué herramientas están instaladas de verdad. El código de salida solo explica por qué terminó.

Nunca añade repositorios, actualiza todo el sistema, limpia paquetes ni desinstala nada, y la aplicación nunca interrumpe una instalación empezada.

| Código | Motivo |
|---|---|
| 0 | Terminó |
| 10 | Contraseña incorrecta o sin permiso; no se instaló nada |
| 11 | No se pudieron actualizar las listas de paquetes, o no hay `apt-get`; no se instaló nada |
| 12 | El usuario respondió que no, o apt falló |
| 13 | Al actualizar las listas cambió lo previsto; no se instaló nada |
| 14 | Se interrumpió: no se sabe hasta dónde llegó |

## Límites

- Un repositorio de otro programa que ya no responda puede hacer fallar `apt-get update`, y entonces no se instala nada.
- Las comprobaciones leen lo que apt dice de cada fuente. No sustituyen la comprobación de firmas de apt ni ven los cambios que haga otra persona durante la instalación.
- Si el usuario por defecto es root, leer la vista previa puede refrescar la caché del propio apt.
- La vista previa tarda unos 10 segundos en el equipo de desarrollo.

## Qué no está demostrado

Se ha comprobado con imitaciones de `sudo`, `apt-get` y `wsl.exe`, y con el apt real solo en modo simulación. Una prueba en una distro desechable debe demostrar todavía la ventana de terminal (que se abre, pide la contraseña y recibe el guion intacto), una instalación real, y Debian y versiones anteriores de apt.
