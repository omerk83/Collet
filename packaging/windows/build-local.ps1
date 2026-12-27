# Builds the Windows test zip on a local Windows PC, the same way the Package workflow does
# (the owner, 2026-11-15: no GitHub minutes; the daily Windows build runs on his PC).
#
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-local.ps1 `
#       -OcctRoot C:\occt\install -OutDir C:\collet\builds [-Test]
#
# Needs: git, rustup (the toolchain in rust-toolchain.toml installs itself), the MSVC build
# tools, and OpenCASCADE 8.0.1 built or unpacked at -OcctRoot (docs/building.md). -Test also
# runs `cargo test --workspace` with the kernel. Writes collet-windows-<short sha>.zip to
# -OutDir and prints its path. -Installer also builds collet-setup-<short sha>.exe there with
# Inno Setup 6 (ISCC.exe; free for any use, a build tool we do not ship): per-user install,
# unsigned. Stops at the first failure.
#
# -Release names both files after the version in Cargo.toml (collet-windows-0.2.0.zip,
# collet-setup-0.2.0.exe) instead of the commit, and fails if the Visual C++ runtime cannot be
# packed with them. It also builds the programs without the builder's user folder in their paths,
# and fails if one still holds it. release.ps1 uses it (docs/releasing.md).
#
# -SignCommand (or COLLET_SIGN_COMMAND) signs the programs, the setup program and the uninstaller.
# It is one command line with {file} where the file goes, for example
#   signtool sign /fd SHA256 /tr http://timestamp.example /td SHA256 /n "Name on certificate" {file}
# Without it the files are unsigned. The command must hold no password or token: the
# certificate comes from the Windows certificate store, a hardware key or a signed-in tool.
#
# -Test records the commit and the programs it built in <target>\release-passed.json.
# -PackageOnly makes the package from those programs without testing or building again, and stops
# if the commit or a program differs from the record. For a tested build from before there was a
# record, -PackageOnly -TestsPassed <commit> states that the tests passed; cargo then brings the
# release build up to that commit (nothing to do if it is current) and the record is written.
#
# Time limits (the owner, 2026-12-23: a test program spun for 10 hours and jammed the PC): each
# cargo step has a limit for the whole step (-StepMinutes) and for any one test program
# (-ProgramMinutes). limit-watchdog.ps1 stops what passes them, with its children, and the name
# of the stuck test program goes into the output and the step fails.
#
# Disk (2026-12-25: every commit leaves its test programs in target\debug, which reached 195 GB
# and filled the drive): before -Test, a debug folder over -MaxDebugGB is removed with
# `cargo clean --profile dev` (only rebuildable files; target\release stays), and the run stops
# unless -MinFreeGB is then free. Tests are built without incremental files and with line
# numbers as the only debug information, unless the caller set those variables.

param(
    [Parameter(Mandatory = $true)][string]$OcctRoot,
    [Parameter(Mandatory = $true)][string]$OutDir,
    [switch]$Test,
    [switch]$Installer,
    [switch]$Release,
    [switch]$PackageOnly,
    [string]$TestsPassed,
    [string]$SignCommand = $env:COLLET_SIGN_COMMAND,
    [double]$ProgramMinutes = 20,
    [double]$StepMinutes = 90,
    [double]$MaxDebugGB = 120,
    [double]$MinFreeGB = 40
)

$ErrorActionPreference = 'Stop'
function Run([string]$what, [scriptblock]$block) {
    Write-Host "== $what"
    # The watchdog runs beside the step and is stopped when the step ends.
    $limitLog = Join-Path $env:TEMP "collet-limits-$PID.log"
    if (Test-Path $limitLog) { Remove-Item -Force $limitLog }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
    $dog = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $PSScriptRoot 'limit-watchdog.ps1'),
        '-TargetDir', "`"$target`"", '-LogFile', "`"$limitLog`"", '-StartedAfter', "`"$((Get-Date).ToString('o'))`"",
        '-ProgramSeconds', ($ProgramMinutes * 60), '-StepSeconds', ($StepMinutes * 60))
    try {
        & $block
        $code = $LASTEXITCODE
    } finally {
        Stop-Process -Id $dog.Id -Force -ErrorAction SilentlyContinue
        if (Test-Path $limitLog) {
            Get-Content $limitLog | ForEach-Object { Write-Host $_ }
            Remove-Item -Force $limitLog
        }
    }
    if ($code -ne 0) { throw "$what failed (exit $code)" }
}

# Signs each file with -SignCommand and checks that a signature is then there. Without the
# command nothing happens. The command runs from a batch file, so that its quotes arrive whole.
function Add-Signature([string[]]$files) {
    if (-not $SignCommand) { return }
    foreach ($file in $files) {
        $script = Join-Path $env:TEMP "collet-sign-$PID.cmd"
        Set-Content -Path $script -Encoding Default -Value ('@' + $SignCommand.Replace('{file}', "`"$file`""))
        try {
            Run "Sign $(Split-Path $file -Leaf)" { & $script }
        } finally { Remove-Item -Force $script }
        if ((Get-AuthenticodeSignature $file).Status -eq 'NotSigned') {
            throw "The signing command left $(Split-Path $file -Leaf) unsigned"
        }
    }
}

