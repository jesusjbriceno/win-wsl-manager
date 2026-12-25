# Win WSL Manager (Windows application)

*[Español](#win-wsl-manager-aplicación-de-windows)*

Native window that shows the Windows version, WSL and the Linux environments already on the computer. **It only looks: it does not install, change or delete anything.**

- The page is embedded in the executable and opens no network port.
- It needs Microsoft Edge WebView2, included in Windows 11, and `WebView2Loader.dll` next to the executable.
- The executable is not signed yet: Smart App Control blocks it.

```bash
cd app
cargo test                                                # logic, on any system
cargo build --release --target x86_64-pc-windows-gnu      # needs mingw-w64 (gcc and windres)
```

---

# Win WSL Manager (aplicación de Windows)

*[English](#win-wsl-manager-windows-application)*

Ventana nativa que muestra la versión de Windows, WSL y los entornos de Linux que ya hay en el equipo. **Solo consulta: no instala, cambia ni borra nada.**

- La página va dentro del ejecutable y no abre ningún puerto de red.
- Necesita Microsoft Edge WebView2, incluido en Windows 11, y `WebView2Loader.dll` junto al ejecutable.
- El ejecutable aún no está firmado: el Control inteligente de aplicaciones lo bloquea.

```bash
cd app
cargo test                                                # lógica, en cualquier sistema
cargo build --release --target x86_64-pc-windows-gnu      # necesita mingw-w64 (gcc y windres)
```
