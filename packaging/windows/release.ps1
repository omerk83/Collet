# Builds the files of a release and, with -CreateDraft, puts them on a draft GitHub release
# (docs/releasing.md). It never publishes: publishing is a button on GitHub.
#
#   powershell -ExecutionPolicy Bypass -File packaging\windows\release.ps1 `
#       -OcctRoot C:\occt\install [-DistDir C:\dev\release] [-CreateDraft]
#
# -Commit <sha> releases that commit, which must be checked out and on origin/main, instead of
# the tip. -PackageOnly goes on from packaging after a run whose tests and release build passed
# (-TestsPassed: see build-local.ps1). -Repo names the tree when this script and the two beside
# it are run from a copy elsewhere.
#
# -SignCommand (or COLLET_SIGN_COMMAND) signs the files; see build-local.ps1.
#
# Needs what build-local.ps1 needs, Inno Setup 6, and for -CreateDraft a signed-in `gh`.

param(
    [Parameter(Mandatory = $true)][string]$OcctRoot,
    [string]$DistDir,
    [switch]$CreateDraft,
    [string]$Commit,
    [switch]$PackageOnly,
    [string]$TestsPassed,
    [string]$SignCommand = $env:COLLET_SIGN_COMMAND,
    [string]$Repo,
    [double]$StepMinutes = 150,
    # Room that must be free before the build starts, on the drive of the build folder.
    [double]$MinFreeGB = 40
)

$ErrorActionPreference = 'Stop'
if ($Repo) { Set-Location $Repo }
$repo = (git rev-parse --show-toplevel).Trim()
if ($LASTEXITCODE -ne 0) { throw 'Not in the repository; name it with -Repo' }
Set-Location $repo
if (git status --porcelain) { throw 'The working tree has changes; a release is built from a commit' }
git fetch --quiet origin main
if ($LASTEXITCODE -ne 0) { throw 'git fetch failed' }
$sha = (git rev-parse HEAD).Trim()
if ($Commit) {
    $want = git rev-parse --verify --quiet "$Commit^{commit}"
    if ($LASTEXITCODE -ne 0) { throw "No commit $Commit" }
    if ($sha -ne $want.Trim()) { throw "The tree is at $sha; check out $Commit first" }
    git merge-base --is-ancestor $sha origin/main
    if ($LASTEXITCODE -ne 0) { throw "$Commit is not on origin/main" }
} elseif ($sha -ne (git rev-parse origin/main).Trim()) {
    throw 'Check out the tip of origin/main first, or name the commit with -Commit'
}

$match = Select-String -Path Cargo.toml -Pattern '^version = "(\d+\.\d+\.\d+)"' | Select-Object -First 1
if (-not $match) { throw 'No version in Cargo.toml' }
$version = $match.Matches[0].Groups[1].Value
$tag = "v$version"
$notes = "docs\release-notes-$version.md"
if (-not (Test-Path $notes)) { throw "Write $notes first" }
# The manual is released with the program: its first page names the version it describes.
$manual = 'docs\manual\README.md'
$said = "This manual describes Collet $version,"
if (-not (Select-String -Path $manual -SimpleMatch $said -Quiet)) {
    throw "Update the manual first: $manual must say '$said as of <date>.' (docs/releasing.md)"
}
if (git ls-remote --tags origin "refs/tags/$tag") { throw "$tag exists already: raise the version in Cargo.toml" }

# A full disk stops a build hours in, so ask for the room first. Only space that is really free
# counts: a new commit is built beside what the folder already holds.
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
$drive = $target
if (Test-Path $target) {
    $item = Get-Item $target -Force
    # A junction to another drive: the room that counts is there.
    if ($item.LinkType -and $item.Target) { $drive = @($item.Target)[0] }
}
$root = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($drive))
$free = [IO.DriveInfo]::new($root).AvailableFreeSpace / 1GB
# Packaging alone needs little.
if ($PackageOnly -and -not $PSBoundParameters.ContainsKey('MinFreeGB')) { $MinFreeGB = 5 }
if ($free -lt $MinFreeGB) {
    $sizes = foreach ($name in 'debug', 'release') {
        $folder = Join-Path $drive $name
        if (Test-Path $folder) {
            $sum = (Get-ChildItem $folder -Recurse -File -Force -ErrorAction SilentlyContinue |
                Measure-Object -Property Length -Sum).Sum / 1GB
            "  {0}: {1:N0} GB" -f $folder, $sum
        }
    }
    throw (("Not enough disk space on {0}: {1:N1} GB free, {2:N0} GB needed. Nothing was deleted. " +
        "To make room, delete old build output, then run this again. 'cargo clean --profile dev' " +
        "in the repository removes the test build, which is rebuilt when needed.`n{3}") -f
        $root, $free, $MinFreeGB, ($sizes -join "`n"))
}
# The package is put together in the temp folder, which may be on another drive.
$tempRoot = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($env:TEMP))
$tempFree = [IO.DriveInfo]::new($tempRoot).AvailableFreeSpace / 1GB
if ($tempFree -lt 3) { throw ("Not enough disk space on {0} for the temp folder: {1:N1} GB free, 3 GB needed" -f $tempRoot, $tempFree) }

if (-not $DistDir) { $DistDir = Join-Path $repo 'target\release-files' }
$dist = Join-Path $DistDir $version
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force $dist | Out-Null

# A small test build: no debug information and no incremental files. What is compiled and run is
# the same, only a failing test's backtrace says less.
$small = @{ CARGO_INCREMENTAL = '0'; CARGO_PROFILE_DEV_DEBUG = '0'; CARGO_PROFILE_TEST_DEBUG = '0' }
$before = @{}
foreach ($name in $small.Keys) {
    $before[$name] = [Environment]::GetEnvironmentVariable($name)
    [Environment]::SetEnvironmentVariable($name, $small[$name])
}
try {
    $how = @{ OcctRoot = $OcctRoot; OutDir = $dist; Installer = $true; Release = $true; StepMinutes = $StepMinutes; SignCommand = $SignCommand }
    if ($PackageOnly) { $how.PackageOnly = $true; $how.TestsPassed = $TestsPassed }
    else { $how.Test = $true }
    & (Join-Path $PSScriptRoot 'build-local.ps1') @how
} finally {
    foreach ($name in $small.Keys) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
}

$files = @(
    (Join-Path $dist "collet-setup-$version.exe"),
    (Join-Path $dist "collet-windows-$version.zip")
)
$sums = foreach ($file in $files) {
    if (-not (Test-Path $file)) { throw "Missing $file" }
    "$((Get-FileHash $file -Algorithm SHA256).Hash.ToLower())  $(Split-Path $file -Leaf)"
}
$sumFile = Join-Path $dist 'SHA256SUMS.txt'
# Plain ASCII with LF, which `sha256sum -c` reads.
[IO.File]::WriteAllText($sumFile, (($sums -join "`n") + "`n"))
$files += $sumFile
Write-Host "== Release files in $dist"
$sums | ForEach-Object { Write-Host $_ }

if ($CreateDraft) {
    # A draft makes no tag; GitHub makes it on this commit when the draft is published.
    gh release create $tag @files --draft --target $sha --title "Collet $version" --notes-file $notes
    if ($LASTEXITCODE -ne 0) { throw 'gh release create failed' }
    Write-Host "== Draft release $tag created; try the installer on a clean PC before publishing"
}