# A zip of `folder`, under its own name. Compress-Archive fails on a file whose date a zip cannot
# hold (before 1980, after 2107); such a date becomes now.
function Write-Zip([string]$folder, [string]$zip) {
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $top = (Get-Item $folder).FullName
    $base = Split-Path $top -Parent
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($item in Get-ChildItem $top -Recurse -Force) {
            $name = $item.FullName.Substring($base.Length + 1).Replace('\', '/')
            if ($item.PSIsContainer) {
                if (-not (Get-ChildItem $item.FullName -Force)) { [void]$archive.CreateEntry("$name/") }
                continue
            }
            $entry = $archive.CreateEntry($name, [IO.Compression.CompressionLevel]::Optimal)
            $time = $item.LastWriteTime
            if ($time.Year -lt 1980 -or $time.Year -gt 2107) { $time = Get-Date }
            $entry.LastWriteTime = [DateTimeOffset]$time
            $reader = [IO.File]::OpenRead($item.FullName)
            try {
                $writer = $entry.Open()
                try { $reader.CopyTo($writer) } finally { $writer.Dispose() }
            } finally { $reader.Dispose() }
        }
    } finally { $archive.Dispose() }
}

# Makes room for the test build, or stops before it starts.
function Clear-ForTests([string]$target) {
    $debug = Join-Path $target 'debug'
    $held = 0
    if (Test-Path $debug) {
        $held = (Get-ChildItem $debug -Recurse -File -Force -ErrorAction SilentlyContinue |
            Measure-Object -Property Length -Sum).Sum / 1GB
    }
    if ($held -gt $MaxDebugGB) {
        Write-Host ("== {0} holds {1:N0} GB, over {2:N0}: cleaning it" -f $debug, $held, $MaxDebugGB)
        Run 'Clean' { cargo clean --profile dev }
    }
    $drive = $target
    if (Test-Path $target) {
        $item = Get-Item $target -Force
        # A junction to another drive: the room that counts is there.
        if ($item.LinkType -and $item.Target) { $drive = @($item.Target)[0] }
    }
    $root = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($drive))
    $free = [IO.DriveInfo]::new($root).AvailableFreeSpace / 1GB
    if ($free -lt $MinFreeGB) {
        throw ("Not enough disk space on {0}: {1:N1} GB free, {2:N0} GB needed for the tests. Delete old build output, then run this again." -f $root, $free, $MinFreeGB)
    }
}

if ($SignCommand -and -not $SignCommand.Contains('{file}')) { throw '-SignCommand needs {file} where the file to sign goes' }

