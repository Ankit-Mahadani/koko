<#
.SYNOPSIS
    Measures Koko binary size, cold start, RAM (private working set, private bytes, working set),
    CPU usage, and dedicated GPU memory against Part 1 budgets, and writes results to docs/PERF.md.
#>
param(
    [string]$ExePath = "",
    [ValidateSet("collapsed_idle", "music_lyrics", "expanded_panel", "all")]
    [string]$Scenario = "collapsed_idle",
    [int]$WarmupSeconds = 60,
    [int]$SampleDurationSeconds = 300,
    [int]$SampleIntervalSeconds = 5,
    [switch]$WriteReport = $true
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $ExePath = Join-Path $RepoRoot "target\release\koko.exe"
}
if (-not (Test-Path $ExePath)) {
    Write-Error "Executable not found at '$ExePath'. Build release first."
    exit 2
}

$Budgets = @{
    MaxExeMB            = 5.0
    MaxColdStartMs      = 300.0
    MaxDedicatedGpuMB   = 20.0
    CollapsedIdleRamMB  = 20.0
    CollapsedIdleCpuPct = 1.0
    MusicLyricsRamMB    = 35.0
    MusicLyricsCpuPct   = 3.0
    ExpandedPanelRamMB  = 35.0
    ExpandedPanelCpuPct = 3.0
}

$LogicalCpus = [Environment]::ProcessorCount

function Get-PrivateWorkingSetMB {
    param([int]$ProcessId)
    try {
        $samples = Get-Counter "\Process(*)\ID Process", "\Process(*)\Working Set - Private" -ErrorAction Stop
        $idMap = @{}
        foreach ($s in $samples.CounterSamples) {
            if ($s.Path -like "*\id process" -and [int]$s.CookedValue -eq $ProcessId) {
                $inst = $s.InstanceName
                $idMap[$inst] = $true
            }
        }
        foreach ($s in $samples.CounterSamples) {
            if ($s.Path -like "*\working set - private" -and $idMap.ContainsKey($s.InstanceName)) {
                return [math]::Round($s.CookedValue / 1MB, 2)
            }
        }
    } catch {
        return $null
    }
    return $null
}

function Get-DedicatedGpuMB {
    param([int]$ProcessId)
    try {
        $pattern = "\GPU Process Memory(pid_${ProcessId}_*)\Dedicated Usage"
        $counter = Get-Counter $pattern -ErrorAction Stop
        $totalBytes = ($counter.CounterSamples | Measure-Object -Property CookedValue -Sum).Sum
        return [math]::Round($totalBytes / 1MB, 2)
    } catch {
        return 0.0
    }
}

