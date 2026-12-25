# Win WSL Manager (Windows application)

*[Español](#win-wsl-manager-aplicación-de-windows)*

Native window that shows the Windows version, WSL and the Linux environments already on the computer. **It only looks: it does not install, change or delete anything.**

- The page is embedded in the executable and opens no network port.
- It needs Microsoft Edge WebView2, included in Windows 11, and `WebView2Loader.dll` next to the executable.
- The executable is not signed yet: Smart App Control blocks it.

```bash
cd app
cargo test                      # logic, on any system
python3 package.py <folder>     # needs mingw-w64 (gcc and windres)
```

`package.py` builds the application and gathers the executable, the DLL and the licenses in an empty folder. `cargo build` alone leaves the DLL out, and the executable does not start without it.

---

# Win WSL Manager (aplicación de Windows)

*[English](#win-wsl-manager-windows-application)*

Ventana nativa que muestra la versión de Windows, WSL y los entornos de Linux que ya hay en el equipo. **Solo consulta: no instala, cambia ni borra nada.**

- La página va dentro del ejecutable y no abre ningún puerto de red.
- Necesita Microsoft Edge WebView2, incluido en Windows 11, y `WebView2Loader.dll` junto al ejecutable.
- El ejecutable aún no está firmado: el Control inteligente de aplicaciones lo bloquea.

```bash
cd app
cargo test                      # lógica, en cualquier sistema
python3 package.py <carpeta>    # necesita mingw-w64 (gcc y windres)
```

`package.py` compila la aplicación y reúne el ejecutable, la DLL y las licencias en una carpeta vacía. `cargo build` por sí solo no incluye la DLL, y el ejecutable no arranca sin ella.
