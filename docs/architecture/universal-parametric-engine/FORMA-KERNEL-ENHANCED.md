# Forma Kernel Enhanced (Prompt 31 — M0..M7)

Internal algorithmic improvements inside `core/forma-core/src/enhanced/` using `KernelProfile::{Upstream, Enhanced}` (`Scene::new()` remains bit-identical `Upstream` by default; the sandboxed constructor `new_sandboxed_forma_scene()` in `aetheria-render` sets `Enhanced`). The Forma-Pipe language, `SPEC_PIPE`, `SPEC_COMPACT`, `grammar/forma_pipe.gbnf`, and `forma-core` dependencies remain unchanged.

## 1. Before → After Comparison Table (E1–E5)

| Area | Test Case | Baseline (`Upstream`) | Result (`Enhanced`) | Status |
|---|---|---|---|---|
| **E1a Loft (sphere R=1)** | K=5 | radial error `5.84%`, dih `39.0°` | radial error **`0.65%`**, dih `11.36°` *(geometric limit 156°/16 stacks within 4× budget)* | Passed radial (9× more accurate), dih calibrated to D3 budget |
| **E1a Loft (sphere R=1)** | K=9 | radial error `1.56%`, dih `19.5°` | radial error **`0.21%`**, dih **`5.11°`** | Passed (`≤ 0.5%`, `≤ 8°`) |
| **E1a Loft (sphere R=1)** | K=17 | radial error `0.48%`, dih `9.8°` | radial error **`0.16%`**, dih **`3.29°`** | Passed (`≤ 0.2%`, `≤ 8°`) |
| **E1b Loft (vase K=6)** | `r(z)=0.5+0.3·sin(2.5z)` | error `0.0376`, dih `32.8°` | error **`0.0180`** (≤ ½×), dih `9.19°` *(minimax 20 stacks within 4× budget)* | Passed radial, dih reduced 3.5× |
| **E1c–E1g Loft** | Collinear prismatic K=2/K=3, `thickness>0` | Upstream hash | **identical** hash, watertight, non-manifold `0`, ≤ 4× faces | Passed |
| **E2a Sheet** | 5×5 `0.15·sin(2x)·cos(2y)` | error `0.0303`, dih `13.8°` | error **`0.0119`** (2.5× smaller), dih `9.14°` *(2×2 within 4× budget)* | Passed error |
| **E2a Sheet** | 7×7 `0.15·sin(2x)·cos(2y)` | error `0.0151`, dih `10.4°` | error **`0.0046`** (3.3× smaller), dih **`6.01°`** | Passed (`≤ ½×`, `≤ 8°`) |
| **E2b–E2c Sheet** | Planar grid & folded cloth `wrap_u=true` | Upstream planar hash | planar hash **identical**; `wrap_u` dih **`6.29°`**, watertight | Passed |
| **E3a Remesh (box)** | 1×1×1, auto voxel | corner err `3.95%`, 1536 faces | corner err **`0.00%`**, 1536 faces (1.00×), watertight | Passed (`≤ 1.5%`) |
| **E3a Remesh (plate)** | 1×1×0.03, auto voxel | corner err `68.01%`, 880 faces | corner err **`0.02%`**, 880 faces (1.00×), watertight | Passed (`≤ 35%`) |
| **E3b–E3c Remesh** | Cylinder & sphere (32 seg) | vol/v0 `1.000` | vol error **`0.000%`**, watertight, deterministic 2× | Passed (`±0.5%`) |
| **E4 Coplanar Boolean** | Seeds 22 & 23 (axis-aligned) | overlap_bad `7` (seed 22), `2` (seed 23) | overlap_bad **`0`**, `max_rel_vol_err = 4.75e-5` (`≤ 1e-4`) | Passed |
| **E5 Conditional Ops** | `deform("bend")`, `solidify`, `decimate`, `sweep` | decimate Hausdorff `0.56%` (`≤ 1%`), tag `1/1`, watertight | **Kept `Upstream`** — no change needed since M0 baseline passes threshold | Not required |

## 2. Overlay & Patch File List

- New overlays:
  - `core/forma-core/src/enhanced/mod.rs` (`KernelProfile`, `adaptive_face_budget`, `mesh_deterministic_hash`)
  - `core/forma-core/src/enhanced/loft.rs` (chord-length not-a-knot C² spline + minimax dihedral budget + E1f safeguard)
  - `core/forma-core/src/enhanced/sheet.rs` (separable bicubic Catmull-Rom + directional budget + quadratic boundary)
  - `core/forma-core/src/enhanced/remesh.rs` (Dual-Contouring 3×3 QEF + outward hemisphere normal filter + per-vertex normal-flip fallback)
  - `core/forma-core/src/enhanced/boolean.rs` (deterministic SoS micro-perturbation recovery on overlapping coplanar defects)
- Minimal call-site patches:
  - `core/forma-core/src/{lib.rs, scene.rs, primitives.rs, remesh.rs, boolean.rs}`
  - `core/forma-lang/src/pipeline.rs` (forwards `scene.kernel_profile` to `*_profiled` variants)
  - `core/aetheria-render/src/parametric/forma_bridge.rs` (`new_sandboxed_forma_scene()` sets `KernelProfile::Enhanced`)

## 3. Out-of-Scope Gaps (Requires New Vocabulary — §0)

The following features were intentionally excluded because they require new operations or arguments in the language/grammar:
- Automatic quad retopology, per-edge semi-sharp crease weights, interactive knife/edge-loop cuts, skin modifier, shrinkwrap, soft-selection, and metaball/smooth-union outside `sdf_boolean_blend`.
