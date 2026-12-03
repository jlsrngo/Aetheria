# Mesh Avatar Studio + Chiffon — Deep Source-Code Integration

**Status:** referensi riset + rencana integrasi. Dokumen sumber dipecah dari prompt root `gemini-code-1796314958014.md`; tidak ada kode yang diubah.

## Tujuan

Audit dan kembangkan Aetheria dengan menggunakan implementasi kode dari dua repository sebagai referensi teknis:

1. [Mesh Avatar Studio](https://github.com/shinshin86/mesh-avatar-studio)
2. [Chiffon](https://github.com/ruyo/Chiffon)

**Penting:** jangan hanya membaca README atau meniru nama fitur. Baca source code, hubungan antarfile, algoritma, data structure, dan execution pipeline.

Target: satu sistem native Aetheria yang menggabungkan character layer reconstruction, mesh generation, mesh deformation, rigging/skinning, facial expression, secondary motion, XPBD physics, collision, wind, dan browser GPU runtime. Aetheria tetap browser-based; Unreal Engine/Remotion bukan runtime wajib.

## Indeks dokumen

1. [Mesh Avatar Studio](01-MESH-AVATAR-STUDIO.md) — runtime karakter, rig/deformasi, hair physics, cloth grid/pendulum, renderer, motion/expression, layer builder, asset format.
2. [Chiffon](02-CHIFFON.md) — CPU XPBD solver, simulation passes, GPU shader, skinning integration, topology cooking, collision, configuration, automated tests.
3. [Audit Aetheria & arsitektur terpadu](03-AETHERIA-AUDIT-AND-ARCHITECTURE.md) — modul yang sudah ada, audit image/layer/asset/rig/mesh/physics, pipeline character creation.

## Aturan adopsi

- Jangan port kode Unreal Engine langsung; pelajari algoritma lalu implementasikan ulang dengan arsitektur Aetheria.
- Jangan membawa dependency engine seperti `FVector`, `TArray`, `ParallelFor` ke Aetheria.
- Jangan membuat solver/rig/asset manager baru jika sudah ada implementasi yang sesuai.
- Setiap keputusan reuse/refactor/modul baru harus disertai bukti kode.

## Hubungan dengan dokumen lain

- Motion engine native: [`../../architecture/motion-engine/README.md`](../../architecture/motion-engine/README.md).
- Roadmap gerak: [`../../architecture/gerak/README.md`](../../architecture/gerak/README.md).
- Pipeline karakter: [`../../architecture/karakter/PROMPT-23-24-REMAINING.md`](../../architecture/karakter/PROMPT-23-24-REMAINING.md).
