//! Headless LLM 9-stage production orchestrator + stage-gate
//! verification (`production_orchestrator`, K-WF19).
//!
//! A resumable state machine over the nine production stages
//! (Previs → Construction → Rig → Anim Blocking → Hero Swap →
//! Anim Polish → Lookdev → Sequence Render → Assembly). Advancing
//! a stage requires its `[CHECK]` gate over an explicit evidence
//! context (UV/material before Rig, rig lint + zero orphan bones
//! before layout, polishing phase + words sync + bake lock before
//! render, complete image sequence before assembly).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Production stage S1..S9 (K-WF19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductionStage {
    PrevisBlocking,
    Construction,
    Rigging,
    AnimationBlocking,
    LayoutHeroSwap,
    AnimationPolish,
    LookdevLighting,
    SequenceRender,
    AssemblyExport,
}

impl ProductionStage {
    pub const ALL: [ProductionStage; 9] = [
        ProductionStage::PrevisBlocking,
        ProductionStage::Construction,
        ProductionStage::Rigging,
        ProductionStage::AnimationBlocking,
        ProductionStage::LayoutHeroSwap,
        ProductionStage::AnimationPolish,
        ProductionStage::LookdevLighting,
        ProductionStage::SequenceRender,
        ProductionStage::AssemblyExport,
    ];

    pub fn index(&self) -> usize {
        Self::ALL.iter().position(|s| s == self).expect("stage in ALL")
    }

    pub fn next(&self) -> Option<ProductionStage> {
        Self::ALL.get(self.index() + 1).copied()
    }

    pub fn parse(name: &str) -> Result<Self, String> {
        let lower = name.trim().to_ascii_lowercase().replace('-', "_");
        for s in Self::ALL {
            let canonical = format!("{:?}", s).to_ascii_lowercase();
            // Accept both serde snake names and debug names.
            let snake = match s {
                ProductionStage::PrevisBlocking => "previs_blocking",
                ProductionStage::Construction => "construction",
                ProductionStage::Rigging => "rigging",
                ProductionStage::AnimationBlocking => "animation_blocking",
                ProductionStage::LayoutHeroSwap => "layout_hero_swap",
                ProductionStage::AnimationPolish => "animation_polish",
                ProductionStage::LookdevLighting => "lookdev_lighting",
                ProductionStage::SequenceRender => "sequence_render",
                ProductionStage::AssemblyExport => "assembly_export",
            };
            if lower == snake || lower == canonical || lower == format!("s{}", s.index() + 1) {
                return Ok(s);
            }
        }
        Err(format!("[CHECK] unknown production stage '{name}'"))
    }
}

/// Per-stage status (K-WF19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Pending,
    InProgress,
    GatePassed,
    Locked,
}

/// Evidence supplied to stage gates (K-WF19). All flags default
/// false — gates fail closed until evidence is provided.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StageGateContext {
    pub previs_done: bool,
    pub has_uvs: bool,
    pub has_materials: bool,
    pub rig_lint_ok: bool,
    pub zero_orphan_bones: bool,
    /// `blocking` | `splining` | `polishing` (anim_phases names).
    pub anim_phase: Option<String>,
    pub hero_swapped: bool,
    pub words_synced: bool,
    pub bake_locked: bool,
    pub aov_ready: bool,
    pub sequence_complete: bool,
}

/// Evaluates the gate for completing `stage` (K-WF19): returns the
/// list of unmet checks (empty = passed). The terminal stage
/// (AssemblyExport) has no outgoing gate.
pub fn unmet_gate_checks(stage: ProductionStage, ctx: &StageGateContext) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    let need = |cond: bool, label: &str, missing: &mut Vec<String>| {
        if !cond {
            missing.push(label.to_string());
        }
    };
    match stage {
        ProductionStage::PrevisBlocking => need(ctx.previs_done, "previs_done", &mut missing),
        ProductionStage::Construction => {
            need(ctx.has_uvs, "has_uvs", &mut missing);
            need(ctx.has_materials, "has_materials", &mut missing);
        }
        ProductionStage::Rigging => {
            need(ctx.rig_lint_ok, "rig_lint_ok", &mut missing);
            need(ctx.zero_orphan_bones, "zero_orphan_bones", &mut missing);
        }
        ProductionStage::AnimationBlocking => {
            need(ctx.anim_phase.as_deref() == Some("blocking"), "anim_phase=blocking", &mut missing)
        }
        ProductionStage::LayoutHeroSwap => need(ctx.hero_swapped, "hero_swapped", &mut missing),
        ProductionStage::AnimationPolish => {
            need(ctx.anim_phase.as_deref() == Some("polishing"), "anim_phase=polishing", &mut missing);
            need(ctx.words_synced, "words_synced", &mut missing);
            need(ctx.bake_locked, "bake_locked", &mut missing);
        }
        ProductionStage::LookdevLighting => need(ctx.aov_ready, "aov_ready", &mut missing),
        ProductionStage::SequenceRender => {
            need(ctx.sequence_complete, "sequence_complete (100% frames)", &mut missing)
        }
        ProductionStage::AssemblyExport => {}
    }
    missing
}

