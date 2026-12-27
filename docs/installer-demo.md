# Installer demo — Win WSL Manager

This directory ships a dependency-free Rust binary that serves an interactive, bilingual installer demo at `http://127.0.0.1:4173/`. It walks through the five installer steps plus the post-install settings mode from the `design/installer/01-demo.html` artboard, while Rust computes the simulated installation plan. Nothing is installed, executed, or written on the host.

---

## English

### Quick path

1. Build and run the demo from the repository root:

   ```bash
   cargo run --offline
   ```

   The binary binds only to `127.0.0.1:4173` and prints the local URL.
2. Open `http://127.0.0.1:4173/` in a browser.
3. Walk through **Welcome → Personalize → Review → Simulated install → Done**.
4. Optional: on the final step, open **Settings**, change any option, and choose **Save and go back**; use **Reset demo** to return to the initial state.

### What the demo covers

| Area | Behavior |
|------|----------|
| Language | Complete Spanish / English UI; language selection updates the interface and the plan produced by Rust. Language toggles are locked during the simulated install. |
| Avatars | Four companions (Byte, Kernel, Tuxy, Orla) with localized role, quote, tag, and skills. Portraits are extracted from the artboard into `web/assets/avatar-*.png`. |
| Themes | `medianoche` (default dark), `aurora` (light), and `brasa` (warm dark), applied immediately to the whole app shell. |
| Plan options | Distribution (`ubuntu`, `debian`, `fedora`) and optional components (`stack`, `terminal`, `dotfiles`, `containers`). Changes invalidate authorization and refresh the Rust plan. |
| Review | Shows the selected avatar, theme, distribution, optional chips, plan item order, component count, and estimated minutes. Authorization is required before installing. |
| Simulated install | Animated progress bar, per-item statuses, and a timestamped simulated log. No command is executed. Language switching is disabled while this step runs. |
| Completion report | Lists the resolved plan, simulated time, component count, and the avatar/profile summary. |
| Settings & reset | The final step can reopen the personalization panel as settings; saving returns to the report, and reset restores the initial demo state. |
| Responsive & accessible | Matches the artboard breakpoints (920px, 760px, 440px), keyboard focus states, radio/checkbox semantics, live regions, and reduced-motion support. |

### Architecture

| Topic | Decision |
|-------|----------|
| Runtime | One Rust binary with no external crates (`std` only). |
| HTTP server | Loopback-only `std::net::TcpListener` with a minimal GET responder; one short-lived thread per connection. |
| Fixed routes | `/`, `/styles.css`, `/app.js`, `/assets/app-icon.svg`, `/assets/avatar-{byte,kernel,tuxy,orla}.png`, and `/api/plan`. Every other path returns `404`; non-GET requests return `405`. |
| Embedded assets | All served files are compiled into the binary with `include_str!` / `include_bytes!`. There is no runtime filesystem access, no shell execution, and no dependency on `design/` at build or run time. |
| Plan engine | `GET /api/plan?distro=ubuntu&prefs=stack,terminal,dotfiles&lang=es` is parsed and resolved in Rust: enabled items, order, minutes, localized titles/descriptions/log lines, and distribution naming. Invalid `distro`, `lang`, or preference values return `400` with a JSON error. |
| Security headers | Responses include `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and a restrictive same-origin Content Security Policy. |
| Frontend | `web/index.html`, `web/styles.css`, and `web/app.js`; no framework, no inline scripts/styles, and no hardcoded base64 portraits. |
| Documentation | This file documents the demo in English and Spanish. |

### API contract

`GET /api/plan?distro=<id>&prefs=<csv>&lang=<es|en>`

- `distro`: `ubuntu` (default), `debian`, or `fedora`.
- `prefs`: comma-separated subset of `stack`, `terminal`, `dotfiles`, `containers`. Omitted uses the defaults `stack,terminal,dotfiles`; an empty value means no optional components.
- `lang`: `es` (default) or `en`.
- Response: JSON with `lang`, `distro` (`id`, `label`, `wsl`), `total_mins`, and `items` (`id`, `title`, `sub`, `tag`, `mins`, `cmd`, `done`).

### Verification

```bash
cargo test --offline
cargo build --offline
```

`cargo test --offline` covers the Rust plan engine (order, localizations, distributions, optional components, minutes, validation) and the embedded HTTP routes over loopback.

### Checklist

- [ ] `cargo test --offline` passes and `cargo build --offline` succeeds.
- [ ] The server runs on `http://127.0.0.1:4173/` and serves only the fixed embedded routes.
- [ ] No runtime path reads from `design/`, touches the filesystem, or invokes a shell.
- [ ] The full five-step flow, settings mode, reset, EN/ES, themes, avatars, options, and authorization behave as described.
- [ ] `docs/installer-demo.md` contains both English and Spanish documentation.

### Next step

Run the demo locally and compare each state against `design/installer/01-demo.html`. The simulation is intentionally non-destructive; a real provisioning engine is out of scope for this demo.

---

## Español

Esta carpeta incluye un binario Rust sin dependencias que sirve una demo interactiva y bilingüe del instalador en `http://127.0.0.1:4173/`. Recorre los cinco pasos del instalador y el modo de ajustes posteriores del artboard `design/installer/01-demo.html`, mientras Rust calcula el plan de instalación simulado. No se instala nada, no se ejecuta ningún comando y no se escribe nada en el equipo.

### Ruta rápida

