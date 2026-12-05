# Attribution & License Notice — Forma

Generated automatically by `scripts/forma-sync.mjs` from `core/forma-upstream.lock.json`.

- **Upstream Repository:** https://github.com/wrong-nebula/forma.git
- **Pinned Commit SHA:** `5cecae80d791c63d0e9524996b51a3183d6f472c`
- **Crate Version:** `0.4.2`
- **License:** GNU General Public License v3.0 or later (`GPL-3.0-or-later`, see [`LICENSE`](./LICENSE))

## Vendored Crates

| Crate | Total Files | Identical | Patched | Overlay |
|---|---:|---:|---:|---:|
| `forma-core` | 37 | 33 | 1 | 3 |
| `forma-lang` | 13 | 10 | 1 | 2 |
| `forma-print` | 10 | 8 | 2 | 0 |
| `forma-wasm` | 2 | 1 | 1 | 0 |

## Saved Patches (`core/forma-patches/`)

- `core/forma-patches/forma-core/src/lib.rs.patch`: Expose pub mod verify overlay in forma-core crate root.
- `core/forma-patches/forma-lang/src/lib.rs.patch`: Expose pub mod workflow overlay in forma-lang crate root.
- `core/forma-patches/forma-print/Cargo.toml.patch`: Local patch on forma-print/Cargo.toml
- `core/forma-patches/forma-print/src/lib.rs.patch`: Gate wasm32-incompatible IO/render/export helpers under cfg(not(target_arch = "wasm32")).
- `core/forma-patches/forma-wasm/src/lib.rs.patch`: Add forma_session_verify_quality export on top of upstream WASM FFI.

## Registered Aetheria Overlays

- `core/forma-core/ATTRIBUTION.md`: Generated upstream provenance and divergence ledger notice.
- `core/forma-core/LICENSE`: Upstream GPL-3.0-or-later LICENSE copied from upstream repository root.
- `core/forma-core/src/verify.rs`: Pure-Rust geometric verification (Chamfer, IoU, sliceability, UV overlap) ported from Forma bench scripts for native/WASM without Python.
- `core/forma-lang/src/workflow.rs`: Pure-Rust in-process workflow adapters (eval_with_critique, inspect_route, tx_dispatch, export/process/inspect) verified against forma-cli/mcp/server.
- `core/forma-lang/tests/canonical_tasks_and_cegar.rs`: Aetheria integration tests verifying canonical Forma-Pipe tasks and CEGAR workflow loops.
