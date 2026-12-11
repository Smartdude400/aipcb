# Changelog

## 0.2.0 (2026-12-10)

- **Run your board before you build it** (Lab → Simulate). Boards with an RP2040, RP2350, ESP32 or STM32 run real
  MicroPython (`firmware/<board>/main.py`) on a simulated chip whose pins drive the parts on your board: LEDs glow
  (also through transistor drivers), WS2812 chains show their colours, servos on 3-pin headers turn, SSD1306/SH1106
  OLEDs draw what the code draws, buttons can be clicked, ADC dividers read their voltage and a logic analyser shows
  every pin. Parts the board doesn't have can be plugged in with a comment (`# sim: J4 = oled`). Errors point at the
  line. The same file goes onto the real board with "Flash to board" (mpremote over USB).
- **The AI writes the firmware.** Type what it should do and press "Write it": the AI looks up what each pin
  drives, writes main.py, runs it in the simulator (pressing buttons if needed) until it works, and the Lab runs it.
  `uv run tools/firmware.py <board> check --press SW1@1.5` does the same from a terminal.
- **Boards without a microcontroller are simulated as circuits.** "Power on" runs the whole board in ngspice: 555
  timers, transistors, LEDs, regulators, buttons, and logic chips like the CD4017 counter. The board view plays it back
  with each LED glowing as bright as its current, notes say how fast each LED blinks and how much it draws, and a
  scope shows the nets that switch. The AI can change the circuit and simulate again until it does what you asked.
- The Parts Lab is still there, as the Lab's "Part tests" mode.
- **Parts Lab: test parts right in Studio** (Lab tab, Ctrl+5). A catalog of 37 popular parts (RP2040, RP2350,
  ESP32-S3 and ESP32 modules, ATmega328P, ATtiny85, STM32F103, CH32V003, OLED/TFT/LCD display modules, LEDs, WS2812B,
  LDOs, a Li-ion charger, MOSFET, Schottky, sensors, USB-C, USB-UART, flash, crystal, 555, PWM and motor drivers).
  Each part gets library tests (the KiCad symbol and footprint load, every pin has a pad, key pins match the datasheet,
  the LCSC number is the right part and in stock) and benches simulated with the ngspice that ships with KiCad: LED
  current, I2C rise time, WS2812 logic levels, LDO dropout and heat, decoupling impedance, crystal load capacitance in
  ppm, USB-C CC detection, MOSFET switching, 555 oscillation, motor PWM ripple. Change any value and simulate again;
  the plot, limits and the SPICE netlist update. `uv run tools/partlab.py test` runs the whole suite.
- **Part checks on your board.** Every check now finds the catalog parts on the board and applies their datasheet
  rules: supply range, decoupling, pins that must be tied (BOOT0, EN, CSB, QSPI flash...), pull-ups, 5 V on pins that
  are not 5 V tolerant, LEDs without a resistor or above their current, I2C rise time with your pull-ups, crystal
  load caps, USB-C CC resistors (including the shared-resistor mistake) and regulator heat, each simulated with the
  board's own values. They show in Checks and in the Lab, with "Try on the bench" and "Ask … to fix".
- **See the current in your copper.** Every check now solves how current flows through the real copper of each
  supply rail: tracks, pours and vias become one resistor network, the connector or regulator feeds it and the parts
  draw their current. You get the voltage each part really sees (IR drop), the copper loss, tracks, vias and pour
  necks that run hot (IPC-2221), and what linear regulators burn. The solver matches hand calculations
  (`uv run tools/power.py --selftest`) and needs nothing beyond numpy.
- **The current view in Studio** (bolt button or I): a current-density map over the pours, tracks coloured by what
  they carry, particles that move the way the current really flows and as fast as it is dense, the drop at each rail's
  worst load and markers on hot spots. Hover any copper for amps, A/mm² and temperature rise.
- **Power in the Checks tab:** each rail with its current and worst drop, regulator heat, and findings you click to fly
  to. "Ask … to fix" sends them to the AI. "Look up real currents" has the AI read the datasheets and write
  `CURRENTS = {"+3V3": {"source": "U3", "loads": {"U1": 0.05}}}` into the circuit; until then currents are estimated
  and marked as such.
- **Board shapes.** `BOARD` takes rounded corners (`corner_radius`), circles (`shape: "circle"`, `diameter`), any
  polygon (`points`), mounting holes (`holes`), cutouts and the board thickness. The outline is redrawn only when
  `BOARD` changes, so outlines you draw yourself in KiCad stay as they are.
