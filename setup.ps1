<#
.SYNOPSIS
    Sets up aipcb on Windows: finds or installs the tools it needs, then builds aipcb Studio.

.DESCRIPTION
    Looks for uv (Python), KiCad 10, Freerouting CLI, Claude Code and Rust. For each tool it cannot find,
    it asks whether to install it, use a copy you already have (you type the path), or skip it.
    The paths are saved in aipcb.local.json, which the pipeline scripts and aipcb Studio read.
    Run it again at any time: saved paths are reused and checked again.

    Downloads come from each project's official source. Files from GitHub releases are checked against
    the SHA-256 that GitHub publishes for them.

.PARAMETER KicadPath
    Your KiCad 10 install: its folder (for example C:\Program Files\KiCad\10.0) or its kicad-cli.exe.
.PARAMETER FreeroutingPath
    Your freerouting-cli.exe, or the folder that holds it.
.PARAMETER UvPath
    Your uv.exe, or the folder that holds it.
.PARAMETER ClaudePath
    Your Claude Code CLI (claude.exe or claude.cmd), or the folder that holds it.
.PARAMETER CargoPath
    Your cargo.exe, or the folder that holds it. Only used to build aipcb Studio from source.
.PARAMETER Prebuilt
    Download aipcb Studio from the latest GitHub release instead of building it.
.PARAMETER NoStudio
    Set up the pipeline only. aipcb Studio is neither built nor downloaded.
.PARAMETER SkipClaude
    Don't look for or install Claude Code (for example when you use an OpenAI-compatible endpoint).
.PARAMETER Yes
    Don't ask anything: install whatever is missing. Studio is built if Rust is found, otherwise downloaded.
.PARAMETER DryRun
    Only show what was found and what would be done. Nothing is downloaded, installed, built or written.
.PARAMETER NoShortcut
    Don't add aipcb Studio to the Start menu. (By default it is added, so you can search for it and pin it.)
.PARAMETER DesktopShortcut
    Also put an aipcb Studio shortcut on the desktop (otherwise setup asks).
.PARAMETER RemoveShortcuts
    Only remove the Start menu and desktop shortcuts that setup made, then stop.

.EXAMPLE
    .\setup.cmd
    Asks about each missing tool.
.EXAMPLE
    .\setup.cmd -KicadPath "D:\Apps\KiCad\10.0" -FreeroutingPath "D:\Tools\freerouting-cli.exe"
    Uses the copies you already have.
.EXAMPLE
    .\setup.cmd -Yes -Prebuilt
    Installs everything that is missing without asking and downloads the ready-made Studio.
#>
[CmdletBinding()]
param(
    [string]$KicadPath,
    [string]$FreeroutingPath,
    [string]$UvPath,
    [string]$ClaudePath,
    [string]$CargoPath,
    [switch]$Prebuilt,
    [switch]$NoStudio,
    [switch]$SkipClaude,
    [switch]$Yes,
    [switch]$DryRun,
    [switch]$NoShortcut,
    [switch]$DesktopShortcut,
    [switch]$RemoveShortcuts,
    [string]$Repo = 'Smartdude400/aipcb',
    [string]$FreeroutingVersion = '2.6.0'
)

