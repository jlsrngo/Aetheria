use crate::components::{
    BadgeVariant, card_box, empty_state, kv_row, panel_header, primary_pill_button, status_badge,
};
use crate::panels::studio::{
    AssetBrowserState, ClipEditorState, ClipItem, CompositorNodeItem, CompositorState,
    GeoNodesState, GpLayerSummary, GreasePencilState, HairSculptState, OutlinerNode,
    OutlinerState, PhysicsPanelState, PrevisSwapState, RenderJob, RenderJobStatus,
    RenderQueueState, RigMannequinState, RigStudioState, ScriptPanelState, ShaderEditorState,
    ShaderNodeItem, StudioPanelKind, StudioPanelState, StudioPreviewState, StudioViewportState,
    TexturePaintState, TimelineState, UvAction, UvAlignMode, UvEditorState, UvSculptBrush,
    UvUnwrapMethod, VseState,
};
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

#[derive(Debug, Clone)]
pub enum StudioPanelEvent {
    RequestOpenChat,
}

const PANEL_GROUPS: &[(&str, &[StudioPanelKind])] = &[
    (
        "Scene",
        &[
            StudioPanelKind::Outliner,
            StudioPanelKind::PrevisSwap,
        ],
    ),
    (
        "Shading",
        &[
            StudioPanelKind::ShaderEditor,
            StudioPanelKind::UvEditor,
            StudioPanelKind::TexturePaint,
            StudioPanelKind::Compositor,
            StudioPanelKind::HairSculpt,
        ],
    ),
    (
        "Animation & Sim",
        &[
            StudioPanelKind::GeoNodes,
            StudioPanelKind::Physics,
            StudioPanelKind::ClipEditor,
            StudioPanelKind::Vse,
            StudioPanelKind::GreasePencil,
        ],
    ),
    ("Pipeline", &[StudioPanelKind::RenderQueue, StudioPanelKind::Script]),
];

fn panel_icon(kind: StudioPanelKind) -> AssetIcon {
    match kind {
        StudioPanelKind::Outliner => AssetIcon::Layers,
        StudioPanelKind::AssetBrowser => AssetIcon::LayoutGrid,
        StudioPanelKind::PrevisSwap => AssetIcon::Boxes,
        StudioPanelKind::ShaderEditor => AssetIcon::Palette,
        StudioPanelKind::TexturePaint => AssetIcon::Brush,
        StudioPanelKind::UvEditor => AssetIcon::LayoutGrid,
        StudioPanelKind::Vse => AssetIcon::Film,
        StudioPanelKind::Compositor => AssetIcon::SlidersHorizontal,
        StudioPanelKind::HairSculpt => AssetIcon::WandSparkles,
        StudioPanelKind::GeoNodes => AssetIcon::Workflow,
        StudioPanelKind::Physics => AssetIcon::Atom,
        StudioPanelKind::ClipEditor => AssetIcon::Clapperboard,
        StudioPanelKind::GreasePencil => AssetIcon::PenTool,
        StudioPanelKind::RenderQueue => AssetIcon::Film,
        StudioPanelKind::Script => AssetIcon::FileCode,
    }
}

pub struct StudioPanel {
    pub state: StudioPanelState,
    pub outliner: OutlinerState,
    pub asset_browser: AssetBrowserState,
    pub shader_editor: ShaderEditorState,
    pub geo_nodes: GeoNodesState,
    pub compositor: CompositorState,
    pub physics: PhysicsPanelState,
    pub render_queue: RenderQueueState,
    pub clip_editor: ClipEditorState,
    pub grease_pencil: GreasePencilState,
    pub hair_sculpt: HairSculptState,
    pub previs_swap: PrevisSwapState,
    pub texture_paint: TexturePaintState,
    pub uv_editor: UvEditorState,
    pub vse: VseState,
    pub script: ScriptPanelState,
    pub timeline: TimelineState,
    pub rig_studio: RigStudioState,
    pub rig_mannequin: RigMannequinState,
    pub preview: StudioPreviewState,
    pub viewport: StudioViewportState,
    pub chat_open: bool,
    pub show_sidebar: bool,
}

impl EventEmitter<StudioPanelEvent> for StudioPanel {}

impl StudioPanel {
    pub fn new() -> Self {
        Self {
            state: StudioPanelState::default(),
            outliner: OutlinerState::default(),
            asset_browser: AssetBrowserState::default(),
            shader_editor: ShaderEditorState::default(),
            geo_nodes: GeoNodesState::default(),
            compositor: CompositorState::default(),
            physics: PhysicsPanelState::default(),
            render_queue: RenderQueueState::default(),
            clip_editor: ClipEditorState::default(),
            grease_pencil: GreasePencilState::default(),
            hair_sculpt: HairSculptState::default(),
            previs_swap: PrevisSwapState::default(),
            texture_paint: TexturePaintState::default(),
            uv_editor: UvEditorState::default(),
            vse: VseState::default(),
            script: ScriptPanelState::default(),
            timeline: TimelineState::default(),
            rig_studio: RigStudioState::default(),
            rig_mannequin: RigMannequinState::default(),
            preview: StudioPreviewState {
                resolution: [1920, 1080],
                playing: false,
                muted: false,
            },
            viewport: StudioViewportState::default(),
            chat_open: true,
            show_sidebar: true,
        }
    }

    pub fn set_active_panel(&mut self, kind: StudioPanelKind) {
        self.state.active_panel = kind;
    }

    pub fn set_chat_open(&mut self, open: bool) {
        self.chat_open = open;
    }

    pub fn set_workspace_root(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        self.viewport.workspace_root = root;
        self.refresh_viewport_models_async(cx);
    }

