//! Scene state types: errors, cached parts, snapshots, history, and the `Scene` struct.
use crate::boolean::OverlapCheck;
use crate::bvh::MeshBvh;
use crate::export_opts::ExportSettings;
use crate::features::{extract_features_with_bvh, MeshFeatures};
use crate::instancing::Trs;
use crate::invariants::MeshInvariants;
use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;
use crate::surface_signals::{
    compute_surface_signals_with_bvh, SurfaceSignalBudget, VertexSurfaceSignals,
};
use crate::units::Unit;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SceneError {
    #[error("unknown part '{0}' (existing parts: {1})")]
    UnknownPart(String, String),
    #[error("unknown checkpoint '{0}'{1}")]
    UnknownCheckpoint(String, String),
    #[error("no checkpoints saved (save one with tx checkpoint, or use undo)")]
    NoCheckpoints,
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("scene has no parts to export")]
    EmptyScene,
    #[error("operation failed: {0}")]
    OpFailed(String),
    #[error("invariant violation on '{part}': {reason} (auto-rolled back)")]
    InvariantViolation { part: String, reason: String },
}

#[derive(Debug)]
pub(crate) struct CachedPart {
    pub(crate) mesh: Arc<PolyMesh>,
    pub(crate) inv: MeshInvariants,
    pub(crate) overlap: OnceLock<OverlapCheck>,
    pub(crate) self_ix: OnceLock<OverlapCheck>,
    pub(crate) features: OnceLock<MeshFeatures>,
    pub(crate) bvh: OnceLock<Arc<MeshBvh>>,
    pub(crate) surface_signals: OnceLock<Arc<VertexSurfaceSignals>>,
}

impl CachedPart {
    pub(crate) fn new(
        mesh: Arc<PolyMesh>,
        inv: MeshInvariants,
        overlap: Option<OverlapCheck>,
        self_ix: Option<OverlapCheck>,
    ) -> Self {
        let overlap_cell = OnceLock::new();
        if let Some(ov) = overlap {
            let _ = overlap_cell.set(ov);
        }
        let self_ix_cell = OnceLock::new();
        if let Some(si) = self_ix {
            let _ = self_ix_cell.set(si);
        }
        Self {
            mesh,
            inv,
            overlap: overlap_cell,
            self_ix: self_ix_cell,
            features: OnceLock::new(),
            bvh: OnceLock::new(),
            surface_signals: OnceLock::new(),
        }
    }

    pub(crate) fn bvh(&self) -> &Arc<MeshBvh> {
        self.bvh
            .get_or_init(|| Arc::new(MeshBvh::build(&self.mesh)))
    }

    pub(crate) fn features(&self) -> &MeshFeatures {
        self.features
            .get_or_init(|| extract_features_with_bvh(&self.mesh, Some(self.bvh().as_ref())))
    }

    pub(crate) fn surface_signals(&self) -> &Arc<VertexSurfaceSignals> {
        self.surface_signals.get_or_init(|| {
            Arc::new(compute_surface_signals_with_bvh(
                &self.mesh,
                Vec3::Z,
                &SurfaceSignalBudget::default(),
                self.bvh().as_ref(),
            ))
        })
    }

    pub(crate) fn overlap_check(&self) -> OverlapCheck {
        *self.overlap.get_or_init(|| {
            if self.inv.components > 1 {
                crate::boolean::check_overlapping_components(&self.mesh)
            } else {
                OverlapCheck::Clear
            }
        })
    }

    pub(crate) fn self_ix_check(&self) -> OverlapCheck {
        *self.self_ix.get_or_init(|| {
            crate::boolean::check_self_intersections(
                &self.mesh,
                crate::boolean::SELF_INTERSECTION_BUDGET,
            )
        })
    }
}

/// Lightweight scene-graph instance sharing an immutable `Arc<PolyMesh>` prototype with a TRS transform.
#[derive(Debug, Clone)]
pub struct SceneInstance {
    pub name: String,
    pub mesh: Arc<PolyMesh>,
    pub trs: Trs,
    pub group: Option<String>,
}

