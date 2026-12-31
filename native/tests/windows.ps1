# Dictates a recording into another program: tests/windows.ps1 <rehearsal build> <wav>
param([string]$App, [string]$Sound)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Keys {
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@

function Wait-Events($milliseconds) {
    $end = [DateTime]::Now.AddMilliseconds($milliseconds)
    while ([DateTime]::Now -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10 }
}
function Send-Shortcut {
    foreach ($flags in 0, 2) {
        [Keys]::keybd_event(0x11, 0, $flags, [UIntPtr]::Zero)
        [Keys]::keybd_event(0x20, 0, $flags, [UIntPtr]::Zero)
        Wait-Events 60
    }
}
function Save-Screen($name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save("$PWD\$name.png")
}

$env:LOQUARA_SOUND = $Sound
$env:LOCALAPPDATA = Join-Path $env:TEMP ([Guid]::NewGuid())
[void](New-Item -ItemType Directory $env:LOCALAPPDATA)
$loquara = Start-Process $App --hidden -PassThru
try {
    foreach ($second in 1..180) {
        if (@(Get-ChildItem $env:LOCALAPPDATA -Recurse -Filter model.tzf.verified).Count -ge 1) { break }
        Start-Sleep 1
    }
    Start-Sleep 3
    Set-Clipboard 'copied before'
    $form = New-Object System.Windows.Forms.Form -Property @{ Text = 'Other program'; Width = 700; Height = 300; TopMost = $true }
    $box = New-Object System.Windows.Forms.TextBox -Property @{ Multiline = $true; Dock = 'Fill'; Font = 'Segoe UI,14' }
    $form.Controls.Add($box); $form.Show(); $form.Activate(); [void]$box.Focus()
    Wait-Events 1000
    Send-Shortcut
    Wait-Events 9000
    Save-Screen windows-overlay
    if ([Keys]::GetForegroundWindow() -ne $form.Handle) { throw 'the overlay took the focus' }
    Send-Shortcut
    Wait-Events 3000
    Save-Screen windows-inserted
    "inserted: $($box.Text)"
    "clipboard: $(Get-Clipboard -Raw)"
    if (-not $box.Text.Trim()) { throw 'nothing was inserted' }
    if ((Get-Clipboard -Raw).Trim() -ne 'copied before') { throw 'the clipboard was not given back' }
    & $App # Asks the running one to show itself.
    Wait-Events 2000
    Save-Screen windows-notes
} finally {
    if (-not $loquara.HasExited) { $loquara.Kill() }
}
