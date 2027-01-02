
use super::field::default_one_f64;
use super::*;
use crate::core::attributes::GeometryAttributes;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use serde::{Deserialize, Serialize};
use smallvec::smallvec;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshCircleFillType {
    #[default]
    None,
    TriangleFan,
    Ngon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GeoNodeKind {
    Grid {
        size_x: f64,
        size_y: f64,
        verts_x: usize,
        verts_y: usize,
    },
    Cube {
        sx: f64,
        sy: f64,
        sz: f64,
    },
    UvSphere {
        radius: f64,
        u_segs: usize,
        v_segs: usize,
    },
    LineCurve {
        points: Vec<[f64; 3]>,
    },
    ExternalMesh {
        input_key: String,
    },
    Transform {
        input: String,
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_deg: [f64; 3],
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    Subdivide {
        input: String,
        levels: u8,
        #[serde(default)]
        crease_sharp: bool,
    },
    SubdivideMesh {
        input: String,
        #[serde(default = "default_subdivide_mesh_level")]
        level: u8,
    },
    Solidify {
        input: String,
        thickness: f64,
        #[serde(default)]
        open_top: bool,
    },
    MeshBevel {
        input: String,
        width: f64,
        #[serde(default = "default_bevel_segments")]
        segments: usize,
        #[serde(default = "default_bevel_profile")]
        profile: f64,
    },
    EdgeSplit {
        input: String,
        #[serde(default = "default_edge_split_angle")]
        split_angle_deg: f64,
    },
    DualMesh {
        input: String,
    },
    SeparateComponents {
        input: String,
    },
    UvUnwrap {
        input: String,
        #[serde(default = "default_uv_unwrap_angle")]
        angle_deg: f64,
        #[serde(default = "default_uv_margin")]
        margin: f32,
    },
    UvPackIslands {
        input: String,
        #[serde(default = "default_uv_margin")]
        margin: f32,
    },
    CurveToMesh {
        curve: String,
        radius: f64,
        #[serde(default = "default_one_f64")]
        tip_scale: f64,
        #[serde(default = "default_radial_segs")]
        radial_segs: usize,
        #[serde(default)]
        profile_curve: Option<String>,
        #[serde(default)]
        taper_curve: Option<String>,
    },
    EdgePathsToCurves {
        mesh: String,
        #[serde(default)]
        start_field: Option<Box<FieldExpr>>,
        #[serde(default)]
        next_field: Option<Box<FieldExpr>>,
    },
    Boolean {
        a: String,
        b: String,
        op: String,
    },
    DistributePointsOnFaces {
        mesh: String,
        count: usize,
        #[serde(default)]
        seed: u64,
        #[serde(default)]
        density_field: Option<FieldExpr>,
    },
    InstanceOnPoints {
        points: String,
        instance: String,
        #[serde(default = "default_one_f64")]
        base_scale: f64,
        #[serde(default)]
        scale_field: Option<FieldExpr>,
        #[serde(default = "default_true_bool")]
        align_to_normal: bool,
        #[serde(default)]
        seed: u64,
    },
    RealizeInstances {
        instances: String,
    },
    JoinGeometry {
        inputs: Vec<String>,
    },
    SetMaterialColor {
        input: String,
        rgba: [f32; 4],
        #[serde(default)]
        metallic: f32,
        #[serde(default = "default_rough")]
        roughness: f32,
    },
    SetPosition {
        input: String,
        offset_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    DeleteGeometry {
        input: String,
        selection_field: Box<FieldExpr>,
        #[serde(default)]
        invert: bool,
    },
    StoreNamedAttribute {
        input: String,
        name: String,
        domain: String,
        value_field: Box<FieldExpr>,
    },
    ResampleCurve { curve: String, count: usize },
    CurveToPoints { curve: String },
    MeshToPoints { mesh: String },
    Switch {
        switch: bool,
        false_input: String,
        true_input: String,
    },
    CurvePrimitiveArc {
        center: [f64; 3],
        start: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    CurvePrimitiveCircle { radius: f64, resolution: usize },
    CurvePrimitiveStar {
        inner_radius: f64,
        outer_radius: f64,
        points: usize,
        resolution: usize,
    },
    CurvePrimitiveSpiral {
        start_radius: f64,
        end_radius: f64,
        rotations: f64,
        steps: usize,
    },
    CurvePrimitiveBezierSegment {
        start: [f64; 3],
        start_handle: [f64; 3],
        end_handle: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    CurvePrimitiveQuadrilateral {
        width: f64,
        height: f64,
    },
    FillCurve { curve: String },
    FilletCurve {
        curve: String,
        radius: Box<FieldExpr>,
    },
    TrimCurve {
        curve: String,
        start_u: Box<FieldExpr>,
        end_u: Box<FieldExpr>,
    },
    ReverseCurve { curve: String },
    SubdivideCurve {
        curve: String,
        cuts: Box<FieldExpr>,
    },
    SetMaterial {
        input: String,
        material_index: Box<FieldExpr>,
    },
    SetId {
        input: String,
        id_field: Box<FieldExpr>,
    },
    SetShadeSmooth {
        input: String,
        smooth: Box<FieldExpr>,
    },
    PointsToVertices { points: String },
    ExtrudeMesh {
        input: String,
        offset: [f64; 3],
    },
    ExtrudeMeshMode {
        input: String,
        #[serde(default)]
        offset: Option<[f64; 3]>,
        #[serde(default = "default_one_f64")]
        offset_scale: f64,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        individual: bool,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    DeletePoints {
        input: String,
        selection_field: Box<FieldExpr>,
        #[serde(default)]
        invert: bool,
    },
    MeshPrimitiveCone {
        radius_bottom: f64,
        radius_top: f64,
        depth: f64,
        vertices: usize,
        #[serde(default = "default_fill_ngon")]
        fill_type: MeshCircleFillType,
    },
    MeshPrimitiveCylinder {
        radius: f64,
        depth: f64,
        vertices: usize,
        #[serde(default = "default_fill_ngon")]
        fill_type: MeshCircleFillType,
    },
    RenameAttribute {
        input: String,
        old_name: String,
        new_name: String,
    },
    RemoveAttribute { input: String, name: String },
    BlurAttribute {
        input: String,
        name: String,
        iterations: usize,
    },
    EvaluateOnDomain {
        input: String,
        attribute: String,
        domain: String,
    },
    TransferAttributeNode {
        input: String,
        source: String,
        attribute: String,
    },
    SampleIndexAttribute {
        input: String,
        source_attribute: String,
        dest_attribute: String,
        index_field: Box<FieldExpr>,
    },
    EvaluateAtIndex {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        index_field: Box<FieldExpr>,
        value_field: Box<FieldExpr>,
        #[serde(default)]
        clamp: bool,
    },
    SampleIndex {
        input: String,
        geometry: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        index_field: Box<FieldExpr>,
        value_field: Box<FieldExpr>,
        #[serde(default)]
        clamp: bool,
    },
    StoreVectorAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<VectorFieldExpr>,
    },
    StoreColorAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<ColorFieldExpr>,
    },
    StoreRotationAttribute {
        input: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<RotationFieldExpr>,
    },
    SetPositionVector {
        input: String,
        offset_field: Box<VectorFieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SeparateVector {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        vector_field: Box<VectorFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    CombineVector {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    SeparateScale {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        vector_field: Box<VectorFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    CombineScale {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    SeparateColor {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        color_field: Box<ColorFieldExpr>,
        dest_r: String,
        dest_g: String,
        dest_b: String,
        dest_a: String,
        #[serde(default = "default_color_mode_rgb")]
        mode: String,
    },
    CombineColor {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        red_field: Box<FieldExpr>,
        green_field: Box<FieldExpr>,
        blue_field: Box<FieldExpr>,
        #[serde(default)]
        alpha_field: Option<Box<FieldExpr>>,
    },
    SeparateRotation {
        input: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        rotation_field: Box<RotationFieldExpr>,
        dest_x: String,
        dest_y: String,
        dest_z: String,
    },
    CombineRotation {
        input: String,
        dest_attribute: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        x_field: Box<FieldExpr>,
        y_field: Box<FieldExpr>,
        z_field: Box<FieldExpr>,
    },
    StoreCurveAttribute {
        curve: String,
        name: String,
        #[serde(default = "default_point_domain")]
        domain: String,
        value_field: Box<FieldExpr>,
    },
    SetCurveHandleType {
        curve: String,
        handle_type: String,
        #[serde(default = "default_handle_mode_both")]
        mode: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetCurveHandles {
        curve: String,
        mode: String,
        position_field: Box<VectorFieldExpr>,
        #[serde(default)]
        offset_field: Option<Box<VectorFieldExpr>>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetCurveSplineType {
        curve: String,
        spline_type: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    ExternalGreasePencil {
        input_key: String,
    },
    CurvesToGreasePencil { curve: String },
    DeformCurvesOnSurface { curve: String, surface: String },
    DeformCurvesOnSurfaceRest {
        curve: String,
        rest_surface: String,
        deformed_surface: String,
    },
    ImageSource {
        name: String,
        width: u32,
        height: u32,
        #[serde(default = "default_image_depth")]
        depth: u32,
        #[serde(default)]
        has_alpha: bool,
        #[serde(default)]
        is_float: bool,
        #[serde(default)]
        is_hdr: bool,
        #[serde(default)]
        is_tiled: bool,
    },
    ImageInfo { image: String },
    GreasePencilToAttributedCurves {
        grease_pencil: String,
        #[serde(default)]
        all_strokes: bool,
    },
    GreasePencilToCurves {
        grease_pencil: String,
        #[serde(default)]
        stroke_index: usize,
        #[serde(default)]
        all_strokes: bool,
    },
    SetGreasePencilColor {
        grease_pencil: String,
        #[serde(default = "default_gp_color_mode_stroke")]
        mode: String,
        color_field: Box<ColorFieldExpr>,
        #[serde(default)]
        opacity_field: Option<Box<FieldExpr>>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetGreasePencilOpacity {
        grease_pencil: String,
        opacity_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetGreasePencilSoftness {
        grease_pencil: String,
        softness_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetGreasePencilDepthMode {
        grease_pencil: String,
        mode: String,
    },
    SetGreasePencilStrokeVisibility {
        grease_pencil: String,
        visibility_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetGreasePencilFillId {
        grease_pencil: String,
        fill_id_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    SetGreasePencilDrawTime {
        grease_pencil: String,
        draw_time_field: Box<FieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    GreasePencilMaterialInfo { material_index: usize },
    NamedLayerSelection {
        grease_pencil: String,
        layer_name: String,
    },
    MergeLayers {
        first: String,
        second: String,
    },
    FieldAverage { input: String, field: Box<FieldExpr> },
    FieldMin { input: String, field: Box<FieldExpr> },
    FieldMax { input: String, field: Box<FieldExpr> },
    CurvePrimitiveQuadraticBezier {
        start: [f64; 3],
        handle: [f64; 3],
        end: [f64; 3],
        resolution: usize,
    },
    MeshPrimitiveIcoSphere {
        radius: f64,
        subdivisions: usize,
    },
    MeshPrimitiveCube {
        #[serde(default = "default_one_f64")]
        sx: f64,
        #[serde(default = "default_one_f64")]
        sy: f64,
        #[serde(default = "default_one_f64")]
        sz: f64,
        #[serde(default = "default_two_usize")]
        verts_x: usize,
        #[serde(default = "default_two_usize")]
        verts_y: usize,
        #[serde(default = "default_two_usize")]
        verts_z: usize,
    },
    MeshPrimitiveCircle {
        radius: f64,
        vertices: usize,
        #[serde(default)]
        fill_type: MeshCircleFillType,
    },
    MeshPrimitiveLine {
        start: [f64; 3],
        end: [f64; 3],
        #[serde(default = "default_line_count")]
        count: usize,
    },
    DistributePointsInGrid {
        mesh: String,
        grid_resolution: [usize; 3],
    },
    DistributePointsInVolume {
        mesh: String,
        count: usize,
        seed: u64,
    },
    PointsToCurves { points: String },
    MeshToCurve { mesh: String },
    GeometryToInstance { geometry: String },
    MeshToVolume { mesh: String, voxel_size: f64 },
    VolumeToMesh { volume: String, threshold: f64 },
    PointsToVolume { points: String, voxel_size: f64 },
    SdfSphereVolume {
        center: [f64; 3],
        radius: f64,
        voxel_size: f64,
        #[serde(default = "default_sdf_padding")]
        padding: f64,
    },
    SdfBoxVolume {
        min: [f64; 3],
        max: [f64; 3],
        voxel_size: f64,
        #[serde(default = "default_sdf_padding")]
        padding: f64,
    },
    EndpointSelection {
        curve: String,
        #[serde(default = "default_count_field")]
        start_size: Box<FieldExpr>,
        #[serde(default = "default_count_field")]
        end_size: Box<FieldExpr>,
    },
    HairGroomCurves {
        scalp: String,
        #[serde(default = "default_hair_guides")]
        guide_count: usize,
        #[serde(default = "default_hair_points")]
        points_per_strand: usize,
        #[serde(default = "default_hair_len")]
        length: f64,
        #[serde(default = "default_hair_root_r")]
        root_radius: f64,
        #[serde(default = "default_hair_tip_r")]
        tip_radius: f64,
        #[serde(default)]
        children_per_guide: usize,
        #[serde(default)]
        curl_radius: f64,
        #[serde(default)]
        curl_turns_per_unit: f64,
        #[serde(default)]
        comb_dir: Option<[f64; 3]>,
        #[serde(default)]
        comb_strength: f64,
        #[serde(default)]
        smooth_iterations: usize,
        #[serde(default)]
        smooth_strength: f64,
        #[serde(default)]
        straighten_strength: f64,
        #[serde(default = "default_one_f64")]
        length_scale: f64,
        #[serde(default = "default_hair_radial")]
        radial_segments: usize,
        #[serde(default)]
        seed: u64,
    },
    CombineBundle {
        entries: BTreeMap<String, String>,
    },
    JoinBundle {
        bundles: Vec<String>,
    },
    SeparateBundle {
        bundle: String,
        key: String,
    },
    CombineList {
        items: Vec<String>,
    },
    GetListItem {
        list: String,
        index: usize,
    },
    Closure {
        input_param: String,
        body_nodes: BTreeMap<String, GeoNodeKind>,
        output_node: String,
    },
    EvaluateClosure {
        closure: String,
        input: String,
    },
    GridAdvect {
        volume: String,
        velocity: [f64; 3],
        dt: f64,
    },
    GridClip {
        volume: String,
        min: f32,
        max: f32,
    },
    GridCurl {
        vx: String,
        vy: String,
        vz: String,
    },
    GridDivergence {
        vx: String,
        vy: String,
        vz: String,
    },
    GridGradient {
        volume: String,
        axis: String,
    },
    GridLaplacian {
        volume: String,
    },
    GridMean {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    GridMedian {
        volume: String,
    },
    GridPoisson {
        rhs: String,
        #[serde(default = "default_poisson_iters")]
        iterations: usize,
    },
    GridPrune {
        volume: String,
        threshold: f32,
    },
    GridDilate {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    GridErode {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    GridTopologyBoolean {
        a: String,
        b: String,
        op: String,
    },
    GridSample {
        volume: String,
        position: [f64; 3],
    },
    GridVoxelInfo {
        volume: String,
    },
    GridResample {
        volume: String,
        voxel_size: f64,
    },
    GridMath {
        a: String,
        #[serde(default)]
        b: Option<String>,
        op: String,
        #[serde(default)]
        scalar: f32,
    },
    GridDeactivate {
        volume: String,
        #[serde(default)]
        threshold: f32,
    },
    GridToPoints {
        volume: String,
        #[serde(default)]
        threshold: f32,
    },
    VolumeCube {
        center: [f64; 3],
        size: f64,
        voxel_size: f64,
        #[serde(default = "default_one_f32")]
        value: f32,
    },
    SdfGridBoolean {
        a: String,
        b: String,
        op: String,
    },
    SdfOffset {
        volume: String,
        offset: f64,
    },
    SdfFillet {
        volume: String,
        radius: f64,
    },
    SdfMeanCurvature {
        volume: String,
    },
    SdfMean {
        volume: String,
        #[serde(default = "default_one_usize")]
        iterations: usize,
    },
    SdfMedian {
        volume: String,
    },
    SdfLaplacian {
        volume: String,
    },
    FieldToGrid {
        field: Box<FieldExpr>,
        voxel_size: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
    },
    PointsToSdfGrid {
        points: String,
        voxel_size: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
    },
    GridSampleIndex {
        volume: String,
        index: [i64; 3],
    },
    GridSetBackground {
        volume: String,
        background: f32,
    },
    GridSetTransform {
        volume: String,
        translate: [f64; 3],
    },
    RasterizePoints {
        points: String,
        voxel_size: f64,
        radius: f64,
        bounds_min: [f64; 3],
        bounds_max: [f64; 3],
    },
    SimulationZone {
        initial: String,
        step_nodes: BTreeMap<String, GeoNodeKind>,
        state_param: String,
        step_output: String,
        steps: usize,
        dt: f64,
        #[serde(default)]
        skip_frames: usize,
    },
    RepeatZone {
        initial: String,
        body_nodes: BTreeMap<String, GeoNodeKind>,
        state_param: String,
        body_output: String,
        iterations: usize,
    },
    ForEachElement {
        input: String,
        domain: String,
        body_nodes: BTreeMap<String, GeoNodeKind>,
        body_output: String,
    },
    BakeGeometry {
        input: String,
        bake_id: String,
    },
    ImportObj {
        path: String,
    },
    ImportStl {
        path: String,
    },
    ImportCsv {
        path: String,
    },
    ImportText {
        path: String,
    },
    ImportPly {
        path: String,
    },
    ImportVdb {
        path: String,
    },
    ImportSpz {
        path: String,
    },
    ToSparseVolume {
        volume: String,
        #[serde(default = "default_sparse_tol")]
        tolerance: f32,
    },
    ToDenseVolume {
        volume: String,
    },
    XpbdSolver {
        mesh: String,
        #[serde(default = "default_xpbd_steps")]
        steps: usize,
        #[serde(default = "default_xpbd_dt")]
        dt: f64,
        #[serde(default = "default_gravity_z")]
        gravity: [f64; 3],
        #[serde(default = "default_one_f64")]
        stiffness: f64,
        #[serde(default = "default_damping")]
        damping: f64,
        #[serde(default)]
        pin_top: bool,
        #[serde(default)]
        floor_z: Option<f64>,
        #[serde(default = "default_xpbd_iters")]
        iterations: usize,
        #[serde(default)]
        pinned_indices: Vec<usize>,
        #[serde(default)]
        bend_stiffness: f64,
        #[serde(default)]
        friction: f64,
        #[serde(default)]
        constraint_coloring: bool,
        #[serde(default)]
        collider: Option<String>,
    },
    GeometryProximity {
        mesh: String,
        target: String,
    },
    Raycast {
        mesh: String,
        origin: [f64; 3],
        direction: [f64; 3],
        #[serde(default = "default_raycast_max")]
        max_distance: f64,
    },
    IndexOfNearest {
        mesh: String,
        points: String,
    },
    SampleNearestSurface {
        mesh: String,
        position: [f64; 3],
    },
    SampleUvSurface {
        mesh: String,
        uv: [f64; 2],
    },
    AccumulateField {
        mesh: String,
        field: Box<FieldExpr>,
    },
    AttributeStatistic {
        mesh: String,
        attribute: String,
        statistic: String,
    },
    FieldVariance {
        mesh: String,
        field: Box<FieldExpr>,
    },
    CaptureAttribute {
        mesh: String,
        field: Box<FieldExpr>,
        #[serde(default = "default_point_domain")]
        domain: String,
        name: String,
    },
    DomainSize {
        mesh: String,
        domain: String,
    },
    GetAttributeNames {
        mesh: String,
    },
    SortElements {
        mesh: String,
        field: Box<FieldExpr>,
        #[serde(default)]
        descending: bool,
    },
    SplitToInstances {
        mesh: String,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
    },
    InstancesToPoints {
        instances: String,
    },
    SetInstanceTransform {
        instances: String,
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_yaw_deg: f64,
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    TranslateInstances {
        instances: String,
        #[serde(default)]
        translation: [f64; 3],
        #[serde(default = "default_true_bool")]
        local_space: bool,
    },
    RotateInstances {
        instances: String,
        #[serde(default)]
        rotation_deg: [f64; 3],
        #[serde(default = "default_true_bool")]
        local_space: bool,
    },
    ScaleInstances {
        instances: String,
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
        #[serde(default)]
        center: [f64; 3],
        #[serde(default = "default_true_bool")]
        local_space: bool,
    },
    BoundingBox {
        mesh: String,
    },
    ConvexHull {
        mesh: String,
    },
    Delaunay2D {
        mesh: String,
    },
    Triangulate {
        mesh: String,
    },
    MergeByDistance {
        mesh: String,
        #[serde(default)]
        distance: f64,
    },
    MergePoints {
        input: String,
        #[serde(default = "default_merge_points_distance")]
        distance: f64,
    },
    SetPointCloudType {
        input: String,
        #[serde(default)]
        selection: Option<Box<FieldExpr>>,
    },
    FaceGroupBoundaries {
        mesh: String,
    },
    SetGeometryName {
        geometry: String,
        name: String,
    },
    GeometryMaterials {
        geometry: String,
    },
    ScaleElements {
        mesh: String,
        #[serde(default = "default_one_f64")]
        scale: f64,
    },
    FlipFaces {
        mesh: String,
    },
    SeparateGeometry {
        mesh: String,
        selection_field: Box<FieldExpr>,
    },
    DuplicateElements {
        mesh: String,
        #[serde(default = "default_one_usize")]
        copies: usize,
        #[serde(default)]
        offset: [f64; 3],
    },
    ClusterByConnected {
        mesh: String,
    },
    ClusterByDistance {
        mesh: String,
        distance: f64,
    },
    ShortestEdgePaths {
        mesh: String,
        sources: Vec<usize>,
    },
    ConstructCurves {
        points: String,
    },
    SampleCurve {
        curve: String,
        #[serde(default)]
        factor: f64,
    },
    CurveLength {
        curve: String,
    },
    SetCurveRadius {
        curve: String,
        field: Box<FieldExpr>,
    },
    SetCurveTilt {
        curve: String,
        tilt_field: Box<FieldExpr>,
    },
    SetPointRadius {
        curve: String,
        radius_field: Box<FieldExpr>,
    },
    SetNurbsOrder {
        curve: String,
        order_field: Box<FieldExpr>,
    },
    SetNurbsWeight {
        curve: String,
        weight_field: Box<FieldExpr>,
    },
    SetSplineCyclic {
        curve: String,
        #[serde(default = "default_cyclic_field")]
        cyclic: Box<FieldExpr>,
    },
    SetSplineResolution {
        curve: String,
        #[serde(default = "default_spline_resolution")]
        resolution: Box<FieldExpr>,
    },
    InputSceneTime {},
    OffsetPointInCurve {
        curve: String,
        #[serde(default)]
        offset: i64,
    },
    MaterialReplace {
        mesh: String,
        from_index: i64,
        to_index: i64,
    },
    CombineMatrix {
        #[serde(default)]
        translate: [f64; 3],
        #[serde(default)]
        rotate_deg: [f64; 3],
        #[serde(default = "default_unit_scale")]
        scale: [f64; 3],
    },
    MatrixMultiply {
        a: String,
        b: String,
    },
    MatrixInvert {
        input: String,
    },
    MatrixTranspose {
        input: String,
    },
    MatrixDeterminant {
        input: String,
    },
    MatrixTransformPoint {
        matrix: String,
        point: [f64; 3],
    },
    MatrixProjectPoint {
        matrix: String,
        point: [f64; 3],
    },
    InputString {
        value: String,
    },
    StringLength {
        input: String,
    },
    StringFind {
        input: String,
        pattern: String,
    },
    StringFormat {
        template: String,
        value_input: String,
    },
    StringMatch {
        input: String,
        pattern: String,
    },
    StringReplace {
        input: String,
        from: String,
        to: String,
    },
    StringReverse {
        input: String,
    },
    StringSetCase {
        input: String,
        mode: String,
    },
    StringSlice {
        input: String,
        start: i64,
        end: i64,
    },
    StringSplit {
        input: String,
        #[serde(default)]
        delimiter: String,
    },
    StringJoin {
        input: String,
        #[serde(default)]
        delimiter: String,
    },
    StringToValue {
        input: String,
    },
    ValueToString {
        input: String,
    },
    SpecialCharacters {
        char_kind: String,
    },
    StringToCurves {
        input: String,
        #[serde(default = "default_one_f64")]
        size: f64,
        #[serde(default)]
        align_x: String,
        #[serde(default = "default_one_f64")]
        character_spacing: f64,
        #[serde(default = "default_one_f64")]
        word_spacing: f64,
        #[serde(default = "default_one_f64")]
        line_spacing: f64,
    },
    ListLength {
        input: String,
    },
    SortList {
        input: String,
        #[serde(default)]
        descending: bool,
    },
    FilterList {
        input: String,
    },
    FieldToList {
        mesh: String,
        field: Box<FieldExpr>,
    },
    GetBundleItem {
        bundle: String,
        item: String,
    },
    StoreBundleItem {
        bundle: String,
        item: String,
        value_input: String,
    },
    ClosureToList {
        input: String,
    },
    MenuSwitch {
        inputs: Vec<String>,
        menu_index: usize,
    },
    IndexSwitch {
        inputs: Vec<String>,
        index: i64,
    },
    Viewer {
        input: String,
    },
    Warning {
        input: String,
        message: String,
    },
    ObjectInfo {
        object_key: String,
    },
    SelfObject {
        #[serde(default = "default_self_object_input")]
        input: String,
    },
    NodeGroup {
        subgraph: Box<GeometryNodeGraph>,
        input: String,
    },
    Points {
        count: usize,
        #[serde(default)]
        position_field: Option<Box<VectorFieldExpr>>,
        #[serde(default)]
        radius_field: Option<Box<FieldExpr>>,
    },
    SetMeshNormal {
        input: String,
        normal_field: Box<VectorFieldExpr>,
        #[serde(default)]
        selection_field: Option<Box<FieldExpr>>,
        #[serde(default = "default_corner_domain")]
        domain: String,
    },
    StoreNamedVectorAttribute {
        input: String,
        name: String,
        domain: String,
        value_field: Box<VectorFieldExpr>,
    },
    StoreNamedColorAttribute {
        input: String,
        name: String,
        domain: String,
        value_field: Box<ColorFieldExpr>,
    },
    EdgeVertices {
        mesh: String,
    },
    QuadSphere {
        #[serde(default = "default_one_f64")]
        radius: f64,
        #[serde(default = "default_quadsphere_sub")]
        subdivisions: usize,
    },
    HeadForm(crate::core::primitives::HeadFormParams),
    TaperedTube {
        points: Vec<[f64; 3]>,
        #[serde(default = "default_tube_r")]
        radius: f64,
        #[serde(default)]
        r_start: Option<f64>,
        #[serde(default)]
        r_end: Option<f64>,
        #[serde(default = "default_one_f64")]
        mid_scale: f64,
        #[serde(default = "default_one_f64")]
        aspect: f64,
        #[serde(default = "default_radial_segs")]
        segs: usize,
        #[serde(default)]
        closed: bool,
    },
    SmoothBoolean {
        a: String,
        b: String,
        #[serde(default = "default_union_op")]
        op: String,
        #[serde(default = "default_smooth_blend")]
        blend: f64,
        #[serde(default)]
        voxel_size: f64,
    },
    MirrorMesh {
        input: String,
        #[serde(default = "default_axis_x")]
        axis: String,
        #[serde(default)]
        use_clip: bool,
        #[serde(default = "default_merge_thresh")]
        merge_threshold: f64,
        #[serde(default)]
        union: bool,
    },
    EllipsoidRecess {
        input: String,
        center: [f64; 3],
        radii: [f64; 3],
        #[serde(default = "default_dir_y")]
        dir: [f64; 3],
        depth: f64,
        #[serde(default)]
        mirror_x: bool,
    },
    SculptOp {
        input: String,
        #[serde(default = "default_sculpt_mode")]
        mode: String,
        #[serde(default)]
        at: Option<[f64; 3]>,
        #[serde(default)]
        path: Vec<[f64; 3]>,
        radius: f64,
        strength: f64,
        #[serde(default)]
        dir: [f64; 3],
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        subdivs: usize,
    },
    Shrinkwrap {
        input: String,
        target: String,
        #[serde(default)]
        offset: f64,
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default)]
        max_dist: f64,
        #[serde(default)]
        dir: Option<[f64; 3]>,
        #[serde(default)]
        preserve_thickness: bool,
    },
    ModifierStack {
        input: String,
        stack: crate::modifiers::ModifierStack,
    },
    SmoothUnion {
        inputs: Vec<String>,
        #[serde(default = "default_smooth_blend")]
        blend: f64,
        #[serde(default)]
        voxel_size: f64,
    },
    SurfaceTube {
        target: String,
        points: Vec<[f64; 3]>,
        #[serde(default)]
        bbox_relative: bool,
        #[serde(default)]
        dir: Option<[f64; 3]>,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        offset_start: Option<f64>,
        #[serde(default)]
        offset_end: Option<f64>,
        #[serde(default = "default_subdivide_path")]
        subdivide_path: usize,
        #[serde(default = "default_tube_r")]
        radius: f64,
        #[serde(default)]
        r_start: Option<f64>,
        #[serde(default)]
        r_end: Option<f64>,
        #[serde(default = "default_one_f64")]
        mid_scale: f64,
        #[serde(default = "default_one_f64")]
        aspect: f64,
        #[serde(default = "default_radial_segs")]
        segs: usize,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        max_dist: f64,
    },
    PlaceOnSurface {
        input: String,
        target: String,
        at: [f64; 3],
        #[serde(default)]
        bbox_relative: bool,
        #[serde(default)]
        dir: Option<[f64; 3]>,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        align_normal: bool,
        #[serde(default = "default_neg_y")]
        align_axis: [f64; 3],
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        max_dist: f64,
    },
    SurfaceRecess {
        input: String,
        at: [f64; 3],
        #[serde(default)]
        bbox_relative: bool,
        #[serde(default)]
        ray_dir: Option<[f64; 3]>,
        radii: [f64; 3],
        #[serde(default)]
        dir: Option<[f64; 3]>,
        depth: f64,
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        max_dist: f64,
    },
    SurfaceRibbon {
        target: String,
        points: Vec<[f64; 3]>,
        #[serde(default)]
        bbox_relative: bool,
        #[serde(default)]
        dir: Option<[f64; 3]>,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        offset_start: Option<f64>,
        #[serde(default)]
        offset_mid: Option<f64>,
        #[serde(default)]
        offset_end: Option<f64>,
        #[serde(default = "default_one_f64")]
        project_strength: f64,
        #[serde(default = "default_subdivide_path")]
        subdivide_path: usize,
        #[serde(default = "default_ribbon_w")]
        width: f64,
        #[serde(default)]
        w_start: Option<f64>,
        #[serde(default)]
        w_end: Option<f64>,
        #[serde(default = "default_ribbon_th")]
        thickness: f64,
        #[serde(default)]
        th_start: Option<f64>,
        #[serde(default)]
        th_end: Option<f64>,
        #[serde(default)]
        ridges: usize,
        #[serde(default = "default_ridge_depth")]
        ridge_depth: f64,
        #[serde(default)]
        ridge_skew: f64,
        #[serde(default = "default_ridge_sharpness")]
        ridge_sharpness: f64,
        #[serde(default)]
        roll_start_deg: f64,
        #[serde(default)]
        roll_end_deg: f64,
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        max_dist: f64,
    },
    StrandCluster {
        target: String,
        points: Vec<[f64; 3]>,
        #[serde(default)]
        bbox_relative: bool,
        #[serde(default)]
        dir: Option<[f64; 3]>,
        #[serde(default)]
        offset: f64,
        #[serde(default)]
        offset_start: Option<f64>,
        #[serde(default)]
        offset_mid: Option<f64>,
        #[serde(default)]
        offset_end: Option<f64>,
        #[serde(default = "default_one_f64")]
        project_strength: f64,
        #[serde(default = "default_subdivide_path")]
        subdivide_path: usize,
        #[serde(default = "default_ribbon_w")]
        width: f64,
        #[serde(default)]
        w_start: Option<f64>,
        #[serde(default)]
        w_end: Option<f64>,
        #[serde(default = "default_ribbon_th")]
        thickness: f64,
        #[serde(default)]
        th_start: Option<f64>,
        #[serde(default)]
        th_end: Option<f64>,
        #[serde(default = "default_strand_count")]
        strands: usize,
        #[serde(default = "default_strand_radial_segs")]
        radial_segs: usize,
        #[serde(default = "default_strand_aspect")]
        aspect: f64,
        #[serde(default = "default_clump_taper")]
        clump_taper: f64,
        #[serde(default)]
        tip_flare: f64,
        #[serde(default)]
        twist_turns: f64,
        #[serde(default = "default_strand_jitter")]
        jitter: f64,
        #[serde(default = "default_strand_seed")]
        seed: u64,
        #[serde(default)]
        roll_start_deg: f64,
        #[serde(default)]
        roll_end_deg: f64,
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        max_dist: f64,
    },
    PlaneTrim {
        input: String,
        point: [f64; 3],
        #[serde(default)]
        bbox_relative: bool,
        normal: [f64; 3],
        #[serde(default = "default_plane_softness")]
        softness: f64,
        #[serde(default = "default_one_f64")]
        strength: f64,
        #[serde(default)]
        region_radius: f64,
        #[serde(default)]
        mirror_x: bool,
    },
    SurfaceSculpt {
        input: String,
        #[serde(default = "default_sculpt_mode")]
        mode: String,
        #[serde(default)]
        at: Option<[f64; 3]>,
        #[serde(default)]
        path: Vec<[f64; 3]>,
        #[serde(default)]
        bbox_relative: bool,
        #[serde(default)]
        ray_dir: Option<[f64; 3]>,
        #[serde(default = "default_subdivide_path")]
        subdivide_path: usize,
        radius: f64,
        strength: f64,
        #[serde(default)]
        dir: Option<[f64; 3]>,
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        falloff: Option<String>,
        #[serde(default)]
        hardness: f64,
        #[serde(default)]
        autosmooth: f64,
        #[serde(default)]
        crease_pinch: f64,
        #[serde(default)]
        taper_start: f64,
        #[serde(default)]
        taper_end: f64,
        #[serde(default)]
        rake_teeth: usize,
        #[serde(default)]
        subdivs: usize,
        #[serde(default)]
        mirror_x: bool,
        #[serde(default)]
        max_dist: f64,
    },
}

fn default_quadsphere_sub() -> usize {
    3
}
fn default_tube_r() -> f64 {
    0.01
}
fn default_ribbon_w() -> f64 {
    0.03
}
fn default_ribbon_th() -> f64 {
    0.006
}
fn default_ridge_depth() -> f64 {
    0.35
}
fn default_ridge_sharpness() -> f64 {
    0.55
}
fn default_plane_softness() -> f64 {
    0.008
}
fn default_union_op() -> String {
    "union".to_string()
}
fn default_smooth_blend() -> f64 {
    0.02
}
fn default_axis_x() -> String {
    "x".to_string()
}
fn default_merge_thresh() -> f64 {
    1e-4
}
fn default_dir_y() -> [f64; 3] {
    [0.0, 1.0, 0.0]
}
fn default_neg_y() -> [f64; 3] {
    [0.0, -1.0, 0.0]
}
fn default_subdivide_path() -> usize {
    2
}
fn default_sculpt_mode() -> String {
    "clay".to_string()
}

fn default_corner_domain() -> String {
    "corner".to_string()
}

fn default_self_object_input() -> String {
    "input".to_string()
}

fn default_sparse_tol() -> f32 {
    1e-6
}
fn default_raycast_max() -> f64 {
    1e9
}
fn default_xpbd_steps() -> usize {
    12
}
fn default_xpbd_iters() -> usize {
    4
}
fn default_one_f32() -> f32 {
    1.0
}
fn default_xpbd_dt() -> f64 {
    1.0 / 60.0
}
fn default_gravity_z() -> [f64; 3] {
    [0.0, 0.0, -9.81]
}
fn default_damping() -> f64 {
    0.02
}

fn default_poisson_iters() -> usize {
    16
}

fn default_one_usize() -> usize {
    1
}
fn default_two_usize() -> usize {
    2
}
fn default_line_count() -> usize {
    2
}
fn default_merge_points_distance() -> f64 {
    0.01
}
fn default_fill_ngon() -> MeshCircleFillType {
    MeshCircleFillType::Ngon
}
fn default_subdivide_mesh_level() -> u8 {
    1
}
fn default_hair_guides() -> usize {
    16
}
fn default_hair_points() -> usize {
    5
}
fn default_hair_len() -> f64 {
    0.25
}
fn default_hair_root_r() -> f64 {
    0.006
}
fn default_hair_tip_r() -> f64 {
    0.001
}
fn default_hair_radial() -> usize {
    6
}

fn default_bevel_segments() -> usize {
    1
}

fn default_bevel_profile() -> f64 {
    2.0
}

fn default_edge_split_angle() -> f64 {
    30.0
}

fn default_uv_unwrap_angle() -> f64 {
    66.0
}

fn default_uv_margin() -> f32 {
    0.001
}

fn default_image_depth() -> u32 {
    4
}

fn default_count_field() -> Box<FieldExpr> {
    Box::new(FieldExpr::Const { value: 1.0 })
}

fn default_cyclic_field() -> Box<FieldExpr> {
    Box::new(FieldExpr::Const { value: 0.0 })
}

fn default_spline_resolution() -> Box<FieldExpr> {
    Box::new(FieldExpr::Const { value: 12.0 })
}

fn default_unit_scale() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}
fn default_radial_segs() -> usize {
    10
}
fn default_sdf_padding() -> f64 {
    0.5
}
fn default_true_bool() -> bool {
    true
}
fn default_rough() -> f32 {
    0.55
}
fn default_point_domain() -> String {
    "point".to_string()
}
fn default_color_mode_rgb() -> String {
    "rgb".to_string()
}
fn default_handle_mode_both() -> String {
    "both".to_string()
}
fn default_gp_color_mode_stroke() -> String {
    "stroke".to_string()
}
fn default_strand_count() -> usize {
    7
}
fn default_strand_radial_segs() -> usize {
    8
}
fn default_strand_aspect() -> f64 {
    0.65
}
fn default_clump_taper() -> f64 {
    0.72
}
fn default_strand_jitter() -> f64 {
    0.25
}
fn default_strand_seed() -> u64 {
    1
}

#[path = "graph_eval.rs"]
mod graph_eval;
pub use self::graph_eval::*;

