# Fase 8 — Motion Graphics dan Visual Motion

> **Dependensi:** audit Universal Motion/effects/render. Satu runtime dan kontrak kecuali audit membuktikan batas teknis nyata.

## Kapabilitas sasaran

Shape/SVG/path/text/layer/mask animation, kinetic typography, transitions, morphing, parallax/depth, motion blur, temporal effects. Integrasikan dengan Universal Motion, effects, renderer/compositor dan timeline yang ada; jangan membuat motion runtime kedua.

## Desain

Petakan property/channel graphics ke kontrak motion yang sama dengan domain-specific validation. Definisikan coordinate space, units, interpolation, easing, compositing order, text/font fallback, path topology untuk morph, serta serialization/versioning. Shader arbitrary dari LLM bukan bagian kontrak.

## Validasi

Fixtures untuk path, text transition, masks, parallax, morph valid/invalid, motion blur dan effects. Uji timeline/graph/dope-sheet edit, preview/export consistency, performance dan project migration. Bandingkan render nyata.

## Acceptance

- [ ] Animasi graphics dievaluasi oleh runtime existing.
- [ ] Tidak ada duplicate scheduler/evaluator.
- [ ] Timeline scrub/preview/render konsisten.
- [ ] Invalid path/morph/font ditangani eksplisit.
- [ ] Existing effects/compositor dan project format tetap kompatibel.