/// World bounds allow the contact sweep to skip most pairs without copying instance geometry.
pub(crate) struct ContactMesh<'a> {
    pub(crate) name: &'a str,
    pub(crate) source: &'a PolyMesh,
    pub(crate) transform: Option<Trs>,
    pub(crate) bounds: Aabb,
    pub(crate) cached_bvh: Option<&'a Arc<MeshBvh>>,
    pub(crate) transformed: std::cell::OnceCell<PolyMesh>,
    pub(crate) bvh_cell: std::cell::OnceCell<Arc<MeshBvh>>,
}

impl ContactMesh<'_> {
    pub(crate) fn mesh(&self) -> &PolyMesh {
        match self.transform {
            Some(trs) => self
                .transformed
                .get_or_init(|| trs.transform_mesh(self.source)),
            None => self.source,
        }
    }

    pub(crate) fn bvh(&self) -> &MeshBvh {
        if self.transform.is_none() {
            if let Some(cached) = self.cached_bvh {
                return cached.as_ref();
            }
        }
        self.bvh_cell
            .get_or_init(|| Arc::new(MeshBvh::build(self.mesh())))
            .as_ref()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SceneSnapshot {
    pub(crate) parts: BTreeMap<String, Arc<CachedPart>>,
    pub(crate) part_groups: BTreeMap<String, String>,
    pub(crate) instances: BTreeMap<String, Vec<SceneInstance>>,
    pub(crate) scalars: BTreeMap<String, f64>,
    pub(crate) consumed_operands: BTreeSet<String>,
    pub(crate) last_modified: Option<String>,
    pub(crate) op_counter: u32,
    pub(crate) unit: Unit,
    pub(crate) export_settings: ExportSettings,
    /// Monotonic checkpoint save order (0 for undo/tx snapshots; >0 for saved checkpoints).
    pub(crate) saved_seq: u64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SceneHistory {
    pub(crate) snapshots: BTreeMap<String, SceneSnapshot>,
    pub(crate) undo_stack: Vec<SceneSnapshot>,
}

/// Full transactional savepoint for `eval_script`, isolated from `undo_stack` and `snapshots`
/// so in-script `undo()`, `rollback()`, and `checkpoint()` cannot corrupt error recovery.
#[derive(Debug, Clone)]
pub struct SceneTransaction {
    pub(crate) pre_snapshot: SceneSnapshot,
    pub(crate) pre_revision: u64,
    pub(crate) history: Box<SceneHistory>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub ok: bool,
    pub elapsed_ms: f64,
    pub parts: BTreeMap<String, MeshInvariants>,
    pub diff: String,
    pub warnings: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Scene {
    pub(crate) parts: BTreeMap<String, Arc<CachedPart>>,
    pub(crate) part_groups: BTreeMap<String, String>,
    pub(crate) instances: BTreeMap<String, Vec<SceneInstance>>,
    pub(crate) scalars: BTreeMap<String, f64>,
    pub(crate) consumed_operands: BTreeSet<String>,
    pub(crate) last_modified: Option<String>,
    pub(crate) history: Box<SceneHistory>,
    pub(crate) op_counter: u32,
    pub(crate) revision: u64,
    pub(crate) last_rendered_rev: u64,
    pub(crate) last_exported_rev: u64,
    /// Length unit of model coordinates (default metre); declared/converted by unit-aware exporters.
    pub unit: Unit,
    /// glTF export defaults (pivot, auto-smooth), set by `pivot(...)` / `smooth(...)` statements or CLI flags.
    pub export_settings: ExportSettings,
    pub strict_manifold: bool,
    pub allow_fs_import: bool,
    pub fs_import_root: Option<std::path::PathBuf>,
    /// Additional allowed root directories for filesystem imports (e.g. repeatable MCP `--root`).
    /// Boxed to keep `Scene` compact in enums (`LoadedGeometry` / `LoadedCadInput`).
    pub(crate) fs_import_roots: Option<Box<[std::path::PathBuf]>>,
    pub max_faces_per_part: usize,
    pub max_statements: usize,
    pub assets: BTreeMap<String, Vec<u8>>,
    pub query_notes: Vec<String>,
    pub eval_warnings: Vec<String>,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn observed_volume_delta(previous: f64, current: f64) -> f64 {
    let delta = current - previous;
    let tolerance = previous.abs().max(current.abs()) * 1e-9;
    if delta.abs() > tolerance {
        delta
    } else {
        0.0
    }
}
