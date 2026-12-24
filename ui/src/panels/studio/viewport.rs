use crate::panels::studio::OutlinerNode;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Image, ImageFormat, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, ScrollDelta,
    ScrollEvent, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, img, px,
};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct ViewportModelItem {
    pub name: String,
    pub path: String,
    pub relative_path: String,
    pub bytes: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ViewportPartSummary {
    pub name: String,
    pub vertex_count: usize,
    pub triangle_count: usize,
}

#[derive(Debug, Clone)]
pub struct StudioViewportState {
    pub models: Vec<ViewportModelItem>,
    pub selected_model_path: Option<String>,
    pub model_picker_open: bool,
    pub orbit_deg: f32,
    pub pitch_deg: f32,
    pub distance: Option<f32>,
    pub suggested_distance: f32,
    pub pan: [f32; 2],
    pub profile: String,
    pub show_floor: bool,
    pub width: u32,
    pub height: u32,
    pub rendering: bool,
    pub pending_rerender: bool,
    pub frame_image: Option<Arc<Image>>,
    pub last_error: Option<String>,
    pub last_render_ms: u64,
    pub last_model_name: Option<String>,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub adapter_summary: Option<String>,
    pub parts: Vec<ViewportPartSummary>,
    pub dragging_orbit: bool,
    pub dragging_pan: bool,
    pub last_mouse_pos: Option<[f32; 2]>,
    pub workspace_root: Option<String>,
    pub initial_scan_done: bool,
    pub render_seq: u64,
}

impl Default for StudioViewportState {
    fn default() -> Self {
        Self {
            models: Vec::new(),
            selected_model_path: None,
            model_picker_open: false,
            orbit_deg: 35.0,
            pitch_deg: 18.0,
            distance: None,
            suggested_distance: 2.2,
            pan: [0.0, 0.0],
            profile: "npr_v2".to_string(),
            show_floor: true,
            width: 800,
            height: 600,
            rendering: false,
            pending_rerender: false,
            frame_image: None,
            last_error: None,
            last_render_ms: 0,
            last_model_name: None,
            vertex_count: 0,
            triangle_count: 0,
            adapter_summary: None,
            parts: Vec::new(),
            dragging_orbit: false,
            dragging_pan: false,
            last_mouse_pos: None,
            workspace_root: None,
            initial_scan_done: false,
            render_seq: 0,
        }
    }
}

impl StudioViewportState {
    pub fn reset_camera(&mut self) {
        self.orbit_deg = 35.0;
        self.pitch_deg = 18.0;
        self.distance = Some(self.suggested_distance);
        self.pan = [0.0, 0.0];
    }

    pub fn toggle_profile(&mut self) {
        self.profile = if self.profile == "npr_v2" {
            "npr_v3".to_string()
        } else {
            "npr_v2".to_string()
        };
    }

    pub fn set_frame_png(&mut self, png_bytes: Vec<u8>, cx: &mut gpui_kit::App) {
        if let Some(prev) = self.frame_image.take() {
            prev.remove_asset(cx);
        }
        let next = Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes));
        next.claim_asset(cx);
        self.frame_image = Some(next);
    }

    pub fn build_outliner_nodes(&self) -> Vec<OutlinerNode> {
        self.parts
            .iter()
            .enumerate()
            .map(|(i, p)| OutlinerNode {
                id: format!("glb-part-{i}"),
                name: p.name.clone(),
                kind: format!("{} tris", p.triangle_count),
                visible: true,
                children: Vec::new(),
            })
            .collect()
    }

    pub fn handle_mouse_down(&mut self, ev: &MouseDownEvent) {
        let pos = [f32::from(ev.position.x), f32::from(ev.position.y)];
        self.last_mouse_pos = Some(pos);
        self.model_picker_open = false;
        if ev.button == MouseButton::Right
            || ev.button == MouseButton::Middle
            || (ev.button == MouseButton::Left && ev.modifiers.shift)
        {
            self.dragging_pan = true;
            self.dragging_orbit = false;
        } else if ev.button == MouseButton::Left {
            self.dragging_orbit = true;
            self.dragging_pan = false;
        }
    }

    pub fn handle_mouse_up(&mut self) {
        self.dragging_orbit = false;
        self.dragging_pan = false;
        self.last_mouse_pos = None;
    }

    pub fn handle_mouse_move(&mut self, ev: &MouseMoveEvent) -> bool {
        if !self.dragging_orbit && !self.dragging_pan {
            return false;
        }
        let pos = [f32::from(ev.position.x), f32::from(ev.position.y)];
        let Some(prev) = self.last_mouse_pos else {
            self.last_mouse_pos = Some(pos);
            return false;
        };
        let dx = pos[0] - prev[0];
        let dy = pos[1] - prev[1];
        if dx.abs() < 0.25 && dy.abs() < 0.25 {
            return false;
        }
        self.last_mouse_pos = Some(pos);
        if self.dragging_orbit {
            self.orbit_deg -= dx * 0.55;
            self.pitch_deg = (self.pitch_deg + dy * 0.45).clamp(-70.0, 75.0);
            true
        } else if self.dragging_pan {
            let scale = self.distance.unwrap_or(self.suggested_distance) * 0.002;
            self.pan[0] = (self.pan[0] - dx * scale).clamp(-3.0, 3.0);
            self.pan[1] = (self.pan[1] + dy * scale).clamp(-3.0, 3.0);
            true
        } else {
            false
        }
    }

    pub fn handle_scroll_wheel(&mut self, ev: &ScrollEvent) -> bool {
        let dy = match ev.delta {
            ScrollDelta::Lines(p) => p.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 36.0,
        };
        if dy.abs() < 0.01 {
            return false;
        }
        let current = self.distance.unwrap_or(self.suggested_distance);
        let factor = if dy > 0.0 { 0.88 } else { 1.14 };
        self.distance = Some((current * factor).clamp(1.0, 12.0));
        true
    }
}