$repo = (git rev-parse --show-toplevel).Trim()
Set-Location $repo
$short = (git rev-parse --short=7 HEAD).Trim()
$match = Select-String -Path Cargo.toml -Pattern '^version = "(\d+\.\d+\.\d+)"' | Select-Object -First 1
if (-not $match) { throw 'No version in Cargo.toml' }
$version = $match.Matches[0].Groups[1].Value
$label = if ($Release) { $version } else { "$version-$short" }
$fileName = if ($Release) { $version } else { $short }
if (-not (Test-Path "$OcctRoot\bin")) { throw "No OpenCASCADE at $OcctRoot (expected a bin folder)" }
$env:OCCT_ROOT = $OcctRoot
$env:PATH = "$OcctRoot\bin;$env:PATH"

$head = (git rev-parse HEAD).Trim()
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
$built = Join-Path $target 'release'
$record = Join-Path $target 'release-passed.json'
$programs = 'collet.exe', 'collet-cli.exe', 'collet-mcp.exe', 'collet-pilot.exe', 'collet-plugin-mass-properties.exe'

function Build-Programs {
    # The released programs must not say who built them: rustc and cl otherwise keep the full
    # path of each crate's source, under the user folder, for panic messages and asserts. With
    # the folder written as ~ a crash report still names the crate, file and line.
    $saved = @{}
    foreach ($name in 'CARGO_ENCODED_RUSTFLAGS', 'CFLAGS', 'CXXFLAGS') { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
    try {
        if ($Release) {
            $flags = @()
            if ($env:CARGO_ENCODED_RUSTFLAGS) { $flags += $env:CARGO_ENCODED_RUSTFLAGS -split [char]31 }
            elseif ($env:RUSTFLAGS) { $flags += -split $env:RUSTFLAGS }
            $flags += "--remap-path-prefix=$($env:USERPROFILE)=~"
            if ($env:CARGO_HOME) { $flags += "--remap-path-prefix=$($env:CARGO_HOME)=~\.cargo" }
            $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
            # The C sources compiled by cc (libgit2 and others). cc splits these at spaces, so a
            # folder with one cannot be given; the check below then stops the release.
            foreach ($folder in @($env:USERPROFILE, $env:CARGO_HOME)) {
                if ($folder -and $folder -notmatch ' ') {
                    $env:CFLAGS = "$env:CFLAGS /d1trimfile:$folder\".Trim()
                    $env:CXXFLAGS = "$env:CXXFLAGS /d1trimfile:$folder\".Trim()
                }
            }
        }
        Run 'Build' { cargo build --release -p collet-app -p collet-cli -p collet-mcp -p collet-pilot -p collet-plugin-host }
    } finally {
        foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    }
}
# Stops if a program holds the user folder or cargo's, written either way, in any case.
function Assert-NoUserFolder {
    $folders = @($env:USERPROFILE, $env:CARGO_HOME) | Where-Object { $_ }
    foreach ($program in $programs) {
        $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes((Join-Path $built $program)))
        foreach ($folder in $folders) {
            foreach ($form in $folder, $folder.Replace('\', '/')) {
                $at = $text.IndexOf($form, [StringComparison]::OrdinalIgnoreCase)
                if ($at -ge 0) {
                    $rest = $text.Substring($at + $form.Length, [Math]::Min(120, $text.Length - $at - $form.Length))
                    throw "$program still holds the builder's folder, before: $(($rest -split "`0")[0]). Build without -PackageOnly"
                }
            }
        }
    }
}
function Save-Record {
    $files = [ordered]@{}
    foreach ($program in $programs) { $files[$program] = (Get-FileHash (Join-Path $built $program) -Algorithm SHA256).Hash }
    @{ commit = $head; files = $files } | ConvertTo-Json | Set-Content -Path $record -Encoding Ascii
}

if ($PackageOnly) {
    if ($Test) { throw '-PackageOnly does not test: leave out -Test' }
    $passed = if (Test-Path $record) { Get-Content $record -Raw | ConvertFrom-Json } else { $null }
    if ($passed -and $passed.commit -eq $head) {
        foreach ($program in $programs) {
            $file = Join-Path $built $program
            if (-not (Test-Path $file) -or (Get-FileHash $file -Algorithm SHA256).Hash -ne $passed.files.$program) {
                throw "$program is not the file that was built and tested at $head; run without -PackageOnly"
            }
        }
        Write-Host "== Tests and release build passed earlier at $head; packaging those files"
    } elseif ($TestsPassed) {
        if ($TestsPassed.Length -lt 7 -or -not $head.StartsWith($TestsPassed.ToLower())) {
            throw "-TestsPassed names $TestsPassed, but the tree is at $head"
        }
        Write-Host "== Taking your word that the tests passed at $head"
        Build-Programs
        Save-Record
    } else {
        throw "No record that the tests and release build passed at $head ($record)"
    }
} else {
    if ($Test) {
        if (Test-Path $record) { Remove-Item -Force $record }
        $env:COLLET_REQUIRE_KERNELS = 'occt'
        if (-not $env:CARGO_INCREMENTAL) { $env:CARGO_INCREMENTAL = '0' }
        if (-not $env:CARGO_PROFILE_DEV_DEBUG) { $env:CARGO_PROFILE_DEV_DEBUG = 'line-tables-only' }
        if (-not $env:CARGO_PROFILE_TEST_DEBUG) { $env:CARGO_PROFILE_TEST_DEBUG = 'line-tables-only' }
        Clear-ForTests $target
        Run 'Test' { cargo test --workspace --exclude collet-ui --quiet }
        # The window tests run one at a time: in parallel the shell tests crashed once on the owner's
        # PC (STATUS_ACCESS_VIOLATION) and passed one at a time (2026-11-15).
        Run 'Window tests' { cargo test -p collet-ui --quiet -- --test-threads=1 }
    }
    Build-Programs
    if ($Test) { Save-Record }
}
if ($Release) { Assert-NoUserFolder }

$work = Join-Path $env:TEMP "collet-windows-$short"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
$out = Join-Path $work 'collet-windows'
New-Item -ItemType Directory -Force "$out\samples", "$out\licenses\opencascade", "$out\tests\pilot" | Out-Null
Copy-Item ($programs | ForEach-Object { Join-Path $built $_ }) $out
# The copies are signed, so the programs in target stay as the record of the tests has them.
Add-Signature ($programs | ForEach-Object { Join-Path $out $_ })
# The sample plugin (R7-5): the program next to collet.exe, its manifest in plugins\.
New-Item -ItemType Directory -Force "$out\plugins\mass-properties" | Out-Null
Copy-Item plugins\mass-properties\plugin.json "$out\plugins\mass-properties"
# The agent panel's Tests tab runs these scripts through collet-pilot (R5-8).
Copy-Item tests\pilot\*.md "$out\tests\pilot"
Copy-Item "$OcctRoot\bin\*.dll" $out
Copy-Item packaging\windows\README.txt, "packaging\windows\Open sample plate.bat" $out
Copy-Item LICENSE, THIRD_PARTY_LICENSES.md, crates\collet-sketch\fonts\LICENSE-Liberation.txt, assets\branding\collet.ico, assets\branding\collet-part.ico, assets\branding\collet-assembly.ico, assets\branding\collet-drawing.ico $out
Get-ChildItem -Recurse $OcctRoot -Include LICENSE_LGPL_21.txt, OCCT_LGPL_EXCEPTION.txt |
    Copy-Item -Destination "$out\licenses\opencascade"
if (-not (Get-ChildItem "$out\licenses\opencascade" -Filter '*LGPL*')) { throw 'OpenCASCADE licence files not found' }

# The manual and what it shows.
New-Item -ItemType Directory -Force "$out\docs" | Out-Null
'docs\manual', 'docs\mcp.md', 'docs\local-models.md', 'docs\writing-tools.md', 'docs\building.md', 'docs\tool-examples' |
    ForEach-Object { Copy-Item -Recurse $_ "$out\docs" }
$notes = "docs\release-notes-$version.md"
if (Test-Path $notes) { Copy-Item $notes "$out\RELEASE-NOTES.md" }
elseif ($Release) { throw "No $notes" }

# The notices of every Rust crate inside the programs.
Run 'Licences' { cargo xtask licenses "$out\licenses\rust" }

# The Visual C++ runtime next to the programs, so a PC without the redistributable starts them.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$crt = $null
if (Test-Path $vswhere) {
    $vs = & $vswhere -latest -products '*' -property installationPath
    if ($vs) {
        $crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory -ErrorAction SilentlyContinue |
            Sort-Object FullName | Select-Object -Last 1
    }
}
if ($crt) { Copy-Item "$($crt.FullName)\*.dll" $out }
elseif ($Release) { throw 'Visual C++ runtime folder not found (VC\Redist\MSVC in Visual Studio)' }
else { Write-Warning 'Visual C++ runtime not packed: this build needs the redistributable' }

# The sample must build on this machine, or the zip is not worth trying.
Run 'Sample' { & "$out\collet-cli.exe" new "$out\samples\plate" }
Run 'Sample script' { & "$out\collet-cli.exe" run samples\plate.json --project "$out\samples\plate" }
$rebuild = & "$out\collet-cli.exe" rebuild --project "$out\samples\plate" | Out-String
if ($rebuild -match '"status": "error"') { throw "The sample does not rebuild:`n$rebuild" }
# The MCP server starts and answers the handshake.
$hello = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"package","version":"1"}}}'
$answer = $hello | & "$out\collet-mcp.exe" --project "$out\samples\plate" | Out-String
if ($answer -notmatch '"serverInfo"') { throw "collet-mcp did not answer:`n$answer" }
# What the runs above wrote for themselves: version history, the lock and the journal. Collet
# makes them again when the sample is used.
'.git', '.collet' | ForEach-Object { Join-Path "$out\samples\plate" $_ } |
    Where-Object { Test-Path $_ } | ForEach-Object { Remove-Item -Recurse -Force $_ }

New-Item -ItemType Directory -Force $OutDir | Out-Null
$zip = Join-Path $OutDir "collet-windows-$fileName.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Write-Zip $out $zip
if ($Installer) {
    $iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 not found (https://jrsoftware.org/isdl.php); install it or leave out -Installer' }
    $signing = @()
    # Inno Setup signs the uninstaller too. $f is the file and $q a quote, in its words.
    if ($SignCommand) { $signing = '/DSign', ('/Scolletsign=' + $SignCommand.Replace('"', '$q').Replace('{file}', '$f')) }
    Run 'Installer' { & $iscc /Q @signing "/DAppVersion=$label" "/DNumericVersion=$version" "/DFileName=$fileName" "/DSourceDir=$out" "/DOutputDir=$OutDir" packaging\windows\collet.iss }
    Write-Host "== Installer: $(Join-Path $OutDir "collet-setup-$fileName.exe")"
}
Remove-Item -Recurse -Force $work
# the owner's PC keeps one build in C:\dev\builds; older ones move to D: (at most 10). The script
# that does it lives outside the repo, so other PCs and folders are left alone.
$tidy = 'C:\dev\collet-tidy-builds.ps1'
if ((Test-Path $tidy) -and (Resolve-Path $OutDir).Path.TrimEnd('\') -eq 'C:\dev\builds') {
    try { & $tidy -Dir $OutDir -Latest $short } catch { Write-Warning "tidy failed: $_" }
}
Write-Host "== Done: $zip"
