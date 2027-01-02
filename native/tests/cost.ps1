# What the finished program costs: tests/cost.ps1 <release build>
param([string]$App)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Look {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    public static bool IsThere() {
        IntPtr window = FindWindow(null, "Loquara");
        return window != IntPtr.Zero && IsWindowVisible(window);
    }
}
'@
$env:LOCALAPPDATA = Join-Path $env:TEMP ([Guid]::NewGuid())
$data = "$env:LOCALAPPDATA\io.loquara.native"
[void](New-Item -ItemType Directory $data)
# Or the first start would come before.
'{"languages":["en"],"check_updates":false}' | Set-Content "$data\settings.json"
1..200 | ForEach-Object {
    "{`"at`":$(1767225600 + $_ * 3600),`"text`":`"Note $_ with enough words to fill a line or two of the window.`",`"language`":`"en`",`"seconds`":4}"
} | Set-Content "$data\notes.jsonl"

$running = Start-Process $App -PassThru
foreach ($second in 1..120) {
    if (Get-ChildItem $data -Recurse -Filter model.tzf.verified) { break }
    Start-Sleep 1
}
Start-Sleep 5
$running.Kill(); $running.WaitForExit()

foreach ($time in 1..5) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $running = Start-Process $App -PassThru
    while (-not [Look]::IsThere()) { if ($clock.Elapsed.TotalSeconds -gt 30) { throw 'no window' } }
    "cost: window after $($clock.ElapsedMilliseconds) ms"
    Start-Sleep 1
    $running.Kill(); $running.WaitForExit()
}
$running = Start-Process $App -PassThru
Start-Sleep 10
$running.Refresh(); $before = $running.TotalProcessorTime
Start-Sleep 20
$running.Refresh()
"cost: idle $([int](($running.TotalProcessorTime - $before).TotalMilliseconds / 20)) ms of processor a second"
"cost: memory $([int]($running.WorkingSet64 / 1MB)) MB, its own $([int]($running.PrivateMemorySize64 / 1MB)) MB"
$running.Kill(); $running.WaitForExit()
"cost: program $([int]((Get-Item $App).Length / 1KB)) KB"
