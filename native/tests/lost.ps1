# What becomes of the words, the clipboard and the keys when something goes wrong:
# tests/lost.ps1 <rehearsal build> <wav>. Goes through all of it, whatever fails on the way.
param([string]$App, [string]$Sound)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Windows.Forms.Primitives, System.ComponentModel.Primitives, System.Drawing.Primitives @'
using System;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public static class Hands {
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool AllowSetForegroundWindow(int process);
    [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
    [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr window, int id);
    public struct Rect { public int Left, Top, Right, Bottom; }
}
// Gets to the clipboard only after a while.
public class SlowBox : TextBox {
    protected override bool ProcessCmdKey(ref Message message, Keys keys) {
        if (keys != (Keys.Control | Keys.V)) return base.ProcessCmdKey(ref message, keys);
        var timer = new Timer { Interval = 700 };
        timer.Tick += (sender, e) => { timer.Dispose(); Paste(); };
        timer.Start();
        return true;
    }
}
'@

$bad = 0
function Wait-Events($milliseconds) {
    $end = [DateTime]::Now.AddMilliseconds($milliseconds)
    while ([DateTime]::Now -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 10 }
}
function Save-Screen($name) {
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save("$PWD\windows-lost-$name.png")
}
function Check($is, $what, $seen) {
    if ($is) { "ok   $what" } else { "LOST $what; seen: $seen"; $script:bad++ }
}
function Press([byte[]]$keys) {
    foreach ($flags in 0, 2) {
        foreach ($key in $keys) { [Hands]::keybd_event($key, 0, $flags, [UIntPtr]::Zero) }
        Wait-Events 60
    }
}
function Send-Shortcut { Press 0x11, 0x20 }
function Send-Escape { Press 0x1B }
function Get-Overlay {
    $window = [Hands]::FindWindow([NullString]::Value, 'Loquara overlay')
    if ($window -eq [IntPtr]::Zero -or -not [Hands]::IsWindowVisible($window)) { return }
    $at = New-Object Hands+Rect
    [void][Hands]::GetWindowRect($window, [ref]$at)
    $at
}
# The button is so far from the right end of the overlay.
function Send-Restore($from = 90) {
    $at = Get-Overlay
    [void][Hands]::SetCursorPos($at.Right - $from, ($at.Top + $at.Bottom) / 2)
    Wait-Events 300
    foreach ($flags in 2, 4) { [Hands]::mouse_event($flags, 0, 0, 0, [UIntPtr]::Zero); Wait-Events 60 }
    [void][Hands]::SetCursorPos(5, 400)
}
function Get-Notes { @(Get-Content $notes -ErrorAction SilentlyContinue | Where-Object { $_ }) }
function Get-Text {
    foreach ($try in 1..10) { try { return [System.Windows.Forms.Clipboard]::GetText() } catch { Wait-Events 50 } }
}
function Start-Loquara { $script:loquara = Start-Process $App --hidden -PassThru; Wait-Events 3000 }
function Stop-Loquara { $loquara.Kill(); $loquara.WaitForExit() }
# The menu in the notification area, by the first letter of a command.
function Send-Tray([byte]$letter) {
    [void][Hands]::AllowSetForegroundWindow($loquara.Id)
    [void][Hands]::PostMessage([Hands]::FindWindow('SlintSystemTrayWindow', [NullString]::Value), 0x8001, [IntPtr]1, [IntPtr]0x205)
    Wait-Events 700
    Save-Screen tray
    Press $letter
}
function Show-Control($control) {
    $form.Controls.Clear()
    $control.Dock = 'Fill'
    $form.Controls.Add($control); $form.Show(); $form.Activate(); [void]$control.Focus()
    Wait-Events 500
    $control
}
function New-Box($more = @{}) { New-Object System.Windows.Forms.TextBox -Property (@{ Multiline = $true; Font = 'Segoe UI,14' } + $more) }
function Send-Dictation($seconds = 4) { Send-Shortcut; Wait-Events ($seconds * 1000); Send-Shortcut; Wait-Events 3000 }

$env:LOQUARA_SOUND = $Sound
$env:LOCALAPPDATA = Join-Path $env:TEMP ([Guid]::NewGuid())
[void](New-Item -ItemType Directory "$env:LOCALAPPDATA\io.loquara.native")
# Or the first start would come before.
'{"languages":["en"]}' | Set-Content "$env:LOCALAPPDATA\io.loquara.native\settings.json"
$notes = "$env:LOCALAPPDATA\io.loquara.native\notes.jsonl"
$form = New-Object System.Windows.Forms.Form -Property @{ Text = 'Other program'; Width = 700; Height = 300; TopMost = $true }
$loquara = Start-Process $App --hidden -PassThru
try {
    foreach ($second in 1..180) {
        if (@(Get-ChildItem $env:LOCALAPPDATA -Recurse -Filter model.tzf.verified).Count -ge 1) { break }
        Start-Sleep 1
    }
    Start-Sleep 3

    '- the clipboard with every kind of content'
    $box = Show-Control (New-Box)
    $content = New-Object System.Windows.Forms.DataObject
    $content.SetText('copied before')
    $content.SetText("Version:0.9`r`nStartHTML:00000097`r`nEndHTML:00000150`r`nStartFragment:00000111`r`nEndFragment:00000136`r`n<html><body><!--StartFragment--><b>copied</b><!--EndFragment--></body></html>", 'Html')
    $content.SetText('{\rtf1 {\b copied} before}', 'Rtf')
    [System.Windows.Forms.Clipboard]::SetDataObject($content, $true)
    Send-Dictation
    Check ($box.Text.Length -gt 20) 'the text arrives' $box.Text
    $formats = [System.Windows.Forms.Clipboard]::GetDataObject().GetFormats($false) -join ', '
    Check ((Get-Text) -eq 'copied before') 'text' (Get-Text)
    Check ([System.Windows.Forms.Clipboard]::GetText('Html') -match '<b>copied</b>') 'formatted text for browsers' $formats
    Check ([System.Windows.Forms.Clipboard]::GetText('Rtf') -match 'copied') 'formatted text for word processors' $formats
    $picture = New-Object System.Drawing.Bitmap 3840, 2160
    $picture.SetPixel(7, 5, [System.Drawing.Color]::FromArgb(255, 10, 200, 30))
    [System.Windows.Forms.Clipboard]::SetImage($picture)
    $box.Clear()
    Send-Dictation
    $back = [System.Windows.Forms.Clipboard]::GetImage()
    Check ($back -and $back.Width -eq 3840 -and $back.GetPixel(7, 5).G -eq 200) 'a large picture' "$back"
    Check ($box.Text.Length -gt 20) 'the text arrives with a picture in the clipboard' $box.Text
    $files = New-Object System.Collections.Specialized.StringCollection
    [void]$files.Add($App); [void]$files.Add($Sound)
    [System.Windows.Forms.Clipboard]::SetFileDropList($files)
    Send-Dictation
    Check ([System.Windows.Forms.Clipboard]::GetFileDropList().Count -eq 2) 'copied files' ([System.Windows.Forms.Clipboard]::GetFileDropList().Count)
    [System.Windows.Forms.Clipboard]::Clear()
    Send-Dictation
    Check (-not (Get-Text)) 'an empty clipboard stays empty' (Get-Text)

    '- a program that is slow to paste'
    Set-Clipboard 'copied before'
    $box = Show-Control (New-Object SlowBox -Property @{ Multiline = $true })
    Send-Dictation
    Check ($box.Text.Length -gt 20 -and $box.Text -notmatch 'copied') 'the new text arrives' $box.Text
    Check ((Get-Text) -eq 'copied before') 'the clipboard comes back' (Get-Text)

    '- nowhere to write'
    foreach ($type in 'ListView', 'Button', 'TreeView') {
        Set-Clipboard 'copied before'
        [void](Show-Control (New-Object System.Windows.Forms.$type))
        Send-Dictation
        Check ((Get-Text).Length -gt 20) "a $type leaves the text in the clipboard" (Get-Text)
        Check (Get-Overlay) "a $type says so" 'no overlay'
    }
    Save-Screen nowhere
    Wait-Events 4000

    '- a password'
    Set-Clipboard 'copied before'
    $before = (Get-Notes).Count
    $box = Show-Control (New-Object System.Windows.Forms.TextBox -Property @{ UseSystemPasswordChar = $true })
    Send-Dictation 3
    Check (-not $box.Text) 'nothing is written into it' $box.Text
    Check ((Get-Notes).Count -eq $before) 'no note' (Get-Notes).Count
    Check ((Get-Text) -eq 'copied before') 'nothing in the clipboard' (Get-Text)
    Save-Screen password
    Wait-Events 5000
    Send-Shortcut; Wait-Events 7000; Send-Shortcut; Wait-Events 1000
    Save-Screen password-long
    Check ((Get-Notes).Count -eq $before) 'no note of a long one' (Get-Notes).Count
    if (Get-Overlay) { Send-Restore 40; Wait-Events 2500 }
    Check ((Get-Notes).Count -eq $before + 1) 'a long one can be restored' (Get-Notes).Count
    Check (-not $box.Text) 'but not into the password' $box.Text
    Wait-Events 5000

    '- a silent microphone'
    $box = Show-Control (New-Box)
    Send-Shortcut; Wait-Events 4000
    Save-Screen listening
    Send-Escape; Wait-Events 1000
    Stop-Loquara
    $wav = [System.IO.File]::ReadAllBytes($Sound)
    $silence = "$env:LOCALAPPDATA\silence.wav"
    [System.IO.File]::WriteAllBytes($silence, $wav[0..43] + (New-Object byte[] 960000))
    $env:LOQUARA_SOUND = $silence
    Start-Loquara
    Send-Shortcut; Wait-Events 3000
    Save-Screen silent
    Send-Shortcut; Wait-Events 6000
    Stop-Loquara
    $env:LOQUARA_SOUND = $Sound

    '- the program ends in the middle'
    Start-Loquara
    $before = (Get-Notes).Count
    Send-Shortcut; Wait-Events 7000
    Stop-Loquara
    Start-Loquara
    Check ((Get-Notes).Count -eq $before + 1) 'the words are a note after a crash' (Get-Notes)[-1]
    "     $((Get-Notes)[-1])"
    Stop-Loquara; Start-Loquara
    Check ((Get-Notes).Count -eq $before + 1) 'but only once' (Get-Notes).Count
    $before = (Get-Notes).Count
    Send-Shortcut; Wait-Events 5000
    Send-Tray 0x51 # Quit
    Check ($loquara.WaitForExit(8000)) 'it quits from its menu' 'still running'
    Check ((Get-Notes).Count -eq $before + 1) 'the words are a note after that' (Get-Notes)[-1]
    if (-not $loquara.HasExited) { Stop-Loquara }

    '- the recognition fails in the middle'
    $env:LOQUARA_FAIL = 5
    Start-Loquara
    $before = (Get-Notes).Count
    Send-Shortcut; Wait-Events 7000
    Save-Screen failed
    Check ((Get-Notes).Count -eq $before + 1) 'the words so far are a note' (Get-Notes)[-1]
    Check ([Hands]::GetForegroundWindow() -eq $form.Handle) 'no window opens' 'another window'
    Stop-Loquara
    $env:LOQUARA_FAIL = $null

    '- the note cannot be saved'
    Start-Loquara
    Set-Clipboard 'copied before'
    $box = Show-Control (New-Box)
    Set-ItemProperty $notes IsReadOnly $true
    Send-Dictation
    Save-Screen not-saved
    Set-ItemProperty $notes IsReadOnly $false
    Check ((Get-Text).Length -gt 20) 'the text stays in the clipboard' (Get-Text)
    Check (Get-Overlay) 'it says so' 'no overlay'
    Wait-Events 5000

    '- paste the last one from the menu'
    Set-Clipboard 'copied before'
    $box.Clear()
    $form.TopMost = $false
    Send-Tray 0x50 # Paste the last note
    Wait-Events 2500
    $form.TopMost = $true
    Check ($box.Text.Length -gt 20) 'it arrives' $box.Text
    Check ((Get-Text) -eq 'copied before') 'the clipboard comes back' (Get-Text)
    Press 0x1B; Press 0x1B

    '- an accidental start after a discarded one'
    [void](Show-Control $box)
    $before = (Get-Notes).Count
    Send-Shortcut; Wait-Events 7000
    Send-Escape; Wait-Events 400; Send-Escape; Wait-Events 1000
    Send-Shortcut; Wait-Events 1500; Send-Escape; Wait-Events 1000
    Save-Screen restore
    Check (Get-Overlay) 'it can still be restored' 'no overlay'
    if (Get-Overlay) { Send-Restore; Wait-Events 2500 }
    Check ((Get-Notes).Count -eq $before + 1) 'and is' (Get-Notes).Count
    Wait-Events 6000

    '- Escape belongs to another program'
    $box.Clear()
    [void][Hands]::RegisterHotKey($form.Handle, 1, 0, 0x1B)
    Send-Shortcut; Wait-Events 6500
    Send-Escape; Wait-Events 500
    Save-Screen escape
    Send-Escape; Wait-Events 500
    Send-Shortcut; Wait-Events 3000
    [void][Hands]::UnregisterHotKey($form.Handle, 1)
    Check ($box.Text.Length -gt 20) 'it discards nothing' $box.Text

    '- begun in the window of Loquara'
    & $App # Asks the running one to show itself.
    Wait-Events 2000
    Send-Shortcut; Wait-Events 1500
    Check (-not (Get-Overlay)) 'its own window is enough' (Get-Overlay)
    $form.Activate(); [void][Hands]::SetForegroundWindow($form.Handle)
    Wait-Events 1500
    Check ([Hands]::GetForegroundWindow() -eq $form.Handle) 'another window is in front' 'it is not'
    Check (Get-Overlay) 'the overlay shows that it listens' 'no overlay'
    Save-Screen left
    Send-Shortcut; Wait-Events 2500
    Stop-Loquara

    '- the window of an administrator'
    Set-Clipboard 'copied before'
    $box.Clear()
    [void](Show-Control $box)
    icacls $env:LOCALAPPDATA /grant "*S-1-5-32-545:(OI)(CI)F" /T /Q | Out-Null
    icacls $env:LOCALAPPDATA /setintegritylevel "(OI)(CI)M" /T /Q | Out-Null
    # A program from such a file may do less than this one.
    $lower = "$env:LOCALAPPDATA\loquara.exe"
    Copy-Item $App $lower
    icacls $lower /setintegritylevel M | Out-Null
    $loquara = Start-Process $lower --hidden -PassThru
    Wait-Events 5000
    $form.Activate(); [void]$box.Focus()
    Send-Dictation
    Save-Screen administrator
    Check (-not $box.Text) 'Windows keeps the keys away' $box.Text
    Check ((Get-Text).Length -gt 20) 'the text waits in the clipboard' (Get-Text)
    Check (Get-Overlay) 'it says so' 'no overlay'
} finally {
    if (-not $loquara.HasExited) { $loquara.Kill() }
}
if ($bad) { throw "$bad of these went wrong" }
