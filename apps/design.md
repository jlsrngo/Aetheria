# Design — Aetheria

A unified design system for the Aetheria desktop workspace (Dark, Light, and Neobrutalism themes).
Canonical CSS tokens live in [`apps/src/index.css`](./src/index.css); all components MUST use those CSS variables rather than raw hex literals.

## Genre
Atmospheric studio workstation — hybrid Chat + HTML5/3D Motion Studio (Activity Bar + Explorer/Panels + Stage/Timeline + AI Chat)

## Macrostructure Family
- Actual app routes (`apps/src/pages/`):
  - `UnifiedWorkstationPage`: 4-panel workspace (Activity Bar | Explorer / Script / Render Queue / Search | Preview Stage + Timeline + Editor Tabs | Right AI Chat)
  - `AnalyticsPage`, `SchedulePage`, `StockVaultPage`, `SettingsPage`

## Theme Tokens (from `apps/src/index.css`)
- **Surfaces:** `--bg-app`, `--bg-main`, `--bg-header`, `--bg-panel`, `--bg-panel-sub`, `--bg-editor`, `--bg-card`, `--bg-elevated`, `--bg-hover`, `--bg-active`, `--bg-input`
- **Borders:** `--border`, `--border-color`, `--border-subtle`, `--border-strong`, `--border-primary`
- **Text:** `--text-primary`, `--text-secondary`, `--text-muted`, `--text-dim`
- **Actions & Status (100% non-green):**
  - Primary accent: `--btn-primary-bg` (`#cf6613`), `--btn-primary-hover` (`#b8580f`), `--btn-primary-border` (`#e07b27`), `--btn-primary-text` (`#ffffff`)
  - Record / destructive / render action: `--btn-action-bg` (`#be123c`), `--btn-action-hover` (`#9f1239`), `--btn-action-border` (`#e11d48`)
  - Completed / ready status: `--status-done-bg` (`#0284c7`), `--status-done-border` (`#38bdf8`), `--status-done-bar` (`#06b6d4`)
  - Warning / active progress: `--status-warn-bar` (`#f59e0b`)
  - Error status: `--status-error-bg` (`#be123c`), `--status-error-border` (`#f43f5e`), `--status-error-bar` (`#e11d48`)
- **Strict Color Policy:** Green/emerald (`emerald-*`, `green-*`, emerald tokens, or green hex codes) is strictly prohibited across all app UI surfaces (`e2e/no-green-ui-style.spec.ts`, `docs/agents/UI-AND-SKILLS.md`).

## Typography & Radii
- **Display & Body:** `'Inter', -apple-system, BlinkMacSystemFont, sans-serif`
- **Monospace (numbers, frame counts, FPS, timestamps, code):** `ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace`
- **Radii:**
  - `--radius-panel`: `12px`
  - `--radius-card`: `10px`
  - `--radius-control`: `8px`
  - `--radius-pill`: `999px`

## Themes Supported
- `dark` (default obsidian surface `#0A0A0A` / `#141414`)
- `light` (crisp neutral `#EFEFF2` / `#FFFFFF`)
- `neobrutalism` (warm tactile high-contrast surface with explicit black borders)

## Layout & Resilience Invariants
- 4-panel workspace layout; bottom controls rendered inside compact toolbars/pills rather than heavy chrome.
- Preview/stage failures must stay isolated inside `<ErrorBoundary>` / player remount without reloading the main window.
