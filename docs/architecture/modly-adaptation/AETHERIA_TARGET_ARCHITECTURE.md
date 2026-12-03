# Arsitektur Target Aetheria — Capability-Driven Creative Execution

**Status:** prinsip sudah diterapkan pada engine (Fase 1–5, 7); diagram dan JSON di bawah tetap ilustrasi target, bukan klaim seluruhnya current. Hindari membangun abstraction sebelum tahap roadmap mempunyai consumer/test nyata.

## 1. Prinsip desain

- Connected AI menerjemahkan tujuan menjadi intent terbatas; Aetheria tetap punya scene/assets dan eksekusi.
- Provider-neutral: provider catalog yang sudah ada menjadi satu-satunya jalur model configuration.
- Gunakan `tool::capability::capability_catalog()` sebagai capability source untuk tools yang sudah terdaftar; jangan tambah registry duplikat. Perluas metadata/catalog hanya saat native API baru perlu diekspos.
- Pertahankan `TaskPlan`/`PlanExecutor` sebagai agent-plan executor; proposal ini bukan pengganti atau implementasi ulang DAG.
- Native engine APIs tetap memiliki data types/domain validation masing-masing; `ToolCapability` catalog tidak mengklaim inventory semua API internal.
- Semua path artifact workspace-relative, divalidasi/canonicalized di boundary filesystem lewat guard existing yang sesuai.
- Preview/reversible operations dipisahkan dari commit destructive operations; izin ditentukan engine, bukan LLM.
- Workflow baru dibangun hanya untuk operasi yang benar-benar membutuhkan sequencing/dependency.

## 2. Diagram

```text
User request / references
          │
          ▼
Provider catalog ──► Vision/LLM adapter (optional)
          │                   │ intent JSON, not executable code
          └───────────────────▼
                         Intent validator
                               │ typed intent + constraints
                               ▼
                     Semantic interpreter
                               │ proposed operation plan
                               ▼
            Existing capability catalog + validator
                               │ allowlist + input contract + scope checks
                               ▼
              Existing TaskPlan / PlanExecutor DAG
                               │ approval + permissions + workspace scope
                               ▼
     Native engines: blueprint | mesh | rig | motion | physics | import/export
                               │ validated typed artifacts + progress/cancel
                               ▼
              Asset/scene transaction + provenance + job history
                               │
                               ▼
                  Studio preview / review / commit
```

## 3. Capability contract extension sketch

Existing `ToolCapability` is source of truth for registered LLM tools. Following JSON is a proposal for **evolving that contract only if consumers need these fields** (for example availability/version/artifact typing); it is not a new registry to implement.

```json
{
  "schema": "aetheria.capability.v1",
  "id": "character.blueprint.compile",
  "version": 1,
  "name": "Compile character blueprint",
  "category": "character-construction",
  "description": "Compile supported declarative character parts into a rig asset.",
  "inputSchema": {"type": "object", "required": ["blueprintPath"]},
  "outputSchema": {"type": "object", "required": ["assetPath"]},
  "parameters": [],
  "requires": ["workspace.read", "workspace.write"],
  "preconditions": ["blueprint validates", "output path isolated"],
  "effects": ["writes preview asset"],
  "availability": "available"
}
```

Contract is discovery metadata, not trust boundary. Rust function must independently validate values and output. No executable code/commands inside manifest.

## 4. Structured task intent

```json
{
  "schema": "aetheria.task-intent.v1",
  "taskId": "client-generated-id",
  "goal": "Create editable stylized character from reference",
  "inputs": [{"kind": "image", "path": "references/hero.png"}],
  "constraints": {"target": "character-blueprint", "humanReview": true},
  "operations": [
    {"capability": "character.blueprint.compile", "input": {"blueprintPath": "draft/hero.blueprint.json"}}
  ],
  "approval": "required"
}
```

This illustrates envelope only. Add exact JSON Schema, version policy, provenance, limits and dependency rules after validating real use cases. Do not accept arbitrary `operations` from an LLM without allowlist and authorization. If vision cannot infer geometry, return a draft plus uncertainty and ask for user input.

## 5. Execution boundaries

1. **Provider adapter:** provider-specific request/response parsing; no filesystem writes.
2. **Intent validator:** schema/version, input size, path policy, supported task IDs, unknown keys.
3. **Interpreter:** map semantic intent into known capability IDs; never eval code or trust model-generated function names.
4. **Capability lookup:** use current `capability_catalog()` for registered tools; deny unknown or unauthorized tools before dispatch. Add availability metadata only when real native capability consumer requires it.
5. **Planner/executor:** reuse `TaskPlan` validation and `PlanExecutor` DAG/state/budget/retry machinery. Extend only for demonstrated artifact contracts, persistence, or authorization gaps; no parallel DAG implementation.
6. **Execution boundary:** reuse existing tool dispatch and validation. Each capability/domain API remains responsible for authoritative validation; explicit cancellation/progress only where supported and required.
7. **Output transaction:** use existing scene/job transaction paths after audit. Add staging/provenance behavior only if selected flow lacks it; on failure retain inputs and clean temporary output safely.
8. **Studio:** use existing preview/review boundary when available; require human review where quality is not machine-verifiable.

## 6. Error contract (proposal)

```json
{
  "ok": false,
  "code": "INVALID_INPUT",
  "message": "Blueprint part has unsupported geometry type.",
  "retryable": false,
  "operationId": "op-...",
  "details": {"path": "draft/hero.blueprint.json", "field": "parts[2].geometry"}
}
```

Stable machine code and bounded details; avoid leaking secrets, absolute paths, prompt contents, or full provider responses. Distinguish invalid input, unavailable capability, permission denied, cancellation, timeout, engine failure, output validation failure. Retry only idempotent or explicitly retry-safe operations.

## 7. Plugin/extension policy

Do not add registry for native tools already described by `ToolCapability`. External process adapters are separate optional tier requiring signed/allowlisted source, user confirmation for install, isolated workspace/model paths, protocol versioning, resource/time limits, cancellation, crash recovery, and removal semantics. Modly's extension process is reference behavior, not evidence that arbitrary downloaded extensions are safe.

## 8. Known gaps before design freeze

- Provider image/vision processing exists, but structured task-intent output → native execution still needs end-to-end trace and provider capability audit.
- `ToolCapability` validates role/scope, required fields, primitive types and preconditions; exact JSON Schema constraints (enums, numeric bounds, unknown-key policy) and permission metadata consistency need targeted audit.
- Existing `PlanExecutor`, task view, tool audit, domain job/session histories must be reconciled for one selected use case before adding persistence.
- Processing operations exist across domains; no claim that one registry should wrap every native engine API. Add descriptors only for actual callers needing discovery.
- Character blueprint input/output file contract and scene asset transaction semantics need integration tests.
- Windows symlink/junction and workspace path threat model must be specified.
- Select first workflow from actual user requirement; current `TaskPlan` already supports dependency DAGs, so use it rather than rebuilding DAG support.
