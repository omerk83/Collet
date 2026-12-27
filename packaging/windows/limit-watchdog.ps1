# Keeps a stuck build or test from jamming the PC (the owner, 2026-12-23: a render test spun one core
# for 10 hours, twice, and broke the nightly build).
#
# build-local.ps1 starts this beside each cargo step. It checks every few seconds and
#   - stops any test program under <TargetDir>\<profile>\deps that has run longer than
#     -ProgramSeconds and writes its name to -LogFile; cargo then reports that test program as
#     failed and goes on with the rest;
#   - stops every cargo, rustc and linker started since -StartedAfter, and the programs from
#     <TargetDir>, when the step as a whole passes -StepSeconds, and writes that to -LogFile.
# It ends by itself when -StepSeconds is over. Only programs started by this build are touched:
# a test program is told by its path, cargo by its start time. (`taskkill /T` is not used: it
# asks WMI for the children and WMI is broken on the owner's PC.)

param(
    [Parameter(Mandatory = $true)][string]$TargetDir,
    [Parameter(Mandatory = $true)][string]$LogFile,
    [Parameter(Mandatory = $true)][datetime]$StartedAfter,
    [double]$ProgramSeconds = 1200,
    [double]$StepSeconds = 3600,
    [double]$PollSeconds = 5
)

$ErrorActionPreference = 'Continue'
$depsPattern = [IO.Path]::Combine($TargetDir, '*', 'deps', '*.exe')

function Note([string]$text) {
    "$(Get-Date -Format s) $text" | Add-Content -LiteralPath $LogFile
}

while ($true) {
    Start-Sleep -Seconds $PollSeconds
    $now = Get-Date
    $running = ($now - $StartedAfter).TotalSeconds

    foreach ($p in @(Get-Process -ErrorAction SilentlyContinue)) {
        try { $path = $p.Path; $start = $p.StartTime } catch { continue }
        if (-not $path -or $path -notlike $depsPattern -or $start -lt $StartedAfter) { continue }
        $age = ($now - $start).TotalSeconds
        if ($age -gt $ProgramSeconds) {
            Note ("TIMEOUT test program {0} ran {1:N0} s (limit {2:N0} s, cpu {3:N0} s): stopped it" -f
                [IO.Path]::GetFileName($path), $age, $ProgramSeconds, $p.CPU)
            Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        }
    }

    if ($running -gt $StepSeconds) {
        $victims = @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
            try {
                $_.StartTime -ge $StartedAfter -and
                ($_.Name -in 'cargo', 'rustc', 'link', 'cl' -or $_.Path -like "$TargetDir\*")
            } catch { $false }
        })
        $names = ($victims | ForEach-Object { $_.Name } | Sort-Object -Unique) -join ', '
        $victims | Stop-Process -Force -ErrorAction SilentlyContinue
        Note ("TIMEOUT step ran {0:N0} s (limit {1:N0} s): stopped {2} process(es): {3}" -f
            $running, $StepSeconds, $victims.Count, $names)
        break
    }
}
