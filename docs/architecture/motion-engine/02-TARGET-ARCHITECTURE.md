# Target Arsitektur, Canonical Motion, Modul, dan Registry

## 3. Target arsitektur Aetheria Motion Engine



Bangun sistem modular yang mempunyai dua sumber motion utama, tetapi

satu format motion internal.



``` text

User Request

    |

Connected LLM / AI Designer

    |

Motion Blueprint JSON

    |

Schema Validation + Semantic Interpretation

    |

Motion Planner

    |

    +-----------------------------+

    |                             |

Text-to-Motion               Video-to-Motion

    |                             |

Procedural Motion Engine     Motion Capture Pipeline

    |                             |

    +-------------+---------------+

                  |

          Canonical Motion Data

                  |

          Motion Processing

                  |

          Retargeting Engine

                  |

          Rig / Skeleton Adapter

                  |

          Animation Runtime

                  |

          Aetheria Scene / Character

                  |

          Motion QA + Preview + Export

```



### Prinsip desain



-   Text-to-Motion tidak boleh membutuhkan video generation model.

-   Video-to-Motion tidak boleh mengunci output pada satu jenis

    skeleton.

-   Kedua jalur harus menghasilkan format canonical yang sama.

-   Motion extraction dipisahkan dari retargeting agar satu hasil motion

    dapat dipakai ulang pada banyak karakter.

-   Rig target dapat berbeda proporsi, bone naming, orientasi, rest

    pose, dan hierarchy.

-   Retargeting harus berbasis rest pose dan semantic bone mapping,

    bukan hanya hardcoded Mixamo names.

-   Sistem harus tetap dapat membuat gerakan procedural meskipun tidak

    ada model AI khusus yang terpasang.

-   Semua model/adapter eksternal harus optional dan terisolasi.

-   Browser runtime tetap menjadi tempat preview/playback utama.

-   Tidak boleh menambah dependency Blender atau Remotion sebagai

    runtime wajib.



------------------------------------------------------------------------



## 4. Canonical Motion Data



Rancang atau adaptasi format internal yang stabil dan versioned. Jangan

langsung mengikat format internal ke output GVHMR, SMPL-X, MediaPipe,

Mixamo, atau Anny.



Format perlu mendukung sekurangnya:



-   `schema_version`

-   `skeleton_id` / `skeleton_profile`

-   `coordinate_system`

-   `units`

-   `fps`

-   `duration`

-   `root_motion`

-   per-joint local rotation (quaternion)

-   optional joint translation

-   timestamps atau uniform frame sampling

-   confidence / visibility per joint

-   source metadata (procedural, mocap, imported)

-   contacts (left foot, right foot, hand/object contact)

-   optional facial channels / blendshape values

-   optional hand/finger articulation

-   markers/events

-   provenance dan license metadata bila berasal dari model/data

    eksternal.



Gunakan quaternion untuk rotasi joint internal bila cocok dengan sistem

yang ada. Hindari Euler-angle accumulation sebagai format utama karena

risiko gimbal lock.



Contoh konseptual (bukan schema final):



``` json

{

  "schema_version": "1.0",

  "source": {

    "type": "procedural",

    "generator": "aetheria.motion.walk"

  },

  "time": {

    "fps": 30,

    "duration_seconds": 2.0,

    "frame_count": 60

  },

  "skeleton_profile": "humanoid",

  "root_motion": {

    "translation": [],

    "rotation": []

  },

  "tracks": [

    {

      "target": "left_upper_arm",

      "property": "rotation",

      "interpolation": "quaternion",

      "samples": []

    }

  ],

  "contacts": [],

  "events": []

}

```



Contoh hanya menjelaskan struktur. Implementasikan schema final sesuai

tipe data, naming, serialization, dan convention Aetheria yang sudah

ada. Jangan membuat duplikasi format jika Aetheria sudah memiliki format

animation track yang bisa diperluas.



------------------------------------------------------------------------



## 5. Modul yang perlu dibangun atau ditingkatkan



### 5.1 Motion Capture Adapter



Buat interface generik untuk input video/image dan output canonical

motion.



Tanggung jawab:



-   Decode video/frame.

-   Person detection dan tracking bila dibutuhkan.

-   Pose landmark extraction.

-   Confidence/visibility handling.

-   Temporal consistency.

-   Optional hand and face extraction.

-   2D-to-3D reconstruction atau IK fitting.

-   Root trajectory recovery.

-   Output canonical motion.

-   Progress, cancellation, caching, and error reporting.



Sediakan adapter terpisah untuk: - MediaPipe Pose/Hand/Face. - Model 3D

motion recovery lain jika lisensinya sesuai. - Future providers tanpa

mengubah canonical motion contract.



Jangan mewajibkan GVHMR. Lisensi GVHMR membatasi penggunaan komersial

berdasarkan upstream license yang perlu diverifikasi langsung. Jangan

