---
title: Provisioning engine — analysis, traceability and proposed architecture
owner: TBD (project maintainers)
sources:
  - docs/11-aprovisionamiento.md
  - docs/installer-demo.md
  - src/lib.rs
  - src/main.rs
  - web/index.html
  - web/app.js
  - Cargo.toml
  - design/installer/handoffs.json
verified: TBD
status: draft
---

# Provisioning engine — analysis, traceability and proposed architecture

## English

**Answer first.** The manual (Volumes I and II, kept privately outside the repository) is a coherent reference specification, but it is not a certified installer, and the repository currently ships only a simulated installer demo. This folder records the full manual analysis, the requirement → recipe → output → acceptance test → status matrix, a proposed Rust engine architecture, and the gaps, contradictions, safe resolutions, open decisions and staged first vertical slice. No UI or source code was changed.

### Status and evidence labels

- **Manual V/C/P** are the manual's own evidence labels (§0.1): `[V]` owner-reported evidence, `[C]` reference configuration without complete acceptance proof, `[P]` pending module. They are **not** acceptance-test results.
- **Validation** in the matrix is separate: `none`, `owner-V` (named by the manual, not re-run here), `ref-C`, `planned-P`, or `demo-sim` (the working-tree demo simulates the step without executing it).
- **Actual repo** is the uncommitted working tree: `HEAD b21d103` contains only `README.md`; the demo, web UI, `docs/*.md`, design files and this task file are uncommitted (intent-to-add, no verified commit). Do not read this as a verified commit.
- The private manual volumes are cited by chapter (`Volume I §x`, `Volume II §x`), never linked or copied. No personal data or raw local content is reproduced.

### Quick path

1. Read [`traceability.md`](traceability.md) for §§0–17 coverage (subsections included) and the status of every requirement.
2. Read [`architecture.md`](architecture.md) for the proposed Rust boundaries, state flow, failure/recovery, trust/authorization and acceptance gates.
3. Read [`gaps-and-decisions.md`](gaps-and-decisions.md) for contradictions, safe resolutions, open decisions and the staged first vertical slice.
4. Read [`verification.md`](verification.md) for reproducible checks, read ranges, limitations and S1–S3 coverage.

### Proposed ID scheme used in the matrix

- Profiles from §1.2 / §15.1 (provisional `@1`): `profile.wsl-base@1`, `profile.devtop@1`; same pattern for `profile.minimal@1`, `profile.dotnet@1`, `profile.frontend@1` and optional profiles.
- Manager/engine contracts from §§15–17: `mgr.acceptance@1`, `mgr.actions@1`, `mgr.apply@1`, `mgr.backup@1`, `mgr.catalog@1`, `mgr.detect@1`, `mgr.diagnostics@1`, `mgr.exec@1`, `mgr.export@1`, `mgr.guide@1`, `mgr.idempotency@1`, `mgr.import@1`, `mgr.journal@1`, `mgr.lock@1`, `mgr.plan@1`, `mgr.profile-resolve@1`, `mgr.rollback@1`, `mgr.security@1`, `mgr.shortcuts@1`, `mgr.shortcuts-catalog@1`, `mgr.store@1`, `mgr.update@1`, `mgr.verify-real-equipment@1`, `mgr.widget@1`.
- Manifest component IDs from §15.4 (provisioning recipes): `wsl2@1`, `ubuntu@1`, `linux-base@1`, `homebrew@1`, `nerd-font@1`, `ghostty@1`, `gentle-shell@1`, `gentle-shell-gpui@1`, `gentle-ai@1`, `opencode@1`, `bash-devtop@1`, `cli-devtop@1`, `git-devtop@1`, `nvm@1`, `node@1`, `dotnet@1`, `nvim-portable@1`, `nvim-devtop@1`, `treesitter@1`, `mason@1`, `lsp-roslyn@1`, `lsp-frontend@1`, `formatters@1`, `dap-dotnet@1`, `dap-frontend@1`, `test-dotnet@1`, `windows-cleanup@1`, `windows-privacy@1`, `dotnet8@1`, `bun@1`, `python@1`, `go@1`, `rust@1`, `sql@1`, `http-client@1`, `docker@1`, `kubernetes@1`.
- Supporting proposals referenced by the matrix: `windows-preflight@1`, `windows-restore@1`, `wsl-resources@1`, `wsl-conf@1`, `distro-backup@1`, `fzf-devtop@1`, `starship@1`, `lsp-common@1`, `lab-dotnet@1`, `lab-frontend@1`, `lab-frameworks@1`, `test-frontend@1`, `dashboard@1`, `dotnet-advanced@1`, `benchmark@1`. All are **proposed** with provisional `@1`, not implemented.

