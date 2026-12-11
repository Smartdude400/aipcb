# aipcb

**Design circuit boards in Python. Watch the AI do the work.**

The circuit is written in Python ([SKiDL](https://github.com/devbisme/skidl)), the board is laid out in
[KiCad 10](https://www.kicad.org/), and every step from checks to fab files is a script. aipcb Studio shows the board
live: select a part, ask the AI to explain or change it, and see every step it takes.

![aipcb Studio: Copilot on the left, the PCB in the middle, parts and the selected part's details on the right](docs/assets/hero.webp)

| | |
|---|---|
| ![Live 3D view](docs/assets/3d.webp) | ![The circuit code next to the board](docs/assets/code.webp) |
| ![Net highlight and part details](docs/assets/net.webp) | ![AI connections: Claude Code or any OpenAI-compatible endpoint](docs/assets/connect.webp) |

**Project page: <https://smartdude400.github.io/aipcb/>** (built from [`docs/`](docs/index.html)).

## Install (Windows 10/11)
- **Ready-made:** download `aipcb-<version>-windows-x64.zip` from
  [Releases](https://github.com/Smartdude400/aipcb/releases/latest), unzip it and double-click `setup.cmd`.
  aipcb Studio is already built (`bin\aipcb-studio.exe`), so you don't need Rust.
- **From source:** `git clone https://github.com/Smartdude400/aipcb.git`, `cd aipcb`, `.\setup.cmd`.

The exe is not code-signed yet, so the first time you start it from a downloaded zip Windows may show "Windows
protected your PC". Click **More info**, then **Run anyway**. The zip's SHA-256 is in `SHA256SUMS.txt` on the release
page if you want to check the download.

Setup looks for uv, KiCad 10, Freerouting CLI 2.6.0 and Claude Code, and for Rust if it has to build Studio. For each
one it can't find, it asks whether to install it, use a copy you already have (you type its path), or skip it.
Downloads come from each project's official source. Files from GitHub releases are checked against their published
SHA-256. Setup then installs the Python packages (`uv sync`), builds and checks the example board, and builds aipcb
Studio. If Rust isn't installed, it uses or downloads the ready-made Studio instead. Finally it adds **aipcb Studio**
to the Start menu, so you can search for "aipcb" to open it or pin it to the taskbar, and asks whether you also want a
desktop shortcut.

The paths are saved in `aipcb.local.json` (not committed). The pipeline scripts and Studio read it. An environment
variable with the same name (`KICAD_HOME`, `FREEROUTING_CLI`, `UV`, `CLAUDE_BIN`) overrides a value. Run setup again
at any time to change a path.

| Option | What it does |
|---|---|
| `-KicadPath <path>` | Use this KiCad 10: its folder (e.g. `C:\Program Files\KiCad\10.0`) or its `kicad-cli.exe` |
| `-FreeroutingPath <path>` | Use this `freerouting-cli.exe` (or the folder that holds it) |
| `-UvPath`, `-ClaudePath`, `-CargoPath` | Use this uv, Claude Code CLI or Rust `cargo.exe` (file or folder) |
| `-Prebuilt` | Download aipcb Studio from the latest release instead of building it |
| `-NoStudio` | Set up the pipeline only |
| `-SkipClaude` | Don't install Claude Code (use an OpenAI-compatible endpoint in Studio) |
| `-Yes` | Don't ask: install whatever is missing |
| `-DryRun` | Only show what was found and what would be done |
| `-NoShortcut` | Don't add aipcb Studio to the Start menu |
| `-DesktopShortcut` | Also put a shortcut on the desktop (otherwise setup asks) |
| `-RemoveShortcuts` | Only remove the shortcuts setup made |

Example: `.\setup.cmd -KicadPath "D:\KiCad\10.0" -FreeroutingPath "D:\Tools\freerouting-cli.exe"`.

## aipcb Studio (desktop app)
`studio\target\release\aipcb-studio.exe`: a Rust app to view boards and work with Claude on them.
- **Home (start screen):** Studio opens here, and the logo or "aipcb" in the top bar brings you back. Describe a board
  in the big box and press **Create with AI**: Studio creates the project and the Copilot picks the parts, writes the
  circuit, places, routes and checks it while you watch. **New project** starts a blank board, copies a project or
  hands a description to the AI. Also on the left: **Projects** (every board as a card with a preview, its size and
  check state; right-click to open in KiCad, duplicate or show in Explorer), **Templates** (copy a project or pick a
  board idea for the AI), **Settings** (AI backend; the tool paths from `aipcb.local.json`, which you can change and
  check; the project folder; whether Studio starts on Home or reopens the last project; check for updates).
- **New boards from the Copilot:** in the editor too, ask for a separate board ("make a new board for a USB-C
  charger") or use **Start a new board**. The AI writes `circuits/<name>.py` and builds it, and Studio opens the new
  board on its own as soon as it exists.
- **Layout:** the top bar has the board picker with a status line (what is running, ERC/DRC state), the view switch
  Schematic | Code | PCB, and every pipeline step as a button: Build, Route, Check, Render, KiCad ↗ and Export (fab
  files). Copilot is on the left. The canvas is in the middle. Objects, Nets and Checks are on the right, with
  Inspect and Project below them. All buttons stay visible, down to the minimum window size of 1280×760.
- **PCB view:** zoom with the scroll wheel, pan by dragging. Click a part to inspect it, Shift-click to select
  several, click a trace or pad to highlight its net. Double-click a part to zoom to it, press F to fit the board
  and Esc to clear the selection. Net names show on traces and pad numbers on pads once you zoom in. On the canvas:
  layer toggles (top left), 2D | 3D and Fit (bottom left), error/warning/unrouted counts and Checks (bottom right).
- **Copilot (left):** ask the AI anything. Selected parts are attached as context (× removes one). While the AI
  works, its steps (files read or edited, builds, routing, checks) show live, then fold into one "Used N tools" line
  you can open. Parts mentioned in a reply become chips that select them. Suggested next prompts follow the last
  reply. **■ Stop** replaces Send while it runs, and there is a second Stop on the canvas badge. The AI can search the
  web (datasheets, pinouts, LCSC numbers), search the parts libraries, write custom footprints and draw board shapes
  and silkscreen. Under the input, the context meter shows how much chat history a local or cloud model is carrying;
  past the limit in Settings → AI the older part is summarized, or press **Compact**. **↶ Undo** in the Copilot header
  reverts the AI's last change to the circuit and board (press it again to redo).
- **Code tab:** the circuit file `circuits/<board>.py` with syntax colouring, plus Open in editor, Ask AI to review
  and Build.
- **AI backends:** Claude Code, or any OpenAI-compatible endpoint. Pick one from the menu under the Copilot input,
  or open **Connections** in the Copilot header. Local servers are found automatically: Ollama
  (11434), LM Studio (1234), llama.cpp/LocalAI (8080), vLLM (8000), Jan (1337), text-generation-webui (5000) and
  KoboldCpp (5001). Cloud providers need a key: paste it in, or set the provider's usual environment variable
  (`OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY`, ...). Selecting an endpoint sets it up for you: it
  fetches the model list, picks a strong default model and tests tool calling. A model without tool calling still
  works, but only for chat (it gets the board data with each message). Settings are saved in
  `%APPDATA%\aipcb-studio\config.json`.
- **3D (live):** PCB → 3D at the bottom left. Drag to orbit, right-drag to pan, scroll to zoom. Double-click a part to
  fly to it. Click a part to select it. Views (top right): Iso/Top/Bottom/Front/Side. Parts, X-ray, Spin and Explode
  at the top left. The model is re-exported from KiCad when the board changes. "Photo renders" shows KiCad's
  ray-traced pictures.
- **Current view** (bolt button in the view bar, or I): how current really flows through the copper of each supply
  rail. A density map over the pours, tracks coloured by what they carry, particles moving the way the current flows,
  the voltage each part really gets and hot spots that run warm (IPC-2221). Hover any copper for amps, A/mm² and
  temperature rise. The Checks tab lists each rail, its drop and regulator heat.
- **Lab → Simulate** (Ctrl+5): run the board before you build it. With an RP2040, RP2350, ESP32 or STM32 it runs
  MicroPython from `firmware/<board>/main.py` on a simulated chip whose pins drive your real parts: LEDs glow, WS2812s
  show their colours, servos turn, OLEDs draw, buttons can be clicked and a logic analyser shows every pin. Type what
  the firmware should do and press **Write it**: the AI writes it, tests it in the simulator and runs it. **Flash to
  board** copies it to a real board over USB. Boards without such a chip (a 555 blinker, a 4017 chaser) are simulated
  as circuits with ngspice: press **Power on** and watch each LED blink as bright as its current.
- **Lab → Part tests:** 37 popular parts (microcontrollers, displays, LEDs, regulators, sensors, USB-C...) with
  library tests and simulated benches you can change and run again. The same datasheet rules check the parts on your
  board, in the Checks tab.
- **Ctrl+K:** command palette. Run pipeline steps, open another project, start a new one, go Home or to Settings,
  jump to a part or net, switch AI backend, or type a question.
- **Right-click** a part on the PCB or in 3D: explain, change, review, zoom, show in the other view.
- **Right panel:** Objects (parts, filterable), Nets (click to highlight) and Checks (ERC/DRC results; click an
  issue to jump to it, "Ask … to fix" sends them to the AI). Inspect shows the selected parts with pad-to-net
  mapping, and its Explain, Change…, Review and Zoom buttons act on the whole board when nothing is selected.
  Project shows the circuit description, a 3D picture and the LCSC coverage.
- **For the Claude Code backend you need the CLI, signed in:** setup installs it if you want, or run
  `irm https://claude.ai/install.ps1 | iex` in PowerShell yourself. Then run `claude` once to log in. To use a specific
  copy, run setup with `-ClaudePath` or set `CLAUDE_BIN`.
- **Build the app:** setup does it, or run `cargo build --release` in `studio\`.

## Looking at a design
| What | Where |
|---|---|
| Schematic | `build/<board>/schematic/<board>.svg` (open in a browser) |
| Board, 3D pictures | `build/<board>/render/top.png`, `bottom.png`, `iso.png` |
| Board, 2D copper and silkscreen | `build/<board>/render/layout.svg` |
| Full board in KiCad | open `boards/<board>/<board>.kicad_pro` in KiCad 10, then the PCB editor (press Alt+3 for 3D) |
| Design-rule check report | `build/<board>/drc.json`, or run `uv run tools/check.py <board>` |
| Files for ordering | `build/<board>/fab/` (Gerber zip, BOM and placement files for JLCPCB) |

You can move parts or route traces in KiCad yourself. Save the board and tell Claude: rebuilds keep your changes.

## Commands
```
uv run tools/build.py <board> --place
uv run tools/autoroute.py <board> --pour GND
uv run tools/check.py <board>
uv run tools/render.py <board>
uv run tools/fab.py <board>
uv run tools/parts.py search usb c receptacle   # KiCad symbols and footprints
uv run tools/parts.py pins Regulator_Linear:AMS1117-3.3
uv run tools/parts.py lcsc AMS1117-3.3          # JLCPCB stock and price
uv run tools/footprint.py check MyParts:MyFootprint
uv run tools/power.py <board>                   # current in the copper: IR drop, heating, regulator loss
uv run tools/partlab.py board <board>           # datasheet rules for the known parts on the board
uv run tools/firmware.py <board> pins           # what each GPIO drives
uv run tools/firmware.py <board> check --press SW1@1.5   # run firmware/<board>/main.py in simulated time
uv run tools/firmware.py <board> flash          # copy it to a MicroPython board on USB
uv run tools/circuitsim.py <board> --seconds 6  # simulate a board without a microcontroller
```

### Board shape, silkscreen and labels
A circuit file can set the outline, holes and board graphics next to the parts (mm from the top-left corner):
```python
BOARD = {"width": 50, "height": 30, "corner_radius": 3, "holes": [{"at": [3.5, 3.5], "d": 3.2}]}
# or {"shape": "circle", "diameter": 40}, or {"shape": "polygon", "points": [[0, 0], [40, 0], [20, 30]]}
SILKSCREEN = [{"text": "MyBoard v1.0", "at": [25, 27], "size": 1.2}, {"rect": [1, 1, 49, 29]}]
LABELS = {"size": 0.8, "hide": ["C*"]}
RULES = {"track": 0.2, "clearance": 0.15}                      # default net class
NETCLASSES = {"Power": {"nets": ["VBUS", "V+"], "track": 1.0}}  # wide tracks for these nets
POURS = [{"net": "GND", "layers": ["top", "bottom"], "stitch": 5}]  # ground planes with stitching vias
```
All the keys are listed at the top of `tools/build.py`. Custom footprints go in
`libs/footprints/<Lib>.pretty/<Name>.kicad_mod`; check them with `tools/footprint.py check`.

## Making a release
Raise the version in `studio/Cargo.toml` and `pyproject.toml`, add a `## <version>` section to
[`CHANGELOG.md`](CHANGELOG.md), commit and push. Then run `.\tools\release.ps1` to build the files in `build\release\`
(the project zip with `bin\aipcb-studio.exe`, the exe on its own and `SHA256SUMS.txt`), and
`.\tools\release.ps1 -Publish` to create the GitHub release with them.

## Problems and uninstalling
- **Studio crashed?** It writes the details to `%APPDATA%\aipcb-studio\crash.log` and says so the next time it
  starts. Please attach that file to an [issue](https://github.com/Smartdude400/aipcb/issues).
- **Uninstall:** run `.\setup.cmd -RemoveShortcuts` to remove the Start menu and desktop shortcuts, then delete the
  aipcb folder (keep `circuits\`, `boards\` and `firmware\` if you want your projects). Studio's settings and chat
  history are in `%APPDATA%\aipcb-studio`. KiCad, uv, Freerouting and Claude Code stay installed; remove them in
  Windows Settings → Apps if you don't need them.

## License
[MIT](LICENSE). KiCad, SKiDL, ngspice, Freerouting and MicroPython are separate projects with their own licences.
