# FISIKA-TOLOK-UKUR — Tolok Ukur Kuantitatif Fisika Aetheria

Dokumen ini mencatat status dan angka terukur aktual untuk subsistem fisika `aetheria-rig` / `aetheria-engine` / `aetheria-motion`.
Acuan terakhir: 2026-12-04 (Windows, GPU `AMD Radeon(TM) RX Vega 11 Graphics`).

---

## 1. Status & Angka Terukur per Fenomena

| Fenomena | Status | Angka Terukur | Nama Tes |
|---|---|---|---|
| Rigid body dasar (`Sphere/Box/Capsule/Plane/ConvexHull`) + joints | **Ada** | Jatuh bebas `< 0.02 m`; pantulan `≤ 5%`; diam `< 1 mm`; pendulum `≤ 3%`; deterministik | `physics_gate.rs` (6 passed) |
| Rantai pantulan & gesekan bidang miring | **Ada** | Puncak ke-1..3 (`e=0.85`, `h0=1.60m`): galat `0.47%`, `1.89%`, `4.28%` (`≤ 5%`); bidang miring 26°: diam `0.0056 m` (`μ=0.60`), meluncur `0.8776 m` (`μ=0.35`) | `p26_m4_benchmarks_and_scenarios.rs` |
| Tabrakan statis cekung (`TriMesh` & `MeshRef`) | **Ada** | Mangkuk cekung: `center_y=0.10021 m` (galat `0.21 mm ≤ 2 mm`), `speed=0.000000 m/s`; tangga 4 anak tangga: `rest_pen=0.07 mm ≤ 2 mm`, `0` tembus; 100 peluncuran CCD `5–25 m/s` vs dinding 5 cm: `0` tembus; kontra `Dynamic+TriMesh`, degenerat, `>20k` segitiga, `MeshRef` tak dikenal → `[PERIKSA]` | `p26_m1_concave_compound.rs` |
| Benda dinamis majemuk (`Compound` ≤ 16 konveks, tanpa `Plane`) | **Ada** | Benda-L diam di sisi datar: `final_y=0.09994 m` vs `0.10000 m` (galat `0.06 mm ≤ 2 mm`); byte-identik 2 run | `p26_m1_concave_compound.rs` |
| Kain mengikuti aktor (`pinnedBindings`, `collidersFrom`, XPBD) | **Ada** | `walk`/`jump`/`sit`: `max_pin_err=0.000000 m` (`≤ 1e-4 m`), `max_pen=0.00017 m` (`≤ 6 mm`), `severe_frames=0`, `max_jump_30fps=0.22278 m` (`≤ 0.25 m`); byte-identik; profil data `assets/physics/collider_profiles/anime_humanoid.json` (`0` konstanta radius per tulang di Rust) | `p26_m2_cloth_follow_friction.rs` |
| Kain terukur (jatuh bebas, gesekan Coulomb, regangan, self-collision) | **Ada** | Jatuh bebas 1.0 s: galat `0.851%` (`≤ 2%`); gesekan lantai (`μ=0.5`): `wind=3` diam `0.000000 m` (`≤ 5 mm`), `wind=8` percepatan `3.1015 m/s²` vs `3.0950 m/s²` (galat `0.21% ≤ 15%`); regangan 16×16 = `0.067%` (`≤ 5%`); lipat self-collision: `0` pasangan `< 0.5*radius` | `p26_m2_cloth_follow_friction.rs` |
| Rantai Verlet (`hero_scarf`, `hero_cape`) | **Terbatas** | Preset dimuat dari `assets/physics/verlet_presets.json` (`F1c` golden identik `0x1d640caca6ccb0b9` & `0x22681b2ac9bbad2c`); mendukung collider tubuh opsional (`evaluate_verlet_chain_with_colliders`), default kosong | `p26_m2_cloth_follow_friction.rs` |
| Rambut (`vrm_spring.rs`) | **Terbatas** | Spring bone VRM 0.x/1.0 dengan collider sphere/capsule | `vrm_spring.rs` |
| Partikel 3D (`aetheria.emitter/v1`) | **Ada** | Tanpa drag galat `0.0000000 m` (`≤ 1e-4 m`); dengan drag galat `0.0000000 m` (`≤ 1e-3 m`); orbit 0°–360° langkah 45° (`1280×720`): galat proyeksi `0.031–0.323 px` (`≤ 1.0 px`); oklusi di belakang prop `0` piksel bocor; anggaran `≤ 4096`; 2000 partikel `7.04 ms/frame`; 5 preset data di `assets/fx/*.emitter.json` | `p26_m3_particles_3d.rs` |
| Ragdoll | **Tidak ada** | Hanya varian enum `PhysicsMode::RagdollSegment` (`contract.rs:208`) | `git grep -i ragdoll` |
| Fluida, soft body volumetrik, fracture | **Di luar lingkup** | Air/api/asap direpresentasikan lewat emitter bergaya (`aetheria.emitter/v1`) / shader | Prompt 26 §0 |

---

## 2. Golden Hashes Beku F1 (Terverifikasi Lulus)

- **F1(a) Rigid-body bake (`1.5 s @ 30 fps`):** `free_fall=0xaa7898c8987d48c8`, `bounce=0x1df5fe0bbd543632`, `pendulum=0xf683e9a96379e591`, `box_rest=0x688f74b2cb9ca22e`
- **F1(b) Cloth bake (`1.0 s @ 30 fps`):** `standard=0x8951c84e4ae818cc`, `xpbd=0xd6911679dd35dcbd`, `self_collision=0x8951c84e4ae818cc`, `wind=0xae93909ecc5951ef`
- **F1(c) Rantai Verlet (`t ∈ {0, 0.5, 1, 2}`):** `hero_scarf=0x1d640caca6ccb0b9`, `hero_cape=0x22681b2ac9bbad2c`
- **F1(d) Render prop lama (`256×256` RGBA):** `prop_render=0x7a215ec56c97c940`