bundel atau aktifkan untuk commercial mode tanpa izin tertulis yang

sesuai.



### 5.2 Procedural Text-to-Motion Engine



Ini komponen inti yang harus dapat berjalan tanpa video model dan tanpa

motion capture model.



LLM memberi instruksi semantik, misalnya:



-   walk forward

-   turn around

-   sit down

-   jump and land

-   wave

-   punch

-   spinning kick

-   pick up an object

-   dance sequence



Aetheria menerjemahkannya menjadi gerakan melalui procedural algorithms,

constraints, and motion composition.



Jangan membuat hanya daftar action preset yang kaku. Bangun primitives

yang bisa dikomposisikan:



-   root trajectory

-   joint targets

-   joint rotations

-   limb aiming

-   look-at

-   balance / center of mass approximation

-   foot and hand contacts

-   reach / grasp

-   IK constraints

-   phase-based motion

-   temporal curves

-   anticipation, follow-through, overshoot, settling

-   motion blending and transitions

-   collision/contact constraints bila engine mendukung.



Semantik aksi adalah input planner, bukan daftar gerakan yang menjadi

batas kemampuan engine.



### 5.3 Rig Normalization and Retargeting



Adaptasi ide terbaik dari `Prompt2Rig/public/retarget.js` dan

Motion2MixamoRig, tetapi implementasikan sesuai rig abstraction

Aetheria.



Wajib menangani:



-   Bone semantic mapping.

-   Bone hierarchy and parent-first evaluation.

-   Rest pose calibration.

-   Local/world transform conversion.

-   Quaternion retargeting.

-   Different limb lengths/proportions.

-   Root/hips trajectory scaling.

-   Axis convention and coordinate conversion.

-   Missing bones and optional bones.

-   Twist distribution.

-   Joint limits.

-   Foot orientation and floor alignment.

-   Hand/finger mapping when source data supports it.

-   Retarget quality diagnostics.



Jangan hardcode hanya Mixamo. Mixamo dapat menjadi salah satu

adapter/profile.



### 5.4 Motion Processing



Evaluasi dan implementasikan bila belum tersedia:



-   Temporal smoothing yang menjaga timing gerak.

-   Outlier rejection.

-   Gap filling untuk landmark yang hilang.

-   Quaternion continuity / sign correction.

-   Foot contact detection and locking.

-   Foot sliding measurement.

-   Ground penetration correction.

-   Root trajectory stabilization.

-   Joint limit enforcement.

-   IK refinement.

-   Motion blending.

-   Loop seam correction.

-   Retiming/time warping.

-   Contact preservation during retargeting.



Hindari smoothing berlebihan yang menghilangkan gerakan cepat atau

impact.



### 5.5 Browser Animation Runtime



Pertahankan browser-first Aetheria.



Evaluasi implementasi native untuk:



-   Pose sampling.

-   FK.

-   Skinning.

-   Animation track playback.

-   Clip blending.

-   Layered animation.

-   Additive animation.

-   Root motion.

-   IK at runtime bila sesuai.

-   Timeline scrubbing.

-   Deterministic frame evaluation.

-   GLB export bila didukung pipeline yang ada.



Pelajari `anny-js` untuk FK/LBS browser-native. Jangan mengadopsi

seluruh body model tanpa evaluasi integrasi, ukuran, lisensi, dan

kesesuaian dengan character system Aetheria.



------------------------------------------------------------------------



## 6. Engine Registry dan AI Interface



Motion Engine harus menjadi capability yang dapat ditemukan dan

dipanggil melalui registry Aetheria.



Registry mendeskripsikan kemampuan, bukan mengekspos seluruh source code

ke LLM.



Setiap capability minimal memiliki:



-   stable ID

-   name

-   description

-   category

-   input schema

-   output schema

-   supported skeleton profiles

-   execution mode (browser, worker, native)

-   dependencies

-   hardware requirements

-   license/provenance

-   availability/health

-   resource estimate bila bisa diukur.



Contoh capability ID:



-   `motion.procedural.generate`

-   `motion.capture.video`

-   `motion.capture.pose`

-   `motion.process.smooth`

-   `motion.process.foot_lock`

-   `motion.retarget`

-   `motion.blend`

-   `motion.validate`

-   `motion.export`



Nama di atas konseptual. Sesuaikan dengan registry dan naming convention

yang sudah ada.



AI-facing workflow:



``` text

LLM

  -> discover motion capabilities

  -> choose required capabilities

  -> submit Motion Blueprint

  -> Aetheria validates and plans

  -> execute capability graph

  -> inspect result / QA

  -> refine only when needed

```



Jangan membuat LLM harus mengirim data per-frame secara manual jika

gerakan bisa dijelaskan secara semantik.



MCP tools harus mempunyai input schema yang ketat, validasi, batas

ukuran, timeout, cancellation, dan progress reporting.



------------------------------------------------------------------------
