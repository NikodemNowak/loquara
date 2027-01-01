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
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    public struct Rect { public int Left, Top, Right, Bottom; }
}
'@

function Wait-Events($milliseconds) {
    $end = [DateTime]::Now.AddMilliseconds($milliseconds)
    while ([DateTime]::Now -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10 }
}
function Send-Key([byte]$key, $flags) { [Keys]::keybd_event($key, 0, $flags, [UIntPtr]::Zero); Wait-Events 60 }
function Send-Shortcut {
    foreach ($flags in 0, 2) {
        [Keys]::keybd_event(0x11, 0, $flags, [UIntPtr]::Zero)
        [Keys]::keybd_event(0x20, 0, $flags, [UIntPtr]::Zero)
        Wait-Events 60
    }
}
function Send-Escape {
    foreach ($flags in 0, 2) { [Keys]::keybd_event(0x1B, 0, $flags, [UIntPtr]::Zero); Wait-Events 60 }
}
# In a longer dictation the first one only asks.
function Send-EscapeTwice { Send-Escape; Wait-Events 400; Send-Escape }
function Get-Overlay {
    $window = [Keys]::FindWindow([NullString]::Value, 'Loquara overlay')
    if ($window -eq [IntPtr]::Zero -or -not [Keys]::IsWindowVisible($window)) { return }
    $size = New-Object Keys+Rect; $corner = New-Object Keys+Rect
    [void][Keys]::GetClientRect($window, [ref]$size); [void][Keys]::GetWindowRect($window, [ref]$corner)
    [PSCustomObject]@{ X = $corner.Left; Y = $corner.Top; Width = $size.Right; Height = $size.Bottom }
}
function Assert($is, $what) {
    if (-not $is) { Save-Screen windows-failed; throw "$what; overlay: $(Get-Overlay)" }
}
function Assert-At($x, $y, $width, $height) {
    $at = Get-Overlay
    # Windows gives the window a line of shadow at the top, which is not a part of the overlay.
    Assert ($at.X -eq $x -and $at.Y - $y -in 0, 1 -and $at.Width -eq $width -and $at.Height -eq $height) "not at $x $y $width $height"
}
function Assert-Notes($count) {
    $found = @(Get-Content "$env:LOCALAPPDATA\io.loquara.native\notes.jsonl").Count
    Assert ($found -eq $count) "$found notes instead of $count"
}
function Assert-Focus { Assert ([Keys]::GetForegroundWindow() -eq $form.Handle) 'the overlay took the focus' }
# To a point of the overlay.
function Move-Pointer($x, $y) {
    $at = Get-Overlay
    [void][Keys]::SetCursorPos($at.X + $x, $at.Y + $y)
    Wait-Events 400
}
function Send-Click {
    foreach ($flags in 2, 4) { [Keys]::mouse_event($flags, 0, 0, 0, [UIntPtr]::Zero); Wait-Events 60 }
}
function Move-Overlay($x, $y) {
    Move-Pointer 150 10
    $at = Get-Overlay
    [Keys]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    foreach ($step in 1..8) {
        [void][Keys]::SetCursorPos($at.X + 150 + ($x - $at.X - 150) * $step / 8, $at.Y + 10 + ($y - $at.Y - 10) * $step / 8)
        Wait-Events 50
    }
    [Keys]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Wait-Events 500
}
function Save-Screen($name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save("$PWD\$name.png")
}