#[cfg(feature = "engine")]
pub fn scan_workspace_models_sync(ws_root: Option<&str>) -> Vec<ViewportModelItem> {
    let root_path = ws_root
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            studio_host::desktop::get_active_workspace_root()
                .filter(|s| !s.trim().is_empty())
                .map(std::path::PathBuf::from)
        });
    let Some(root) = root_path else {
        return Vec::new();
    };
    if !root.is_dir() {
        return Vec::new();
    }
    studio_host::studio::viewport::list_workspace_models(&root)
        .into_iter()
        .map(|m| ViewportModelItem {
            name: m.name,
            path: m.path,
            relative_path: m.relative_path,
            bytes: m.bytes,
            modified_ms: m.modified_ms,
        })
        .collect()
}

#[cfg(not(feature = "engine"))]
pub fn scan_workspace_models_sync(_ws_root: Option<&str>) -> Vec<ViewportModelItem> {
    Vec::new()
}

#[derive(Clone)]
pub struct ViewportFrameResult {
    pub png_bytes: Vec<u8>,
    pub model_name: String,
    pub model_path: String,
    pub parts: Vec<ViewportPartSummary>,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub suggested_distance: f32,
    pub render_ms: u64,
    pub adapter_summary: String,
}

#[cfg(feature = "engine")]
pub fn render_model_sync(
    model_path: String,
    width: u32,
    height: u32,
    orbit_deg: f32,
    pitch_deg: f32,
    distance: Option<f32>,
    pan: [f32; 2],
    profile: String,
    show_floor: bool,
    hidden_parts: Vec<usize>,
) -> Result<ViewportFrameResult, String> {
    let req = studio_host::studio::viewport::ViewportRenderRequest {
        model_path: Some(model_path),
        scene_id: None,
        width,
        height,
        orbit_deg,
        pitch_deg,
        distance,
        pan,
        profile: Some(profile),
        show_floor,
        hidden_parts,
        view_preset: None,
        focus_parts: Vec::new(),
        background_color: None,
        silhouette_mode: false,
    };
    let out = studio_host::studio::viewport::render_viewport_frame(&req)?;
    Ok(ViewportFrameResult {
        png_bytes: out.png_bytes,
        model_name: out.model_name,
        model_path: out.model_path,
        parts: out
            .parts
            .into_iter()
            .map(|p| ViewportPartSummary {
                name: p.name,
                vertex_count: p.vertex_count,
                triangle_count: p.triangle_count,
            })
            .collect(),
        vertex_count: out.vertex_count,
        triangle_count: out.triangle_count,
        suggested_distance: out.suggested_distance,
        render_ms: out.render_ms,
        adapter_summary: out.adapter_summary,
    })
}

