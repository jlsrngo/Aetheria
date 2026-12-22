# GPUI Kit UI Guidelines

Repository UI rules for `ui/` (`aetheria-ui`), adapted from `jlsrngo/arunika`'s checked-out `gpui-kit` guidelines.

## 1. Backend Selection

- Use `gpui-kit`'s default `gpui-pre` backend on Windows rather than `gpui-fast`.
- `gpui-fast` on Windows can stall frame delivery when `VSyncProvider` skips `!is_window_presentable(hwnd)` before clearing `fast_frame_request.pending`.
- Under `gpui-pre`, popups render inside the window.

## 2. Bootstrap and Single `Root`

- Call `gpui_kit::init(cx)` once inside `application().run(...)` before opening windows.
- Open windows with `gpui_kit::open_window(...)` and return the application view directly—never wrap it in a second `Root`.
- Detach or await the `Task` returned by `gpui_kit::open_window(...)`; dropping it cancels window creation.

## 3. Title Bar and Window Drag Areas

- Base custom-title-bar windows on `TitleBar::window_options()`.
- Interactive control groups inside a custom title bar must call `.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())` so presses on controls do not initiate window dragging.

## 4. Top-Bar Menus and Popovers

- Coordinate top-bar menus through a single owner (matching `AppMenuBar`) holding `selected_index: Option<usize>` and `action_context: Option<FocusHandle>`.
- Menu triggers inside a drag-capable title bar must call `window.prevent_default(); cx.stop_propagation();` on left mouse down before toggling.
- Do **not** use disconnected `Button::dropdown_menu` triggers for a desktop top menu bar.
- Do **not** call `window.refresh()` inside `Popover::on_open_change`.
- Capture `Weak` handles when subscribing to `PopupMenu` `DismissEvent` to avoid reference cycles.

## 5. Focus, Keys, and Actions

- Call `cx.bind_keys(...)` before building menus so shortcut hints exist when menus render.
- Attach `key_context` and `on_action` handlers to the same focused region.
- Retain `FocusHandle` in the owning entity and never request focus unconditionally in `render`.

## 6. Async Work, UI Thread, and `cx.notify()`

- Do not perform disk I/O, blocking locks, or async launches unconditionally inside `render`.
- Start async work from events, lifecycle hooks, or named methods; capture weak entities; mutate entity state on the GPUI context; notify the narrowest owning entity once after coherent updates.
- Represent async states explicitly (`idle`, `loading`, `loaded`, `failed`) and keep usable previous data while refreshing.

## 7. Headless UI Interaction Testing

- Add `test-support` to `[dev-dependencies]` using the exact same `gpui-kit` version/source as `[dependencies]`.
- Use `#[gpui_kit::test]` and explicit imports from `gpui_kit::test::TestWindowExt` (avoid `use gpui_kit::*;`).
- Mark custom elements with `.id(...).test_support()` before `.track_focus(&handle)`.