$env:LOQUARA_SOUND = $Sound
$env:LOCALAPPDATA = Join-Path $env:TEMP ([Guid]::NewGuid())
[void](New-Item -ItemType Directory "$env:LOCALAPPDATA\io.loquara.native")
# Or the first start would come before.
'{"languages":["en"]}' | Set-Content "$env:LOCALAPPDATA\io.loquara.native\settings.json"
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
    Send-Escape; Wait-Events 400
    Save-Screen windows-asks
    Send-Shortcut # Also while it asks.
    Wait-Events 3000
    Save-Screen windows-inserted
    "inserted: $($box.Text)"
    "clipboard: $(Get-Clipboard -Raw)"
    if (-not $box.Text.Trim()) { throw 'nothing was inserted' }
    if ((Get-Clipboard -Raw).Trim() -ne 'copied before') { throw 'the clipboard was not given back' }
    Assert (-not (Get-Overlay)) 'still an overlay after the text'
    Assert-Notes 1

    '- a short one goes at once'
    Send-Shortcut; Wait-Events 2000
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    Assert-At (($area.Width - 300) / 2) ($area.Bottom - 76) 300 60
    Send-Escape; Wait-Events 1500
    Assert (-not (Get-Overlay)) 'still an overlay after a short one'
    Assert-Notes 1

    '- a long one can be restored'
    $before = $box.Text.Length
    Send-Shortcut; Wait-Events 6000
    '  nobody presses again'
    Send-Escape; Wait-Events 4000
    '  a key that bounces'
    foreach ($flags in 0, 2, 0, 2, 0, 2) { [Keys]::keybd_event(0x1B, 0, $flags, [UIntPtr]::Zero); Start-Sleep -Milliseconds 20 }
    Wait-Events 4000
    '  a key held down'
    foreach ($repeated in 1..30) { Send-Key 0x1B 0 }
    Send-Key 0x1B 2; Wait-Events 2000
    Assert (Get-Overlay) 'no overlay after all of these'
    Assert ($box.Text.Length -eq $before) 'something was inserted'
    '  twice'
    Send-EscapeTwice; Wait-Events 1000
    Save-Screen windows-discarded
    Move-Pointer 196 30; Send-Click; Wait-Events 3000
    Assert (-not (Get-Overlay)) 'still an overlay after it was restored'
    Assert ($box.Text.Length -gt $before) 'the restored text was not inserted'
    Assert-Notes 2; Assert-Focus

    '- but only for a moment'
    Send-Shortcut; Wait-Events 6000
    Send-EscapeTwice; Wait-Events 7000
    Assert (Get-Overlay) 'no overlay after 7 seconds'
    Wait-Events 2500
    Assert (-not (Get-Overlay)) 'still an overlay after 9 seconds'
    Assert-Notes 2

    '- while the shortcut is held'
    Send-Key 0x11 0; Send-Key 0x20 0; Wait-Events 6000
    Send-EscapeTwice; Wait-Events 1000
    Save-Screen windows-held
    Send-Key 0x20 2; Send-Key 0x11 2; Wait-Events 1000
    Assert (Get-Overlay) 'nothing to restore'
    Wait-Events 8000
    Assert (-not (Get-Overlay)) 'still an overlay after the keys were let go'
    Assert-Notes 2; Assert-Focus

    '- the buttons, and nothing by a click on the body'
    Send-Shortcut; Wait-Events 1000
    Move-Pointer 150 10
    Save-Screen windows-hover
    Send-Click; Wait-Events 1500
    Assert (Get-Overlay) 'no overlay after a click on the body'
    Assert-Notes 2; Assert-Focus
    Move-Pointer 28 30
    Save-Screen windows-hover-discard
    Send-Click; Wait-Events 1500
    Assert (-not (Get-Overlay)) 'still an overlay after the button that discards'
    Assert-Focus

    '- drag'
    Send-Shortcut; Wait-Events 1000
    Move-Overlay 400 300
    Assert-At 250 290 300 60
    Move-Overlay 160 20 # Near the corner.
    Assert-At 16 16 300 60
    Save-Screen windows-dragged
    Wait-Events 4000
    Move-Pointer 272 30; Send-Click; Wait-Events 3000
    Assert (-not (Get-Overlay)) 'still an overlay after the button that finishes'
    Assert-Notes 3; Assert-Focus

    '- another start knows the place, and the size'
    $loquara.Kill(); $loquara.WaitForExit()
    $settings = "$env:LOCALAPPDATA\io.loquara.native\settings.json"
    (Get-Content $settings -Raw).Replace('"overlay_is_small": false', '"overlay_is_small": true') | Set-Content $settings -NoNewline
    $loquara = Start-Process $App --hidden -PassThru
    Wait-Events 3000
    [void][Keys]::SetCursorPos(600, 600)
    Send-Shortcut; Wait-Events 3000
    Assert-At 16 16 148 40
    Save-Screen windows-small
    Move-Pointer 74 5
    Save-Screen windows-small-hover
    [void][Keys]::SetCursorPos(600, 600)
    Wait-Events 3000
    Send-Escape; Wait-Events 400
    Save-Screen windows-small-asks
    Send-Escape; Wait-Events 1000
    Save-Screen windows-small-discarded
    Send-Shortcut; Wait-Events 1000 # A new one by accident.
    Assert-At 16 16 148 40
    Send-Escape; Wait-Events 1500
    Assert (Get-Overlay) 'the one before cannot be restored'
    Wait-Events 8000
    Assert (-not (Get-Overlay)) 'still an overlay after both'
    Assert-Notes 3

    & $App # Asks the running one to show itself.
    Wait-Events 2000
    Save-Screen windows-notes
} finally {
    if (-not $loquara.HasExited) { $loquara.Kill() }
}
