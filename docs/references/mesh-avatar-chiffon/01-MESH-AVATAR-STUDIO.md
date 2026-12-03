# Mesh Avatar Studio — Referensi Source Code

## PART 1 — SOURCE CODE REFERENCE: MESH AVATAR STUDIO



**Repository:**

https://github.com/shinshin86/mesh-avatar-studio



Pelajari source code berikut secara langsung.



### 1. Main Character Runtime



**File:**

`packages/runtime/src/engine/createMeshAvatar.js`



**Referensi fungsi:**

- `createMeshAvatarImpl()`

- `deformTassel()`

- Asset loading dan runtime initialization.



Pelajari bagaimana modul-modul berikut digabungkan menjadi satu character runtime:

- `createRig()`

- `createRenderer()`

- `createPhysics()`

- `createCloth()`

- `createSpriteModule()`

- `Motion`

- `ExpressionOverlay`



Yang harus dipelajari:

1. Bagaimana rig dibuat dari JSON.

2. Bagaimana image layers dimuat.

3. Bagaimana setiap bagian karakter dihubungkan dengan runtime.

4. Bagaimana mesh deformation dijalankan.

5. Bagaimana physics menghasilkan offset untuk mesh.

6. Bagaimana hasil simulasi diterapkan ke renderer.

7. Bagaimana ekspresi dan gerakan dipisahkan dari rendering.



Implementasikan prinsip modular runtime ini di Aetheria. Jangan menyalin API atau struktur internalnya secara mentah.



### 2. Rig dan Character Deformation



**File:**

`packages/runtime/src/engine/rig.js`



**Referensi:**

- `createRig()`

- `PARAMS`

- `baseWeights`

- `deformBase`

- `eyeLidsRaw()`

- `eyeLids()`



Pelajari:

- Influence calculation.

- Spatial weighting.

- Head/body deformation.

- Eye geometry deformation.

- Parameter-driven rigging.

- Hubungan parameter animasi dengan vertex deformation.



Perhatikan bahwa rig di sini menggunakan coordinate system dari gambar sumber. Pelajari bagaimana koordinat tersebut digunakan untuk menghasilkan deformasi karakter.



**File tambahan:**

- `packages/runtime/src/rig/types.ts`

- `packages/runtime/src/rig/validate.ts`

- `docs/rig-fields.md`

- `docs/rig-mapping.md`



Pelajari schema rig, validasi angka, koordinat, hierarchy, dan pemetaan bagian karakter.



**Target Aetheria:**

- Universal rig schema.

- Generic bone hierarchy.

- Flexible part hierarchy.

- Vertex influence.

- Automatic weight generation.

- Manual weight correction.

- Mesh deformation.



Jangan mengunci Aetheria pada parameter atau anatomi karakter contoh dari repository ini.



### 3. Hair Physics dan Spring Chains



**File:**

`packages/runtime/src/engine/physics.js`



**Referensi:**

- `createPhysics()`

- `Physics` class.

- `Physics.step()`

- Hair strand initialization.

- `hairAnchor()`

- Strand spring-chain update.

- Tassel pendulum update.



Pelajari implementasi:

- Hair strand representation.

- Root-to-tip motion propagation.

- Spring stiffness.

- Damping.

- Parent-to-child coupling.

- Inertia.

- Soft displacement limit.

- Head movement response.

- Substepping.



Perhatikan bagaimana setiap strand direpresentasikan dengan empat node dan bagaimana gerakan kepala memengaruhi node-node tersebut.



Ini merupakan referensi untuk membangun sistem strand-based secondary motion yang lebih umum di Aetheria.



Jangan hanya menyalin parameter `STRAND_K`, `STRAND_COUPLE`, atau `HAIR_TUNE`. Pelajari model gerak dan alasan parameter tersebut digunakan.



### 4. Cloth Grid dan Cloth Deformation



**File:**

`packages/runtime/src/engine/cloth.js`



**Referensi:**

- `createCloth()`

- `resample()`

- Grid construction.

- Garment deformation.

- Mesh output dan update.



**File:**

`packages/runtime/src/engine/cloth-grid.js`



**Referensi:**

- `sampleLine()`

- `lineLength()`

- `clothGrid()`

- Seam dan tier intersection.



**File:**

`packages/runtime/src/engine/cloth-pendulum.js`



**Referensi:**

- `solve()`

- `eigenSymmetric()`

- `pendulumSystem()`

- `stepPendulum()`



Pelajari:

- Cloth grid construction.

- Garment surface representation.

- Waist dan hem sampling.

- Custom cloth geometry.

- Pendulum dynamics.

- Mass distribution.

- Damping.

- Angular motion.

- Mesh deformation berdasarkan hasil simulasi.



Catatan teknis: sistem cloth dan pendulum Mesh Avatar Studio bukan pengganti XPBD Chiffon. Gunakan kode ini sebagai referensi untuk character-specific cloth representation dan motion behavior, bukan sebagai implementasi XPBD.



### 5. Rendering dan Mesh Update



**File:**

`packages/runtime/src/engine/renderer.js`



Pelajari:

- WebGL2 renderer.

- Grid mesh.

- Vertex deformation.

- Texture sampling.

- Shader-based facial rendering.

- Layer rendering.

- Geometry update.



Perhatikan bahwa renderer Mesh Avatar Studio menggunakan textured grid meshes dengan vertex deformation yang dihitung di CPU, serta fragment shader untuk beberapa elemen wajah.



Jangan menganggap seluruh deformasi sudah berjalan di GPU.



Target Aetheria adalah mengevaluasi pembagian CPU/GPU yang lebih baik menggunakan WebGPU bila tersedia.



### 6. Animation dan Expression



**File:**

- `packages/runtime/src/engine/motion.js`

- `packages/runtime/src/engine/motions.js`

- `packages/runtime/src/engine/expression-overlay.js`

- `packages/runtime/src/engine/sprites.js`



Pelajari:

- Motion tracks.

- Keyframe sampling.

- Additive motion.

- Idle motion.

- Expression parameters.

- Lip synchronization.

- Sprite-based expression.

- Facial animation.



Gunakan prinsip pemisahan motion intent, rig parameters, expression state, dan physics state.



### 7. Layer Builder



**File:**

`tools/build-layers.py`



Pelajari implementasi sebenarnya untuk:

- Image loading.

- Polygon masks.

- Accessory masks.

- Layer extraction.

- Image processing.

- Layer output.

- Metadata generation.



**File tambahan:**

`reference/build_layers.py`



Bandingkan implementasi referensi dan tool yang digunakan dalam workflow terbaru.



Pelajari bagaimana image sumber diubah menjadi layer asset yang digunakan runtime.



Jangan mengasumsikan semua bagian dapat dipisahkan otomatis hanya melalui segmentasi. Identifikasi bagian yang membutuhkan input geometri dari AI atau koreksi manual.



### 8. Asset Format dan Validation



**File:**

- `packages/runtime/src/format/manifest.ts`

- `packages/runtime/src/format/open.ts`

- `packages/runtime/src/format/validate.ts`

- `packages/runtime/src/format/project-archive.ts`



Pelajari:

- Asset manifest.

- Rig JSON.

- Layer metadata.

- Project archive.

- File validation.

- Versioning.

- Asset compatibility.



Target Aetheria adalah memiliki format Character Asset yang menyimpan sumber gambar, layer, mesh, rig, expression, dan physics configuration dalam satu struktur yang dapat dibuka kembali dan diedit.



---
