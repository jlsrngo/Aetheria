# Aetheria 1:1 Blender 5.3.1 Oracle E2E Suite

This directory organizes **1:1 Oracle** test runners against **Blender 5.3.1** (`BLENDER_BIN=.cache\blender\blender-5.3.1-windows-x64\blender.exe`) by domain subfolder so every parity claim can be independently reproduced and verified.

## Prerequisites
- Run from Windows PowerShell at the repository root (`f:\JS\Aetheria`).
- Ensure the pinned Blender 5.3.1 binary is installed:
  ```powershell
  node scripts/ensure-blender-bin.mjs --install
  ```

## Domain Subfolders
| Domain | Runner Script | Source Generator / Oracle | Rust Test Targets |
|---|---|---|---|
| **Grease Pencil (2D/3D)** | [`grease_pencil/run.ps1`](grease_pencil/run.ps1) | `benchmarks/gp_parity/generate_blender_gp_fixtures.py` (59 scenarios) | `scene-core --test gp_blender_parity`, `gp_parity_harness`, unit `grease_pencil` |
| **Geometry** | `geometry/run.ps1` *(pending domain re-verification)* | `scripts/generate-blender-golden.py` | `geometry --test blender_golden -- --ignored` |
| **Shading & Material** | `shading/run.ps1` *(pending domain re-verification)* | `scripts/generate-blender-shading-golden.py` | `scene-core --test blender_shading_golden -- --ignored` |
| **Audio & Loudness** | `audio/run.ps1` *(pending domain re-verification)* | `core/scene-core/tests/audio_blender_parity_e2e.rs` | `scene-core --test audio_blender_parity_e2e` |

> **Note:** Original generator scripts in `benchmarks/gp_parity/` and `scripts/` remain in place so `.github/workflows/ci.yml` paths stay intact; `e2e/oracle/<domain>/` provides the unified entry point for re-verification.
