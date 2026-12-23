use crate::components::{BadgeVariant, empty_state, kv_row, panel_header, section_card, status_badge};
use crate::panels::studio::{
    AssetBrowserState, ClipEditorState, ClipItem, CompositorNodeItem, CompositorState,
    GeoNodeItem, GeoNodesState, GpLayerSummary, GreasePencilState, HairSculptState,
    OutlinerNode, OutlinerState, PhysicsPanelState, PrevisSwapState, RenderJob,
    RenderJobStatus, RenderQueueState, RigMannequinState, RigStudioState, ScriptPanelState,
    ShaderEditorState, ShaderNodeItem, StudioPanelKind, StudioPanelState, StudioPreviewState,
    TexturePaintState, TimelineState,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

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
    pub script: ScriptPanelState,
    pub timeline: TimelineState,
    pub rig_studio: RigStudioState,
    pub rig_mannequin: RigMannequinState,
    pub preview: StudioPreviewState,
}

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
            script: ScriptPanelState::default(),
            timeline: TimelineState::default(),
            rig_studio: RigStudioState::default(),
            rig_mannequin: RigMannequinState::default(),
            preview: StudioPreviewState {
                resolution: [1920, 1080],
                playing: false,
                muted: false,
            },
        }
    }

    pub fn set_active_panel(&mut self, kind: StudioPanelKind) {
        self.state.active_panel = kind;
    }

    pub fn step_timeline(&mut self, delta: i32) {
        let next = (self.timeline.current_frame as i32 + delta)
            .clamp(self.timeline.start_frame as i32, self.timeline.end_frame as i32);
        self.timeline.current_frame = next as u32;
        self.clip_editor.playhead_frame = self.timeline.current_frame;
    }

    fn render_panel_body(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        match self.state.active_panel {
            StudioPanelKind::Outliner => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div().flex().flex_row().gap_2().child(
                        Button::new("outliner-add-obj")
                            .xsmall()
                            .outline()
                            .label("+ Object")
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
                .when(self.outliner.nodes.is_empty(), |el| {
                    el.child(empty_state(
                        "Scene Outliner",
                        "No scene objects loaded yet.",
                        cx,
                    ))
                })
                .children(self.outliner.nodes.iter().enumerate().map(|(idx, node)| {
                    let selected = self.outliner.selected_id.as_deref() == Some(node.id.as_str());
                    let id = node.id.clone();
                    let vis_id = node.id.clone();
                    div()
                        .id(("outliner-row", idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .bg(if selected {
                            theme.list_active
                        } else {
                            theme.sidebar
                        })
                        .border_1()
                        .border_color(theme.border)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.outliner.selected_id = Some(id.clone());
                            cx.notify();
                        }))
                        .child(div().text_sm().child(node.name.clone()))
                        .child(
                            div()
                                .flex()
                                .flex_row()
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
                                        .label(if node.visible { "Hide" } else { "Show" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(n) =
                                                this.outliner.nodes.iter_mut().find(|x| x.id == vis_id)
                                            {
                                                n.visible = !n.visible;
                                            }
                                            cx.notify();
                                        })),
                                ),
                        )
                }))
                .into_any_element(),
            StudioPanelKind::AssetBrowser => div()
                .flex()
                .flex_col()
                .gap_2()
                .when(self.asset_browser.assets.is_empty(), |el| {
                    el.child(empty_state(
                        "Asset Browser",
                        "Workspace assets (3D, audio, textures) appear here.",
                        cx,
                    ))
                })
                .children(self.asset_browser.assets.iter().map(|a| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(a.name.clone()))
                        .child(status_badge(a.category.clone(), BadgeVariant::Outline, cx))
                }))
                .into_any_element(),
            StudioPanelKind::ShaderEditor => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div().flex().flex_row().gap_2().child(
                        Button::new("shader-add-node")
                            .xsmall()
                            .outline()
                            .label("+ Shader Node")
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
                    el.child(empty_state(
                        "Shader Editor",
                        "Add material IR nodes to inspect or edit.",
                        cx,
                    ))
                })
                .children(self.shader_editor.nodes.iter().map(|n| {
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(n.op.clone()))
                        .child(status_badge(n.id.clone(), BadgeVariant::Secondary, cx))
                }))
                .into_any_element(),
            StudioPanelKind::GeoNodes => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div().flex().flex_row().gap_2().child(
                        Button::new("geo-add-node")
                            .xsmall()
                            .outline()
                            .label("+ Geo Node")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let n = this.geo_nodes.nodes.len() + 1;
                                this.geo_nodes.nodes.push(GeoNodeItem {
                                    id: format!("gn-{n}"),
                                    kind: "Transform".to_string(),
                                    position: [n as f32 * 40.0, 20.0],
                                });
                                cx.notify();
                            })),
                    ),
                )
                .when(self.geo_nodes.nodes.is_empty(), |el| {
                    el.child(empty_state(
                        "Geometry Nodes",
                        "Procedural geometry node graph.",
                        cx,
                    ))
                })
                .children(self.geo_nodes.nodes.iter().map(|n| {
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(n.kind.clone()))
                        .child(status_badge(n.id.clone(), BadgeVariant::Secondary, cx))
                }))
                .into_any_element(),
            StudioPanelKind::Compositor => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Button::new("comp-add-node")
                        .xsmall()
                        .outline()
                        .label("+ Effect")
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
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(n.kind.clone()))
                        .child(
                            Button::new(("comp-toggle", idx))
                                .xsmall()
                                .ghost()
                                .label(if n.enabled { "On" } else { "Off" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(item) =
                                        this.compositor.nodes.iter_mut().find(|x| x.id == id)
                                    {
                                        item.enabled = !item.enabled;
                                    }
                                    cx.notify();
                                })),
                        )
                }))
                .into_any_element(),
            StudioPanelKind::Physics => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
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
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                Button::new("phys-toggle")
                                    .small()
                                    .primary()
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
                                    .outline()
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
                    );
                section_card("Physics Simulation", body.into_any_element(), cx).into_any_element()
            }
            StudioPanelKind::RenderQueue => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Button::new("rq-add")
                        .xsmall()
                        .primary()
                        .label("+ Queue Render")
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
                    el.child(empty_state(
                        "Render Queue",
                        "Queue shots for native FFmpeg/wgpu render.",
                        cx,
                    ))
                })
                .children(self.render_queue.jobs.iter().map(|job| {
                    let (lbl, variant) = match job.status {
                        RenderJobStatus::Queued => ("Queued", BadgeVariant::Secondary),
                        RenderJobStatus::Rendering => ("Rendering", BadgeVariant::Default),
                        RenderJobStatus::Done => ("Done", BadgeVariant::Success),
                        RenderJobStatus::Failed => ("Failed", BadgeVariant::Danger),
                    };
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(job.label.clone()))
                        .child(status_badge(
                            format!("{lbl} {:.0}%", job.progress * 100.0),
                            variant,
                            cx,
                        ))
                }))
                .into_any_element(),
            StudioPanelKind::ClipEditor => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            Button::new("clip-add")
                                .xsmall()
                                .outline()
                                .label("+ Clip")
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
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(c.name.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("{} - {}", c.start_frame, c.end_frame)),
                        )
                }))
                .into_any_element(),
            StudioPanelKind::GreasePencil => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    Button::new("gp-add-layer")
                        .xsmall()
                        .outline()
                        .label("+ Layer")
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
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .p_2()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_sm().child(l.name.clone()))
                        .child(
                            Button::new(("gp-vis", idx))
                                .xsmall()
                                .ghost()
                                .label(if l.visible { "Visible" } else { "Hidden" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(layer) =
                                        this.grease_pencil.layers.iter_mut().find(|x| x.id == id)
                                    {
                                        layer.visible = !layer.visible;
                                    }
                                    cx.notify();
                                })),
                        )
                }))
                .into_any_element(),
            StudioPanelKind::HairSculpt => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(kv_row("Tool", self.hair_sculpt.active_tool.clone(), cx))
                    .child(kv_row("Radius", format!("{:.2}", self.hair_sculpt.brush_radius), cx))
                    .child(kv_row("Strength", format!("{:.2}", self.hair_sculpt.strength), cx))
                    .child(
                        div().flex().flex_row().gap_1().children(
                            ["comb", "puff", "cut", "smooth"].into_iter().enumerate().map(
                                |(idx, tool)| {
                                    let t = tool.to_string();
                                    let active = self.hair_sculpt.active_tool == tool;
                                    Button::new(("hair-tool", idx))
                                        .xsmall()
                                        .when(active, |b| b.primary())
                                        .when(!active, |b| b.outline())
                                        .label(tool)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.hair_sculpt.active_tool = t.clone();
                                            cx.notify();
                                        }))
                                },
                            ),
                        ),
                    );
                section_card("Hair Sculpt", body.into_any_element(), cx).into_any_element()
            }
            StudioPanelKind::PrevisSwap => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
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
                            .outline()
                            .label(if self.previs_swap.proxy_mode {
                                "Switch to Final"
                            } else {
                                "Switch to Proxy"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.previs_swap.proxy_mode = !this.previs_swap.proxy_mode;
                                cx.notify();
                            })),
                    );
                section_card("Previs Swap", body.into_any_element(), cx).into_any_element()
            }
            StudioPanelKind::TexturePaint => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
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
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                Button::new("tp-dec")
                                    .xsmall()
                                    .outline()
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
                                    .outline()
                                    .label("+ Size")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.texture_paint.brush_size =
                                            (this.texture_paint.brush_size + 4.0).min(256.0);
                                        cx.notify();
                                    })),
                            ),
                    );
                section_card("Texture Paint", body.into_any_element(), cx).into_any_element()
            }
            StudioPanelKind::Script => {
                let title = self
                    .script
                    .active_path
                    .clone()
                    .unwrap_or_else(|| "Untitled.forma".to_string());
                let dirty = if self.script.dirty { " *" } else { "" };
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(kv_row("File", format!("{title}{dirty}"), cx))
                    .child(
                        div()
                            .p_2()
                            .rounded(px(4.))
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.foreground)
                            .child(if self.script.source.is_empty() {
                                "// No script loaded".to_string()
                            } else {
                                self.script.source.clone()
                            }),
                    );
                section_card("Script Editor", body.into_any_element(), cx).into_any_element()
            }
        }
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
        let active_idx = self.state.active_panel.index();
        let viewport_meta = format!(
            "{}x{}  {} fps  f{}",
            self.preview.resolution[0],
            self.preview.resolution[1],
            self.timeline.fps,
            self.timeline.current_frame
        );
        let content = self.render_panel_body(cx);

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .bg(theme.background)
            .child(panel_header(
                self.state.active_panel.label(),
                Some(viewport_meta),
                vec![
                    Button::new("studio-prev-frame")
                        .xsmall()
                        .ghost()
                        .label("<")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.step_timeline(-1);
                            cx.notify();
                        }))
                        .into_any_element(),
                    Button::new("studio-play-toggle")
                        .xsmall()
                        .outline()
                        .label(if self.preview.playing { "Pause" } else { "Play" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preview.playing = !this.preview.playing;
                            cx.notify();
                        }))
                        .into_any_element(),
                    Button::new("studio-next-frame")
                        .xsmall()
                        .ghost()
                        .label(">")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.step_timeline(1);
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
                cx,
            ))
            .child(
                div()
                    .id("studio-tabs-scroll")
                    .px_2()
                    .pt_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .overflow_x_scroll()
                    .child(
                        TabBar::new("studio-panel-tabs")
                            .underline()
                            .selected_index(active_idx)
                            .children(StudioPanelKind::ALL.into_iter().enumerate().map(
                                |(idx, kind)| {
                                    Tab::new().label(kind.label()).on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(k) = StudioPanelKind::from_index(idx) {
                                                this.set_active_panel(k);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                },
                            )),
                    ),
            )
            .child(
                div()
                    .id("studio-body-scroll")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}
