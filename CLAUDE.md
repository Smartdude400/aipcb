# aipcb: PCB design as code

Circuits are written in Python with SKiDL. Boards live in KiCad 10. All checking, rendering and fab export is
scripted with `kicad-cli`.

## Layout
- `circuits/<board>.py`: SKiDL circuit (source of truth for parts and connections). Optional `BOARD` (outline: size,
  `corner_radius`, circle/polygon `shape`, `holes`, `cutouts`, `thickness`), `SILKSCREEN` (text/line/rect/circle/poly
  on either side), `LABELS` (reference designator size, `hide` globs), `RULES` (default net class track/clearance/
  via, board minimums), `NETCLASSES` (per-net track widths, glob patterns), `POURS` (copper zones for any net, area,
  priority, pad connection, `stitch` via pitch), `SCHEMATIC` (schematic blocks: `groups` title -> refs/globs,
  `columns` order; the rest is grouped automatically, see `tools/schematic.py`), `CURRENTS` (supply currents per rail
  for `tools/power.py`: `source` ref, `loads` ref/glob -> amps, `copper` um), `ROTATIONS` (JLCPCB CPL rotation
  corrections by ref or footprint glob) and `PLACEMENT` (ref -> [x, y, rot, side], mm from the board's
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
- `firmware/<board>/main.py`: MicroPython for the board's microcontroller (commit it); shared drivers in
  `firmware/lib/` (ssd1306.py). The same file runs in the simulator and on the real board.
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
uv run tools/check.py <board> [--strict]  # KiCad DRC, compact summary, full report in build/<board>/drc.json;
                                          # then the power analysis (its findings never change the exit code)
uv run tools/power.py <board> [--res 0.2] # current in the copper: IR drop per load, IPC-2221 heating, regulator loss
uv run tools/power.py --selftest          # the solver against closed-form resistances (track, pour, via, IPC)
uv run tools/partlab.py test [<part>...] [--offline]  # Parts Lab suite: library tests + ngspice benches per part
uv run tools/partlab.py run <part> [--bench led --set vs=5 --set r=150]  # one part, optionally with other values
uv run tools/partlab.py board <board>     # datasheet rules + benches for the known parts on a board (check.py runs it)
uv run tools/spice.py --selftest          # KiCad's ngspice (bin/ngspice.dll via ctypes) against closed-form circuits
uv run tools/firmware.py <board> pins     # what each GPIO drives (LEDs, buttons, servos, WS2812, I2C devices)
uv run tools/firmware.py <board> check [--seconds 5] [--press SW1@1.5]  # run firmware/<board>/main.py in simulated time
uv run tools/firmware.py <board> run|new|flash  # real time JSON events (Studio) | blink starter | copy to a board (mpremote)
uv run tools/circuitsim.py <board> [--seconds 6] [--press SW1] [--set NET=V]  # MCU-less board in ngspice -> sim.json
uv run tools/autoroute.py <board> [--clean] [--pour GND] [--passes N]  # Freerouting, then DRC
uv run tools/edit.py <board> info|move|nudge|rotate|flip|lock|align|distribute|unroute ...  # edit by ref
uv run tools/render.py <board> [--hq]     # build/<board>/render/{top,bottom,iso}.png + layout SVGs
uv run tools/fab.py <board>               # gerbers+drill zip, JLCPCB bom.csv/cpl.csv (refuses unless DRC strict passes;
                                          # parts without LCSC/dnp are left out and listed)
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
   To change single parts later use `edit.py` (it saves the board and rewrites `PLACEMENT`; moved parts lose their
   tracks, so autoroute afterwards). Never write pcbnew scripts or edit the `.kicad_pcb` text for this.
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
  find_parts/check_footprint/web_search/fetch_url, writes limited to circuits/, libs/, boards/ and firmware/). `web.rs` does the
  search (DuckDuckGo HTML) and page-to-text. History is compacted past `compact_tokens` (config, default 24k,
  capped at 85 % of the model's window when `GET /models` reports it). The meter counts the whole request: system
  prompt, tool definitions and history (estimated at 3.3 chars/token, then the server's real `usage` from
  `stream_options.include_usage`, retried without it on a 400). Past the limit, old tool outputs are shortened first, then older
  turns are summarized by a non-streamed call. `providers.rs` holds the presets, port discovery and auto-configuration. The config lives in
  `%APPDATA%\aipcb-studio\config.json` (`AIPCB_CONFIG` overrides it).
- build.py writes `build/<board>/build_status.json` (`ok`, `message`, circuit `line`) on every run, from Studio, the AI
  or a terminal; Studio shows a failed build from it (top bar, Checks, Code tab line). ERC messages are kept in
  netlist.json `erc.messages`; `erc.unconnected` makes `check.py --strict` fail. check.py prints positions in board mm.
- view.json zone fills are unfractured (`polys` plus `holes`): the fractured fills showed their zero-width bridges as
  thin lines. Mounting holes (`Footprint::is_hole`) are not counted as parts.
- `launch.rs` opens KiCad 10 (kicad.exe next to kicad-cli) and the editor (config `editor` with {file}/{line}, else VS
  Code, Notepad++, Notepad) by program path: `.kicad_pro`/`.py` file associations are unreliable.
- Thinking level per backend (config `thinking`, composer 🧠 picker): Claude Code gets `--effort low..max`; local
  OpenAI-compatible servers (`Endpoint::is_local`: a local preset or a localhost/LAN address) get `chat_template_kwargs.enable_thinking` + `think` (+ `reasoning_effort`), cloud ones
  `reasoning_effort`. Optional request fields are dropped and the request retried when a server answers 400.
- Tokens/s: `AgentEvent::Speed` (live estimate while streaming, exact from `usage` or Claude's `duration_api_ms`),
  shown under the composer and in each Done line.
- Chat history (`chats.rs`): saved per board after every answer in `<config dir>/chats/<board>/<id>.json` (never in
  the repo); the 🕘 button reopens one (Claude session, model history, messages) or deletes it. Project rename moves
  them. Projects can be renamed or moved to the Recycle Bin (`model::rename_project`, `delete_project`; card ⋯ menu).
- Command palette: ranked (exact part/net name first), with rotate/flip/lock/unroute for the selection; on the PCB,
  R rotates and Shift+F flips the selected parts (both through `tools/edit.py`); the part right-click menu has the
  same edits. Keys: F fit, R/Shift+F, arrows nudge 0.5 mm (Shift 0.1), M measure, Ctrl+Z undo/redo, Ctrl+K palette,
  Ctrl+1..5 tabs (5 = Lab), F1 (or ? in the view bar) lists them. A cursor readout (board mm, zoom %) sits top-right.
- After a Build or a board edit Studio runs check.py quietly (job "Checking quietly"), so the ratsnest and the
  ERC/DRC status stay current. After an AI run that changed files, a chat note says what changed (circuit lines,
  parts moved, tracks, DRC before → after) with "View changes" (`model::line_diff`, `moved_parts`).
- Dialogs use `theme::modal_frame()` + `theme::scrim()`; text sizes `theme::size::*`, radii `theme::R_SM/MD/LG`,
  section labels `theme::section_label()`. Icons: `theme::icon::*` (Segoe Fluent Icons / Segoe MDL2 Assets, loaded from
  C:\Windows\Fonts as the last fallback font, so they work inside any text; no emoji). The main button of a screen is
  `theme::primary_button` (green-to-cyan gradient with a glow); icon-only buttons use `theme::icon_button`, coloured
  tiles `theme::icon_tile`.
- Motion (`fx.rs`): `fx::ease` (hover easing), `fx::shimmer` (titles, working lines), `fx::circuit_backdrop` (Home hero,
  Copilot welcome), `fx::typing_dots`, `fx::Burst` (particles where a step or AI run finished; confetti for Export,
  anchored on `btn_rects`). The canvas lights the nets of a small selection, locks corner brackets on, and sweeps a
  scan line while Build/Route/Check/Export run. Chat items fade in once (`chat_seen`). Config `animations` (Settings →
  Appearance) turns it all off via `fx::set_motion`; `fx::tick` asks for ~30 fps only while something moves. The Schematic tab recolours the SVG in memory (`dark_schematic`); the
  file keeps KiCad's colours.
- UI reviews: the `ui-review` skill (user level) reads `.claude/ui-review.md`; `.claude/ui-review/capture.ps1`
  screenshots every screen hidden at 1280x760 and 1600x960 on a `zz_review` copy of a board.
- Schematic tab (`dialogs.rs` `schematic_view`): pan/zoom canvas over the overview SVG, rasterized at power-of-two
  widths; `index.json` gives block and part rectangles for "Go to block", hover and click-to-select.
- The AI edits placement through `tools/edit.py` (Claude Code: in the system prompt; OpenAI backends: the
  `board_query` and `edit_board` tools).
- App icon: `studio/assets/icon.ico` (embedded by `build.rs` with winresource; the build still works without the
  Windows SDK, just without the icon) and `icon.png` (window icon).
- Power analysis (`tools/power.py`, numpy only): one resistor network per rail from view.json (tracks exact, pours
  rasterized at ~0.2 mm, via barrels, pads joined to the cells under them), source pads at 0 V, loads draw their
  current; solved with conjugate gradients and an aggregation multigrid preconditioner (tens to ~200 iterations).
  Sources: a rail's connector (a row of identical connectors on a rail counts as outputs), regulators and pass parts
  (diodes by anode/cathode, fuses, ferrites, FETs) link rails; the load of a rail is drawn from the one upstream.
  Ground is solved with the return currents. Pour hot spots are judged on a 2 mm window (a single cell at a pad corner
  spikes with finer grids). Writes `build/<board>/power.json` and `power_F.png`/`power_B.png` (density maps).
- Parts Lab (`tools/partlab.py`, catalog in `tools/partlab_catalog.py`, SPICE in `tools/spice.py`): per part the
  symbol, footprint, datasheet key pins (`pins`, regexes; KiCad 10 stacked pins `[1,15,38]` are expanded), LCSC
  (jlcsearch, cached a day in build/_partlab/lcsc.json), supply range, `needs` rules and benches with defaults that
  pass. Benches return metrics with limits, notes, a plot spec and the SPICE deck. `board` writes
  build/<board>/partlab.json (checks with refs, status, and bench params to reopen); `selftest` is a made-up board
  with one mistake per rule. Rail voltages come from net names, else power.json. Studio: Lab tab (`lab.rs`,
  `Tab::Lab`, Ctrl+5, `AIPCB_TAB=lab`, `AIPCB_LAB=<part>|_board`) runs partlab.py itself (not a chat job), draws
  the plots, and the Checks tab has a Parts section. The AI gets part problems in board_info and the context block,
  and run_pipeline has a `partlab` step (`partlab.py <board> [command ...]`). The Lab has two modes (`LabMode`, a
  bar on top): Simulate (default) and Part tests (the above; `AIPCB_LAB` opens it).
- Lab → Simulate (`labsim.rs`): boards with an RP2040/RP2350, ESP32 or STM32 run MicroPython (`tools/firmware.py`:
  `Target` maps GPIOs through nets and series resistors to devices: LEDs (also through NPN/N-MOSFET drivers), WS2812
  chains (DOUT->DIN), switches, 3-pin servo headers, buzzers, catalog I2C parts (SSD1306/SH1106 decode commands into
  a framebuffer, sensors answer chip ids), ADC dividers; `# sim: <ref|ref.pin|GPIO> = led|button|servo|oled|neopixel
  N|pot|buzzer` lines plug in parts the board lacks). Shim modules machine/time/neopixel/framebuf/micropython replace
  the real ones; `run` streams JSON lines (hello, pin, pwm, dev, print, error with the main.py line, end) and reads
  press/adc/stop commands on stdin. Other boards run `tools/circuitsim.py` (netlist -> SPICE: R/C/L, LEDs by colour,
  diodes, BJTs, MOSFETs, 555 as comparators + latch, linear regulators, switches, connectors as supplies; CD4017 and
  inverters are Python models fed back as PWL sources over up to 3 passes) and play build/<board>/sim.json back
  looped. Studio: code editor with Python colouring (error line red), Run/Stop/Save/Flash, "Write it" (the AI writes
  and checks main.py or changes the circuit, then the Lab runs it), console, ADC sliders; the board canvas
  (`canvas::show` with its own camera) gets LED glow, WS2812 colours, servo dials, docked OLED screens, clickable
  buttons; a logic analyser (firmware) or scope (circuit) below. Hooks: `AIPCB_SIM=1` (Simulate, started; the
  screenshot waits ~2.5 s into the run), `AIPCB_SIM_ASK=<text>` (press Write it). The context block gets a firmware
  line and the simulation's errors/prints/notes; run_pipeline has `firmware` and `circuitsim` steps. Claude Code may
  run `uv run tools/*` through Bash or PowerShell, but only as a single command without prefixes.
- Current view (canvas `Layers::current`, view-bar bolt, key I, layer row, palette, `AIPCB_CURRENT=1`): the density
  maps over the pours, tracks coloured by current density with particles moving the way the current flows (speed from
  the density), the voltage drop at each rail's worst load, hot-spot markers, a legend top-right, and a tooltip with
  amps, A/mm² and temperature rise. Checks tab: a Power section (rails, drop bars, regulator loss, findings that glide
  to the spot, "Ask … to fix", "Look up real currents"). The AI gets a power line in the context block and
  `power_summary` in board_info; run_pipeline has a `power` step.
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
- OpenAI agent robustness: a panic inside one tool becomes that tool's error (the run and its history go on); an
  `{"error": ...}` event inside the stream (a server that fails mid-answer) ends the run with that message.
- Closing (`App::on_exit`): stops the agent, the Lab simulation and every `jobs::spawn` process except board writers
  (build.py, autoroute.py, edit.py finish so the .kicad_pcb is never half-saved; `jobs::stop_on_exit`), and saves the
  window size/maximized state into the config (`Config::window`; not for test runs). Panics append to `crash.log`
  next to the config; a panic on the main thread leaves a `crashed` marker that the next start turns into a Copilot
  note (test hook `AIPCB_PANIC=1` panics on frame 10).
- The agent counts as finished when the answer arrives (`Done`, or `finish_reason` on the OpenAI stream), not when
  the process or stream closes. Stop kills the whole process tree (`taskkill /T`): `claude.cmd` runs node under cmd.
- Test hooks (env vars): `AIPCB_HOME=home|projects|templates|settings|new|off` (start page; without it Studio starts on
  Home unless an editor hook below is set), `AIPCB_CREATE=blank:<name>|copy:<from>:<name>|ai:<name>:<description>`,
  `AIPCB_CONFIG=<json>`, `AIPCB_STREAM_LOG=<file>` (log every line an OpenAI-compatible server streams), `AIPCB_ENDPOINT=ollama` (select and auto-configure at startup;
  `AIPCB_ASK` then waits for it), `AIPCB_CONNECT=1`, `AIPCB_PALETTE=<query>`, `AIPCB_EXPLODE=1`, and: `AIPCB_SCREENSHOT=<png>` saves the window and quits; `AIPCB_SELECT=U1,C2`, `AIPCB_NET`,
  `AIPCB_TAB=schematic|code|3d`, `AIPCB_RIGHT=objects|nets|checks`, `AIPCB_RUN=check`, `AIPCB_ASK=...`,
  `AIPCB_DEMO_CHAT=1`, `AIPCB_UNDO=1`, `AIPCB_HISTORY=1` (open the chat history), `AIPCB_HIDDEN=1` (open off-screen, no taskbar button, no focus: use it for automated runs), `AIPCB_SIZE=WxH` (start size), `AIPCB_STOP_AFTER=<s>` (press Stop after s seconds), `AIPCB_QUIET=1` (no toasts), `AIPCB_FX=1` (a burst and the scan line in the screenshot), `AIPCB_CURRENT=1` (the current view on), `AIPCB_LAB=<part id>|_board` (Parts Lab on that part), `AIPCB_SIM=1`, `AIPCB_SIM_ASK=<text>` (Lab Simulate). Use these
  to check UI changes visually. Screen control can't attach to the dev build.
- egui 0.38 API notes: `App::ui(&mut self, ui, frame)`; `egui::Panel::left/right/top/bottom(..).show(ui, ..)`;
  `Frame::new()`; integer `Margin`/`CornerRadius`; `ctx.style_mut_of(Theme::Dark, ..)`. Load local images
  through `ImageSource::Bytes`: the `file://` loader breaks on Windows drive paths.

## Rules learned
- Pours connect SMD pads solidly and through-hole pads with thermal reliefs (`ZONE_CONNECTION_THT_THERMAL`): thermal
  spokes on small SMD pads gave "starved thermal" DRC errors. Islands are removed. `stitch` places vias on a grid and
  one in every pour piece the grid missed, so top and bottom pours join. Stitching vias stay off silkscreen.
- SKiDL's no-connect net is `builtins.NC` (`from skidl import NC` fails).
- `POWER` is SKiDL's pin-drive constant (circuit files import it), so the currents key is `CURRENTS`.
- Studio keeps undo snapshots of the circuit, board and project before each AI request and before each
  board-changing job (edit.py, autoroute, build --place) in `build/<board>/history/<ms>/` (last 20; dropped when
  nothing changed). Undo (Ctrl+Z) swaps them back, so a second Undo is Redo. Test hook `AIPCB_UNDO=1`.
- `kicad_edit.py` moving a part removes only the copper from its pads to the next pad, via or branch
  (`pad_tracks`), not its whole nets (GND would lose every track). `unroute` with refs does the same; with nets it
  clears whole nets.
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
