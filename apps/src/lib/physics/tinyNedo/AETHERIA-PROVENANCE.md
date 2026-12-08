# tinyNeDO Provenance & Adoption Record

- **Upstream Repository:** `https://github.com/wrong-nebula/tinyNeDO`
- **Pinned Commit:** `7e0f80577c93d63c5cb5951d7b4c3e28057270ac` (audited from `2299e4cf`; upstream commits `2299e4c..7e0f805` added native C++/Vulkan demo & `tinynedo-three` npm packaging with zero diff in vendored `engine.ts`, `shaders/*.wgsl`, or `weights/`)
- **License:** Apache License 2.0 (see `LICENSE` and `NOTICE`; compatible with Aetheria GPL-3.0-or-later)
- **Role in Aetheria:** Optional WebGPU soft-body / cloth simulation backend behind `SoftBodyAdapter` (`apps/src/lib/physics/tinyNedoAdapter.ts`), consuming `ClothBindingSpec` and per-frame kinematic bone pins + capsule colliders produced by `UnifiedScene` (`core/aetheria-engine/src/studio/unified_scene.rs`) and `motion-core::xpbd_softbody`.
- **Vendored Runtime Files:**
  - `apps/src/lib/physics/tinyNedo/engine.ts` (`TinyNedoWebGPUSolver`)
  - `apps/src/lib/physics/tinyNedo/shaders/*.wgsl` (7 WGSL compute/render shaders)
  - `apps/src/lib/physics/tinyNedo/weights/tiny_nedo_v2_w32.{f16.bin,f32.bin,manifest.json}` (45.1 KB f32 / 22.5 KB f16 weights)
