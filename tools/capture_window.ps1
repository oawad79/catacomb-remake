param(
    [string]$Process = "catacomb-dos",
    [string]$Out = "$env:TEMP\cat-win.bmp"
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WinApi {
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")]
    public static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr h, int cmd);
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    public struct POINT { public int X, Y; }
}
"@

$proc = Get-Process $Process -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $proc) {
    Write-Output "window-not-found"
    exit 1
}
$h = $proc.MainWindowHandle
[void][WinApi]::ShowWindow($h, 9)
[void][WinApi]::SetForegroundWindow($h)
Start-Sleep -Milliseconds 500

$r = New-Object WinApi+RECT
[void][WinApi]::GetClientRect($h, [ref]$r)
$p = New-Object WinApi+POINT
[void][WinApi]::ClientToScreen($h, [ref]$p)
$w = $r.Right - $r.Left
$hh = $r.Bottom - $r.Top
Write-Output "client=${w}x${hh} at $($p.X),$($p.Y)"

$bmp = New-Object System.Drawing.Bitmap $w, $hh
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($p.X, $p.Y, 0, 0, (New-Object System.Drawing.Size $w, $hh))
$g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Bmp)
$bmp.Dispose()
Write-Output "saved=$Out"
