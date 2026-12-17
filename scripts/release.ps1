<#
.SYNOPSIS
  Publishes a new DMonitor version in one go.

.DESCRIPTION
  1. Sets the version in Cargo.toml
  2. Builds once locally as a check (this also updates Cargo.lock)
  3. Commits "Release vX.Y.Z", tags it (the release notes go into the tag message)
     and pushes both to GitHub
  4. GitHub Actions (.github/workflows/release.yml) then builds the Windows exe on a
     GitHub-hosted runner, builds the Linux and macOS packages and creates the GitHub
     release with all of them. Releases are not code-signed (the signing step stays off
     until a signing service is set up).

  Releases are built in CI, not on this PC, so only reviewed source from the repository
  ends up in a release.

  Every DMonitor with "Check for updates automatically" on (the default) then offers
  the new version at its next start, or within a day if it keeps running.

.EXAMPLE
  .\scripts\release.ps1 0.2.0 -Notes "- New: ...`n- Fixed: ..."

.EXAMPLE
  .\scripts\release.ps1 0.2.0 -NotesFile notes.md

.EXAMPLE
  .\scripts\release.ps1 0.2.0          # notes from CHANGELOG.md's "Unreleased" section
                                          # (moved under the new version), else from the commits
#>
param(
    [Parameter(Mandatory = $true, Position = 0)][string]$Version,
    [string]$Notes = "",
    [string]$NotesFile = ""
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

$Version = $Version.TrimStart('v', 'V')
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "The version must look like 1.2.3" }
$tag = "v$Version"
if (git status --porcelain) { throw "Commit (or stash) your changes first." }
if (git tag -l $tag) { throw "Tag $tag already exists." }
if (-not (git remote)) { throw "No git remote. Push the repository to GitHub first." }
if ($NotesFile) { $Notes = [IO.File]::ReadAllText((Resolve-Path $NotesFile).Path) }

# 0a. Third-party licenses (embedded in the program, shipped in the packages), fresh from
#     Cargo.lock. First, before anything is changed: cargo-about runs with --locked.
& (Join-Path $PSScriptRoot 'licenses.ps1')

# 0. Without -Notes / -NotesFile: the "Unreleased" section of CHANGELOG.md becomes the release
#    notes, and moves under a heading for this version (a fresh "Unreleased" stays on top).
$logPath = Join-Path (Get-Location) "CHANGELOG.md"
if (-not $Notes.Trim() -and (Test-Path $logPath)) {
    $log = [IO.File]::ReadAllText($logPath)
    $m = [regex]::Match($log, '(?ms)^## Unreleased[ \t]*\r?\n(.*?)(?=^## )')
    if ($m.Success -and $m.Groups[1].Value.Trim()) {
        $Notes = $m.Groups[1].Value.Trim()
        $log = $log.Substring(0, $m.Index) + "## Unreleased`n`n## $Version`n`n" + $Notes + "`n`n" + $log.Substring($m.Index + $m.Length)
        [IO.File]::WriteAllText($logPath, $log)
    }
}

# 1. Version in Cargo.toml (the first `version = ` line is the [package] one)
$tomlPath = (Resolve-Path Cargo.toml).Path
$toml = [IO.File]::ReadAllText($tomlPath)
$toml = ([regex]'(?m)^version\s*=\s*"[^"]*"').Replace($toml, "version = `"$Version`"", 1)
[IO.File]::WriteAllText($tomlPath, $toml)   # UTF-8 without BOM

# 1b. Website fallbacks (the page reads the latest release from GitHub; these show if it cannot)
$sitePath = (Resolve-Path docs/index.html).Path
$site = [IO.File]::ReadAllText($sitePath)
$site = ([regex]'(id="ver">)v[0-9.]+(<)').Replace($site, "`${1}v$Version`${2}", 1)
$site = ([regex]'(id="updv">DMonitor )[0-9.]+(<)').Replace($site, "`${1}$Version`${2}", 1)
[IO.File]::WriteAllText($sitePath, $site)

# 2. Local check build (close any DMonitor started from target\release first, or the exe is locked)
cargo build --release
if ($LASTEXITCODE -ne 0) { git checkout -- Cargo.toml Cargo.lock docs/index.html CHANGELOG.md licenses; throw "Build failed" }

# 3. Commit, tag (notes in the tag message: the release workflow uses them), push
git add Cargo.toml Cargo.lock docs/index.html CHANGELOG.md licenses
git commit -m "Release $tag"
if ($LASTEXITCODE -ne 0) { throw "git commit failed" }
$msgFile = Join-Path ([IO.Path]::GetTempPath()) "dmonitor-tag-$tag.txt"
$msg = "DMonitor $tag"
if ($Notes.Trim()) { $msg += "`n`n" + $Notes.Trim() }
[IO.File]::WriteAllText($msgFile, $msg + "`n")
git tag -a $tag -F $msgFile
$tagged = $LASTEXITCODE
Remove-Item $msgFile -ErrorAction SilentlyContinue
if ($tagged -ne 0) { throw "git tag failed" }
git push origin HEAD $tag
if ($LASTEXITCODE -ne 0) { throw "git push failed" }

# 4. The rest happens in GitHub Actions
$repo = (gh repo view --json nameWithOwner --jq .nameWithOwner) 2>$null
Write-Host "`n$tag pushed. GitHub Actions now builds and publishes the release." -ForegroundColor Green
if ($repo) { Write-Host "Follow it at https://github.com/$repo/actions/workflows/release.yml" }
Write-Host "Afterwards set the website's checksum fallback (let HASH in docs/index.html) to the new DMonitor.exe."
