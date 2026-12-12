# LAPORAN-STATUS-PARITAS-PHYSICS.md — Section 6 (Physics/Simulation/GeoNodes, K-SIM1–K-SIM23)

Acuan: Blender @ `065ab41fcccc5451775000235a745af0d48f4cb2`; rumus diambil dari
sumber upstream per kernel (fetch `raw.githubusercontent.com`), diimplementasikan
idiomatis di Rust pada crate pemiliknya (fix-at-the-owner). Deviasi dicatat eksplisit.

| Kernel | Isi | Commit |
|---|---|---|
| K-SIM20 (sebagian) | **Unified Point Cache**: `PointCacheSet` (multi named caches + add/remove `[CHECK]`), `CacheExtrapolation` (Clip/Extend/PingPong/Repeat pada `sample_series_extrapolated`), `invalidate_from_frame`, `bake_from_cache`, helper snapshot `frame_from_named_series`/`series_from_rigid_transforms`; wiring `UnifiedScene` (`point_caches` field, `add_point_cache`/`invalidate_point_cache_from`, `bake_cloth_point_cache` deterministik dari rest per frame @ fps, `sample_cloth_cache` interpolasi antar-frame, `evaluate_at` memprioritaskan cache untuk scrub deterministik bit-identik). Belum: volume sequence CLIP/EXTEND/PING_PONG/REPEAT + Volume Displace, Mesh Sequence Cache (`.abc`/`.usd`/`.mdd`), disk cache `.vdb`/zstd, Bake All Dynamics UI | push ini |

| K-SIM12 | **13 Force Fields** (`sim/force_fields.rs`): Force (gravitasi opsional 1/d²), Wind, Vortex (old point + new plane/line), Magnetic, Harmonic (rest-length `f_size`), Charge, Lennard-Jones (clamp repetitif 2.0), Texture (Gradient/Curl/RGB atas field prosedural — deviasi: bukan tekstur gambar Blender), Curve Guide (polyline terdekat + tangen — disederhanakan dari path-following BKE), Boid (ditangani solver boids, return 0 seperti upstream), Turbulence (fbm permutasi koordinat), Drag (formula `fac*(strength*fac+damp)`), Fluid Flow (grid kecepatan tertanam); shapes Point/Plane/Line/Surface + falloff Sphere/Tube/Cone (`falloff_func` persis) + ZDir masking + flow retention. Wind noise deterministik hash spasial (deviasi dari RNG stream Blender agar scrub-stabil) | push ini |
| K-SIM11 | **Boids solver** (`sim/boids.rs`): brain rules Goal/Avoid (predict + landing smoothness), AvoidCollision (deflector spheres + CPA antar-boid rumus upstream), Separate, Flock (10 tetangga terdekat), FollowLeader (blocking + queue), AverageSpeed (wander hash deterministik + leveling), Fight (strength/morale/flee + damage deterministik); ruleset Fuzzy/Random/Average persis upstream; body steering (turn cap `max_ave`, speed cap `max_acc`, integrasi velocity-difference-as-acceleration upstream, mode Air/Land/Falling/Liftoff dengan ground plane datar — Y-up, surface climbing penuh ditunda) | push ini |

## Antrean berikutnya (urutan dokumen §1–§8)

1. K-SIM12: 13 Force Fields (`core/motion`) + wiring ke cloth/particles.
2. K-SIM11: Boids solver.
3. K-SIM10: particle systems expansion (mesh emit, collision, rotation).
4. K-SIM1: cloth vgroup weights/sewing/pressure/internal springs/tearing/time_scale/Cvi/aero + deforming-mesh collision.
5. K-SIM2: SoftBody solver (goal inertia).
6. K-SIM4: hair wiring ke UnifiedScene (particle_hair + strand XPBD).
7. K-SIM8/K-SIM9: rigid entities + 12 constraints + breakable + Connect + bake keyframes + Voronoi fracture.
8. K-SIM14: Ocean FFT. K-SIM13: Dynamic Paint.
9. K-SIM5/K-SIM6: FLIP/APIC liquid + secondary particles.
10. K-SIM7: gas CFL/dissolve-slow/wavelet/adaptive-domain + wiring.
11. K-SIM3: hair grooming brushes + procedural stack operators.
12. K-SIM15–K-SIM19: GeoNodes wiring/zones/sparse grid PDE/spatial/function nodes.
13. K-SIM22: GBNF motion/physics ops. K-SIM23: Studio physics panels. K-SIM21: GPU sim rendering (parsial terjadwal).
