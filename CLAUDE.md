# aipcb: PCB design as code

Circuits are written in Python with SKiDL. Boards live in KiCad 10. All checking, rendering and fab export is
scripted with `kicad-cli`.

## Layout
- `circuits/<board>.py`: SKiDL circuit (source of truth for parts and connections). Optional `BOARD` (outline: size,
  `corner_radius`, circle/polygon `shape`, `holes`, `cutouts`, `thickness`), `SILKSCREEN` (text/line/rect/circle/poly
  on either side), `LABELS` (reference designator size, `hide` globs), `RULES` (default net class track/clearance/
  via, board minimums), `NETCLASSES` (per-net track widths, glob patterns), `POURS` (copper zones for any net, area,
  priority, pad connection, `stitch` via pitch) and `PLACEMENT` (ref -> [x, y, rot, side], mm from the board's
  top-left corner). The keys are documented in `tools/build.py`. `kicad_sync.py` draws outline and
  silkscreen as groups `aipcb-outline:<hash>` / `aipcb-silkscreen:<hash>` and redraws them only when the spec changes;
  an outline without that group was drawn by the user and is left alone. RULES/NETCLASSES are written into the
  `.kicad_pro` (KiCad 10 keeps design rules and net classes there; the board file doesn't hold them). Without
  NETCLASSES, classes made in KiCad are kept. POURS are zones named `aipcb:<net>:<layer>:<hash>`; hand-made zones are
  left alone. BOARD holes are footprints `MH<n>` with field `aipcb=hole` (NPTH, excluded from BOM/CPL). The sync sets
  the drill/place origin to the outline's bottom-left; fab.py exports Gerbers, drills and CPL from it.
- `boards/<board>/<board>.kicad_pcb`: the board (source of truth for placement, routing, zones, outline).
  Commit it. The user opens `<board>.kicad_pro` in KiCad.
- `libs/footprints/<Lib>.pretty`, `libs/symbols/*.kicad_sym`: project-specific parts. They override stock libs.
- `build/<board>/`: generated output (netlist.json, schematic SVG, drc.json, renders, fab). Not committed.
- `tools/`: pipeline scripts. `kicad_sync.py` runs in KiCad's bundled Python (it needs `pcbnew`). The others run
  with `uv run`. `tools/release.ps1 [-Publish]` builds the release files (and the GitHub release) from HEAD.
- `setup.ps1` (run via `setup.cmd`): finds or installs uv, KiCad 10, Freerouting CLI, Claude Code and Rust, then
  writes `aipcb.local.json` (tool paths for this machine, not committed). `tools/common.py` and Studio's `main.rs`
  load it at startup. Keys are environment variable names, and a variable that is already set wins. `UV` is put on
  PATH. It also adds an "aipcb Studio" Start menu shortcut (`-NoShortcut`, `-DesktopShortcut`,
  `-RemoveShortcuts`). Test it with `-DryRun`. Keep it ASCII and Windows PowerShell 5.1 compatible.
- `CHANGELOG.md`: release notes. `release.ps1` publishes the `## <version>` section (version from `studio/Cargo.toml`).

## Commands (run from the repo root)
```
uv run tools/build.py <board> [--place]   # SKiDL ERC -> netlist -> schematic SVG -> sync .kicad_pcb
uv run tools/check.py <board> [--strict]  # KiCad DRC, compact summary, full report in build/<board>/drc.json
uv run tools/autoroute.py <board> [--clean] [--pour GND] [--passes N]  # Freerouting, then DRC
uv run tools/render.py <board> [--hq]     # build/<board>/render/{top,bottom,iso}.png + layout SVGs
uv run tools/fab.py <board>               # gerbers+drill zip, JLCPCB bom.csv/cpl.csv (refuses unless DRC strict passes)
uv run tools/parts.py search|symbols|footprints <words>  # KiCad library search (stock + libs/), cached in build/_index
uv run tools/parts.py pins <Lib:Symbol>   # pin numbers/names/types (derived symbols use the parent's pins)
uv run tools/parts.py lcsc <words>        # JLCPCB stock/price via jlcsearch.tscircuit.com; import <C123> needs easyeda2kicad
uv run tools/footprint.py check <Lib:Name>  # load a footprint, list pads, warn, preview in build/_footprints
```
Set `PYTHONIOENCODING=utf-8` when output is piped (SKiDL prints non-ASCII characters).

## Workflow
1. Write or modify `circuits/<board>.py`. Find parts with `parts.py` (and the web for datasheets and LCSC numbers).
   If no stock footprint fits, write one in `libs/footprints/<Lib>.pretty` and run `footprint.py check`. Use stock
   KiCad symbol and footprint names (`Lib:Name`) where they exist. Add
   `lcsc="C…"` to parts for assembly. Give power nets `net.drive = POWER` when they come from a connector.
2. `build.py` must report ERC 0 errors. Fix the warnings or explain why each is acceptable.
3. Placement: write `PLACEMENT`, run `build.py --place`, then `render.py` and **look at top.png** before going on.
   Group parts by function, put decoupling capacitors close to their pins and connectors on the board edges.
4. Routing: `autoroute.py <board> --pour GND` (Freerouting). Existing tracks are kept and only the missing ones
   are routed. `--clean` rips up everything first. The board before routing is saved to
   `build/<board>/pre_route.kicad_pcb`. Then render the board and look at it. Autorouters don't understand
   current, loop area or sensitive signals. For power paths, switching regulators, crystals, USB/high-speed pairs
   and RF, route those nets by script or have the user route them, then autoroute the rest.
5. `fab.py` only when `check.py --strict` passes.

## aipcb Studio (studio/, Rust + egui 0.38)
- It reads `build/<board>/view.json` (written by `tools/kicad_view.py`, which `kicad_sync.py` and `kicad_route.py`
  also call), `drc.json`, `netlist.json`, the schematic SVG and render PNGs. It polls modification times and
  re-exports view.json when the .kicad_pcb is newer, e.g. after a GUI edit.
- The AI runs as `claude -p --output-format stream-json`. The prompt is sent on stdin and starts with an
  `[aipcb context]` block (board, selection, DRC/ERC). In Studio, refer to parts by reference so they become links.
- AI backends: Claude Code (`agent.rs`, allowed tools include WebSearch/WebFetch) or any OpenAI-compatible endpoint
  (`oai_agent.rs`: SSE streaming, a function-calling loop with read/edit/write/list/search/run_pipeline/board_info/
  find_parts/check_footprint/web_search/fetch_url, writes limited to circuits/, libs/ and boards/). `web.rs` does the
  search (DuckDuckGo HTML) and page-to-text. History is compacted past `compact_tokens` (config, default 24k,
  estimated as chars/4): old tool outputs are shortened first, then older turns are summarized by a non-streamed call. `providers.rs` holds the presets, port discovery and auto-configuration. The config lives in
  `%APPDATA%\aipcb-studio\config.json` (`AIPCB_CONFIG` overrides it).
- App icon: `studio/assets/icon.ico` (embedded by `build.rs` with winresource; the build still works without the
  Windows SDK, just without the icon) and `icon.png` (window icon).
- Live 3D (`viewer3d.rs`): wgpu renders into an offscreen Rgba8Unorm texture (4x MSAA) registered with egui. It loads
  `build/<board>/3d/board.glb` (`kicad-cli pcb export glb --subst-models ...`, re-exported when the board is newer).
  GLB nodes are named by reference, so picking ray-casts each part's bounding box. glam 0.34 has no
  `Mat4::look_at_rh` / `perspective_rh`; viewer3d.rs has its own.
- UI code: `app.rs` holds state and logic, `ui.rs` the layout (top bar, Copilot, right panel, canvas overlays, Code
  tab), `dialogs.rs` the connections window, command palette, toasts and right-click menu, `home.rs` the Home screen
  (projects, templates, settings, New project dialog), `theme.rs` the colours. `self.home` is `Some(page)` while
  Home shows instead of the editor. A project is one board (`model::create_project`, `duplicate_project`,
  `scan_projects`). Recent projects and `home_on_start` live in the Studio config.
- New boards from the AI: while an agent runs, `watch_new_boards` looks for new `circuits/*.py` and switches to one
  once its view.json exists, keeping the session. The OpenAI agent's `run_pipeline` takes an optional `board`.
  Layout rule: every action has a button that is always visible (disabled while busy, never hidden). Check new UI at
  `AIPCB_SIZE=1280x760` (the minimum window size) as well as the default size.
- The agent counts as finished when the answer arrives (`Done`, or `finish_reason` on the OpenAI stream), not when
  the process or stream closes. Stop kills the whole process tree (`taskkill /T`): `claude.cmd` runs node under cmd.
- Test hooks (env vars): `AIPCB_HOME=home|projects|templates|settings|new|off` (start page; without it Studio starts on
  Home unless an editor hook below is set), `AIPCB_CREATE=blank:<name>|copy:<from>:<name>|ai:<name>:<description>`,
  `AIPCB_CONFIG=<json>`, `AIPCB_STREAM_LOG=<file>` (log every line an OpenAI-compatible server streams), `AIPCB_ENDPOINT=ollama` (select and auto-configure at startup;
  `AIPCB_ASK` then waits for it), `AIPCB_CONNECT=1`, `AIPCB_PALETTE=<query>`, `AIPCB_EXPLODE=1`, and: `AIPCB_SCREENSHOT=<png>` saves the window and quits; `AIPCB_SELECT=U1,C2`, `AIPCB_NET`,
  `AIPCB_TAB=schematic|code|3d`, `AIPCB_RIGHT=objects|nets|checks`, `AIPCB_RUN=check`, `AIPCB_ASK=...`,
  `AIPCB_DEMO_CHAT=1`, `AIPCB_UNDO=1`, `AIPCB_SIZE=WxH` (start size), `AIPCB_STOP_AFTER=<s>` (press Stop after s seconds), `AIPCB_QUIET=1` (no toasts). Use these
  to check UI changes visually. Screen control can't attach to the dev build.
- egui 0.38 API notes: `App::ui(&mut self, ui, frame)`; `egui::Panel::left/right/top/bottom(..).show(ui, ..)`;
  `Frame::new()`; integer `Margin`/`CornerRadius`; `ctx.style_mut_of(Theme::Dark, ..)`. Load local images
  through `ImageSource::Bytes`: the `file://` loader breaks on Windows drive paths.

## Rules learned
- Pours connect SMD pads solidly and through-hole pads with thermal reliefs (`ZONE_CONNECTION_THT_THERMAL`): thermal
  spokes on small SMD pads gave "starved thermal" DRC errors. Islands are removed. `stitch` places vias on a grid and
  one in every pour piece the grid missed, so top and bottom pours join.
- SKiDL's no-connect net is `builtins.NC` (`from skidl import NC` fails).
- Studio keeps undo snapshots of the circuit, board and project before each AI request in
  `build/<board>/history/<ms>/` (last 20; dropped when the run changed nothing). Undo swaps them back, so a second
  Undo is Redo. Test hook `AIPCB_UNDO=1`.
- In `kicad_route.py`, delete tracks with `board.Delete()`, not `board.Remove()`: Remove leaves the board
  inconsistent and the next `Zones()` call segfaults.
- Board coordinates (PLACEMENT, view.json bbox) are relative to the outline *shape*'s bounding box. The edge-cuts
  bounding box adds half the line width.
- The sync is keyed by reference designator. Placement and tracks survive rebuilds. A new part is parked in a
  grid below the outline. A changed footprint is swapped in place.
- `--place` overwrites positions for every ref listed in PLACEMENT. Don't use it after the user has moved parts in
  the GUI unless PLACEMENT has been updated to match.
- Verify pinouts and footprints against datasheets. SKiDL pin numbers map directly to footprint pad numbers.
- The design rules in `kicad_sync.py` (`RULES`) target JLCPCB standard 2-layer. Change them per board if needed.
- Write files with the Write tool or UTF-8 *without* a byte-order mark (BOM). PowerShell 5.1 `Set-Content -Encoding
  utf8` adds a BOM.
- Freerouting 2.6.0 is a native command-line program (no Java needed) at
  `%LOCALAPPDATA%\Programs\freerouting\cli\freerouting-cli.exe`. Override the path with `FREEROUTING_CLI`.
  The Freerouting jar needs Java 25; the machine has Java 21.
- JLCPCB can show some parts rotated wrongly in its placement preview (SOT-223 and some connectors are common).
  Tell the user to check the preview on the order page.
- KiCad install: `%LOCALAPPDATA%\Programs\KiCad\10.0` (override with the `KICAD_HOME` env var). KiCad 9 is also
  installed. Ignore it.
