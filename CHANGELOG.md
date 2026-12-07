# Changelog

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
