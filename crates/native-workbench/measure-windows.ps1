#Requires -Version 7.4
# 仅对比隔离测试窗口的私有内存量级。两种生命周期不同，不能用进程运行时长推算启动耗时。
param([switch]$Shells,[string]$OutputPath)
$ErrorActionPreference = 'Stop'

function Get-TestExecutable([string]$Manifest,[string]$Target) {
    $messages = cargo test --locked --manifest-path $Manifest --no-run --message-format=json $Target
    if ($LASTEXITCODE -ne 0) { throw "test build failed" }
    $bins = foreach($line in $messages){
        $message = ConvertFrom-Json -InputObject $line
        if ($message.executable -and $message.profile.test) { $message.executable }
    }
    if (@($bins).Count -ne 1) { throw 'expected exactly one test executable' }
    $bins
}

function Measure-WindowTree([string]$Binary,[string]$Test,[int]$Round,[int]$Sessions=0) {
    $environment=@{}
    if ($Sessions) { $environment.KROSNA_SAMPLE_SHELLS="$Sessions" }
    $p = Start-Process -FilePath $Binary -ArgumentList $Test,'--ignored','--exact' -PassThru -WindowStyle Hidden -Environment $environment
    $cpu=@{}
    $threads=0
    $handles=0
    $ids = [Collections.Generic.HashSet[int]]::new()
    $null = $ids.Add($p.Id)
    $peak = 0
    $count = 0
    $samples = 0
    while (!$p.HasExited) {
        $processes = @(Get-Process -Name 'msedgewebview2','conhost','powershell','krosna_lib-*','krosna_native_workbench-*' -ErrorAction SilentlyContinue)
        do {
            $previous = $ids.Count
            foreach($child in $processes){
                if ($child.Parent -and $ids.Contains($child.Parent.Id)) { $null=$ids.Add($child.Id) }
            }
        } while ($ids.Count -gt $previous)
        $tree = @($processes | Where-Object { $ids.Contains($_.Id) })
        foreach ($child in $tree) {
            if (!$child.HasExited) {
                $cpu[$child.Id]=[Math]::Max([double]$cpu[$child.Id],[double]$child.CPU)
                if ($child.Id -eq $p.Id -and $child.HandleCount -gt 0) {
                    $threads=$child.Threads.Count
                    $handles=$child.HandleCount
                }
            }
        }
        $bytes = ($tree | Measure-Object -Property PrivateMemorySize64 -Sum).Sum
        $peak=[Math]::Max([double]$peak,[double]$bytes)
        $count=[Math]::Max($count,$tree.Count)
        $samples++
        Start-Sleep -Milliseconds 30
    }
    if ($p.ExitCode -ne 0 -or $peak -eq 0) { throw "failed $Test" }
    $row=[ordered]@{test=$Test; round=$Round; peakPrivateMiB=[Math]::Round($peak/1MB,2); maxProcesses=$count; samples=$samples}
    if ($Sessions) {
        $row.sessions=$Sessions
        $row.sampledCpuMs=[Math]::Round(($cpu.Values | Measure-Object -Sum).Sum * 1000)
        $row.lastThreads=$threads
        $row.lastHandles=$handles
    }
    [pscustomobject]$row
}

$native = Get-TestExecutable "$PSScriptRoot/Cargo.toml" '--bins'
if ($Shells) {
    if (!$OutputPath) {$OutputPath="$PSScriptRoot/measurements/shell-resources.csv"}
    $rows=foreach ($n in 1,4,10) {
        foreach ($i in 1..5) {
            Measure-WindowTree $native 'terminal::tests::concurrent_shells' $i $n
        }
    }
    $rows | Export-Csv -LiteralPath $OutputPath -NoTypeInformation
    $rows
    return
}
if (!$OutputPath) {$OutputPath="$PSScriptRoot/measurements/windows.csv"}
$tauri = Get-TestExecutable "$PSScriptRoot/../../src-tauri/Cargo.toml" '--lib'
$rows = foreach($i in 1..5){
    Measure-WindowTree $tauri 'commands::native_diff::smoke::webview_diff_lifecycle' $i
    Measure-WindowTree $native 'shell::tests::diff_window' $i
}
$rows | Export-Csv -LiteralPath $OutputPath -NoTypeInformation
$rows
