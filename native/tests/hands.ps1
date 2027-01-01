# Hands and eyes for tests/welcome.mjs: takes one command per line and answers each with a line.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Hands {
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
    [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr window, int id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect area);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    public struct Rect { public int Left, Top, Right, Bottom; }
}
'@
function Press([byte[]]$keys) {
    foreach ($flags in 0, 2) {
        foreach ($key in $keys) { [Hands]::keybd_event($key, 0, $flags, [UIntPtr]::Zero) }
        Start-Sleep -Milliseconds 60
    }
}
# Windows brings a program to the front when somebody starts it, but not when a test does.
function Show-Loquara {
    $window = (Get-Process loquara | Where-Object MainWindowHandle -ne 0 | Select-Object -Last 1).MainWindowHandle
    $front = [Hands]::GetForegroundWindow()
    if ($front -eq $window) { return 'was there' }
    [void][Hands]::ShowWindow($front, 6)
    Start-Sleep -Milliseconds 500
    $area = New-Object Hands+Rect
    [void][Hands]::GetWindowRect($window, [ref]$area)
    [void][Hands]::SetCursorPos($area.Left + 300, $area.Top + 16)
    foreach ($flags in 2, 4) { [Hands]::mouse_event($flags, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
    [void][Hands]::SetCursorPos(5, 5)
    Start-Sleep -Milliseconds 300
    [Hands]::GetForegroundWindow() -eq $window
}
while ($line = [Console]::In.ReadLine()) {
    $command, $value = $line -split ' ', 2
    $answer = 'done'
    switch ($command) {
        'return' { Press 0x0D }
        'shift-tab' { Press 0x10, 0x09 }
        'shortcut' { Press 0x11, 0x20 }
        'front' { $answer = Show-Loquara }
        'take' { $answer = [Hands]::RegisterHotKey([IntPtr]::Zero, 1, 2, 0x20) }
        'give' { $answer = [Hands]::UnregisterHotKey([IntPtr]::Zero, 1) }
        'overlay' {
            $window = [Hands]::FindWindow([NullString]::Value, 'Loquara overlay')
            $answer = "$($window -ne [IntPtr]::Zero -and [Hands]::IsWindowVisible($window))".ToLower()
        }
        'picture' {
            $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
            $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
            [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
            $picture.Save($value)
        }
    }
    [Console]::Out.WriteLine($answer)
}
