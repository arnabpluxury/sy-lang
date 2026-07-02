# Sy-Lang Upcoming Update Roadmap (v1.1)

## CLI / Developer Experience
- **HUD polish**: consistent box/grid alignment across build/dev, stable widths, clearer labels.
- **Help UX**: richer examples, command ordering, and concise subcommand descriptions.
- **Diagnostics**: `sy doctor` (env + paths + permissions), `sy info` (toolchain + project info).

## Compiler (syc)
- **Phase stats**: keep expanding timing breakdown (parsing, pages, apis, wasm emit) and file lists.
- **Better errors**: span-aware diagnostics (file/line/col) for SyX/SyT parsing.
- **Incremental builds**: cache AST + render outputs keyed by file hashes.

## Runtime (syrt)
- **Structured logs**: stable log schema for CLI parsing (request id, latency, status).
- **Request latency**: measure end-to-end durations for PAGE/API/STATIC.
- **Optional proxy metrics**: capture upstream status/latency when proxying `/api/*`.

## Stdlib
- **@sy/web**: core UI primitives + layout components.
- **@sy/http**: routing helpers, JSON helpers, common responses.
- **@sy/fs**: safe file utilities for tooling.

## Packaging / Installer
- **Versioned releases**: ensure `sy/syc/syrt` and installers share one version.
- **MSI/Inno parity**: keep both outputs in sync and tested.
