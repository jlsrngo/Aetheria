# LAPORAN-STATUS-PARITAS-PHYSICS.md — Section 6 (Physics/Simulation/GeoNodes, K-SIM1–K-SIM23)

Acuan: Blender @ `065ab41fcccc5451775000235a745af0d48f4cb2`; rumus diambil dari
sumber upstream per kernel (fetch `raw.githubusercontent.com`), diimplementasikan
idiomatis di Rust pada crate pemiliknya (fix-at-the-owner). Deviasi dicatat eksplisit.

| Kernel | Isi | Commit |
|---|---|---|
| K-SIM20 (sebagian) | **Unified Point Cache**: `PointCacheSet` (multi named caches + add/remove `[CHECK]`), `CacheExtrapolation` (Clip/Extend/PingPong/Repeat pada `sample_series_extrapolated`), `invalidate_from_frame`, `bake_from_cache`, helper snapshot `frame_from_named_series`/`series_from_rigid_transforms`; wiring `UnifiedScene` (`point_caches` field, `add_point_cache`/`invalidate_point_cache_from`, `bake_cloth_point_cache` deterministik dari rest per frame @ fps, `sample_cloth_cache` interpolasi antar-frame, `evaluate_at` memprioritaskan cache untuk scrub deterministik bit-identik). Belum: volume sequence CLIP/EXTEND/PING_PONG/REPEAT + Volume Displace, Mesh Sequence Cache (`.abc`/`.usd`/`.mdd`), disk cache `.vdb`/zstd, Bake All Dynamics UI | push ini |

| K-SIM12 | **13 Force Fields** (`sim/force_fields.rs`): Force (gravitasi opsional 1/d²), Wind, Vortex (old point + new plane/line), Magnetic, Harmonic (rest-length `f_size`), Charge, Lennard-Jones (clamp repetitif 2.0), Texture (Gradient/Curl/RGB atas field prosedural — deviasi: bukan tekstur gambar Blender), Curve Guide (polyline terdekat + tangen — disederhanakan dari path-following BKE), Boid (ditangani solver boids, return 0 seperti upstream), Turbulence (fbm permutasi koordinat), Drag (formula `fac*(strength*fac+damp)`), Fluid Flow (grid kecepatan tertanam); shapes Point/Plane/Line/Surface + falloff Sphere/Tube/Cone (`falloff_func` persis) + ZDir masking + flow retention. Wind noise deterministik hash spasial (deviasi dari RNG stream Blender agar scrub-stabil) | push ini |
| K-SIM11 | **Boids solver** (`sim/boids.rs`): brain rules Goal/Avoid (predict + landing smoothness), AvoidCollision (deflector spheres + CPA antar-boid rumus upstream), Separate, Flock (10 tetangga terdekat), FollowLeader (blocking + queue), AverageSpeed (wander hash deterministik + leveling), Fight (strength/morale/flee + damage deterministik); ruleset Fuzzy/Random/Average persis upstream; body steering (turn cap `max_ave`, speed cap `max_acc`, integrasi velocity-difference-as-acceleration upstream, mode Air/Land/Falling/Liftoff dengan ground plane datar — Y-up, surface climbing penuh ditunda) | push ini |

| K-SIM1 | **Cloth lengkap** di `xpbd_softbody.rs`: Vertex Group Weights (`ClothWeights`: pin/goal/structural/tension/compression/shear-daagonal/bend/shrink/pressure/self_collision-mask), `time_scale`, `air_viscosity` (Cvi), **Sewing Springs** (`max_sewing` clamp), **Internal Pressure** (target volume × fluid_density, gaya per-face terdistribusi), **Internal Springs**, **Tearing** (threshold + hitung sobek), **Impulse Clamping**, **Rest Shape Key** (`from_forma_mesh_weighted` dgn rest mesh terpisah), **Aero drag+lift aproksimasi** vs wind config, **collision segitiga deforming mesh** (`collide_mesh_triangles`), wiring `attach_particle_system` sejenis di scene untuk partikel (K-SIM10 di bawah). Belum: collision mesh penuh di dalam step (API post-pass), goal spring pin parsial penuh ala Blender, self-coll upwind | push ini |
| K-SIM10 | **Particle systems**: MeshVertices/MeshSurface(area-weighted)/MeshVolume emission di emitter tertutup-bentuk; **ParticleSim stepped Newtonian** (substeps, Brownian hash deterministik, drag, gravitasi, ForceField acceleration via K-SIM12, sphere+ground collision Kill/Bounce/Stick, **sub-emitter** saat mati/impact, **dynamic rotation** 9 mode `PART_ROT_*`, **size deflect**); **SPH fluid mini** (Poly6/spiky/viscosity standar); **Keyed morph** antar-sistem; texture-slot multipliers (time/lifetime/density/size/velocity/force/gravity sebagai pengali skalar); wiring `UnifiedScene::attach/step/sample_particle_system`. Belum: Particle Instance modifier penuh (mesh mengikuti jalur — instance transform dari samples sudah ada via render instances), Fluid SPH skala produksi, render-as collection | push ini |

| K-SIM2 | **SoftBody solver** (`sim/softbody.rs`): goal springs (mapping `1/(1-k)-1`, snap ≥0.999 mengikuti goal persis, goal friction + velocity goal), edge pull/push springs dgn `springweight^4`, stiff-quad diagonals (`shearstiff²`), second-order bend springs (`secondspring`), viskositas spring + media friction, gravitasi, effector force-fields (K-SIM12), sphere/ground collision; wiring `UnifiedScene::attach/step_softbody_entity`. Aero-edge aproksimasi damping (terdokumentasi) | push ini |

| K-SIM8 | **Rigid body world/entities**: shape Cylinder/Cone/ConvexHull/Compound (+ VHACD-lite per-component decomposition) dengan AABB/inertia + collision vs sphere/plane/compound-recursion; **sleeping** (start_deactivated, thresholds per body, wake via impulse/contact); **collision collections** bitmask 20-bit (0 = semua); `mass_from_mesh` (volume×density); wiring `UnifiedScene::attach_rigid_body_entity` (Active/Passive/Kinematic, delta transform di `evaluate_at`), `step_rigid_bodies`, `set_rigid_kinematic_transform`, `bake_rigid_body_to_keyframes` (ActionClip via `bake_physics_to_action`). Belum: hull-vs-box/capsule deep narrowphase, deforming mesh base/deform/final, split impulse setting GPIO | push ini |
| K-SIM9 | **12 constraints + Connect + fracture**: varian baru Universal/Slider/Piston/Motor/Generic6Dof/Generic6DofSpring dgn solver velocity+position; meta per-constraint (break_threshold dgn event `BrokenConstraintEvent`, disable_linked_collisions — ragdoll lama di-set true agar tak regresi, override_iterations); `connect_chain`; **Voronoi fracture** (`sim/fracture.rs`: clip bisector + cap fan material dalam + adjacency) + `glue_fragments` Fixed+threshold + `UnifiedScene::fracture_entity_rigid`. Explode modifier sudah ada di geometry (tahun lalu) | push ini |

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