#[cfg(not(feature = "engine"))]
pub fn render_model_sync(
    _model_path: String,
    _width: u32,
    _height: u32,
    _orbit_deg: f32,
    _pitch_deg: f32,
    _distance: Option<f32>,
    _pan: [f32; 2],
    _profile: String,
    _show_floor: bool,
    _hidden_parts: Vec<usize>,
) -> Result<ViewportFrameResult, String> {
    Err("3D viewport requires --features engine".to_string())
}

pub fn render_viewport_card<T: 'static>(
    vp: &StudioViewportState,
    cx: &mut Context<T>,
    on_refresh: impl Fn(&mut T, &mut Context<T>) + 'static,
    on_reset: impl Fn(&mut T, &mut Context<T>) + 'static,
    on_toggle_profile: impl Fn(&mut T, &mut Context<T>) + 'static,
    on_toggle_picker: impl Fn(&mut T, &mut Context<T>) + 'static,
    on_select_model: impl Fn(&mut T, String, &mut Context<T>) + 'static,
    on_mouse_down: impl Fn(&mut T, &MouseDownEvent, &mut Context<T>) + 'static,
    on_mouse_move: impl Fn(&mut T, &MouseMoveEvent, &mut Context<T>) + 'static,
    on_mouse_up: impl Fn(&mut T, &MouseUpEvent, &mut Context<T>) + 'static,
    on_scroll: impl Fn(&mut T, &ScrollEvent, &mut Context<T>) + 'static,
) -> gpui_kit::AnyElement {
    let theme = cx.theme().clone();
    let active_label = vp
        .last_model_name
        .clone()
        .or_else(|| {
            vp.selected_model_path.as_ref().and_then(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
            })
        })
        .unwrap_or_else(|| "No model selected".to_string());
    let profile_label = if vp.profile == "npr_v3" {
        "NprV3"
    } else {
        "NprV2"
    };
    let stats_text = if vp.triangle_count > 0 {
        format!(
            "{} parts  {} tris  {}ms",
            vp.parts.len(),
            vp.triangle_count,
            vp.last_render_ms
        )
    } else if vp.rendering {
        "Rendering...".to_string()
    } else {
        "wgpu".to_string()
    };

    let toolbar = div()
        .h_flex()
        .w_full()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .bg(theme.sidebar)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .h_flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new("vp-model-picker")
                        .xsmall()
                        .secondary()
                        .icon(Icon::new(AssetIcon::Box).size(px(12.)))
                        .label(active_label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_toggle_picker(this, cx);
                        })),
                )
                .child(
                    Button::new("vp-refresh")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(AssetIcon::RefreshCw).size(px(12.)))
                        .tooltip("Refresh Workspace Models")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_refresh(this, cx);
                        })),
                )
                .child(
                    Button::new("vp-reset-cam")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(AssetIcon::RotateCcw).size(px(12.)))
                        .tooltip("Reset Camera")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_reset(this, cx);
                        })),
                ),
        )
        .child(
            div()
                .h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(stats_text),
                )
                .child(
                    Button::new("vp-profile")
                        .xsmall()
                        .ghost()
                        .label(profile_label)
                        .tooltip("Switch Render Profile (NprV2 / NprV3)")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_toggle_profile(this, cx);
                        })),
                ),
        );

    let picker_popup = vp.model_picker_open.then(|| {
        let on_sel = Arc::new(on_select_model);
        div()
            .id("vp-model-popup")
            .absolute()
            .top(px(38.))
            .left(px(8.))
            .w(px(280.))
            .max_h(px(220.))
            .p_1()
            .rounded(px(8.))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .v_flex()
            .gap_0p5()
            .overflow_y_scroll()
            .when(vp.models.is_empty(), |el| {
                el.child(
                    div()
                        .px_2()
                        .py_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("No .glb/.gltf models found in workspace."),
                )
            })
            .children(vp.models.iter().enumerate().map(|(idx, m)| {
                let is_sel = vp.selected_model_path.as_deref() == Some(m.path.as_str());
                let path_clone = m.path.clone();
                let cb = on_sel.clone();
                div()
                    .id(("vp-model-opt", idx))
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(if is_sel {
                        theme.list_active
                    } else {
                        theme.popover
                    })
                    .hover(|s| s.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cb(this, path_clone.clone(), cx);
                    }))
                    .child(
                        div()
                            .v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(theme.foreground)
                                    .truncate()
                                    .child(m.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(m.relative_path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(theme.muted_foreground)
                            .flex_shrink_0()
                            .child(format!("{} KB", (m.bytes / 1024).max(1))),
                    )
            }))
    });

    let on_md_l = Arc::new(on_mouse_down);
    let on_md_r = on_md_l.clone();
    let on_md_m = on_md_l.clone();
    let on_mu_l = Arc::new(on_mouse_up);
    let on_mu_r = on_mu_l.clone();
    let on_mu_m = on_mu_l.clone();
    let status_heading = if vp.rendering {
        "Rendering 3D model...".to_string()
    } else if let Some(err) = &vp.last_error {
        err.clone()
    } else {
        "Live 3D Viewport".to_string()
    };

    let canvas = div()
        .id("studio-3d-viewport-canvas")
        .relative()
        .flex_1()
        .w_full()
        .min_h(px(280.))
        .overflow_hidden()
        .bg(theme.background)
        .cursor_grab()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev, _, cx| {
                on_md_l(this, ev, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev, _, cx| {
                on_md_r(this, ev, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |this, ev, _, cx| {
                on_md_m(this, ev, cx);
            }),
        )
        .on_mouse_move(cx.listener(move |this, ev, _, cx| {
            on_mouse_move(this, ev, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, ev, _, cx| {
                on_mu_l(this, ev, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(move |this, ev, _, cx| {
                on_mu_r(this, ev, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Middle,
            cx.listener(move |this, ev, _, cx| {
                on_mu_m(this, ev, cx);
            }),
        )
        .on_scroll(cx.listener(move |this, ev, _, cx| {
            on_scroll(this, ev, cx);
        }))
        .child(if let Some(frame) = &vp.frame_image {
            img(frame.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            div()
                .v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .child(
                    Icon::new(AssetIcon::Box)
                        .size(px(28.))
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(theme.foreground)
                        .child(status_heading),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Ask the agent to generate a 3D model or click Refresh."),
                )
                .into_any_element()
        })
        .when(vp.frame_image.is_some(), |el| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(8.))
                    .left(px(8.))
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .bg(theme.sidebar)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(10.))
                    .text_color(theme.muted_foreground)
                    .child("Drag: Orbit  |  Right/Shift+Drag: Pan  |  Scroll: Zoom"),
            )
        });

    div()
        .relative()
        .v_flex()
        .flex_1()
        .w_full()
        .min_h(px(320.))
        .rounded(px(10.))
        .overflow_hidden()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .child(toolbar)
        .child(canvas)
        .children(picker_popup)
        .into_any_element()
}