$ErrorActionPreference = 'Stop'
trap {
    Write-Host ''
    Write-Host "Setup stopped: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}
$ProgressPreference = 'SilentlyContinue'   # the progress bar makes Invoke-WebRequest very slow in Windows PowerShell
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Root = $PSScriptRoot
$ConfigFile = Join-Path $Root 'aipcb.local.json'
$Temp = Join-Path $env:TEMP 'aipcb-setup'
$Arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x86_64' }

function Test-CanAsk {
    # Questions need a console. -Yes, a redirected input or -NonInteractive means nobody can answer.
    if ($Yes) { return $false }
    try { if ([Console]::IsInputRedirected) { return $false } } catch { return $false }
    if ([Environment]::GetCommandLineArgs() | Where-Object { $_ -match '^-noni' }) { return $false }
    return [Environment]::UserInteractive
}
$script:Interactive = Test-CanAsk

# ---------------------------------------------------------------------------------------------- output

function Write-Step([string]$Text) { Write-Host ''; Write-Host "== $Text" -ForegroundColor Cyan }
function Write-Ok([string]$Text) { Write-Host "  [ok] $Text" -ForegroundColor Green }
function Write-Warn([string]$Text) { Write-Host "  [!]  $Text" -ForegroundColor Yellow }
function Write-Note([string]$Text) { Write-Host "       $Text" }
function Write-Dry([string]$Text) { Write-Host "       [dry run] would $Text" -ForegroundColor Magenta }

# ---------------------------------------------------------------------------------------------- questions

function Read-Choice([string[]]$Options, [string]$Default) {
    # $Options are "K=Text". Returns the chosen key. With -Yes (or in a dry run without a console) the
    # default is taken. Without a console and without -Yes, setup stops rather than install unasked.
    if (-not $script:Interactive) {
        if ($Yes -or $DryRun) { return $Default }
        throw 'Setup needs an answer but cannot ask here (no console). Run it again with -Yes to install what is missing, pass the tool paths, or skip optional parts with -SkipClaude / -NoStudio. Options: Get-Help .\setup.ps1 -Detailed'
    }
    foreach ($o in $Options) {
        $k, $t = $o -split '=', 2
        $mark = if ($k -eq $Default) { '   (default, press Enter)' } else { '' }
        Write-Host "       [$k] $t$mark"
    }
    while ($true) {
        try { $a = Read-Host '       Choice' } catch { $script:Interactive = $false; return Read-Choice $Options $Default }
        $a = "$a".Trim().ToUpper()
        if ($a -eq '') { return $Default }
        foreach ($o in $Options) { if ($o.StartsWith("$a=")) { return $a } }
        Write-Host "       Type one of: $(($Options | ForEach-Object { $_.Substring(0, 1) }) -join ', ')"
    }
}

function Read-Answer([string]$Prompt) {
    if (-not $script:Interactive) { return '' }
    try { $a = Read-Host "       $Prompt" } catch { $script:Interactive = $false; return '' }
    return "$a".Trim().Trim('"', "'").Trim()
}

# ---------------------------------------------------------------------------------------------- running programs

function Invoke-Quiet([string]$Exe, [string[]]$Arguments, [int]$TimeoutSeconds = 30) {
    # Runs a program without showing anything and returns its output, or $null when it can't run, fails or
    # hangs. (Not "& exe 2>`$null": Windows PowerShell still prints a native program's error output then.)
    try {
        $psi = New-Object Diagnostics.ProcessStartInfo
        $psi.FileName = $Exe
        $psi.Arguments = ($Arguments | ForEach-Object { if ($_ -match '[\s"]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ } }) -join ' '
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $proc = [Diagnostics.Process]::Start($psi)
        $proc.StandardInput.Close()
        $err = $proc.StandardError.ReadToEndAsync()   # read both streams at once so neither can block
        $out = $proc.StandardOutput.ReadToEndAsync()
        if (-not $proc.WaitForExit($TimeoutSeconds * 1000)) { $proc.Kill(); return $null }
        if ($proc.ExitCode -ne 0) { return $null }
        [void]$err.Wait(1000)
        return $out.Result.Trim()
    } catch { return $null }
}

function Invoke-Native([string]$Exe, [string[]]$Arguments) {
    # Runs a program with its output on the console. Throws when it fails.
    $ErrorActionPreference = 'Continue'
    & $Exe @Arguments | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "$(Split-Path $Exe -Leaf) $($Arguments -join ' ') failed (exit code $LASTEXITCODE)." }
}

function Invoke-Installer([string]$Command) {
    # Runs an official "irm <url> | iex" installer in its own PowerShell, so it can't change this one.
    Invoke-Native "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', $Command)
}

# ---------------------------------------------------------------------------------------------- downloads

function Get-ReleaseAsset([string]$Repository, [string]$Tag, [string]$TagPattern, [string]$NamePattern) {
    # Finds a file in a GitHub release: the given tag, or the newest release whose tag matches $TagPattern.
    $api = "https://api.github.com/repos/$Repository/releases"
    $headers = @{ 'User-Agent' = 'aipcb-setup'; 'Accept' = 'application/vnd.github+json' }
    if ($Tag) {
        $releases = , (Invoke-RestMethod -Uri "$api/tags/$Tag" -Headers $headers)
    } else {
        $list = Invoke-RestMethod -Uri "$($api)?per_page=40" -Headers $headers
        $releases = $list | Where-Object { -not $_.draft -and -not $_.prerelease -and (-not $TagPattern -or $_.tag_name -match $TagPattern) }
    }
    foreach ($r in $releases) {
        $asset = $r.assets | Where-Object { $_.name -match $NamePattern } | Select-Object -First 1
        if ($asset) {
            $sha = $null
            if ("$($asset.digest)" -like 'sha256:*') { $sha = "$($asset.digest)".Substring(7) }
            return [pscustomobject]@{ Name = $asset.name; Url = $asset.browser_download_url; Size = [long]$asset.size; Sha256 = $sha; Tag = $r.tag_name }
        }
    }
    throw "No file matching '$NamePattern' in the releases of github.com/$Repository."
}

function Format-Size([long]$Bytes) {
    if ($Bytes -ge 1GB) { return '{0:N1} GB' -f ($Bytes / 1GB) }
    return '{0:N0} MB' -f [math]::Max(1, $Bytes / 1MB)
}

function Save-Download([string]$Url, [string]$Sha256, [string]$FileName) {
    # Downloads to %TEMP%\aipcb-setup and checks the SHA-256 when one is known. Returns the file's path.
    New-Item -ItemType Directory -Force -Path $Temp | Out-Null
    $dest = Join-Path $Temp $FileName
    if ((Test-Path -LiteralPath $dest) -and $Sha256 -and (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -eq $Sha256) {
        Write-Note "Using the copy downloaded earlier: $dest"
        return $dest
    }
    Remove-Item -LiteralPath $dest -Force -ErrorAction SilentlyContinue
    Write-Note "Downloading $Url"
    $curl = Join-Path $env:SystemRoot 'System32\curl.exe'
    if (Test-Path $curl) {
        Invoke-Native $curl @('-fL', '--retry', '3', '--progress-bar', '-o', $dest, $Url)
    } else {
        Invoke-WebRequest -Uri $Url -OutFile $dest -UseBasicParsing
    }
    if ($Sha256) {
        $hash = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash
        if ($hash -ne $Sha256) {
            Remove-Item -LiteralPath $dest -Force
            throw "The download of $FileName is damaged or not the published file (SHA-256 $hash, expected $Sha256). It was deleted."
        }
        Write-Note 'SHA-256 checked.'
    } else {
        Write-Warn "No checksum is published for $FileName, so it could not be verified."
    }
    return $dest
}

# ---------------------------------------------------------------------------------------------- finding tools

function Resolve-Exe([string]$Path, [string[]]$Names) {
    # A program file, or a folder that holds one of $Names. Returns the program's full path or $null.
    if (-not $Path) { return $null }
    $p = [Environment]::ExpandEnvironmentVariables($Path.Trim().Trim('"', "'"))
    if (Test-Path -LiteralPath $p -PathType Leaf) { return (Resolve-Path -LiteralPath $p).Path }
    if (Test-Path -LiteralPath $p -PathType Container) {
        foreach ($n in $Names) {
            $c = [IO.Path]::Combine($p, $n)
            if (Test-Path -LiteralPath $c -PathType Leaf) { return (Resolve-Path -LiteralPath $c).Path }
        }
    }
    return $null
}

function Find-OnPath([string]$Name) {
    $c = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($c) { return $c.Source }
    return $null
}

function Resolve-KicadHome([string]$Path) {
    # Accepts the KiCad folder, its bin folder, kicad-cli.exe / kicad.exe, or C:\...\KiCad (holding 10.0).
    if (-not $Path) { return $null }
    $p = [Environment]::ExpandEnvironmentVariables($Path.Trim().Trim('"', "'"))
    if (Test-Path -LiteralPath $p -PathType Leaf) { $p = Split-Path $p }
    # [IO.Path]::Combine, not Join-Path: Join-Path fails on a drive letter that doesn't exist.
    foreach ($c in @($p, (Split-Path $p), [IO.Path]::Combine($p, '10.0'))) {
        if ($c -and (Test-Path -LiteralPath ([IO.Path]::Combine($c, 'bin\kicad-cli.exe')))) { return (Resolve-Path -LiteralPath $c).Path }
    }
    return $null
}

function Get-KicadInstalls {
    # KiCad 10 installs registered with Windows (per user and for all users), then the default folders.
    $list = @()
    $keys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
    foreach ($k in $keys) {
        foreach ($e in @(Get-ItemProperty $k -ErrorAction SilentlyContinue)) {
            if ("$($e.DisplayName)" -like 'KiCad 10*' -and $e.InstallLocation) { $list += "$($e.InstallLocation)" }
        }
    }
    $list += Join-Path $env:LOCALAPPDATA 'Programs\KiCad\10.0'
    $list += Join-Path $env:ProgramFiles 'KiCad\10.0'
    return $list
}

function Find-Tool($Tool) {
    # Returns @{ Path; Version } for the first candidate that works, or $null.
    foreach ($c in @(& $Tool.Candidates)) {
        $r = & $Tool.Resolve $c
        if (-not $r) { continue }
        $v = & $Tool.Describe $r
        if ($v) { return @{ Path = $r; Version = $v } }
    }
    return $null
}

function Resolve-Tool($Tool) {
    # Finds a tool, or asks how to get it: install, point to an existing copy, or skip. Returns its path or $null.
    if ($Tool.Given) {
        $r = & $Tool.Resolve $Tool.Given
        $v = if ($r) { & $Tool.Describe $r }
        if (-not $v) { throw "$($Tool.Name): '$($Tool.Given)' is not usable. $($Tool.PointHelp)" }
        Write-Ok "$($Tool.Name) $v"
        Write-Note $r
        return $r
    }
    $hit = Find-Tool $Tool
    if ($hit) {
        Write-Ok "$($Tool.Name) $($hit.Version)"
        Write-Note $hit.Path
        return $hit.Path
    }
    Write-Warn "$($Tool.Name) was not found."
    Write-Note $Tool.Why
    $options = @("I=$($Tool.InstallText)", "P=Use a copy I already have (type its path)", "S=Skip $($Tool.SkipText)")
    for ($attempt = 0; $attempt -lt 5; $attempt++) {
        $choice = Read-Choice $options $Tool.Default
        if ($choice -eq 'S') { Write-Note "Skipped. $($Tool.SkipNote)"; return $null }
        if ($choice -eq 'P') {
            $ans = Read-Answer "Path to $($Tool.PointHint)"
            if (-not $ans) { continue }
            $r = & $Tool.Resolve $ans
            $v = if ($r) { & $Tool.Describe $r }
            if ($v) { Write-Ok "$($Tool.Name) $v"; Write-Note $r; return $r }
            Write-Warn "Nothing usable at '$ans'. $($Tool.PointHelp)"
            continue
        }
        # Install
        try {
            $installed = & $Tool.Install
        } catch {
            Write-Warn "Installing $($Tool.Name) failed: $($_.Exception.Message)"
            if (-not $script:Interactive) { return $null }
            continue
        }
        if ($DryRun) { return $null }
        $hit = $null
        if ($installed) {
            $r = & $Tool.Resolve "$installed"
            $v = if ($r) { & $Tool.Describe $r }
            if ($v) { $hit = @{ Path = $r; Version = $v } }
        }
        if (-not $hit) { $hit = Find-Tool $Tool }
        if ($hit) { Write-Ok "$($Tool.Name) $($hit.Version)"; Write-Note $hit.Path; return $hit.Path }
        Write-Warn "$($Tool.Name) still can't be found after installing it."
        if (-not $script:Interactive) { return $null }
    }
    return $null
}

# ---------------------------------------------------------------------------------------------- the tools

$Saved = @{}
if (Test-Path -LiteralPath $ConfigFile) {
    try {
        $json = Get-Content -LiteralPath $ConfigFile -Raw -Encoding UTF8 | ConvertFrom-Json
        foreach ($p in $json.PSObject.Properties) { $Saved[$p.Name] = [string]$p.Value }
    } catch {
        Write-Warn "aipcb.local.json can't be read ($($_.Exception.Message)). Starting from scratch."
    }
}

$UvTool = @{
    Name        = 'uv'
    Given       = $UvPath
    Default     = 'I'
    Why         = 'uv runs the pipeline scripts and installs their Python packages (and Python itself if needed).'
    InstallText = 'Install it (official installer from astral.sh)'
    SkipText    = '(the pipeline will not work)'
    SkipNote    = 'Install uv later and run setup again.'
    PointHint   = 'uv.exe (or its folder)'
    PointHelp   = 'Give the path to uv.exe or the folder that holds it.'
    Candidates  = { $Saved['UV']; Find-OnPath 'uv'; "$env:USERPROFILE\.local\bin\uv.exe"; "$env:USERPROFILE\.cargo\bin\uv.exe" }
    Resolve     = { param($p) Resolve-Exe $p @('uv.exe') }
    Describe    = { param($p) $v = Invoke-Quiet $p @('--version'); if ($v -match '^uv \d') { $v.Substring(3) } }
    Install     = {
        if ($DryRun) { Write-Dry 'run the official uv installer: irm https://astral.sh/uv/install.ps1 | iex'; return }
        Invoke-Installer 'irm https://astral.sh/uv/install.ps1 | iex'
        "$env:USERPROFILE\.local\bin\uv.exe"
    }
}

$KicadTool = @{
    Name        = 'KiCad 10'
    Given       = $KicadPath
    Default     = 'I'
    Why         = 'KiCad 10 holds the boards. Its kicad-cli and Python run the checks, routing, renders and fab export.'
    InstallText = 'Download and run the KiCad 10 installer (from github.com/KiCad, about 1 GB)'
    SkipText    = '(build, check, route, render and fab export will not work)'
    SkipNote    = 'Install KiCad 10 later and run setup again, or pass -KicadPath.'
    PointHint   = 'your KiCad 10 folder (e.g. C:\Program Files\KiCad\10.0) or its kicad-cli.exe'
    PointHelp   = 'Give the KiCad 10 folder (the one with bin\kicad-cli.exe). KiCad 9 and older are not supported.'
    Candidates  = { $Saved['KICAD_HOME']; $env:KICAD_HOME; Get-KicadInstalls }
    Resolve     = { param($p) Resolve-KicadHome $p }
    Describe    = { param($p) $v = Invoke-Quiet (Join-Path $p 'bin\kicad-cli.exe') @('version'); if ($v -match '^10\.') { $v } }
    Install     = {
        $a = Get-ReleaseAsset -Repository 'KiCad/kicad-source-mirror' -TagPattern '^10\.' -NamePattern "^kicad-10\.[\d.]+-$Arch\.exe$"
        if ($DryRun) { Write-Dry "download $($a.Name) ($(Format-Size $a.Size)) from github.com/KiCad and run it"; return }
        Write-Note "KiCad $($a.Tag) for Windows ($Arch), $(Format-Size $a.Size)."
        $exe = Save-Download $a.Url $a.Sha256 $a.Name
        Write-Note 'The KiCad installer opens now. "Install just for me" needs no admin rights; either choice works.'
        Start-Process -FilePath $exe -Wait
        if (-not (Find-Tool $KicadTool) -and $script:Interactive) {
            # An all-users install restarts itself with admin rights, so the first process can end early.
            Read-Answer 'Press Enter once the KiCad installer has finished' | Out-Null
        }
        if (Find-Tool $KicadTool) { Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue }
    }
}

$FreeroutingTool = @{
    Name        = 'Freerouting CLI'
    Given       = $FreeroutingPath
    Default     = 'I'
    Why         = 'The autorouter behind tools/autoroute.py (a native program, no Java needed).'
    InstallText = "Download Freerouting CLI $FreeroutingVersion (from github.com/freerouting, about 20 MB)"
    SkipText    = '(autorouting will not work)'
    SkipNote    = 'Install it later and run setup again, or pass -FreeroutingPath.'
    PointHint   = 'freerouting-cli.exe (or its folder)'
    PointHelp   = 'Give the path to freerouting-cli.exe (the native command-line build, not the .jar).'
    Candidates  = { $Saved['FREEROUTING_CLI']; $env:FREEROUTING_CLI; "$env:LOCALAPPDATA\Programs\freerouting\cli\freerouting-cli.exe"; Find-OnPath 'freerouting-cli' }
    Resolve     = { param($p) Resolve-Exe $p @('freerouting-cli.exe') }
    Describe    = { param($p) $v = Invoke-Quiet $p @('--help'); if ($v -match 'Freerouting CLI v([\d.]+)') { $Matches[1] } }
    Install     = {
        $a = Get-ReleaseAsset -Repository 'freerouting/freerouting' -Tag "v$FreeroutingVersion" -NamePattern '^freerouting-cli-.*-windows-x64\.zip$'
        $dest = Join-Path $env:LOCALAPPDATA 'Programs\freerouting\cli'
        if ($DryRun) { Write-Dry "download $($a.Name) ($(Format-Size $a.Size)) from github.com/freerouting and unpack it to $dest"; return }
        $zip = Save-Download $a.Url $a.Sha256 $a.Name
        $unpacked = Join-Path $Temp 'freerouting-cli'
        Remove-Item -LiteralPath $unpacked -Recurse -Force -ErrorAction SilentlyContinue
        Expand-Archive -LiteralPath $zip -DestinationPath $unpacked -Force
        $exe = Get-ChildItem -LiteralPath $unpacked -Recurse -Filter 'freerouting-cli.exe' | Select-Object -First 1
        if (-not $exe) { throw 'freerouting-cli.exe is not in the downloaded zip.' }
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        Copy-Item -Path (Join-Path $exe.DirectoryName '*') -Destination $dest -Recurse -Force
        Remove-Item -LiteralPath $unpacked, $zip -Recurse -Force -ErrorAction SilentlyContinue
        Join-Path $dest 'freerouting-cli.exe'
    }
}

$ClaudeTool = @{
    Name        = 'Claude Code'
    Given       = $ClaudePath
    Default     = 'I'
    Why         = 'The default AI in aipcb Studio (needs a Claude account). Not needed if you use an OpenAI-compatible endpoint such as Ollama, LM Studio or OpenRouter.'
    InstallText = 'Install it (official installer from claude.ai)'
    SkipText    = '(use an OpenAI-compatible endpoint in Studio instead)'
    SkipNote    = 'Studio can still use any OpenAI-compatible endpoint (Copilot > Connections).'
    PointHint   = 'claude.exe or claude.cmd (or its folder)'
    PointHelp   = 'Give the path to claude.exe / claude.cmd or the folder that holds it.'
    Candidates  = { $Saved['CLAUDE_BIN']; $env:CLAUDE_BIN; Find-OnPath 'claude'; "$env:USERPROFILE\.local\bin\claude.exe"; "$env:APPDATA\npm\claude.cmd" }
    Resolve     = { param($p) Resolve-Exe $p @('claude.exe', 'claude.cmd') }
    Describe    = { param($p) $v = Invoke-Quiet $p @('--version'); if ($v) { ($v -split "`r?`n")[0] } }
    Install     = {
        if ($DryRun) { Write-Dry 'run the official Claude Code installer: irm https://claude.ai/install.ps1 | iex'; return }
        Invoke-Installer 'irm https://claude.ai/install.ps1 | iex'
        "$env:USERPROFILE\.local\bin\claude.exe"
    }
}

$CargoTool = @{
    Name        = 'Rust (cargo)'
    Given       = $CargoPath
    Candidates  = { $Saved['AIPCB_CARGO']; Find-OnPath 'cargo'; "$env:USERPROFILE\.cargo\bin\cargo.exe" }
    Resolve     = { param($p) Resolve-Exe $p @('cargo.exe') }
    Describe    = { param($p) $v = Invoke-Quiet $p @('--version'); if ($v -match '^cargo (\S+)') { $Matches[1] } }
    PointHelp   = 'Give the path to cargo.exe or the folder that holds it.'
}

# ---------------------------------------------------------------------------------------------- Studio

function Install-Rust {
    $url = "https://static.rust-lang.org/rustup/dist/$Arch-pc-windows-msvc/rustup-init.exe"
    if ($Arch -eq 'arm64') { $url = 'https://static.rust-lang.org/rustup/dist/aarch64-pc-windows-msvc/rustup-init.exe' }
    if ($DryRun) { Write-Dry "download rustup-init.exe from static.rust-lang.org and run it"; return $null }
    $sha = ((New-Object Net.WebClient).DownloadString("$url.sha256").Trim() -split '\s+')[0]
    $exe = Save-Download $url $sha 'rustup-init.exe'
    Write-Note 'rustup installs Rust. If it offers to install the Visual Studio C++ build tools, accept: Rust needs them on Windows.'
    # Started directly in this console (not through a pipe) so its questions show up.
    $proc = Start-Process -FilePath $exe -NoNewWindow -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "rustup-init ended with exit code $($proc.ExitCode)." }
    Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue
    return Resolve-Exe "$env:USERPROFILE\.cargo\bin" @('cargo.exe')
}

function Build-Studio([string]$Cargo) {
    if ($DryRun) { Write-Dry "build aipcb Studio: cargo build --release (in studio\)"; return $null }
    Write-Note 'Building aipcb Studio (the first build takes a few minutes)...'
    $oldPath = $env:PATH
    $env:PATH = (Split-Path $Cargo) + ';' + $env:PATH   # rustc lives next to cargo
    Push-Location (Join-Path $Root 'studio')
    try { Invoke-Native $Cargo @('build', '--release') }
    finally { Pop-Location; $env:PATH = $oldPath }
    return Join-Path $Root 'studio\target\release\aipcb-studio.exe'
}

function Get-PrebuiltStudio {
    # Returns the downloaded exe, or $null (with a warning) when there is no release to download.
    try { return Save-PrebuiltStudio } catch { Write-Warn "Downloading aipcb Studio failed: $($_.Exception.Message)"; return $null }
}

function Save-PrebuiltStudio {
    $a = Get-ReleaseAsset -Repository $Repo -NamePattern '^aipcb-studio\.exe$'
    $dest = Join-Path $Root 'bin\aipcb-studio.exe'
    if ($DryRun) { Write-Dry "download aipcb Studio $($a.Tag) ($(Format-Size $a.Size)) from github.com/$Repo to bin\"; return $null }
    $file = Save-Download $a.Url $a.Sha256 $a.Name
    New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
    Move-Item -LiteralPath $file -Destination $dest -Force
    Write-Note "aipcb Studio $($a.Tag) downloaded."
    return $dest
}

function Resolve-Studio {
    # Returns the path of a ready aipcb Studio, or $null.
    $bundled = Join-Path $Root 'bin\aipcb-studio.exe'
    if ($Prebuilt) { return Get-PrebuiltStudio }

    $cargo = $null
    if ($CargoPath) {
        $cargo = Resolve-Tool $CargoTool
    } else {
        $hit = Find-Tool $CargoTool
        if ($hit) { Write-Ok "Rust $($hit.Version)"; Write-Note $hit.Path; $cargo = $hit.Path }
    }
    if (-not $cargo -and (Test-Path -LiteralPath $bundled)) {
        Write-Ok 'aipcb Studio (ready-made, from the release zip)'
        return $bundled
    }
    if (-not $cargo) {
        Write-Warn 'Rust was not found. It is only needed to build aipcb Studio from source.'
        $options = @('D=Download the ready-made aipcb Studio from the latest release',
                     'I=Install Rust (rustup) and build Studio from source',
                     'P=Use my Rust install (type the path to cargo.exe)',
                     'S=Skip aipcb Studio')
        for ($attempt = 0; $attempt -lt 5 -and -not $cargo; $attempt++) {
            $choice = Read-Choice $options 'D'
            if ($choice -eq 'S') { Write-Note 'Skipped. The pipeline works without Studio.'; return $null }
            if ($choice -eq 'D') { return Get-PrebuiltStudio }
            if ($choice -eq 'I') {
                try { $cargo = Install-Rust } catch { Write-Warn "Installing Rust failed: $($_.Exception.Message)" }
                if ($DryRun) { break }
            }
            if ($choice -eq 'P') {
                $r = Resolve-Exe (Read-Answer 'Path to cargo.exe (or its folder)') @('cargo.exe')
                if ($r -and (& $CargoTool.Describe $r)) { $cargo = $r } else { Write-Warn $CargoTool.PointHelp }
            }
            if (-not $cargo -and -not $script:Interactive) { return $null }
        }
        if (-not $cargo) { return $null }
    }
    $script:CargoFound = $cargo
    try {
        return Build-Studio $cargo
    } catch {
        Write-Warn "The build failed: $($_.Exception.Message)"
        if (Test-Path -LiteralPath $bundled) { Write-Note 'Using the ready-made Studio in bin\ instead.'; return $bundled }
        $choice = Read-Choice @('D=Download the ready-made aipcb Studio instead', 'S=Skip aipcb Studio') 'D'
        if ($choice -eq 'D') { return Get-PrebuiltStudio }
        return $null
    }
}

# ---------------------------------------------------------------------------------------------- shortcuts

$ShortcutName = 'aipcb Studio.lnk'
$StartMenuLink = Join-Path ([Environment]::GetFolderPath('Programs')) $ShortcutName   # this user's Start menu
$DesktopLink = Join-Path ([Environment]::GetFolderPath('Desktop')) $ShortcutName

function Set-Shortcut([string]$Link, [string]$Target) {
    $shell = New-Object -ComObject WScript.Shell
    $lnk = $shell.CreateShortcut($Link)
    $lnk.TargetPath = $Target
    $lnk.WorkingDirectory = $Root
    $lnk.IconLocation = "$Target,0"
    $lnk.Description = 'aipcb Studio: circuit boards as code, with an AI copilot'
    $lnk.Save()
}

function Add-Shortcuts([string]$Studio) {
    Write-Step 'Windows shortcuts'
    if ($NoShortcut) { Write-Note 'Skipped (-NoShortcut).'; return }
    if ($DryRun) { Write-Dry "add $StartMenuLink"; if ($DesktopShortcut) { Write-Dry "add $DesktopLink" }; return }
    Set-Shortcut $StartMenuLink $Studio
    Write-Ok 'Start menu: aipcb Studio (search for "aipcb" to open it, right-click it to pin it)'
    $desktop = $DesktopShortcut -or (Test-Path -LiteralPath $DesktopLink)   # keep an existing one up to date
    if (-not $desktop -and $script:Interactive) {
        $desktop = (Read-Answer 'Also put a shortcut on the desktop? [y/N]') -match '^[Yy]'
    }
    if ($desktop) { Set-Shortcut $DesktopLink $Studio; Write-Ok 'Desktop: aipcb Studio' }
    Write-Note 'To remove them: .\setup.cmd -RemoveShortcuts'
}

if ($RemoveShortcuts) {
    foreach ($l in $StartMenuLink, $DesktopLink) {
        if (Test-Path -LiteralPath $l) {
            if ($DryRun) { Write-Dry "remove $l" } else { Remove-Item -LiteralPath $l -Force; Write-Host "Removed $l" }
        }
    }
    return
}

# ---------------------------------------------------------------------------------------------- main

Write-Host ''
Write-Host 'aipcb setup' -ForegroundColor White
Write-Host "Project folder: $Root"
if ($DryRun) { Write-Host 'Dry run: nothing is downloaded, installed, built or written.' -ForegroundColor Magenta }

Write-Step 'Python pipeline (uv)'
$uv = Resolve-Tool $UvTool

Write-Step 'KiCad 10'
$kicad = Resolve-Tool $KicadTool

Write-Step 'Autorouter (Freerouting CLI)'
$freerouting = Resolve-Tool $FreeroutingTool

Write-Step 'AI (Claude Code)'
$claude = $null
if ($SkipClaude) { Write-Note 'Skipped (-SkipClaude).' } else { $claude = Resolve-Tool $ClaudeTool }

# Save the paths before anything runs: the pipeline scripts read them from aipcb.local.json.
Write-Step 'Saving tool paths'
$config = [ordered]@{ '_about' = 'Tool paths for this computer, written by setup.ps1. An environment variable with the same name overrides a value.' }
if ($kicad) { $config['KICAD_HOME'] = $kicad }
if ($freerouting) { $config['FREEROUTING_CLI'] = $freerouting }
if ($uv) { $config['UV'] = $uv }
if ($claude) { $config['CLAUDE_BIN'] = $claude } elseif ($SkipClaude -and $Saved['CLAUDE_BIN']) { $config['CLAUDE_BIN'] = $Saved['CLAUDE_BIN'] }
if ($Saved['AIPCB_CARGO']) { $config['AIPCB_CARGO'] = $Saved['AIPCB_CARGO'] }
function Save-Config {
    $text = ($config | ConvertTo-Json) + "`n"
    [IO.File]::WriteAllText($ConfigFile, $text, (New-Object Text.UTF8Encoding $false))
}
if ($DryRun) { Write-Dry "write $ConfigFile" } else { Save-Config; Write-Ok $ConfigFile }

$tested = $false
if ($uv) {
    Write-Step 'Python packages'
    if ($DryRun) { Write-Dry 'run: uv sync' } else {
        Push-Location $Root
        try { Invoke-Native $uv @('sync'); Write-Ok 'Python packages installed (.venv)' }
        catch { Write-Warn $_.Exception.Message; $uv = $null }
        finally { Pop-Location }
    }
}
if ($uv -and $kicad) {
    Write-Step 'Test: build and check the example board'
    if ($DryRun) { Write-Dry 'run: uv run tools/build.py example_ldo, then uv run tools/check.py example_ldo' } else {
        $env:PYTHONIOENCODING = 'utf-8'
        Push-Location $Root
        try {
            Invoke-Native $uv @('run', 'tools/build.py', 'example_ldo')
            Invoke-Native $uv @('run', 'tools/check.py', 'example_ldo')
            $tested = $true
            Write-Ok 'The pipeline works.'
        } catch {
            Write-Warn "The test failed: $($_.Exception.Message)"
        } finally { Pop-Location }
    }
}

$studio = $null
if ($NoStudio) {
    Write-Step 'aipcb Studio'
    Write-Note 'Skipped (-NoStudio).'
} else {
    Write-Step 'aipcb Studio'
    $script:CargoFound = $null
    $studio = Resolve-Studio
    if ($script:CargoFound -and -not $DryRun) { $config['AIPCB_CARGO'] = $script:CargoFound; Save-Config }
    if ($studio -and -not $DryRun) { Write-Ok "aipcb Studio: $studio" }
}
if ($studio) { Add-Shortcuts $studio }

# ---------------------------------------------------------------------------------------------- summary

Write-Step 'Summary'
$rows = @(
    @('uv', $uv), @('KiCad 10', $kicad), @('Freerouting CLI', $freerouting),
    @('Claude Code', $(if ($SkipClaude) { $config['CLAUDE_BIN'] } else { $claude }), $SkipClaude), @('aipcb Studio', $studio, $NoStudio)
)
foreach ($row in $rows) {
    if ($row[1]) { Write-Host ('  [ok] {0,-16} {1}' -f $row[0], $row[1]) -ForegroundColor Green; continue }
    $why = if ($row.Count -gt 2 -and $row[2]) { 'skipped' } elseif ($DryRun) { '(dry run)' } else { 'not set up' }
    Write-Host ('  [--] {0,-16} {1}' -f $row[0], $why) -ForegroundColor Yellow
}
if ($tested) { Write-Host '  [ok] Test build and DRC of example_ldo passed' -ForegroundColor Green }

if (-not $DryRun) {
    Write-Host ''
    Write-Host 'Next:' -ForegroundColor White
    if ($studio) {
        $how = if ($NoShortcut) { "& `"$studio`"" } else { 'search for "aipcb" in the Start menu' }
        Write-Host "  Start aipcb Studio:   $how"
    }
    if ($claude) { Write-Host '  Sign in to Claude:    run  claude  once in a new terminal' }
    if ($uv) {
        $uvCmd = if (Find-OnPath 'uv') { 'uv' } else { "& `"$uv`"" }
        Write-Host "  Pipeline:             $uvCmd run tools/build.py example_ldo   (see README.md)"
    }
    Write-Host '  Change a tool path:   run setup again, e.g.  .\setup.cmd -KicadPath "D:\KiCad\10.0"'
    if ($studio -and $script:Interactive) {
        $go = Read-Answer 'Start aipcb Studio now? [Y/n]'
        if ($go -eq '' -or $go -match '^[Yy]') { Start-Process -FilePath $studio -WorkingDirectory $Root }
    }
}