### Doc map

| File | Purpose |
|---|---|
| [`traceability.md`](traceability.md) | Single bilingual matrix: §§0–17 + normative scope → proposed recipe → output/file → acceptance test → manual state / actual repo / validation |
| [`architecture.md`](architecture.md) | Proposed Rust boundaries, state machine, failure/recovery, trust/authorization, acceptance gates (grounded in manual §§15–17, not code) |
| [`gaps-and-decisions.md`](gaps-and-decisions.md) | Actual-vs-proposed gaps, contradictions, safe resolution, open decisions, staged first vertical slice |
| [`durable-core.md`](durable-core.md) | Implemented G2 library: flow, guarantees and limits |
| [`wsl-provisioning.md`](wsl-provisioning.md) | G3 preview: steps for WSL2 and a new distro, and how Windows steps will be recorded |
| [`analysis.md`](analysis.md) | Implemented engine part T5a: read-only analysis of one existing distro (groups, states, versions, origins, notes) |
| [`install.md`](install.md) | Implemented engine part T5b: preview and installation of the missing tools from the official archive |
| [`verification.md`](verification.md) | Reproducible checks, read ranges, limitations, S1–S3 coverage |

## Español

**Respuesta primero.** El manual (Volúmenes I y II, conservados en privado fuera del repositorio) es una especificación de referencia coherente, pero no un instalador certificado, y el repositorio solo contiene una demo simulada del instalador. Esta carpeta recoge el análisis completo del manual, la matriz requisito → receta → salida → prueba de aceptación → estado, una arquitectura propuesta para el motor en Rust, y las lagunas, contradicciones, resolución segura, decisiones abiertas y el primer corte vertical por etapas. No se ha modificado interfaz ni código fuente.

### Etiquetas de estado y evidencia

- **V/C/P del manual** son etiquetas de evidencia del propio manual (§0.1): `[V]` evidencia aportada por el propietario, `[C]` configuración de referencia sin aceptación completa, `[P]` módulo pendiente. **No** son resultados de pruebas de aceptación.
- **Validación** en la matriz es distinta: `none`, `owner-V` (citada por el manual, no re-ejecutada aquí), `ref-C`, `planned-P` o `demo-sim` (la demo del árbol de trabajo simula el paso sin ejecutarlo).
- **Repo actual** es el árbol de trabajo sin commit: `HEAD b21d103` solo contiene `README.md`; la demo, la interfaz web, `docs/*.md`, diseño y esta tarea están sin commitear (intent-to-add, sin commit verificado). No debe leerse como commit verificado.
- Los volúmenes privados del manual se citan por capítulo (`Volumen I §x`, `Volumen II §x`), nunca enlazados ni copiados. No se reproduce ningún dato personal ni contenido local en bruto.

### Ruta rápida

1. Lee [`traceability.md`](traceability.md) para la cobertura de §§0–17 (incluidas subsecciones) y el estado de cada requisito.
2. Lee [`architecture.md`](architecture.md) para los límites Rust propuestos, flujo de estados, fallo/recuperación, confianza/autorización y puertas de aceptación.
3. Lee [`gaps-and-decisions.md`](gaps-and-decisions.md) para contradicciones, resolución segura, decisiones abiertas y el primer corte vertical por etapas.
4. Lee [`verification.md`](verification.md) para comprobaciones reproducibles, rangos leídos, limitaciones y cobertura de S1–S3.

### Esquema de IDs propuesto en la matriz