/// One stage's persisted state (K-WF19 resumable turns).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageEntry {
    pub stage: ProductionStage,
    pub status: StageStatus,
}

/// The 9-stage pipeline state machine (K-WF19).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionPipeline {
    pub stages: Vec<StageEntry>,
    pub current_index: usize,
}

impl Default for ProductionPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl ProductionPipeline {
    pub fn new() -> Self {
        Self {
            stages: ProductionStage::ALL
                .iter()
                .enumerate()
                .map(|(i, s)| StageEntry {
                    stage: *s,
                    status: if i == 0 {
                        StageStatus::InProgress
                    } else {
                        StageStatus::Pending
                    },
                })
                .collect(),
            current_index: 0,
        }
    }

    pub fn status(&self, stage: ProductionStage) -> StageStatus {
        self.stages[stage.index()].status
    }

    pub fn current_stage(&self) -> ProductionStage {
        ProductionStage::ALL[self.current_index]
    }

    pub fn is_complete(&self) -> bool {
        self.stages.iter().all(|e| e.status == StageStatus::GatePassed)
    }

    /// Marks a stage Locked (blocked from completion until unlocked
    /// by resetting it to Pending via `set_status`).
    pub fn set_status(&mut self, stage: ProductionStage, status: StageStatus) {
        self.stages[stage.index()].status = status;
    }

    /// Begins `stage` (must be the current stage; sequential turns).
    pub fn begin(&mut self, stage: ProductionStage) -> Result<(), String> {
        if stage != self.current_stage() {
            return Err(format!(
                "[CHECK] cannot begin {:?} out of order (current stage is {:?})",
                stage,
                self.current_stage()
            ));
        }
        self.stages[stage.index()].status = StageStatus::InProgress;
        Ok(())
    }

    /// Completes the current stage if its gate passes over `ctx`;
    /// advances the cursor. Locked stages and failed gates are
    /// `[CHECK]` errors naming the unmet checks.
    pub fn complete(&mut self, stage: ProductionStage, ctx: &StageGateContext) -> Result<(), String> {
        if stage != self.current_stage() {
            return Err(format!(
                "[CHECK] cannot complete {:?} out of order (current stage is {:?})",
                stage,
                self.current_stage()
            ));
        }
        if self.status(stage) == StageStatus::Locked {
            return Err(format!("[CHECK] stage {:?} is Locked", stage));
        }
        let missing = unmet_gate_checks(stage, ctx);
        if !missing.is_empty() {
            return Err(format!(
                "[CHECK] stage-gate failed for {:?}: missing {}",
                stage,
                missing.join(", ")
            ));
        }
        self.stages[stage.index()].status = StageStatus::GatePassed;
        if let Some(next) = stage.next() {
            self.current_index = next.index();
            if self.stages[next.index()].status == StageStatus::Pending {
                self.stages[next.index()].status = StageStatus::InProgress;
            }
        }
        Ok(())
    }

    /// Structural sanity: GatePassed stages form a prefix.
    pub fn validate(&self) -> Result<(), String> {
        if self.stages.len() != ProductionStage::ALL.len() {
            return Err("[CHECK] pipeline must contain exactly 9 stages".into());
        }
        let mut seen_unpassed = false;
        for e in &self.stages {
            if e.status != StageStatus::GatePassed {
                seen_unpassed = true;
            } else if seen_unpassed {
                return Err(format!(
                    "[CHECK] stage {:?} passed after an unpassed stage",
                    e.stage
                ));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "current": format!("{:?}", self.current_stage()),
            "complete": self.is_complete(),
            "stages": self.stages.iter().map(|e| json!({
                "stage": format!("{:?}", e.stage),
                "status": format!("{:?}", e.status),
            })).collect::<Vec<_>>(),
        })
    }
}

