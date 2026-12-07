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

The project page is in [`docs/`](docs/index.html) (GitHub Pages: serve from the `docs` folder of `main`).

## aipcb Studio (desktop app)
`studio\target\release\aipcb-studio.exe`: a Rust app to view boards and work with Claude on them.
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
  reply. **■ Stop** replaces Send while it runs, and there is a second Stop on the canvas badge.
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
- **Ctrl+K:** command palette. Run pipeline steps, jump to a part or net, switch AI backend, or type a question.
- **Right-click** a part on the PCB or in 3D: explain, change, review, zoom, show in the other view.
- **Right panel:** Objects (parts, filterable), Nets (click to highlight) and Checks (ERC/DRC results; click an
  issue to jump to it, "Ask … to fix" sends them to the AI). Inspect shows the selected parts with pad-to-net
  mapping, and its Explain, Change…, Review and Zoom buttons act on the whole board when nothing is selected.
  Project shows the circuit description, a 3D picture and the LCSC coverage.
- **For the Claude Code backend you need the CLI, signed in:** run `irm https://claude.ai/install.ps1 | iex` in PowerShell, then
  `claude` once to log in. To use a specific copy, set `CLAUDE_BIN`.
- **Build the app:** `cargo build --release` in `studio\`.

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
```