- Perfiles de §1.2 / §15.1 (`@1` provisional): `profile.wsl-base@1`, `profile.devtop@1`; mismo patrón para `profile.minimal@1`, `profile.dotnet@1`, `profile.frontend@1` y perfiles opcionales.
- Contratos del gestor/motor de §§15–17: `mgr.acceptance@1`, `mgr.actions@1`, `mgr.apply@1`, `mgr.backup@1`, `mgr.catalog@1`, `mgr.detect@1`, `mgr.diagnostics@1`, `mgr.exec@1`, `mgr.export@1`, `mgr.guide@1`, `mgr.idempotency@1`, `mgr.import@1`, `mgr.journal@1`, `mgr.lock@1`, `mgr.plan@1`, `mgr.profile-resolve@1`, `mgr.rollback@1`, `mgr.security@1`, `mgr.shortcuts@1`, `mgr.shortcuts-catalog@1`, `mgr.store@1`, `mgr.update@1`, `mgr.verify-real-equipment@1`, `mgr.widget@1`.
- IDs de componente del manifiesto §15.4 (recetas de aprovisionamiento): `wsl2@1`, `ubuntu@1`, `linux-base@1`, `homebrew@1`, `nerd-font@1`, `ghostty@1`, `gentle-shell@1`, `gentle-shell-gpui@1`, `gentle-ai@1`, `opencode@1`, `bash-devtop@1`, `cli-devtop@1`, `git-devtop@1`, `nvm@1`, `node@1`, `dotnet@1`, `nvim-portable@1`, `nvim-devtop@1`, `treesitter@1`, `mason@1`, `lsp-roslyn@1`, `lsp-frontend@1`, `formatters@1`, `dap-dotnet@1`, `dap-frontend@1`, `test-dotnet@1`, `windows-cleanup@1`, `windows-privacy@1`, `dotnet8@1`, `bun@1`, `python@1`, `go@1`, `rust@1`, `sql@1`, `http-client@1`, `docker@1`, `kubernetes@1`.
- Propuestas de apoyo citadas por la matriz: `windows-preflight@1`, `windows-restore@1`, `wsl-resources@1`, `wsl-conf@1`, `distro-backup@1`, `fzf-devtop@1`, `starship@1`, `lsp-common@1`, `lab-dotnet@1`, `lab-frontend@1`, `lab-frameworks@1`, `test-frontend@1`, `dashboard@1`, `dotnet-advanced@1`, `benchmark@1`. Todas son **propuestas** con `@1` provisional, no implementadas.

### Mapa de documentos

| Archivo | Propósito |
|---|---|
| [`traceability.md`](traceability.md) | Matriz bilingüe única: §§0–17 + alcance normativo → receta propuesta → salida/archivo → prueba de aceptación → estado manual / repo actual / validación |
| [`architecture.md`](architecture.md) | Límites Rust propuestos, máquina de estados, fallo/recuperación, confianza/autorización, puertas de aceptación (basado en el manual §§15–17, no en código) |
| [`gaps-and-decisions.md`](gaps-and-decisions.md) | Diferencias real-vs-propuesto, contradicciones, resolución segura, decisiones abiertas, primer corte vertical por etapas |
| [`durable-core.md`](durable-core.md#núcleo-durable-g2) | Biblioteca G2 implementada: flujo, garantías y límites |
| [`wsl-provisioning.md`](wsl-provisioning.md#wsl2-y-distro-g3) | Vista previa de G3: pasos para WSL2 y una distro nueva, y cómo se registrarán los pasos de Windows |
| [`analysis.md`](analysis.md#análisis-de-una-distro-existente-t5a) | Parte del motor T5a implementada: análisis de solo lectura de una distro existente (grupos, estados, versiones, orígenes, notas) |
| [`install.md`](install.md#instalar-las-herramientas-que-faltan-t5b-parte-del-motor) | Parte del motor T5b implementada: vista previa e instalación de las herramientas que faltan desde el archivo oficial |
| [`verification.md`](verification.md) | Comprobaciones reproducibles, rangos leídos, limitaciones, cobertura de S1–S3 |
