# DESIGN.md — Desktop UI System (GPUI + gpui-component — Strict Flat Edition)

> **Instruction for AI Agents:** This document is the strict design contract for the **native Rust desktop UI** in `ui/` (`aetheria-ui`), built with **GPUI** and **gpui-component** from [GPUI Kit](https://github.com/longbridge/gpui-kit). It is **brand-agnostic** (hex values live only in `ui/themes/aetheria.json`) and **strictly flat** (zero shadows, zero gradients). During the transition from Tauri/React (`apps/`), `ui/` remains a leaf crate with zero domain-kernel logic.

## 1. Core Philosophy (Desktop-First & Strict Flat)

- **High Information Density, Zero Visual Pollution:** Design for wide screens and pointer precision, not oversized mobile-style buttons.
- **100% Flat Surface (No Shadows & No Gradients):** Depth and separation come **only** from:
  1. Surface tone differences (`background`, `sidebar.background`, `popover.background`).
  2. Thin hairline borders (`border`).
  3. Disciplined whitespace.
- **Strict Layer Separation:** Separate the **Content Layer** (3D viewport, timeline, outliner data) from the **Control Layer** (sidebar, title bar, toolbar, popover, dialog) via background tone and `border`.
- **Native Feel:** System UI font (`.SystemUIFont`, Segoe UI on Windows), hairline borders, fast micro-interactions, GPU-rendered at display refresh rate.

## 2. Theme & Design Tokens

- All colors, radii, and fonts are defined **only** in `ui/themes/aetheria.json` (`light` and `dark` `ThemeConfig`, `shadow: false`).
- Views read colors **only** through `cx.theme()`. Views must never branch on light/dark mode.
- Required theme-level settings:
  - `shadow`: `false`
  - `radius`: `6`
  - `radius.lg`: `8`
  - `font.size`: `16`
  - `font.family`: `.SystemUIFont`
- Use `primary.background` for the brand accent (GPUI Kit's `accent.background` means neutral hover).
- **90 / 10 Proportion:** At least 90% neutral roles; at most **one** `Button::primary()` per view, toolbar, panel, or dialog.
- **Typography:** `.text_xl().font_semibold()` (20px page title), `.text_base().font_semibold()` (16px section), `.text_sm().font_semibold()` (14px panel), `.text_size(px(13.))` or `.text_sm()` (body), `.text_xs()` (meta), `.text_size(px(11.))` (badge/minimum). Use `tnum` for numeric tables, timeline frames, and metrics.
- **Spacing (4px scale):** `.gap_1()` (4px), `.gap_2()` (8px), `.p_3()` (12px), `.p_4()` (16px), `.gap_6()` (24px).

## 3. Layout Architecture (`ui/src/`)

- **Title Bar:** gpui-component `TitleBar` (client-decorated), `title_bar.background` + `title_bar.border`.
- **Workstation Panels:** `DockArea` for left Outliner/Explorer, center Tabs + 3D `wgpu` Viewport, right Chat/Inspector (resizable, serializable).
- **Main Content:** `.flex_1().min_w_0().overflow_hidden()` (`min_w_0` is mandatory).
- **Click Targets:** Toolbar buttons & nav items 28–32px; primary dialog buttons 32–36px (never `.large()` in desktop chrome); icons `Icon::new(IconName::..)` at `.size_4()`.
- **Large Data:** Outliner, asset lists, and tables must virtualize (`uniform_list`, `List`, or `Table`).
- **Keyboard Accessibility:** Custom interactive elements must `track_focus(&focus_handle)` and show focus with `cx.theme().ring`.
- **Animation:** Never use `linear` easing; use `Animation::new(Duration::from_millis(150))` with ease-out curve.

## 4. Component Reuse Rule (Mandatory)

- Prefer `gpui-component` primitives (`Button`, `Input`, `Select`, `Popover`, `Dialog`, `Tabs`, `List`, `Table`, `Sidebar`, `TitleBar`, `DockArea`, `Icon`, `Kbd`) matching `jlsrngo/arunika`.
- **Anything used more than once MUST be extracted into a reusable component** inside `ui/src/components/`. Do not duplicate styling, layout blocks, headers, badges, or control patterns across panels.