    pub fn refresh_viewport_models_async(&mut self, cx: &mut Context<Self>) {
        let ws = self.viewport.workspace_root.clone();
        self.viewport.initial_scan_done = true;
        cx.spawn(async move |this, cx| {
            let models = cx
                .background_executor()
                .spawn(async move { super::viewport::scan_workspace_models_sync(ws.as_deref()) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                let prev_selected = panel.viewport.selected_model_path.clone();
                let next_selected = if let Some(prev) = &prev_selected {
                    if models.iter().any(|m| &m.path == prev) {
                        Some(prev.clone())
                    } else {
                        models.first().map(|m| m.path.clone())
                    }
                } else {
                    models.first().map(|m| m.path.clone())
                };
                let changed_model = next_selected != prev_selected;
                panel.viewport.models = models;
                panel.sync_assets_from_models();
                panel.viewport.selected_model_path = next_selected.clone();
                if changed_model {
                    panel.viewport.distance = None;
                }
                if next_selected.is_some()
                    && (changed_model || panel.viewport.frame_image.is_none())
                {
                    panel.request_viewport_render_async(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn sync_assets_from_models(&mut self) {
        for model in &self.viewport.models {
            if !self
                .asset_browser
                .assets
                .iter()
                .any(|a| a.path == model.path)
            {
                self.asset_browser
                    .assets
                    .push(super::asset_browser::AssetEntry {
                        id: format!("model:{}", model.path),
                        name: model.name.clone(),
                        category: "Model".to_string(),
                        path: model.path.clone(),
                    });
            }
        }
    }

    pub fn select_viewport_model_async(&mut self, path: String, cx: &mut Context<Self>) {
        self.viewport.model_picker_open = false;
        self.viewport.selected_model_path = Some(path);
        self.viewport.distance = None;
        self.viewport.pan = [0.0, 0.0];
        self.viewport.orbit_deg = 35.0;
        self.viewport.pitch_deg = 18.0;
        self.request_viewport_render_async(cx);
    }

    pub fn evaluate_geo_nodes_async(&mut self, cx: &mut Context<Self>) {
        if self.geo_nodes.evaluating {
            return;
        }
        let graph_json = match self.geo_nodes.build_graph_json() {
            Ok(v) => v,
            Err(e) => {
                self.geo_nodes.last_error = Some(e);
                cx.notify();
                return;
            }
        };
        let ws = self.viewport.workspace_root.clone();
        self.geo_nodes.evaluating = true;
        self.geo_nodes.last_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { super::geo_nodes::evaluate_geo_nodes_sync(graph_json, ws) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.geo_nodes.evaluating = false;
                match res {
                    Ok(out) => {
                        panel.geo_nodes.last_summary = Some(out.summary);
                        panel.geo_nodes.last_error = None;
                        panel.geo_nodes.last_output_path = out.output_path.clone();
                        if let Some(path) = out.output_path {
                            panel.viewport.selected_model_path = Some(path);
                            panel.request_viewport_render_async(cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        panel.geo_nodes.last_error = Some(err);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn request_viewport_render_async(&mut self, cx: &mut Context<Self>) {
        let Some(model_path) = self.viewport.selected_model_path.clone() else {
            cx.notify();
            return;
        };
        if self.viewport.rendering {
            self.viewport.pending_rerender = true;
            return;
        }
        self.viewport.rendering = true;
        self.viewport.pending_rerender = false;
        self.viewport.last_error = None;
        self.viewport.render_seq = self.viewport.render_seq.wrapping_add(1);
        let width = self.viewport.width;
        let height = self.viewport.height;
        let orbit_deg = self.viewport.orbit_deg;
        let pitch_deg = self.viewport.pitch_deg;
        let distance = self.viewport.distance;
        let pan = self.viewport.pan;
        let profile = self.viewport.profile.clone();
        let show_floor = self.viewport.show_floor;
        let hidden_parts: Vec<usize> = self
            .outliner
            .nodes
            .iter()
            .filter(|n| !n.visible)
            .filter_map(|n| n.id.strip_prefix("glb-part-")?.parse::<usize>().ok())
            .collect();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    super::viewport::render_model_sync(
                        model_path,
                        width,
                        height,
                        orbit_deg,
                        pitch_deg,
                        distance,
                        pan,
                        profile,
                        show_floor,
                        hidden_parts,
                    )
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.viewport.rendering = false;
                match result {
                    Ok(out) => {
                        let first_for_model =
                            panel.viewport.last_model_name.as_deref() != Some(out.model_name.as_str());
                        panel.viewport.suggested_distance = out.suggested_distance;
                        if panel.viewport.distance.is_none() || first_for_model {
                            panel.viewport.distance = Some(out.suggested_distance);
                        }
                        panel.viewport.last_model_name = Some(out.model_name);
                        panel.viewport.vertex_count = out.vertex_count;
                        panel.viewport.triangle_count = out.triangle_count;
                        panel.viewport.last_render_ms = out.render_ms;
                        panel.viewport.adapter_summary = Some(out.adapter_summary);
                        panel.viewport.parts = out.parts;
                        panel.viewport.last_error = None;
                        panel.viewport.set_frame_png(out.png_bytes, cx);
                        let prev_hidden: std::collections::HashSet<String> = panel
                            .outliner
                            .nodes
                            .iter()
                            .filter(|n| !n.visible)
                            .map(|n| n.id.clone())
                            .collect();
                        let mut next_nodes = panel.viewport.build_outliner_nodes();
                        if !first_for_model {
                            for n in &mut next_nodes {
                                if prev_hidden.contains(&n.id) {
                                    n.visible = false;
                                }
                            }
                        }
                        panel.outliner.nodes = next_nodes;
                    }
                    Err(err) => {
                        panel.viewport.last_error = Some(err);
                    }
                }
                if panel.viewport.pending_rerender {
                    panel.viewport.pending_rerender = false;
                    panel.request_viewport_render_async(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn step_timeline(&mut self, delta: i32) {
        let next = (self.timeline.current_frame as i32 + delta)
            .clamp(self.timeline.start_frame as i32, self.timeline.end_frame as i32);
        self.timeline.current_frame = next as u32;
        self.clip_editor.playhead_frame = self.timeline.current_frame;
    }

    pub fn render_assets_only(&self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let header = div()
            .flex_shrink_0()
            .w_full()
            .px_6()
            .pt_6()
            .pb_4()
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .max_w(px(1020.))
                    .mx_auto()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Asset Browser"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Browse and manage 3D meshes, textures, shaders, and audio in your workspace."),
                    ),
            );

        let body = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("assets-page-scroll")
                    .v_flex()
                    .size_full()
                    .min_h_full()
                    .px_6()
                    .pb_6()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .w_full()
                            .max_w(px(1020.))
                            .mx_auto()
                            .min_h(px(540.))
                            .gap_4()
                            .p_6()
                            .rounded_xl()
                            .bg(theme.sidebar)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(Icon::new(AssetIcon::LayoutGrid).size(px(15.)))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(theme.foreground)
                                                    .child("Workspace Asset Catalog"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(format!(
                                                "{} indexed asset(s)",
                                                self.asset_browser.assets.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .p_4()
                                    .rounded(px(10.))
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(if self.asset_browser.assets.is_empty() {
                                        empty_state(
                                            "Asset Browser",
                                            "Workspace assets (3D meshes, audio, textures) appear here.",
                                            cx,
                                        )
                                        .into_any_element()
                                    } else {
                                        div()
                                            .v_flex()
                                            .gap_2()
                                            .children(
                                                self.asset_browser
                                                    .assets
                                                    .iter()
                                                    .map(|a| kv_row(a.name.clone(), a.category.clone(), cx)),
                                            )
                                            .into_any_element()
                                    }),
                            ),
                    ),
            );

        div()
            .relative()
            .v_flex()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.background)
            .child(header)
            .child(body)
    }

    pub fn render_render_queue_only(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let header = div()
            .flex_shrink_0()
            .w_full()
            .px_6()
            .pt_6()
            .pb_4()
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .max_w(px(1020.))
                    .mx_auto()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child("Render Queue"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Manage background wgpu and FFmpeg MP4/AAC export jobs."),
                    ),
            );

        let body = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("render-page-scroll")
                    .v_flex()
                    .size_full()
                    .min_h_full()
                    .px_6()
                    .pb_6()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .w_full()
                            .max_w(px(1020.))
                            .mx_auto()
                            .min_h(px(540.))
                            .gap_4()
                            .p_6()
                            .rounded_xl()
                            .bg(theme.sidebar)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(Icon::new(AssetIcon::Film).size(px(15.)))
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .text_color(theme.foreground)
                                                            .child("Native Render Queue"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(format!(
                                                        "{} queued job(s)",
                                                        self.render_queue.jobs.len()
                                                    )),
                                            ),
                                    )
                                    .child(
                                        primary_pill_button("rq-page-add", "Queue Render")
                                            .icon(Icon::new(AssetIcon::Plus).xsmall())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let n = this.render_queue.jobs.len() + 1;
                                                this.render_queue.jobs.push(RenderJob {
                                                    id: format!("job-{n}"),
                                                    label: format!("Shot {n} (1920x1080)"),
                                                    status: RenderJobStatus::Queued,
                                                    progress: 0.0,
                                                });
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when(self.render_queue.jobs.is_empty(), |el| {
                                el.child(
                                    div()
                                        .p_4()
                                        .rounded(px(10.))
                                        .bg(theme.background)
                                        .border_1()
                                        .border_color(theme.border)
                                        .child(empty_state(
                                            "Render Queue",
                                            "Queue shots for native FFmpeg/wgpu render.",
                                            cx,
                                        )),
                                )
                            })
                            .children(self.render_queue.jobs.iter().map(|job| {
                                let (lbl, variant) = match job.status {
                                    RenderJobStatus::Queued => ("Queued", BadgeVariant::Secondary),
                                    RenderJobStatus::Rendering => ("Rendering", BadgeVariant::Default),
                                    RenderJobStatus::Done => ("Done", BadgeVariant::Success),
                                    RenderJobStatus::Failed => ("Failed", BadgeVariant::Danger),
                                };
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .p_4()
                                    .rounded(px(10.))
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(div().text_sm().child(job.label.clone()))
                                    .child(status_badge(
                                        format!("{lbl} {:.0}%", job.progress * 100.0),
                                        variant,
                                        cx,
                                    ))
                            })),
                    ),
            );

        div()
            .relative()
            .v_flex()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.background)
            .child(header)
            .child(body)
    }

    fn render_panel_body(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        match self.state.active_panel {
            StudioPanelKind::Outliner => {
                let vp_el = super::viewport::render_viewport_card(
                    &self.viewport,
                    cx,
                    |this, cx| this.refresh_viewport_models_async(cx),
                    |this, cx| {
                        this.viewport.reset_camera();
                        this.request_viewport_render_async(cx);
                    },
                    |this, cx| {
                        this.viewport.toggle_profile();
                        this.request_viewport_render_async(cx);
                    },
                    |this, cx| {
                        this.viewport.model_picker_open = !this.viewport.model_picker_open;
                        if this.viewport.model_picker_open {
                            this.refresh_viewport_models_async(cx);
                        }
                        cx.notify();
                    },
                    |this, path, cx| {
                        this.select_viewport_model_async(path, cx);
                    },
                    |this, ev, cx| {
                        this.viewport.handle_mouse_down(ev);
                        cx.notify();
                    },
                    |this, ev, cx| {
                        if this.viewport.handle_mouse_move(ev) {
                            this.request_viewport_render_async(cx);
                        }
                    },
                    |this, _, cx| {
                        this.viewport.handle_mouse_up();
                        cx.notify();
                    },
                    |this, ev, cx| {
                        if this.viewport.handle_scroll_wheel(ev) {
                            this.request_viewport_render_async(cx);
                        }
                    },
                );

                div()
                    .v_flex()
                    .size_full()
                    .min_h_0()
                    .gap_3()
                    .child(vp_el)
                    .when(!self.outliner.nodes.is_empty(), |el| {
                        el.child(
                            div()
                                .id("outliner-parts-strip")
                                .v_flex()
                                .flex_shrink_0()
                                .max_h(px(148.))
                                .gap_1()
                                .overflow_y_scrollbar()
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .px_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_semibold()
                                                .text_color(theme.muted_foreground)
                                                .child(format!(
                                                    "Scene Parts ({})",
                                                    self.outliner.nodes.len()
                                                )),
                                        )
                                        .child(
                                            Button::new("outliner-add-obj")
                                                .xsmall()
                                                .ghost()
                                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                                .label("Add Object")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    let n = this.outliner.nodes.len() + 1;
                                                    this.outliner.nodes.push(OutlinerNode {
                                                        id: format!("obj-{n}"),
                                                        name: format!("Object {n}"),
                                                        kind: "Mesh".to_string(),
                                                        visible: true,
                                                        children: Vec::new(),
                                                    });
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .children(self.outliner.nodes.iter().enumerate().map(|(idx, node)| {
                                    let selected = self.outliner.selected_id.as_deref()
                                        == Some(node.id.as_str());
                                    let id = node.id.clone();
                                    let vis_id = node.id.clone();
                                    div()
                                        .id(("outliner-row", idx))
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(px(6.))
                                        .cursor_pointer()
                                        .bg(if selected {
                                            theme.list_active
                                        } else {
                                            theme.popover
                                        })
                                        .border_1()
                                        .border_color(theme.border)
                                        .hover(|s| s.bg(theme.list_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.outliner.selected_id = Some(id.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap_2()
                                                .child(Icon::new(AssetIcon::Layers).size(px(12.)))
                                                .child(div().text_xs().child(node.name.clone())),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap_2()
                                                .child(status_badge(
                                                    node.kind.clone(),
                                                    BadgeVariant::Secondary,
                                                    cx,
                                                ))
                                                .child(
                                                    Button::new(("outliner-vis", idx))
                                                        .xsmall()
                                                        .ghost()
                                                        .icon(Icon::new(if node.visible {
                                                            AssetIcon::Eye
                                                        } else {
                                                            AssetIcon::EyeOff
                                                        }).size(px(12.)))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            if let Some(n) = this
                                                                .outliner
                                                                .nodes
                                                                .iter_mut()
                                                                .find(|x| x.id == vis_id)
                                                            {
                                                                n.visible = !n.visible;
                                                            }
                                                            this.request_viewport_render_async(cx);
                                                        })),
                                                ),
                                        )
                                })),
                        )
                    })
                    .into_any_element()
            }
            StudioPanelKind::AssetBrowser => div()
                .v_flex()
                .gap_3()
                .when(self.asset_browser.assets.is_empty(), |el| {
                    el.child(card_box(cx).child(empty_state(
                        "Asset Browser",
                        "Workspace assets (3D meshes, audio, textures) appear here.",
                        cx,
                    )))
                })
                .children(self.asset_browser.assets.iter().map(|a| {
                    card_box(cx).child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(a.name.clone()))
                            .child(status_badge(a.category.clone(), BadgeVariant::Outline, cx)),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::ShaderEditor => div()
                .v_flex()
                .gap_3()
                .child(
                    div().h_flex().gap_2().child(
                        Button::new("shader-add-node")
                            .xsmall()
                            .secondary()
                            .icon(Icon::new(AssetIcon::Plus).size(px(13.)))
                            .label("Add Shader Node")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = this.shader_editor.nodes.len() + 1;
                                this.shader_editor.nodes.push(ShaderNodeItem {
                                    id: format!("sh-{n}"),
                                    op: "PrincipledBSDF".to_string(),
                                    position: [n as f32 * 40.0, 20.0],
                                });
                                cx.notify();
                            })),
                    ),
                )
                .when(self.shader_editor.nodes.is_empty(), |el| {
                    el.child(card_box(cx).child(empty_state(
                        "Shader Editor",
                        "Add Material IR nodes to inspect or edit.",
                        cx,
                    )))
                })
                .children(self.shader_editor.nodes.iter().map(|n| {
                    card_box(cx).child(
                        div()
                            .h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_sm().child(n.op.clone()))
                            .child(status_badge(n.id.clone(), BadgeVariant::Secondary, cx)),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::GeoNodes => div()
                .v_flex()
                .gap_3()
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("geo-add-quadsphere")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                .label("QuadSphere")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.geo_nodes.add_node_preset("quad_sphere");
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("geo-add-headform")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                .label("HeadForm")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.geo_nodes.add_node_preset("head_form");
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("geo-add-smoothbool")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                .label("SmoothBool")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.geo_nodes.add_node_preset("smooth_boolean");
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("geo-add-transform")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                .label("Transform")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.geo_nodes.add_node_preset("transform");
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("geo-add-subdiv")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                .label("Subsurf")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.geo_nodes.add_node_preset("subdivide");
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("geo-add-mirror")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(12.)))
                                .label("Mirror")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.geo_nodes.add_node_preset("mirror_mesh");
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("geo-eval-viewport")
                                .xsmall()
                                .primary()
                                .label(if self.geo_nodes.evaluating {
                                    "Evaluating..."
                                } else {
                                    "Evaluate -> Viewport"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.evaluate_geo_nodes_async(cx);
                                })),
                        ),
                )
                .when_some(self.geo_nodes.last_summary.clone(), |el, summary| {
                    el.child(status_badge(summary, BadgeVariant::Success, cx))
                })
                .when_some(self.geo_nodes.last_error.clone(), |el, err| {
                    el.child(status_badge(err, BadgeVariant::Danger, cx))
                })
                .when(self.geo_nodes.nodes.is_empty(), |el| {
                    el.child(card_box(cx).child(empty_state(
                        "Procedural Mode (Geometry Nodes)",
                        "Build a non-destructive node graph (QuadSphere, HeadForm, SmoothBool, Transform, Subsurf, Mirror) and click Evaluate -> Viewport.",
                        cx,
                    )))
                })
                .children(self.geo_nodes.nodes.iter().enumerate().map(|(idx, n)| {
                    let nid_minus = n.id.clone();
                    let nid_plus = n.id.clone();
                    let nid_toggle = n.id.clone();
                    let nid_del = n.id.clone();
                    let summary = n.summary_line();
                    card_box(cx).child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        div()
                                            .h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(div().text_sm().font_semibold().child(n.kind.clone()))
                                            .child(status_badge(
                                                n.id.clone(),
                                                if n.enabled {
                                                    BadgeVariant::Secondary
                                                } else {
                                                    BadgeVariant::Outline
                                                },
                                                cx,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .gap_1()
                                            .child(
                                                Button::new(("geo-dec", idx))
                                                    .xsmall()
                                                    .secondary()
                                                    .label("-")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.geo_nodes.nudge_primary_param(&nid_minus, -0.01);
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(("geo-inc", idx))
                                                    .xsmall()
                                                    .secondary()
                                                    .label("+")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.geo_nodes.nudge_primary_param(&nid_plus, 0.01);
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(("geo-tog", idx))
                                                    .xsmall()
                                                    .secondary()
                                                    .label(if n.enabled { "On" } else { "Off" })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.geo_nodes.toggle_node(&nid_toggle);
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new(("geo-del", idx))
                                                    .xsmall()
                                                    .secondary()
                                                    .label("×")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.geo_nodes.remove_node(&nid_del);
                                                        cx.notify();
                                                    })),
                                            ),
                                    ),
                            )
                            .when(!summary.is_empty(), |row| {
                                row.child(div().text_xs().child(summary))
                            }),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::Compositor => div()
                .v_flex()
                .gap_3()
                .child(
                    Button::new("comp-add-node")
                        .xsmall()
                        .secondary()
                        .icon(Icon::new(AssetIcon::Plus).size(px(13.)))
                        .label("Add Effect")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let n = this.compositor.nodes.len() + 1;
                            this.compositor.nodes.push(CompositorNodeItem {
                                id: format!("fx-{n}"),
                                kind: "Bloom".to_string(),
                                enabled: true,
                            });
                            cx.notify();
                        })),
                )
                .children(self.compositor.nodes.iter().enumerate().map(|(idx, n)| {
                    let id = n.id.clone();
                    card_box(cx).child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(n.kind.clone()))
                            .child(
                                Switch::new(("comp-switch", idx))
                                    .checked(n.enabled)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(item) =
                                            this.compositor.nodes.iter_mut().find(|x| x.id == id)
                                        {
                                            item.enabled = !item.enabled;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::Physics => card_box(cx)
                .child(div().text_sm().font_semibold().child("Physics Simulation"))
                .child(kv_row(
                    "Status",
                    if self.physics.running {
                        "Running"
                    } else {
                        "Paused"
                    },
                    cx,
                ))
                .child(kv_row("Frame", self.physics.frame.to_string(), cx))
                .child(kv_row("Substeps", self.physics.substeps.to_string(), cx))
                .child(kv_row("Gravity Y", format!("{:.2}", self.physics.gravity_y), cx))
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            Button::new("phys-toggle")
                                .small()
                                .primary()
                                .icon(Icon::new(if self.physics.running {
                                    AssetIcon::Pause
                                } else {
                                    AssetIcon::Play
                                }).size(px(13.)))
                                .label(if self.physics.running {
                                    "Pause"
                                } else {
                                    "Play"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.physics.running = !this.physics.running;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("phys-step")
                                .small()
                                .secondary()
                                .label("Step")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.physics.frame += 1;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("phys-reset")
                                .small()
                                .ghost()
                                .label("Reset")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.physics.running = false;
                                    this.physics.frame = 0;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
            StudioPanelKind::RenderQueue => div()
                .v_flex()
                .gap_3()
                .child(
                    Button::new("rq-add")
                        .xsmall()
                        .primary()
                        .icon(Icon::new(AssetIcon::Plus).size(px(13.)))
                        .label("Queue Render")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let n = this.render_queue.jobs.len() + 1;
                            this.render_queue.jobs.push(RenderJob {
                                id: format!("job-{n}"),
                                label: format!("Shot {n} (1920x1080)"),
                                status: RenderJobStatus::Queued,
                                progress: 0.0,
                            });
                            cx.notify();
                        })),
                )
                .when(self.render_queue.jobs.is_empty(), |el| {
                    el.child(card_box(cx).child(empty_state(
                        "Render Queue",
                        "Queue shots for native FFmpeg/wgpu render.",
                        cx,
                    )))
                })
                .children(self.render_queue.jobs.iter().map(|job| {
                    let (lbl, variant) = match job.status {
                        RenderJobStatus::Queued => ("Queued", BadgeVariant::Secondary),
                        RenderJobStatus::Rendering => ("Rendering", BadgeVariant::Default),
                        RenderJobStatus::Done => ("Done", BadgeVariant::Success),
                        RenderJobStatus::Failed => ("Failed", BadgeVariant::Danger),
                    };
                    card_box(cx).child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(job.label.clone()))
                            .child(status_badge(
                                format!("{lbl} {:.0}%", job.progress * 100.0),
                                variant,
                                cx,
                            )),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::ClipEditor => div()
                .v_flex()
                .gap_3()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("clip-add")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIcon::Plus).size(px(13.)))
                                .label("Add Clip")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let n = this.clip_editor.clips.len() + 1;
                                    this.clip_editor.clips.push(ClipItem {
                                        id: format!("clip-{n}"),
                                        name: format!("Clip {n}"),
                                        start_frame: (n as u32 - 1) * 48,
                                        end_frame: n as u32 * 48,
                                    });
                                    cx.notify();
                                })),
                        )
                        .child(status_badge(
                            format!("Frame {}", self.clip_editor.playhead_frame),
                            BadgeVariant::Outline,
                            cx,
                        )),
                )
                .children(self.clip_editor.clips.iter().map(|c| {
                    card_box(cx).child(
                        div()
                            .h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_sm().child(c.name.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .font_features(tabular_nums())
                                    .text_color(theme.muted_foreground)
                                    .child(format!("{} - {}", c.start_frame, c.end_frame)),
                            ),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::GreasePencil => div()
                .v_flex()
                .gap_3()
                .child(
                    Button::new("gp-add-layer")
                        .xsmall()
                        .secondary()
                        .icon(Icon::new(AssetIcon::Plus).size(px(13.)))
                        .label("Add Layer")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let n = this.grease_pencil.layers.len() + 1;
                            this.grease_pencil.layers.push(GpLayerSummary {
                                id: format!("gp-{n}"),
                                name: format!("Layer {n}"),
                                opacity: 1.0,
                                visible: true,
                            });
                            cx.notify();
                        })),
                )
                .children(self.grease_pencil.layers.iter().enumerate().map(|(idx, l)| {
                    let id = l.id.clone();
                    card_box(cx).child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_sm().child(l.name.clone()))
                            .child(
                                Button::new(("gp-vis", idx))
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(if l.visible {
                                        AssetIcon::Eye
                                    } else {
                                        AssetIcon::EyeOff
                                    }).size(px(13.)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(layer) = this
                                            .grease_pencil
                                            .layers
                                            .iter_mut()
                                            .find(|x| x.id == id)
                                        {
                                            layer.visible = !layer.visible;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                }))
                .into_any_element(),
            StudioPanelKind::HairSculpt => card_box(cx)
                .child(div().text_sm().font_semibold().child("Hair Sculpt"))
                .child(kv_row("Tool", self.hair_sculpt.active_tool.clone(), cx))
                .child(kv_row(
                    "Radius",
                    format!("{:.2}", self.hair_sculpt.brush_radius),
                    cx,
                ))
                .child(kv_row(
                    "Strength",
                    format!("{:.2}", self.hair_sculpt.strength),
                    cx,
                ))
                .child(
                    div().h_flex().gap_1p5().children(
                        ["comb", "puff", "cut", "smooth"].into_iter().enumerate().map(
                            |(idx, tool)| {
                                let t = tool.to_string();
                                let active = self.hair_sculpt.active_tool == tool;
                                Button::new(("hair-tool", idx))
                                    .xsmall()
                                    .when(active, |b| b.primary())
                                    .when(!active, |b| b.secondary())
                                    .label(tool)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.hair_sculpt.active_tool = t.clone();
                                        cx.notify();
                                    }))
                            },
                        ),
                    ),
                )
                .into_any_element(),
            StudioPanelKind::PrevisSwap => card_box(cx)
                .child(div().text_sm().font_semibold().child("Previs Swap"))
                .child(kv_row(
                    "Mode",
                    if self.previs_swap.proxy_mode {
                        "Proxy"
                    } else {
                        "Final"
                    },
                    cx,
                ))
                .child(kv_row(
                    "Selected",
                    self.previs_swap
                        .selected_asset_id
                        .clone()
                        .unwrap_or_else(|| "None".to_string()),
                    cx,
                ))
                .child(
                    Button::new("previs-toggle")
                        .small()
                        .secondary()
                        .label(if self.previs_swap.proxy_mode {
                            "Switch to Final"
                        } else {
                            "Switch to Proxy"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.previs_swap.proxy_mode = !this.previs_swap.proxy_mode;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            StudioPanelKind::TexturePaint => card_box(cx)
                .child(div().text_sm().font_semibold().child("Texture Paint"))
                .child(kv_row(
                    "Brush Size",
                    format!("{:.1} px", self.texture_paint.brush_size),
                    cx,
                ))
                .child(kv_row(
                    "Opacity",
                    format!("{:.0}%", self.texture_paint.opacity * 100.0),
                    cx,
                ))
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            Button::new("tp-dec")
                                .xsmall()
                                .secondary()
                                .label("- Size")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.texture_paint.brush_size =
                                        (this.texture_paint.brush_size - 4.0).max(1.0);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tp-inc")
                                .xsmall()
                                .secondary()
                                .label("+ Size")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.texture_paint.brush_size =
                                        (this.texture_paint.brush_size + 4.0).min(256.0);
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
            StudioPanelKind::UvEditor => self.render_uv_editor_body(cx).into_any_element(),
            StudioPanelKind::Vse => self.render_vse_body(cx).into_any_element(),
            StudioPanelKind::Script => {
                let title = self
                    .script
                    .active_path
                    .clone()
                    .unwrap_or_else(|| "Untitled.forma".to_string());
                let dirty = if self.script.dirty { " *" } else { "" };
                card_box(cx)
                    .child(div().text_sm().font_semibold().child("Script Editor"))
                    .child(kv_row("File", format!("{title}{dirty}"), cx))
                    .child(
                        div()
                            .p_3()
                            .rounded(px(8.))
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.foreground)
                            .child(if self.script.source.is_empty() {
                                "No script loaded.".to_string()
                            } else {
                                self.script.source.clone()
                            }),
                    )
                    .into_any_element()
            }
        }
    }

    #[inline(never)]
    fn render_uv_editor_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let islands = crate::panels::studio::uv_islands(&self.uv_editor.triangles);
        let tri_count = self.uv_editor.triangles.len();
        let selected_label = self
            .uv_editor
            .selected_island
            .map(|i| format!("Island {}", i + 1))
            .unwrap_or_else(|| "None".to_string());
        let method = self.uv_editor.method;
        let brush = self.uv_editor.sculpt_brush;
        let radius = self.uv_editor.sculpt_radius;
        let strength = self.uv_editor.sculpt_strength;
        let last_action = self
            .uv_editor
            .last_action
            .clone()
            .unwrap_or_else(|| "Ready".to_string());
        card_box(cx)
            .child(div().text_sm().font_semibold().child("UV Editor"))
            .child(kv_row("Islands", format!("{}", islands.len()), cx))
            .child(kv_row("Triangles", format!("{tri_count}"), cx))
            .child(kv_row("Selected", selected_label, cx))
            .child(kv_row("Unwrap Method", method.label().to_string(), cx))
            .child(kv_row(
                "Sculpt Brush",
                format!("{} (r={radius:.2}, s={strength:.2})", brush.label()),
                cx,
            ))
            .child(kv_row("Last Action", last_action, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("uv-unwrap")
                            .small()
                            .label("Unwrap")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::Unwrap { method });
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-method-toggle")
                            .small()
                            .ghost()
                            .label(match method {
                                UvUnwrapMethod::Lscm => "Switch Smart",
                                UvUnwrapMethod::Smart => "Switch LSCM",
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.method = match this.uv_editor.method {
                                    UvUnwrapMethod::Lscm => UvUnwrapMethod::Smart,
                                    UvUnwrapMethod::Smart => UvUnwrapMethod::Lscm,
                                };
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-pack")
                            .small()
                            .ghost()
                            .label("Pack Exact")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::PackExact);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-arrange")
                            .small()
                            .ghost()
                            .label("Arrange")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::Arrange);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-seam")
                            .small()
                            .ghost()
                            .label("Mark Seam")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::MarkSeam);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-align-auto")
                            .small()
                            .ghost()
                            .label("Align Auto")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::Align {
                                    mode: UvAlignMode::Auto,
                                });
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-sculpt")
                            .small()
                            .ghost()
                            .label("Sculpt")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::Sculpt {
                                    brush,
                                    radius,
                                    strength,
                                });
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-brush-cycle")
                            .small()
                            .ghost()
                            .label(brush.label())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.sculpt_brush = match this.uv_editor.sculpt_brush {
                                    UvSculptBrush::Grab => UvSculptBrush::Pinch,
                                    UvSculptBrush::Pinch => UvSculptBrush::Relax,
                                    UvSculptBrush::Relax => UvSculptBrush::Grab,
                                };
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-export-svg")
                            .small()
                            .ghost()
                            .label("Export SVG")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::ExportLayout {
                                    format: "svg".to_string(),
                                });
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("uv-export-png")
                            .small()
                            .ghost()
                            .label("Export PNG")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.uv_editor.record_action(UvAction::ExportLayout {
                                    format: "png".to_string(),
                                });
                                cx.notify();
                            })),
                    ),
            )
            .child(if tri_count == 0 {
                empty_state(
                    "No UV Mesh",
                    "Run Unwrap on an object to inspect UV islands.",
                    cx,
                )
                .into_any_element()
            } else {
                div()
                    .p_2()
                    .rounded(px(8.))
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{} island(s) across {tri_count} triangles ready.",
                        islands.len()
                    ))
                    .into_any_element()
            })
    }

    #[inline(never)]
    fn render_vse_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (min_f, max_f) = self.vse.frame_range();
        let tc = crate::panels::studio::format_timecode(self.vse.playhead_frame, self.vse.fps);
        let lanes = crate::panels::studio::timeline_lanes(&self.vse.strips);
        let active_count = crate::panels::studio::visible_strips_at_frame(
            &self.vse.strips,
            self.vse.playhead_frame,
        )
        .len();
        let strip_rows: Vec<_> = self
            .vse
            .strips
            .iter()
            .map(|s| {
                let selected = self.vse.selected_strip_id.as_deref() == Some(&s.id);
                let id = s.id.clone();
                let meta = format!(
                    "{} · f{}-f{} · {}{}",
                    s.kind,
                    s.start_frame,
                    s.end_frame,
                    crate::panels::studio::channel_label(s.channel, &self.vse.channel_headers),
                    if s.mute { " · muted" } else { "" }
                );
                div()
                    .id((
                        "vse-strip",
                        s.channel as usize * 1000 + s.start_frame.max(0) as usize,
                    ))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if selected { theme.primary } else { theme.border })
                    .bg(theme.background)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vse.selected_strip_id = Some(id.clone());
                        cx.notify();
                    }))
                    .child(div().text_xs().font_semibold().child(s.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(meta),
                    )
            })
            .collect();
        card_box(cx)
            .child(div().text_sm().font_semibold().child("Video Sequencer"))
            .child(kv_row("Timecode", format!("{tc} · f{}", self.vse.playhead_frame), cx))
            .child(kv_row(
                "Range",
                format!("f{min_f} .. f{max_f} @ {:.0} fps", self.vse.fps),
                cx,
            ))
            .child(kv_row("Channels", format!("{} ({active_count} active)", lanes.len()), cx))
            .child(kv_row(
                "Audio Peaks",
                format!("{} buckets", self.vse.audio_peaks.len()),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        Button::new("vse-prev")
                            .small()
                            .ghost()
                            .label("-1f")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vse.seek(this.vse.playhead_frame - 1);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("vse-next")
                            .small()
                            .ghost()
                            .label("+1f")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vse.seek(this.vse.playhead_frame + 1);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("vse-mute")
                            .small()
                            .ghost()
                            .label("Toggle Mute")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vse.toggle_selected_mute();
                                cx.notify();
                            })),
                    ),
            )
            .child(if strip_rows.is_empty() {
                empty_state(
                    "No Strips Loaded",
                    "Add video or audio strips to sequence shots.",
                    cx,
                )
                .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(strip_rows)
                    .into_any_element()
            })
    }
}

