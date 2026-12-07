# Changelog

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
