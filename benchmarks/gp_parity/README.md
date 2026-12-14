# Grease Pencil Parity Benchmarks (M0 Harness)

Isolated outside engine crates (`AGENTS.md` §1 rule 4). Used only by `core/scene-core/tests/gp_parity_harness.rs`.

## Regenerating Golden Reference from Blender `065ab41f`

When Blender is installed (`BLENDER_BIN` or on `PATH`), run:

```powershell
blender --background --python benchmarks/gp_parity/generate_blender_gp_fixtures.py -- --out benchmarks/gp_parity/golden
```

This exports numeric GPv3 JSON fixtures (`*.json`) and EEVEE golden renders (`*.png`) for comparison against `gp_parity_harness.rs`.
When `BLENDER_BIN` / golden PNGs are absent on a dev machine, `gp_parity_harness.rs` still validates deterministic Blender `065ab41f` analytic function fixtures and GPU-vs-CPU perceptual parity (`SSIM` and `CIEDE2000 ΔE`).
