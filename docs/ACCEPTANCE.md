# Kernel Enhancement & Acceptance Contract

**Document type:** Governance & kernel change-control policy  
**Status:** Active  
**Owner:** Core Architecture & Subsystem Maintainers  

## 1. Purpose

This document defines Aetheria’s review and acceptance process for all algorithmic upgrades and behavioral changes inside the core engines (`core/forma-core`, `core/hullyeah-core`, `core/bonedry-*`, `core/rig-core`, `core/motion-core`, `core/material-core`, `core/jolteon-*`, and `core/aetheria-render`).

Its goal is twofold:
1. **Eliminate permanent `enhanced/` side-by-side splits:** improvements belong directly inside the authoritative core modules rather than accumulating in parallel overlay folders.
2. **Require direct human before-vs-after validation:** no enhancement is accepted into core solely because tests compile or an agent claims improvement — every change must demonstrate its exact visual, geometric, and performance difference against the current baseline and receive direct human sign-off.

---

## 2. Core Policy: No Permanent `enhanced/` Split

Historically, `core/forma-core/src/enhanced/*` existed to isolate Aetheria upgrades from `wrong-nebula/sculta` upstream syncs. Going forward:

1. **No new `enhanced/` directories or duplicate solver paths:** Do not create `enhanced/`, `v2/`, or parallel `KernelProfile` forks in any crate.
2. **Patch the authoritative owner directly (via gated review):** Every fix or capability upgrade targets the single authoritative implementation defined in [ARCHITECTURE.md](ARCHITECTURE.md).
3. **Staging is temporary, core is singular:** While an enhancement is under evaluation, it lives in an isolated branch/worktree (or a strictly temporary A/B comparison harness for generating before-vs-after evidence). Once accepted, only the validated core path ships.

---

## 3. Staged Review & Promotion Workflow

All kernel enhancements follow a strict five-stage pipeline:

```text
[1. Isolated Patch] -> [2. Automated Gates] -> [3. Before/After Diff Package] -> [4. Direct Human Visual & Metric Review] -> [5. Direct Core Merge]
```

### Stage 1 — Isolated Patch Against the Owning Crate
- Implement the candidate change directly against the owning module in an isolated branch or `git worktree`, touching only the minimum code required.
- Preserve all external contracts (`ConstructionIr`, `Forma-Pipe`, `Rig-Pipe`, `Universal Motion IR`, `Material IR`, `grammar/*.gbnf`) unless an explicit architecture change is approved.

### Stage 2 — Automated Engineering & Determinism Gates
Before human review, the patch must pass locally:
- `cargo check --workspace --tests`
- Relevant crate unit, invariant, and lint suites (`cargo test -p <crate>`, `core/forma-core/src/verify.rs`, `bonedry-lint`, `bonedry-bind::skin_metrics`)
- Determinism & safety checks (no panics, no NaNs, zero non-manifold regressions, workspace isolation intact)

### Stage 3 — Mandatory Before-vs-After Evidence Package
The author (agent or developer) must run the **exact same canonical inputs/prompts/fixtures** on both:
- **Before (Baseline):** current `main` core implementation
- **After (Candidate):** proposed enhancement

Submitting an enhancement with only "After" screenshots or prose claims is invalid.

### Stage 4 — Direct Human Validation Gate
A human maintainer directly inspects the Before-vs-After visual renders, wireframe/topology overlays, deformation poses, and numerical metric deltas:
- Confirm the intended visual/structural improvement is visibly real.
- Confirm no unintended regressions appeared (silhouette drift, UV distortion, volume collapse, shader artifacts, or excessive polycount/latency).
- Explicitly approve or request revision. **Agents may never self-approve or silently promote their own enhancements into core.**

### Stage 5 — Direct Promotion into Core
- Upon human sign-off, merge the patch directly into the owning core module on `main`.
- Remove any temporary A/B comparison toggle or staging wrapper so the core remains singular and readable.

---

## 4. Mandatory Before-vs-After Comparison Standard

Every enhancement submission must document **what changed between Before and After** using both visual artifacts and objective metrics appropriate to its subsystem:

| Subsystem | Required Visual Evidence (Before vs. After) | Required Quantitative Delta (Before vs. After) |
|---|---|---|
| **Geometry & Conditioning** (`forma-core`, `hullyeah-core`) | Side-by-side `quad` studio views + close-up wireframe/topology views of edited regions | Watertightness (`WT`), non-manifold count (`NM=0`), face/vertex count, Chamfer/IoU or curvature/crease error, UV overlap/packing efficiency, eval time (`ms`) |
| **Rigging & Skinning** (`bonedry-*`, `rig-core`) | Rest pose + extreme stress poses (squat, overhead reach, torso twist, facial expressions) | `bonedry-bind::skin_metrics` scores (volume preservation, weight smoothness, bone leakage), `bonedry-lint` warnings, bind/eval time |
| **Motion & Physics** (`motion-core`) | Multi-frame filmstrip / contact-zone views (foot contact, cloth/hair drape, ragdoll) | Penetration depth, foot-skate / drift delta, fixed-step stability (`dt = 1/60s`), step time (`ms`) |
| **Material & Lookdev** (`material-core`) | Side-by-side lit material spheres + UV baked maps (`albedo`, `normal`, `orm`, `sdf`) | Bake time (`ms`), texel seam/dilation coverage, sRGB/linear validation, memory footprint |
| **Rendering** (`aetheria-render`, `jolteon-cpu`) | Identical camera & scene renders comparing `aetheria-render` (`wgpu`) and `jolteon-cpu` oracle | Frame time (`ms`), outline/shadow artifact check, color-space/tonemapping parity |

Every submission must include a concise **Delta Summary** answering:
1. **What changed in behavior/math?** (1–3 sentences referencing exact modules/functions)
2. **What improved visually and numerically?** (exact Before → After numbers and rendered image paths)
3. **What trade-offs or edge cases exist?** (e.g., face count increase, CPU cost delta, or known limits)

---

## 5. Direct Human Sign-Off & Rejection Criteria

### Sign-Off Record
Accepted enhancements record explicit human review provenance in the commit/PR or verification log:

```text
Enhancement-Scope: <crate/module>
Baseline-Compare: <baseline commit/metric summary> -> <candidate metric summary>
Visual-Validated-By: <Human Reviewer Name>
```

### Automatic Rejection Criteria
An enhancement **must be rejected** (not merged to core) if any of the following apply:
1. Missing Before-vs-After comparison on identical inputs.
2. Visual improvement cannot be verified directly by a human reviewer (e.g., metrics-only claim without renders, or renders without baseline).
3. Introduces a new `enhanced/` folder, hidden fallback template, or competing solver outside the authoritative owner.
4. Breaks determinism, watertight/manifold invariants, or external LLM/IR contracts (`grammar/*.gbnf`).
5. Exceeds performance or face-budget regressions without explicit human waiver.

---

## 6. Retirement Path for Existing `enhanced/` Modules

Existing modules in `core/forma-core/src/enhanced/*` are grandfathered only until audited and promoted into core:

1. **Freeze growth:** No unrelated new features may be added to `src/enhanced/` just to bypass core review.
2. **Module-by-module promotion:** As Aetheria consolidates `core/forma-core` (moving toward unified `core/geometry/` per architecture consolidation), each `enhanced/*` capability (`loft`, `sheet`, `remesh`, `boolean`, `repair`, `sdf`, `sweep`, `surfaces`, `surface_signals`, `bvh`, `tangents`, `transfer`, `uv_gbuffer`, `quality`) is promoted into the core module only after a Before-vs-After human validation check confirms superiority and stability over the legacy baseline.
3. **Decommission switch:** Once all capabilities pass validation and are promoted directly into core, remove `KernelProfile::Upstream` vs `KernelProfile::Enhanced` branching and delete the `src/enhanced/` directory cleanly.

---

## 7. Governing Rule

**Core accepts only proven, human-validated upgrades — never permanent `enhanced/` workarounds.** Every change must show exact Before-vs-After visual and numerical differences and receive direct human sign-off before becoming authoritative core behavior.