impl Default for StudioPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for StudioPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let active_panel = self.state.active_panel;
        let show_sidebar = self.show_sidebar;
        let chat_open = self.chat_open;
        let viewport_meta = format!(
            "{}x{}  {} fps  f{}",
            self.preview.resolution[0],
            self.preview.resolution[1],
            self.timeline.fps,
            self.timeline.current_frame
        );
        let content = self.render_panel_body(cx);

        let mut header_actions = vec![
            Button::new("studio-toggle-sidebar")
                .xsmall()
                .ghost()
                .icon(Icon::new(if show_sidebar {
                    AssetIcon::PanelLeftClose
                } else {
                    AssetIcon::PanelLeftOpen
                }).size(px(13.)))
                .tooltip(if show_sidebar {
                    "Hide Panel List"
                } else {
                    "Show Panel List"
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_sidebar = !this.show_sidebar;
                    cx.notify();
                }))
                .into_any_element(),
            Button::new("studio-prev-frame")
                .xsmall()
                .ghost()
                .icon(Icon::new(AssetIcon::SkipBack).size(px(13.)))
                .tooltip("Previous Frame")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.step_timeline(-1);
                    cx.notify();
                }))
                .into_any_element(),
            Button::new("studio-play-toggle")
                .xsmall()
                .secondary()
                .icon(Icon::new(if self.preview.playing {
                    AssetIcon::Pause
                } else {
                    AssetIcon::Play
                }).size(px(13.)))
                .tooltip(if self.preview.playing { "Pause" } else { "Play" })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.preview.playing = !this.preview.playing;
                    cx.notify();
                }))
                .into_any_element(),
            Button::new("studio-next-frame")
                .xsmall()
                .ghost()
                .icon(Icon::new(AssetIcon::SkipForward).size(px(13.)))
                .tooltip("Next Frame")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.step_timeline(1);
                    cx.notify();
                }))
                .into_any_element(),
        ];

        if !chat_open {
            header_actions.push(
                Button::new("studio-open-chat")
                    .xsmall()
                    .secondary()
                    .icon(Icon::new(AssetIcon::PanelRightOpen).size(px(13.)))
                    .tooltip("Show Chat Panel")
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(StudioPanelEvent::RequestOpenChat);
                    }))
                    .into_any_element(),
            );
        }

        let tab_bar = div()
            .id("studio-panel-tabbar")
            .h_flex()
            .w_full()
            .h(px(34.))
            .flex_shrink_0()
            .items_stretch()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border)
            .px_2()
            .gap_1()
            .overflow_x_scrollbar()
            .children(
                PANEL_GROUPS
                    .iter()
                    .flat_map(|(_, kinds)| kinds.iter().copied())
                    .map(|kind| {
                        let is_active = kind == active_panel;
                        gpui_kit::base::Button::new(("studio-nav", kind.index()))
                            .h_flex()
                            .items_center()
                            .gap_1p5()
                            .h_full()
                            .px_2p5()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .text_xs()
                            .border_b_2()
                            .border_color(if is_active {
                                theme.foreground
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .hover(|s| s.bg(theme.list_hover))
                            .text_color(if is_active {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .when(is_active, |el| el.font_semibold())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_active_panel(kind);
                                cx.notify();
                            }))
                            .child(
                                Icon::new(panel_icon(kind))
                                    .size(px(13.))
                                    .text_color(if is_active {
                                        theme.foreground
                                    } else {
                                        theme.muted_foreground
                                    }),
                            )
                            .child(if kind == StudioPanelKind::Outliner {
                                "Viewport"
                            } else {
                                kind.label()
                            })
                    }),
            );

        let header_title = if active_panel == StudioPanelKind::Outliner {
            "Viewport"
        } else {
            active_panel.label()
        };

        div()
            .v_flex()
            .size_full()
            .min_w_0()
            .bg(theme.background)
            .child(panel_header(
                header_title,
                Some(viewport_meta),
                header_actions,
                cx,
            ))
            .when(show_sidebar, |el| el.child(tab_bar))
            .child(
                div()
                    .id("studio-body-scroll")
                    .v_flex()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scrollbar()
                    .p_4()
                    .child(content),
            )
    }
}
