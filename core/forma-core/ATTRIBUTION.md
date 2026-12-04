# Attribution & License Notice — Forma

All Forma crates and grammar/WASM assets vendored into AetheriaNexus originate from [wrong-nebula/forma](https://github.com/wrong-nebula/forma) (upstream `v0.4.5`, commit `91b530c`) under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**.

## Adopted Upstream Crates & Assets

- `core/forma-core/` (from `crates/forma-core`): Geometry kernel (`PolyMesh`, primitives, curves, boolean CSG, deform, remesh, UV/UV-policy, semantic selectors, spatial clearance/contact, `features.rs` compiler, `MeshInvariants`, `Scene` transactional state, GLB/OBJ/STL/STEP/3MF import/export, `render.rs`). License: [`core/forma-core/LICENSE`](./LICENSE).
- `core/forma-lang/` (from `crates/forma-lang`): `Forma-Pipe` (`Dialect::Pipe`) and `Forma-Compact` (`Dialect::Compact`) parsers/evaluators, progressive disclosure specs (`SPEC_PIPE`, `SPEC_COMPACT`, `SPEC_PIPE_GBNF`), plus extracted pure-Rust `workflow.rs` (`eval_with_critique`, `inspect_route`, `tx_dispatch`, `export_target_bytes`, `process_mesh_bytes`, `inspect_mesh_bytes`).
- `core/forma-print/` (from `crates/forma-print`): Pure-Rust 3D printability DFM library (9 checks, BVH, printer/material profiles, orientation optimizer, diagnostic heatmap, `.3mf` & mm `.step` exporters), excluding standalone binary/stdio MCP wrappers (`main.rs`, `mcp.rs`, `cli_and_mcp.rs`).
- `core/forma-wasm/` (from `crates/forma-wasm`): WebAssembly browser library compiling Forma (`forma-core` + `forma-lang`) to `apps/public/wasm/forma.wasm`, wrapped by `apps/src/lib/forma/` (`edge.mjs`, `forma.worker.ts`, `workerClient.ts`).
- `grammar/forma_pipe.gbnf` (from `grammar/forma_pipe.gbnf`): Context-free GBNF grammar for constrained LLM generation.
- `docs/references/forma/` (from upstream `SKILL.md`, `AGENTS.md`, `docs/explanation/architecture.md`): Provenance & design reference.

## Integration Boundaries

- Native Rust adapter: [`core/aetheria-rig/src/parametric/forma_bridge.rs`](../../core/aetheria-rig/src/parametric/forma_bridge.rs)
- LLM Artist & tools: [`core/aetheria-engine/src/studio/artist_3d.rs`](../../core/aetheria-engine/src/studio/artist_3d.rs), [`core/aetheria-engine/src/tool/rig_studio.rs`](../../core/aetheria-engine/src/tool/rig_studio.rs), [`core/aetheria-engine/src/tool/mesh_process.rs`](../../core/aetheria-engine/src/tool/mesh_process.rs)
- Browser WebWorker runtime: [`apps/src/lib/forma/workerClient.ts`](../../apps/src/lib/forma/workerClient.ts) & [`apps/public/wasm/forma.wasm`](../../apps/public/wasm/forma.wasm)
- No external CLI, MCP server, HTTP daemon, Blender, or Remotion binaries are required at runtime.
