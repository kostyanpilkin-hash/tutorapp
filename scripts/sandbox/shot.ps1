# Скриншот окна песочницы (по заголовку с "ПЕСОЧНИЦА") в sandbox\shots\shot-<время>.png
# Запуск: powershell -File scripts/sandbox/shot.ps1
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Win32 {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr hWnd, int nCmdShow);
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
}
"@
$proc = Get-Process | Where-Object { $_.MainWindowTitle -like '*ПЕСОЧНИЦА*' } | Select-Object -First 1
if (-not $proc) { Write-Error 'окно песочницы не найдено'; exit 1 }
[Win32]::ShowWindow($proc.MainWindowHandle, 9) | Out-Null
[Win32]::SetForegroundWindow($proc.MainWindowHandle) | Out-Null
Start-Sleep -Milliseconds 400
$rect = New-Object Win32+RECT
[Win32]::GetWindowRect($proc.MainWindowHandle, [ref]$rect) | Out-Null
$w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
if ($w -le 0 -or $h -le 0) { Write-Error 'окно свёрнуто или невидимо'; exit 1 }
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bmp.Size)
$dir = Join-Path $PSScriptRoot '..\..\sandbox\shots'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$out = Join-Path $dir ("shot-{0:yyyyMMdd-HHmmss}.png" -f (Get-Date))
$bmp.Save($out)
$g.Dispose(); $bmp.Dispose()
Write-Output $out
