//! Imports shared by the DFM audit submodules.
pub(super) use crate::core::math::{Aabb, Vec3};
pub(super) use crate::core::mesh::{edge_key, EdgeAdjacency};
pub(super) use crate::core::spatial::clearance;
pub(super) use crate::core::{MeshInvariants, PolyMesh, Scene};
pub(super) use crate::print::bvh::TriBvh;
pub(super) use crate::print::profiles::{MaterialProfile, PrinterProfile, Tech};
pub(super) use serde::{Deserialize, Serialize};
pub(super) use std::collections::{BTreeMap, BTreeSet, HashMap};
