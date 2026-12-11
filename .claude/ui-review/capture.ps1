<#
Screenshots of every aipcb Studio screen, taken hidden (nothing appears on screen), for UI reviews.

  powershell -ExecutionPolicy Bypass -File .claude\ui-review\capture.ps1 [-From <board>] [-Out <dir>]
      [-Sizes 1280x760,1600x960] [-Only pcb,chat] [-Keep] [-Cleanup]

It copies board -From (default rp2040_servo if it exists, else example_ldo) to a throwaway project (-Name, default zz_review) so the user's boards are never touched,
writes a config without API keys and two sample chats, then runs Studio once per screen and size with the
AIPCB_* test hooks. Output: <Out>\<size>\<screen>.png plus <Out>\shots.md. The copy is removed at the end
unless -Keep (use -Keep while fixing, then -Cleanup). Build Studio first (cargo build --release in studio\).
#>
param(
    [string]$From = "",
    [string]$Name = "zz_review",
    [string]$Out = (Join-Path $env:TEMP "aipcb-ui-review"),
    [string[]]$Sizes = @("1280x760", "1600x960"),
    [string[]]$Only = @(),
    [string]$Select = "U1",
    [string]$Net = "GND",
    [switch]$Keep,
    [switch]$Cleanup
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $root
$exe = Join-Path $root "studio\target\release\aipcb-studio.exe"

function Remove-Copy {
    Remove-Item (Join-Path $root "circuits\$Name.py") -ErrorAction SilentlyContinue
    foreach ($d in @("boards\$Name", "build\$Name", "firmware\$Name")) {
        $p = Join-Path $root $d
        if (Test-Path $p) { Remove-Item $p -Recurse -Force }
    }
}
if (-not $Name.StartsWith("zz_")) { throw "-Name must start with zz_ (it is deleted afterwards)" }
if ($Cleanup) { Remove-Copy; "Removed the $Name copy."; return }
if (-not (Test-Path $exe)) { throw "Build Studio first: cargo build --release in studio\" }
if (-not $From) { $From = if (Test-Path "circuits\rp2040_servo.py") { "rp2040_servo" } else { "example_ldo" } }
if (-not (Test-Path "circuits\$From.py")) { throw "No circuits\$From.py" }

# 1) throwaway copy of the board (circuit, KiCad files, build output)
if (-not (Test-Path "circuits\$Name.py")) {
    Copy-Item "circuits\$From.py" "circuits\$Name.py"
    New-Item -ItemType Directory -Force "boards\$Name" | Out-Null
    foreach ($ext in @("kicad_pcb", "kicad_pro", "kicad_prl")) {
        if (Test-Path "boards\$From\$From.$ext") { Copy-Item "boards\$From\$From.$ext" "boards\$Name\$Name.$ext" }
    }
    if (Test-Path "boards\$From\fp-lib-table") { Copy-Item "boards\$From\fp-lib-table" "boards\$Name\" }
    if (Test-Path "build\$From") {
        New-Item -ItemType Directory -Force "build\$Name" | Out-Null
        foreach ($d in @("render", "3d")) {
            if (Test-Path "build\$From\$d") { Copy-Item "build\$From\$d" "build\$Name\$d" -Recurse }
        }
    }
}
if (-not (Test-Path "build\$Name\netlist.json")) {
    # through cmd: PowerShell 5.1 turns a native program's stderr into errors
    $env:PYTHONIOENCODING = "utf-8"
    cmd /c "uv run tools/build.py $Name 2>&1" | Select-String -Pattern "^(BUILD|SCHEMATIC|ERROR)" | ForEach-Object { $_.Line }
    cmd /c "uv run tools/check.py $Name 2>&1" | Select-Object -First 1
}

# 2) a config without API keys, opening the copy, plus two saved chats for the History window
$cfgDir = Join-Path $Out "config"
New-Item -ItemType Directory -Force $cfgDir | Out-Null
$userCfg = Join-Path $env:APPDATA "aipcb-studio\config.json"
$cfg = if (Test-Path $userCfg) { Get-Content $userCfg -Raw | ConvertFrom-Json } else { New-Object psobject }
if ($cfg.PSObject.Properties["endpoints"]) { foreach ($e in $cfg.endpoints) { if ($e.PSObject.Properties["api_key"]) { $e.api_key = "" } } }
$cfg | Add-Member -Force -NotePropertyName recent -NotePropertyValue @($Name)
[IO.File]::WriteAllText((Join-Path $cfgDir "config.json"), ($cfg | ConvertTo-Json -Depth 20))
$chatDir = Join-Path $cfgDir "chats\$Name"
New-Item -ItemType Directory -Force $chatDir | Out-Null
$now = [int][double]::Parse((Get-Date -UFormat %s))
$chats = @(
    @{ id = "1"; t = $now - 7200; title = "Why is the LED so dim at 5 V?"; a = "R3 is 1 k and the output high drops about 1.7 V, so D1 gets under 2 mA. Use 330 R." },
    @{ id = "2"; t = $now - 90000; title = "Move the decoupling caps closer to U1"; a = "Moved C2 and C3 next to pins 8 and 5, re-routed: DRC 0 errors." }
)
foreach ($c in $chats) {
    $j = @{ id = $c.id; board = $Name; title = $c.title; updated = $c.t; backend = "claude-code"; history = @()
        items = @(@{ kind = "user"; text = $c.title; refs = @() }, @{ kind = "assistant"; text = $c.a }) } | ConvertTo-Json -Depth 6
    [IO.File]::WriteAllText((Join-Path $chatDir "$($c.id).json"), $j)
}

# 3) one Studio run per screen and size
$shots = [ordered]@{
    "home"        = @{ AIPCB_HOME = "home" }
    "projects"    = @{ AIPCB_HOME = "projects" }
    "templates"   = @{ AIPCB_HOME = "templates" }
    "settings"    = @{ AIPCB_HOME = "settings" }
    "new_project" = @{ AIPCB_HOME = "new" }
    "pcb"         = @{ AIPCB_HOME = "off" }
    "pcb_select"  = @{ AIPCB_HOME = "off"; AIPCB_SELECT = $Select }
    "pcb_net"     = @{ AIPCB_HOME = "off"; AIPCB_NET = $Net }
    "pcb_current" = @{ AIPCB_HOME = "off"; AIPCB_CURRENT = "1"; AIPCB_RIGHT = "checks" }
    "lab_sim"     = @{ AIPCB_HOME = "off"; AIPCB_SIM = "1" }
    "lab_part"    = @{ AIPCB_HOME = "off"; AIPCB_LAB = "ssd1306_i2c" }
    "lab_board"   = @{ AIPCB_HOME = "off"; AIPCB_LAB = "_board" }
    "chat"        = @{ AIPCB_HOME = "off"; AIPCB_DEMO_CHAT = "1" }
    "nets"        = @{ AIPCB_HOME = "off"; AIPCB_RIGHT = "nets" }
    "checks"      = @{ AIPCB_HOME = "off"; AIPCB_RIGHT = "checks" }
    "schematic"   = @{ AIPCB_HOME = "off"; AIPCB_TAB = "schematic" }
    "code"        = @{ AIPCB_HOME = "off"; AIPCB_TAB = "code" }
    "3d"          = @{ AIPCB_HOME = "off"; AIPCB_TAB = "3d" }
    "palette"     = @{ AIPCB_HOME = "off"; AIPCB_PALETTE = "rout" }
    "history"     = @{ AIPCB_HOME = "off"; AIPCB_HISTORY = "1" }
    "connections" = @{ AIPCB_HOME = "off"; AIPCB_CONNECT = "1" }
}
$hooks = @("AIPCB_HOME", "AIPCB_SELECT", "AIPCB_NET", "AIPCB_CURRENT", "AIPCB_LAB", "AIPCB_SIM", "AIPCB_TAB", "AIPCB_RIGHT", "AIPCB_PALETTE", "AIPCB_DEMO_CHAT",
    "AIPCB_HISTORY", "AIPCB_CONNECT", "AIPCB_ASK", "AIPCB_RUN", "AIPCB_UNDO", "AIPCB_EXPLODE", "AIPCB_STOP_AFTER", "AIPCB_CREATE", "AIPCB_ENDPOINT")
$md = @("# Studio screenshots", "", "Board: $Name (copy of $From). Window sizes: $($Sizes -join ', ').", "")
foreach ($size in $Sizes) {
    $dir = Join-Path $Out $size
    New-Item -ItemType Directory -Force $dir | Out-Null
    foreach ($name in $shots.Keys) {
        if ($Only.Count -and -not ($Only -contains $name)) { continue }
        foreach ($k in $hooks) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
        $env:AIPCB_CONFIG = Join-Path $cfgDir "config.json"
        $env:AIPCB_HIDDEN = "1"; $env:AIPCB_QUIET = "1"; $env:AIPCB_SIZE = $size
        $env:AIPCB_SCREENSHOT = Join-Path $dir "$name.png"
        foreach ($kv in $shots[$name].GetEnumerator()) { Set-Item "Env:$($kv.Key)" $kv.Value }
        $p = Start-Process -FilePath $exe -PassThru
        if (-not $p.WaitForExit(90000)) { Stop-Process -Id $p.Id -Force; "TIMEOUT $size $name" }
        $md += "- $size/$name.png"
    }
}
foreach ($k in $hooks + @("AIPCB_CONFIG", "AIPCB_HIDDEN", "AIPCB_QUIET", "AIPCB_SIZE", "AIPCB_SCREENSHOT")) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
[IO.File]::WriteAllText((Join-Path $Out "shots.md"), ($md -join "`n"))
if (-not $Keep) { Remove-Copy }
"Screenshots in $Out ($((Get-ChildItem $Out -Recurse -Filter *.png).Count) files)"
