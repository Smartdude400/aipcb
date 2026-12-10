# UI review: aipcb Studio

App: aipcb Studio, a Windows desktop app (Rust, egui 0.38, dark theme) for designing printed circuit boards with
an AI copilot. A project is a SKiDL circuit file plus a KiCad board. The editor shows the PCB, schematic, code and
3D views, a Copilot chat on the left and Objects/Nets/Checks plus an Inspect panel on the right. Home has
projects, templates and settings.

Build: `cargo build --release` in `studio\`. If the exe is locked by a running Studio (the user's), don't close
it: rename `studio\target\release\aipcb-studio.exe` to `aipcb-studio.prev.exe` and build again.

Capture: `powershell -ExecutionPolicy Bypass -File .claude\ui-review\capture.ps1 -Out <dir> -Keep`
(hidden, nothing shows on screen; works on a `zz_review` copy of `-From` (rp2040_servo if present, else example_ldo), a config without API keys
and two sample chats; `-Only pcb,chat` re-takes single screens). Cleanup: the same with `-Cleanup`.

Sizes: 1280x760 (minimum window size), 1600x960.

Screens: home; projects; templates; settings; new_project (dialog); pcb (editor, nothing selected); pcb_select
(U1 selected, Inspect filled); pcb_net (net GND highlighted); chat (sample Copilot conversation); nets; checks;
schematic; code; 3d; palette (command palette, query "rout"); history (chat history window); connections (AI
connections window).

Code (`studio\src\`): `ui.rs` layout (top bar, Copilot, right panel, canvas overlays, Code tab); `home.rs` Home
screen; `dialogs.rs` connections window, palette, toasts, schematic view, history window; `canvas.rs` board
drawing; `theme.rs` colours; `app.rs` state, logic and the chat markdown renderer.

Rules: every action keeps an always-visible button (disabled when unavailable, never hidden); it must work at
1280x760; dark theme; no other product's branding. After UI changes also run `cargo test --release` and update
CLAUDE.md where it documents the UI.