/// Tool arguments for `production_orchestrator` (K-WF19).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionOrchestratorRequest {
    /// `status` | `complete_stage` | `reset`
    pub action: String,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub context: Option<StageGateContext>,
    /// Previously serialized pipeline (resumable turns).
    #[serde(default)]
    pub pipeline: Option<ProductionPipeline>,
}

/// Executes the `production_orchestrator` tool (K-WF19).
pub fn execute_production_orchestrator(arguments: &Value) -> Value {
    let req: ProductionOrchestratorRequest = match serde_json::from_value(arguments.clone()) {
        Ok(r) => r,
        Err(e) => {
            return json!({ "error": format!("[CHECK] production_orchestrator arguments: {e}") })
        }
    };
    let mut pipeline = req.pipeline.clone().unwrap_or_default();
    if let Err(e) = pipeline.validate() {
        return json!({ "error": e });
    }
    match req.action.as_str() {
        "status" => json!({
            "success": true,
            "action": "status",
            "pipeline": pipeline.to_json(),
        }),
        "reset" => {
            let fresh = ProductionPipeline::new();
            json!({
                "success": true,
                "action": "reset",
                "pipeline": fresh.to_json(),
            })
        }
        "complete_stage" => {
            let Some(stage_name) = req.stage.as_deref() else {
                return json!({ "error": "[CHECK] 'stage' is required for complete_stage" });
            };
            let stage = match ProductionStage::parse(stage_name) {
                Ok(s) => s,
                Err(e) => return json!({ "error": e }),
            };
            let ctx = req.context.clone().unwrap_or_default();
            match pipeline.complete(stage, &ctx) {
                Ok(()) => json!({
                    "success": true,
                    "action": "complete_stage",
                    "completed": format!("{stage:?}"),
                    "pipeline": pipeline.to_json(),
                    "resumable": pipeline_ser(&pipeline),
                }),
                Err(e) => json!({ "error": e }),
            }
        }
        other => json!({
            "error": format!("[CHECK] unknown production_orchestrator action '{other}' (use status|complete_stage|reset)")
        }),
    }
}

fn pipeline_ser(p: &ProductionPipeline) -> Value {
    serde_json::to_value(p).unwrap_or(Value::Null)
}

