[← Index](README.md) · [← Bagian 9](09-domain-examples.md) · [Bagian 11 →](11-descriptive-style-system.md)

---

## 10. UNIVERSAL SCENE DESCRIPTION

Pisahkan design intent dari implementasi geometri.

LLM-facing description harus menyampaikan:

* Objek yang dibutuhkan.

* Dimensi dan proporsi.

* Appearance dan material intent.

* Spatial relationships.

* Style dalam bahasa deskriptif.

* Detail level.

* Constraints dan priorities.

LLM tidak perlu menentukan triangulasi atau menulis kode geometri.

Contoh:

```json
{
  "schema_version": "1.0",
  "scene": {
    "description": "a small modern town square",
    "units": "meters",
    "seed": 1024
  },
  "objects": [
    {
      "id": "central_building",
      "intent": "building",
      "description": "a modern civic building with a wide public entrance",
      "parameters": {
        "width": 24,
        "depth": 16,
        "height": 18
      },
      "appearance": {
        "materials": ["light_concrete", "glass"],
        "style_description": "minimal, contemporary, calm"
      },
      "relations": [
        {
          "type": "faces",
          "target": "main_square"
        }
      ]
    },
    {
      "id": "main_square",
      "intent": "public_space",
      "description": "open paved plaza",
      "parameters": {
        "width": 40,
        "depth": 30
      }
    }
  ]
}
```

Ini contoh ilustratif. Desain schema final setelah audit format Aetheria yang sudah ada.

### 10.1 Schema requirements

* Versioned dan migratable.

* Typed dan validated.

* Extensible tanpa arbitrary code execution.

* Stable IDs.

* Explicit units dan coordinate conventions.

* Intent terpisah dari evaluated geometry.

* Structured diagnostics.

* Mendukung unknown attributes.

* Backward compatibility jika memungkinkan.

Jangan menerima arbitrary LLM-generated scripts sebagai interface konstruksi utama.


---

[← Index](README.md) · [← Bagian 9](09-domain-examples.md) · [Bagian 11 →](11-descriptive-style-system.md)
