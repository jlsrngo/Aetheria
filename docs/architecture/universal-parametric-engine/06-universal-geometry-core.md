[← Index](README.md) · [← Bagian 5](05-target-architecture.md) · [Bagian 7 →](07-parametric-generator-framework.md)

---

## 6. UNIVERSAL GEOMETRY CORE

Fondasi terpenting adalah operasi geometri yang reusable.

### 6.1 Primitive construction

Dukung bentuk parametrik:

* Box / rounded box.

* Sphere / ellipsoid.

* Cylinder / tapered cylinder.

* Cone / frustum.

* Capsule.

* Torus.

* Plane.

* Polygon / polyline.

* Arbitrary profile.

* Custom mesh.

Parameter harus mencakup dimensi, orientasi, pivot, resolusi, dan parameter profil yang relevan.

### 6.2 Curve dan profile operations

Dukung:

* Polyline.

* Bezier atau spline equivalent.

* Catmull-Rom atau interpolasi lain yang sesuai.

* Curve sampling.

* Tangent dan normal frames.

* Profile generation.

* Curve offset.

* Curve joining.

* Path constraints.

Sweep harus memiliki konstruksi frame yang stabil. Tangani tangent degeneracy dan sharp corners.

### 6.3 Construction operations

Audit dan prioritaskan:

* Extrude.

* Inset.

* Bevel.

* Sweep along path.

* Loft between profiles.

* Revolve / lathe.

* Skin along edges.

* Array / repetition.

* Radial distribution.

* Mirror.

* Boolean union / difference / intersection.

* Subdivision.

* Surface deformation.

* Mesh merge dan cleanup.

Setiap operasi harus mendefinisikan:

* Input.

* Parameters.

* Output.

* Topology guarantees.

* Failure modes.

* Performance expectations.

* Validation tests.

Jangan mengimplementasikan semuanya sekaligus. Prioritaskan operasi yang membuka variasi konstruksi paling luas.

### 6.4 Mesh integrity

Validasi:

* Invalid indices.

* NaN/Inf positions.

* Degenerate triangles.

* Duplicate vertices jika relevan.

* Inconsistent winding.

* Non-manifold edges jika membutuhkan watertight mesh.

* Missing normals/tangents.

* Self-intersection jika relevan.

* Bounds dan scale anomalies.

Tidak semua mesh harus watertight. Open surface bisa merupakan hasil yang memang disengaja. Validasi harus disesuaikan dengan kebutuhan operasi.


---

[← Index](README.md) · [← Bagian 5](05-target-architecture.md) · [Bagian 7 →](07-parametric-generator-framework.md)