pub fn production_orchestrator_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "production_orchestrator",
            "description": "9-stage production pipeline state machine with [CHECK] stage gates (K-WF19): status reports the resumable pipeline; complete_stage advances only when the stage gate evidence (UV/material, rig lint, anim phase, words sync, bake lock, AOV, complete sequence) passes. Pass the returned pipeline back on the next turn to resume.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "complete_stage", "reset"] },
                    "stage": { "type": "string", "description": "Stage name for complete_stage (e.g. 'construction', 's3', 'Rigging')." },
                    "context": { "type": "object", "description": "Gate evidence: { previsDone, hasUvs, hasMaterials, rigLintOk, zeroOrphanBones, animPhase, heroSwapped, wordsSynced, bakeLocked, aovReady, sequenceComplete }." },
                    "pipeline": { "type": "object", "description": "Previously returned pipeline state (resumable turns); omit to start fresh." }
                },
                "required": ["action"]
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_ctx() -> StageGateContext {
        StageGateContext {
            previs_done: true,
            has_uvs: true,
            has_materials: true,
            rig_lint_ok: true,
            zero_orphan_bones: true,
            anim_phase: Some("polishing".into()),
            hero_swapped: true,
            words_synced: true,
            bake_locked: true,
            aov_ready: true,
            sequence_complete: true,
        }
    }

    #[test]
    fn gates_fail_closed_and_walk_all_nine_stages() {
        let mut p = ProductionPipeline::new();
        assert_eq!(p.current_stage(), ProductionStage::PrevisBlocking);
        // Empty evidence fails every gate closed.
        let empty = StageGateContext::default();
        for stage in &ProductionStage::ALL[..8] {
            assert!(!unmet_gate_checks(*stage, &empty).is_empty(), "{stage:?} gate must fail closed");
        }
        // Out-of-order completion rejected.
        assert!(p.complete(ProductionStage::Rigging, &full_ctx()).is_err());
        // S1 gate names the missing check.
        let err = p.complete(ProductionStage::PrevisBlocking, &empty).unwrap_err();
        assert!(err.contains("previs_done"), "{err}");
        // Walk all nine stages with stage-appropriate evidence.
        let mut ctx = StageGateContext::default();
        ctx.previs_done = true;
        p.complete(ProductionStage::PrevisBlocking, &ctx).unwrap();
        assert_eq!(p.current_stage(), ProductionStage::Construction);
        // S2 without UVs fails naming has_uvs.
        let err = p.complete(ProductionStage::Construction, &ctx).unwrap_err();
        assert!(err.contains("has_uvs"), "{err}");
        ctx.has_uvs = true;
        ctx.has_materials = true;
        p.complete(ProductionStage::Construction, &ctx).unwrap();
        ctx.rig_lint_ok = true;
        ctx.zero_orphan_bones = true;
        p.complete(ProductionStage::Rigging, &ctx).unwrap();
        ctx.anim_phase = Some("blocking".into());
        p.complete(ProductionStage::AnimationBlocking, &ctx).unwrap();
        ctx.hero_swapped = true;
        p.complete(ProductionStage::LayoutHeroSwap, &ctx).unwrap();
        ctx.anim_phase = Some("polishing".into());
        // Polish gate needs words + bake too.
        assert!(p.complete(ProductionStage::AnimationPolish, &ctx).is_err());
        ctx.words_synced = true;
        ctx.bake_locked = true;
        p.complete(ProductionStage::AnimationPolish, &ctx).unwrap();
        ctx.aov_ready = true;
        p.complete(ProductionStage::LookdevLighting, &ctx).unwrap();
        ctx.sequence_complete = true;
        p.complete(ProductionStage::SequenceRender, &ctx).unwrap();
        p.complete(ProductionStage::AssemblyExport, &ctx).unwrap();
        assert!(p.is_complete());
        assert!(p.validate().is_ok());
        // Locked stage cannot complete.
        let mut p2 = ProductionPipeline::new();
        p2.set_status(ProductionStage::PrevisBlocking, StageStatus::Locked);
        assert!(p2.complete(ProductionStage::PrevisBlocking, &full_ctx()).unwrap_err().contains("Locked"));
        // Begin out of order rejected.
        assert!(p2.begin(ProductionStage::Rigging).is_err());
        // Stage parsing variants.
        assert_eq!(ProductionStage::parse("s3").unwrap(), ProductionStage::Rigging);
        assert_eq!(ProductionStage::parse("SequenceRender").unwrap(), ProductionStage::SequenceRender);
        assert!(ProductionStage::parse("bogus").is_err());
    }

    #[test]
    fn tool_status_complete_resume() {
        let out = execute_production_orchestrator(&json!({"action": "status"}));
        assert_eq!(out["success"], true, "{out}");
        assert_eq!(out["pipeline"]["current"], "PrevisBlocking");

        let out = execute_production_orchestrator(&json!({
            "action": "complete_stage",
            "stage": "previs_blocking",
            "context": { "previsDone": true },
        }));
        assert_eq!(out["success"], true, "{out}");
        let resumed = out["resumable"].clone();
        // Resume from the returned state: construction gate now active.
        assert_eq!(resumed["currentIndex"], 1);
        let out2 = execute_production_orchestrator(&json!({
            "action": "complete_stage",
            "stage": "construction",
            "context": { "hasUvs": true, "hasMaterials": true },
            "pipeline": resumed,
        }));
        assert_eq!(out2["success"], true, "{out2}");

        // Gate failure surfaces as structured error.
        let out3 = execute_production_orchestrator(&json!({
            "action": "complete_stage",
            "stage": "rigging",
            "context": {},
            "pipeline": out2["resumable"].clone(),
        }));
        assert!(out3["error"].as_str().unwrap_or_default().contains("rig_lint_ok"), "{out3}");

        let out4 = execute_production_orchestrator(&json!({"action": "explode"}));
        assert!(out4["error"].as_str().unwrap_or_default().contains("unknown"));
    }
}