- **Silkscreen and labels from the circuit file.** `SILKSCREEN` draws text, lines, rectangles, circles and polygons
  (filled or not) on either side, for titles, version numbers, logos and pin labels. `LABELS` sets the size of the
  reference designators and hides the ones you list (`"C*"`). Studio shows both on the PCB view.
- **Parts search:** `uv run tools/parts.py` finds KiCad symbols and footprints (stock and project libraries), lists a
  symbol's pins, and looks up JLCPCB/LCSC stock and prices (basic parts first). `parts.py import C12345` brings an LCSC
  part's symbol, footprint and 3D model into `libs/` (needs `uv add easyeda2kicad`).
- **Custom footprints:** `uv run tools/footprint.py check Lib:Name` loads a footprint from `libs/footprints/`, lists its
  pads, warns about problems (no courtyard, unnumbered pads, holes without a drill) and renders a preview.
- **The AI can search the web.** Claude Code may use web search and fetch pages. OpenAI-compatible backends get
  `web_search` and `fetch_url` tools (no API key needed), plus `find_parts` and `check_footprint`.
- **Design rules and net classes from the circuit file.** `RULES` sets the default track width and clearance (now
  0.2/0.15 mm, fine enough for the RP2040's 0.4 mm pins; it was 0.25/0.2 mm because KiCad's template project
  overrode the board's rules). `NETCLASSES` gives named nets wider tracks, and the autorouter follows them.
- **Copper pours for any net.** `POURS` makes ground planes or power areas, on one or both layers, with priorities
  and stitching vias (`"stitch": 5`). Pours connect SMD pads solidly (no more "starved thermal" errors) and drop
  islands.
- **Mounting holes are real drill holes** (non-plated, in the drill file), not circles in the outline.
- **Fab files from the board's corner.** Gerbers, drill files and the placement file now use the board's
  bottom-left corner as origin, so placement coordinates are positive and line up with the Gerbers.
- **Undo for AI changes.** Studio saves the circuit and board before every AI request. **↶ Undo** in the Copilot
  header (or Ctrl+K) puts them back and rebuilds; press it again to redo.
- The parts search retries when the free JLCPCB search service is briefly down, and every tool answers `--help`.
- When an AI request fails before it starts (no server, bad key), the chat now says why.
- **Readable schematics.** The schematic is drawn as titled blocks, one per function (USB, power, MCU, servo
  outputs ...), with net labels between them. Repeated channels become one block. Name your own blocks and their
  order with `SCHEMATIC = {"groups": {...}, "columns": [...]}`; anything left out is grouped automatically.
  The Schematic tab zooms with the mouse wheel, pans by dragging, jumps to a block, and selects a part when you
  click it (parts selected on the board are outlined there too).
- **Move parts by reference.** `uv run tools/edit.py <board> move C2 12 8` (also nudge, rotate, flip, lock, align,
  distribute, unroute, info) edits the board and keeps `PLACEMENT` in the circuit file in step. The AI uses it
  instead of writing its own pcbnew scripts; local models get `board_query` and `edit_board` tools for it.
- **Thinking level and speed.** A 🧠 picker next to the AI picker sets how hard the model thinks (Claude Code: low
  to max; local reasoning models: off to high). The tokens-per-second rate shows under the chat box and in each
  "Done" line.
- **Chat history.** Every conversation is saved per board (next to Studio's settings, not in the project). The 🕘
  button in the Copilot header reopens an earlier chat, with its memory, or deletes it.
- **Rename and delete projects** from the ⋯ menu on each project card. Delete moves the files to the Recycle Bin.
- **Failed builds say why.** The top bar shows "Build failed", the Checks tab shows the error, and the Code tab
  marks the line (syntax errors, unknown footprints, bad settings). ERC warnings are listed in Checks, and
  `check.py --strict` (so also the fab export) refuses unconnected pins.
- **Fab files for JLCPCB.** Parts without an LCSC number are left out of the BOM and placement files and listed (you
  solder them). Rotations are 0-359, and `ROTATIONS = {"U3": 180}` corrects parts JLCPCB's preview shows turned.
  Text smaller than 0.8 mm is caught at build time. DRC positions are in mm from the board's corner.
- **Better part search.** An exact part number comes first, and values like "100nF 0402" or "5.1k 0402" find
  JLCPCB's basic parts.
- **Fixes:** part counts no longer include mounting holes; parts sort C1, C2, C10; Objects and Nets have their own
  filters; no more thin lines across copper pours or unrouted lines running off the board; the Layers panel folds
  away; notices no longer cover buttons; the Connections window says when a local server isn't running; the command
  palette ranks results and has rotate, flip, lock and BOM commands (R rotates and Shift+F flips selected parts);
  KiCad and the editor open by program path, not file association; "yesterday" instead of "1 days ago"; quieter
  build output.
- **Local AI fixes:** a custom endpoint on localhost or the LAN now counts as local, so "off" really turns thinking
  off; a server error in the middle of an answer is shown instead of an empty reply; a crash inside one AI tool (a web
  search result with "&" next to "•" did it) no longer ends the run; reading an image gives a clear message; the text
  search skips generated board data; chat answers show *italics*.
- **UI review round** (two reviewer agents, 94 findings): Undo (Ctrl+Z) now covers your own edits too (Route,
  rotate, flip, moves, Build with placement), not just the AI's; the right-click menu can rotate, flip, lock and
  unroute parts; a shortcut sheet (? in the view bar, F1); Ctrl+1..4 switch tabs; the board fits beside the layer
  list; one check status everywhere ("ERC 1 warning · DRC not run"); ERC messages select the parts they name;
  the Inspect card shows the footprint name and a Datasheet link instead of raw URLs; net pins grouped by part;
  calmer net highlight; Objects shows the package ("0402"); the AI is named by its model when the connection's
  name is a number; switching models says the new one doesn't see the chat; "Improve placement" goes to the
  composer instead of running at once; chat bullets wrap under their text; the History window confirms deletes and
  closes with Esc; the palette shows matches, keys and a footer; Templates lists the examples plus "Copy a
  project…"; project cards say which check ("DRC not run", "✖ DRC 26 errors") and drop the repeated name.
- **Motion:** a living circuit on the Home screen and behind the Copilot welcome, with pulses running along the
  traces; titles that shimmer; current flowing along the nets of the selected parts, corner brackets that lock onto
  a selection, and a scan line across the board while Build, Route, Check or Export runs; bursts of particles when a
  step or an AI run finishes (confetti for Export); chat messages that fade in, bouncing typing dots, toasts with an
  icon and a draining bar; buttons and cards that glow up on hover. Settings → Appearance → Animations turns it off.
- **New look:** real icons everywhere (Windows' own Segoe Fluent icon font, nothing to download) instead of text and
  symbol characters; a deeper slate palette with green, cyan and violet accents; gradient main buttons with a glow;
  coloured icon tiles on the Copilot and Home cards; a soft glow behind the board. The right panel is wider, and the
  cursor readout no longer wraps into a column of single characters.
- **Second UI round:** moving or nudging a part now removes only the tracks that run to it (moving a capacitor
  used to rip up all of GND); arrow keys nudge the selection, M measures, and a corner readout shows the cursor in
  board mm and the zoom; the design-rule check runs by itself after each Build or edit, so the ratsnest is always
  current; after an AI run a note says what changed, with "View changes" (a diff of the circuit file); chat answers
  have Copy, your last message Edit and Retry; the schematic is dark; the connection in use is listed first in
  Connections; one dialog style, text scale and icon set (no more colour emoji).
- **Stitching vias stay off silkscreen text**, and `edit.py` warns when a moved part's pads end up too close to
  other nets' tracks. PLACEMENT entries keep their side when edit.py rewrites them.
- **The context meter is right.** It counted only the chat history (about 0.2k of a 4k-token first request). It now
  counts the system prompt and tool definitions too, shows the server's real token count once it reports one, and
  compaction stays below the model's context window when the server says how big it is.
- **Chat compaction.** With local and cloud models, long conversations are trimmed and then summarized once they pass a
  token limit (24k by default; change it in Settings → AI, 0 turns it off). The Copilot footer shows how full the
  context is, with a **Compact** button (also in Ctrl+K). Claude Code compacts on its own.

- **aipcb is now MIT licensed** (`LICENSE`).
- **Closing Studio stops what it started:** the AI, a running simulation and background checks no longer keep
  running after the window is gone. Build, autoroute and part moves still finish, so the board file is never cut off
  halfway through saving.
- **If Studio crashes,** the details go to `%APPDATA%\aipcb-studio\crash.log` and the next start says so in the
  Copilot, with where the file is.
- **Studio remembers its window size** and whether it was maximized.
- The README covers the Lab, the current view, the "Windows protected your PC" prompt for the unsigned exe, crash
  reports and how to uninstall; the project page shows the simulator and the current view.

## 0.1.1 (2026-12-06)

- **Fixed: the Copilot kept "Writing…" after the answer was done** with OpenAI-compatible backends (local models
  especially), so you had to press Stop. A reply chunk ending in a character like →, µ or Ω crashed the reader. If an AI
  run ever ends without saying so, Studio now ends it too and says so in the chat.
- **Home screen in aipcb Studio.** Studio opens on a start screen where you create and open projects:
  - Describe a board and press **Create with AI**. The Copilot picks the parts, writes the circuit, places, routes and
    checks it.
  - **New project**: a blank board, a copy of another project, or a description for the AI.
  - **Projects**: every board as a card with a preview and its check state, plus search, Open in KiCad, Duplicate and
    Show in folder.
  - **Templates**: copy a project, or start from one of six board ideas.
  - **Settings**: the AI backend, the tool paths (shown with their versions, editable, saved to `aipcb.local.json`),
    the project folder, start on Home or on the last project, and a check for updates.
  - The logo in the top bar, the board menu and the command palette (Ctrl+K) all lead back to Home.
- **The Copilot can start new boards.** Ask for a separate board in the chat, or use **Start a new board**. The AI
  writes `circuits/<name>.py` and builds it, and Studio opens the new board by itself. OpenAI-compatible backends get
  an optional `board` argument on `run_pipeline` for this.
- Setup adds aipcb Studio to the Start menu, so you can search for "aipcb" and pin it. It asks whether you also want a
  desktop shortcut. Options: `-NoShortcut`, `-DesktopShortcut`, `-RemoveShortcuts`.
- aipcb Studio has an app icon (the exe, the window and the taskbar).

## 0.1.0 (2026-12-06)

The first release: design circuit boards in Python, with KiCad 10 doing the board work and an AI copilot in a desktop app.

### Install on Windows 10 or 11 (x64)

1. Download **aipcb-0.1.0-windows-x64.zip** below and unzip it.
2. Double-click **setup.cmd**. It looks for uv, KiCad 10, Freerouting CLI and Claude Code. For each one it can't find,
   it asks whether to install it, use a copy you already have (you type the path), or skip it. Then it installs the
   Python packages and builds and checks the example board.
3. Start **bin\aipcb-studio.exe**. It is already built, so you don't need Rust.

Already have the tools somewhere else? Pass their paths, for example
`setup.cmd -KicadPath "D:\KiCad\10.0" -FreeroutingPath "D:\Tools\freerouting-cli.exe"`.
Other options: `-Yes` (install whatever is missing without asking), `-SkipClaude`, `-NoStudio`, `-DryRun` (only show
what would happen). Setup saves the paths in `aipcb.local.json`. Run it again at any time to change them.

From a git clone, `.\setup.cmd` builds Studio from source if Rust is installed. Otherwise it offers to download
`aipcb-studio.exe` from this release.

### What's in it

- **Pipeline:** SKiDL circuits go to KiCad 10 boards. Scripts run ERC and DRC, autorouting with Freerouting,
  3D renders, and fab export (Gerbers, BOM and placement files for JLCPCB).
- **aipcb Studio:**
  - Copilot on the left, the live PCB or 3D board in the middle, parts, nets and checks on the right.
  - Ask the AI to explain or change the selected parts and watch each step it takes. Stop it at any time.
  - AI backends: Claude Code or any OpenAI-compatible endpoint. Local servers (Ollama, LM Studio, llama.cpp,
    vLLM and others) are found and set up automatically.
  - Live 3D view with orbit, X-ray, explode and part picking.
  - Command palette (Ctrl+K), the circuit code next to the board, and every pipeline step as a button.
- **Setup:** `setup.cmd` finds or installs the tools, and downloads are checked against their published SHA-256.

### Good to know

- Windows only for now.
- `aipcb-studio.exe` is not code-signed. Windows SmartScreen may warn the first time you start it
  (More info > Run anyway). `SHA256SUMS.txt` lists the checksums of the files.
- JLCPCB sometimes shows parts rotated wrongly in its placement preview, often SOT-223 parts and connectors. Check
  the preview on the order page.
