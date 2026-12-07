<#
.SYNOPSIS
    Builds the Windows release files of aipcb and, with -Publish, creates the GitHub release.

.DESCRIPTION
    The version comes from studio\Cargo.toml (tag v<version>). The files go to build\release\:
      aipcb-<version>-windows-x64.zip   the project at the current commit plus bin\aipcb-studio.exe.
                                        Unzip it and run setup.cmd: no Rust needed.
      aipcb-studio.exe                  the app on its own (setup.ps1 downloads it when it can't build).
      SHA256SUMS.txt
    The release notes are the "## <version>" section of CHANGELOG.md.

.PARAMETER Publish
    Create the GitHub release (gh CLI, signed in) and upload the files. The commit must be pushed.
.PARAMETER Draft
    With -Publish: create the release as a draft.

.EXAMPLE
    .\tools\release.ps1             # build the files only
.EXAMPLE
    .\tools\release.ps1 -Publish    # build them and publish release v<version>
#>
[CmdletBinding()]
param([switch]$Publish, [switch]$Draft)

$ErrorActionPreference = 'Stop'
$Root = Split-Path $PSScriptRoot
Set-Location $Root

function Invoke-Native([string]$Exe, [string[]]$Arguments) {
    $ErrorActionPreference = 'Continue'   # native programs write progress to stderr
    & $Exe @Arguments | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($Arguments -join ' ') failed (exit code $LASTEXITCODE)." }
}

$cargoToml = Get-Content -LiteralPath 'studio\Cargo.toml' -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'No version in studio\Cargo.toml.' }
$version = $Matches[1]
$tag = "v$version"
Write-Host "aipcb $version" -ForegroundColor Cyan

if (git status --porcelain --untracked-files=no) { throw 'Commit your changes first: the zip is made from the last commit.' }
$notesText = Get-Content -LiteralPath 'CHANGELOG.md' -Raw -Encoding UTF8
$m = [regex]::Match($notesText, "(?ms)^## $([regex]::Escape($version))\b[^\n]*\n(.*?)(?=^## |\z)")
if (-not $m.Success) { throw "CHANGELOG.md has no '## $version' section." }

Write-Host 'Building aipcb Studio...'
Push-Location studio
try { Invoke-Native 'cargo' @('build', '--release') } finally { Pop-Location }

$out = Join-Path $Root 'build\release'
Remove-Item -LiteralPath $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $out | Out-Null

$exe = 'studio/target/release/aipcb-studio.exe'
$zip = Join-Path $out "aipcb-$version-windows-x64.zip"
Copy-Item -LiteralPath $exe -Destination (Join-Path $out 'aipcb-studio.exe')
# The tracked files of HEAD under aipcb-<version>\, plus the exe as aipcb-<version>\bin\aipcb-studio.exe.
Invoke-Native 'git' @('archive', '--format=zip', "--prefix=aipcb-$version/bin/", "--add-file=$exe",
                      "--prefix=aipcb-$version/", '-o', $zip, 'HEAD')

$files = @($zip, (Join-Path $out 'aipcb-studio.exe'))
$sums = foreach ($f in $files) { '{0}  {1}' -f (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLower(), (Split-Path $f -Leaf) }
$sumsFile = Join-Path $out 'SHA256SUMS.txt'
[IO.File]::WriteAllText($sumsFile, (($sums -join "`n") + "`n"), (New-Object Text.UTF8Encoding $false))
$notesFile = Join-Path $out 'notes.md'
[IO.File]::WriteAllText($notesFile, $m.Groups[1].Value.Trim() + "`n", (New-Object Text.UTF8Encoding $false))

foreach ($f in $files + $sumsFile) { Write-Host ('  {0,-34} {1,8:N1} MB' -f (Split-Path $f -Leaf), ((Get-Item -LiteralPath $f).Length / 1MB)) }

if (-not $Publish) {
    Write-Host "Files are in $out. Run again with -Publish to create release $tag on GitHub."
    return
}

$head = (git rev-parse HEAD).Trim()
$branch = (git rev-parse --abbrev-ref HEAD).Trim()
$remoteHead = (git ls-remote origin "refs/heads/$branch") -split '\s+' | Select-Object -First 1
if ($remoteHead -ne $head) { throw "Push $branch first: GitHub's $branch is not at $head." }
$ErrorActionPreference = 'Continue'
gh release view $tag *> $null
$exists = $LASTEXITCODE -eq 0
$ErrorActionPreference = 'Stop'
if ($exists) { throw "Release $tag already exists. Raise the version in studio\Cargo.toml (and pyproject.toml) first." }

$ghArgs = @('release', 'create', $tag) + $files + @($sumsFile, '--target', $head, '--title', "aipcb $version", '--notes-file', $notesFile)
if ($Draft) { $ghArgs += '--draft' }
Invoke-Native 'gh' $ghArgs
Write-Host "Published: https://github.com/$((gh repo view --json nameWithOwner -q .nameWithOwner).Trim())/releases/tag/$tag" -ForegroundColor Green
