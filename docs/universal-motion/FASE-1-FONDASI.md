# Fase 1 — Stabilkan Fondasi Universal Motion (`aetheria-motion`)

Dokumen ini mencatat fondasi Fase 1 (Area A, B, dan C): pemisahan kontrak Universal Motion JSON dari `aetheria-rig`, penyatuan registry channel data-driven, dan penyatuan interpolator deterministik.

## 1. Crate Independen `core/aetheria-motion`
Untuk mencegah Universal Motion semakin terikat pada `core/aetheria-rig`, kontrak dan evaluator dasar kini berada di crate murni-CPU `core/aetheria-motion` (tanpa dependensi GPU/Tokio):
- [contract.rs](../../core/aetheria-motion/src/contract.rs):
  - Skema kanonik `"aetheria.universal-motion/v1"` (`schemaVersion: 1`) dengan entitas terstandar: `actors`, `objects`, `cameras`, `timeline`, `channels`, `actions`, `targets`, dan `domains` (`rig | object | camera | html2d | svg | text | shape | effects`).
  - Memisahkan instruksi semantik (`UniversalAction` + `UniversalTarget`) dari transform tingkat rendah (`TransformSpec`).
  - Migrasi otomatis `migrate_universal_motion_json` (v0/`RigFilmSpec`-shaped `stage.props` & `camera` → v1) serta validasi penuh `[PERIKSA]` untuk koordinat path, offset attachment, timing, dan referensi target.
- [registry.rs](../../core/aetheria-motion/src/registry.rs):
  - `ChannelRegistry` terpadu untuk channel bawaan (`rig`, `object`, `camera`, `html2d`, `effects`) maupun custom channel dengan metadata lengkap (`valueType`, `domain`, `min`, `max`, `default`, `unit`, `wrap`, `evaluator`, `dependsOn`).
  - Deteksi siklus dependensi channel (`validate_dependencies`) dan registrasi evaluator domain (`register_evaluator`).
- [interpolation.rs](../../core/aetheria-motion/src/interpolation.rs):
  - Penyatuan `sample_time_clamped`, normalisasi keyframe duplikat (`normalize_keyframes`), `linear`, `cubic_bezier`, `catmull_rom`, easing Penner/anime, `slerp_shortest_path` (quaternion shortest-path), dan `interpolate_transform3d`.

## 2. Contoh JSON Lintas-Domain (`aetheria.universal-motion/v1`)
```json
{
  "schema": "aetheria.universal-motion/v1",
  "schemaVersion": 1,
  "duration": 4.0,
  "fps": 30,
  "actors": [{ "id": "hero", "domain": "rig", "preset": "aria" }],
  "objects": [
    { "id": "cup", "domain": "object", "kind": "prop", "anchors": { "handle": [0, 0.05, 0] } },
    { "id": "headline", "domain": "text", "kind": "title" }
  ],
  "cameras": [{ "id": "main_cam", "mode": "track", "target": "hero", "fov": 36 }],
  "timeline": [
    { "id": "b1", "t": [0.0, 2.0], "targetId": "hero", "domain": "rig", "action": { "name": "walk" } },
    { "id": "b2", "t": [0.4, 3.5], "targetId": "headline", "domain": "text", "action": { "name": "enter" } }
  ],
  "channels": [
    { "targetId": "headline", "channel": "opacity", "keys": [{ "t": 0.0, "value": 0.0 }, { "t": 0.5, "value": 1.0, "ease": "in_out_cubic" }] }
  ]
}
```