1. Compila y ejecuta la demo desde la raíz del repositorio:

   ```bash
   cargo run --offline
   ```

   El binario escucha únicamente en `127.0.0.1:4173` e imprime la URL local.
2. Abre `http://127.0.0.1:4173/` en el navegador.
3. Recorre **Bienvenida → Personaliza → Revisión → Instalación simulada → Listo**.
4. Opcional: en el paso final, abre **Ajustes**, cambia cualquier opción y pulsa **Guardar y volver**; usa **Reiniciar demo** para volver al estado inicial.

### Qué cubre la demo

| Área | Comportamiento |
|------|----------------|
| Idioma | Interfaz completa en español / inglés; el idioma actualiza la interfaz y el plan calculado por Rust. Los botones de idioma se bloquean durante la instalación simulada. |
| Avatares | Cuatro compañeros (Byte, Kernel, Tuxy, Orla) con rol, cita, etiqueta y habilidades localizados. Los retratos se extrajeron del artboard a `web/assets/avatar-*.png`. |
| Temas | `medianoche` (oscuro por defecto), `aurora` (claro) y `brasa` (oscuro cálido), aplicados al instante a toda la interfaz. |
| Opciones del plan | Distribución (`ubuntu`, `debian`, `fedora`) y componentes opcionales (`stack`, `terminal`, `dotfiles`, `containers`). Los cambios invalidan la autorización y recargan el plan desde Rust. |
| Revisión | Muestra avatar, tema, distribución, chips de opcionales, orden de componentes, cantidad y minutos estimados. La autorización es obligatoria antes de instalar. |
| Instalación simulada | Barra de progreso animada, estado por componente y registro simulado con marcas de tiempo. No se ejecuta ningún comando. El idioma no se puede cambiar durante este paso. |
| Informe final | Lista el plan resuelto, el tiempo simulado, la cantidad de componentes y el resumen de avatar/perfil. |
| Ajustes y reinicio | El paso final puede reabrir el panel de personalización como ajustes; guardar vuelve al informe y reiniciar restaura el estado inicial de la demo. |
| Adaptable y accesible | Respeta los cortes del artboard (920px, 760px, 440px), foco de teclado, semántica de radios/casillas, regiones en vivo y reducción de movimiento. |

### Arquitectura

| Tema | Decisión |
|------|----------|
| Ejecutable | Un único binario Rust sin crates externos (solo `std`). |
| Servidor HTTP | `std::net::TcpListener` limitado a loopback, con un respondedor GET mínimo y un hilo corto por conexión. |
| Rutas fijas | `/`, `/styles.css`, `/app.js`, `/assets/app-icon.svg`, `/assets/avatar-{byte,kernel,tuxy,orla}.png` y `/api/plan`. Cualquier otra ruta devuelve `404`; los métodos distintos de GET devuelven `405`. |
| Recursos embebidos | Todos los archivos servidos se compilan en el binario con `include_str!` / `include_bytes!`. No hay acceso al sistema de archivos en tiempo de ejecución, ni ejecución de shell, ni dependencia de `design/` al compilar o ejecutar. |
| Motor del plan | `GET /api/plan?distro=ubuntu&prefs=stack,terminal,dotfiles&lang=es` se analiza y resuelve en Rust: componentes activos, orden, minutos, textos y líneas de registro localizados, y nombre de la distribución. Valores inválidos de `distro`, `lang` o preferencias devuelven `400` con un error JSON. |
| Cabeceras de seguridad | Las respuestas incluyen `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` y una Content Security Policy restrictiva del mismo origen. |
| Frontend | `web/index.html`, `web/styles.css` y `web/app.js`; sin framework, sin scripts/estilos en línea y sin retratos base64 incrustados. |
| Documentación | Este archivo documenta la demo en inglés y español. |

### Contrato de la API

`GET /api/plan?distro=<id>&prefs=<csv>&lang=<es|en>`

- `distro`: `ubuntu` (por defecto), `debian` o `fedora`.
- `prefs`: subconjunto separado por comas de `stack`, `terminal`, `dotfiles`, `containers`. Si se omite se usan `stack,terminal,dotfiles`; un valor vacío significa sin componentes opcionales.
- `lang`: `es` (por defecto) o `en`.
- Respuesta: JSON con `lang`, `distro` (`id`, `label`, `wsl`), `total_mins` e `items` (`id`, `title`, `sub`, `tag`, `mins`, `cmd`, `done`).

### Verificación

```bash
cargo test --offline
cargo build --offline
```

`cargo test --offline` cubre el motor Rust del plan (orden, traducciones, distribuciones, componentes opcionales, minutos, validación) y las rutas HTTP embebidas sobre loopback.

### Lista de comprobación

- [ ] `cargo test --offline` pasa y `cargo build --offline` compila.
- [ ] El servidor corre en `http://127.0.0.1:4173/` y solo sirve las rutas fijas embebidas.
- [ ] Ninguna ruta de ejecución lee de `design/`, toca el sistema de archivos ni invoca una shell.
- [ ] El flujo completo de cinco pasos, ajustes, reinicio, EN/ES, temas, avatares, opciones y autorización se comportan como se describe.
- [ ] `docs/installer-demo.md` contiene documentación en inglés y en español.

### Siguiente paso

Ejecuta la demo en local y compara cada estado con `design/installer/01-demo.html`. La simulación es intencionalmente no destructiva; un motor real de aprovisionamiento queda fuera del alcance de esta demo.