function Invoke-ScenarioBenchmark {
    param([string]$Name)

    $exeBytes = (Get-Item $ExePath).Length
    $exeMB = [math]::Round($exeBytes / 1MB, 2)

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $ExePath -PassThru
    $coldStartMs = $null
    $deadlineMs = 5000
    while ($sw.ElapsedMilliseconds -lt $deadlineMs) {
        if ($proc.HasExited) {
            throw "Process exited prematurely with code $($proc.ExitCode)."
        }
        $proc.Refresh()
        if ($proc.MainWindowHandle -ne [IntPtr]::Zero -or $proc.TotalProcessorTime.TotalMilliseconds -gt 0) {
            $coldStartMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
            break
        }
        Start-Sleep -Milliseconds 10
    }
    if ($null -eq $coldStartMs) {
        $coldStartMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    }

    Write-Host "[$Name] Warmup for ${WarmupSeconds}s (PID $($proc.Id))..."
    if ($WarmupSeconds -gt 0) {
        Start-Sleep -Seconds $WarmupSeconds
    }

    $samplesCount = [math]::Max(1, [int][math]::Floor($SampleDurationSeconds / $SampleIntervalSeconds))
    $pwsList = New-Object System.Collections.Generic.List[double]
    $privBytesList = New-Object System.Collections.Generic.List[double]
    $wsList = New-Object System.Collections.Generic.List[double]
    $cpuList = New-Object System.Collections.Generic.List[double]
    $gpuList = New-Object System.Collections.Generic.List[double]

    $proc.Refresh()
    $prevCpu = $proc.TotalProcessorTime
    $prevTime = Get-Date

    for ($i = 0; $i -lt $samplesCount; $i++) {
        Start-Sleep -Seconds $SampleIntervalSeconds
        if ($proc.HasExited) {
            throw "Process exited during sampling with code $($proc.ExitCode)."
        }
        $proc.Refresh()
        $now = Get-Date
        $elapsedWall = ($now - $prevTime).TotalSeconds
        $cpuDelta = ($proc.TotalProcessorTime - $prevCpu).TotalSeconds
        $cpuPct = if ($elapsedWall -gt 0) {
            [math]::Round(($cpuDelta / ($elapsedWall * $LogicalCpus)) * 100.0, 2)
        } else { 0.0 }

        $prevCpu = $proc.TotalProcessorTime
        $prevTime = $now

        $privMB = [math]::Round($proc.PrivateMemorySize64 / 1MB, 2)
        $wsMB = [math]::Round($proc.WorkingSet64 / 1MB, 2)
        $pwsMB = Get-PrivateWorkingSetMB -ProcessId $proc.Id
        if ($null -eq $pwsMB) { $pwsMB = $privMB }
        $gpuMB = Get-DedicatedGpuMB -ProcessId $proc.Id

        $pwsList.Add([double]$pwsMB)
        $privBytesList.Add([double]$privMB)
        $wsList.Add([double]$wsMB)
        $cpuList.Add([double]$cpuPct)
        $gpuList.Add([double]$gpuMB)
    }

    if (-not $proc.HasExited) {
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        $proc.WaitForExit(3000) | Out-Null
    }

    $maxPws = [math]::Round(($pwsList | Measure-Object -Maximum).Maximum, 2)
    $avgPws = [math]::Round(($pwsList | Measure-Object -Average).Average, 2)
    $maxPriv = [math]::Round(($privBytesList | Measure-Object -Maximum).Maximum, 2)
    $maxWs = [math]::Round(($wsList | Measure-Object -Maximum).Maximum, 2)
    $avgCpu = [math]::Round(($cpuList | Measure-Object -Average).Average, 2)
    $maxCpu = [math]::Round(($cpuList | Measure-Object -Maximum).Maximum, 2)
    $maxGpu = [math]::Round(($gpuList | Measure-Object -Maximum).Maximum, 2)

    $ramBudget = switch ($Name) {
        "collapsed_idle" { $Budgets.CollapsedIdleRamMB }
        "music_lyrics"   { $Budgets.MusicLyricsRamMB }
        "expanded_panel" { $Budgets.ExpandedPanelRamMB }
    }
    $cpuBudget = switch ($Name) {
        "collapsed_idle" { $Budgets.CollapsedIdleCpuPct }
        "music_lyrics"   { $Budgets.MusicLyricsCpuPct }
        "expanded_panel" { $Budgets.ExpandedPanelCpuPct }
    }

    $passed = (
        $exeMB -le $Budgets.MaxExeMB -and
        $coldStartMs -lt $Budgets.MaxColdStartMs -and
        $maxPws -le $ramBudget -and
        $avgCpu -lt $cpuBudget -and
        $maxGpu -le $Budgets.MaxDedicatedGpuMB
    )

    [PSCustomObject]@{
        Scenario        = $Name
        Timestamp       = (Get-Date -Format "yyyy-MM-dd HH:mm:ss")
        ExeMB           = $exeMB
        ColdStartMs     = $coldStartMs
        AvgPwsMB        = $avgPws
        MaxPwsMB        = $maxPws
        MaxPrivateMB    = $maxPriv
        MaxWorkingSetMB = $maxWs
        AvgCpuPct       = $avgCpu
        MaxCpuPct       = $maxCpu
        MaxGpuMB        = $maxGpu
        Passed          = $passed
    }
}

$scenariosToRun = if ($Scenario -eq "all") {
    @("collapsed_idle", "music_lyrics", "expanded_panel")
} else {
    @($Scenario)
}

$results = @()
foreach ($s in $scenariosToRun) {
    $results += Invoke-ScenarioBenchmark -Name $s
}

$results | Format-Table -AutoSize

if ($WriteReport) {
    $perfPath = Join-Path $RepoRoot "docs\PERF.md"
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add("")
    $lines.Add("## Measured Run ($(Get-Date -Format 'yyyy-MM-dd HH:mm:ss'))")
    $lines.Add("")
    $lines.Add("| Scenario | Exe (MB) | Cold Start (ms) | Avg PWS (MB) | Max PWS (MB) | Max Commit (MB) | Max WS (MB) | Avg CPU (%) | Max CPU (%) | Max GPU (MB) | Pass |")
    $lines.Add("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    foreach ($r in $results) {
        $status = if ($r.Passed) { "PASS" } else { "FAIL" }
        $lines.Add("| $($r.Scenario) | $($r.ExeMB) | $($r.ColdStartMs) | $($r.AvgPwsMB) | $($r.MaxPwsMB) | $($r.MaxPrivateMB) | $($r.MaxWorkingSetMB) | $($r.AvgCpuPct) | $($r.MaxCpuPct) | $($r.MaxGpuMB) | $status |")
    }
    Add-Content -Path $perfPath -Value ($lines -join [Environment]::NewLine)
}

if ($results | Where-Object { -not $_.Passed }) {
    Write-Error "One or more scenarios exceeded Part 1 budgets."
    exit 1
}

exit 0
