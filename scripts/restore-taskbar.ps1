<#
.SYNOPSIS
    Emergency failsafe script to immediately restore all Windows 11 taskbars and saved work areas.

.DESCRIPTION
    Restores Explorer's saved ABM_SETSTATE (if BloodShard enabled full-height edge-to-edge mode),
    finds the primary taskbar (Shell_TrayWnd) and all secondary monitor taskbars
    (Shell_SecondaryTrayWnd), restores them via Win32 ShowWindow(SW_SHOW), and cleans up
    %LOCALAPPDATA%\BloodShard\taskbar_state.json.

.EXAMPLE
    .\scripts\restore-taskbar.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

if (-not ("BloodShardTaskbarRestoreV5" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

[StructLayout(LayoutKind.Sequential)]
public struct BSRect {
    public int left;
    public int top;
    public int right;
    public int bottom;
}

[StructLayout(LayoutKind.Sequential)]
public struct BSAppBarData {
    public int cbSize;
    public IntPtr hWnd;
    public uint uCallbackMessage;
    public uint uEdge;
    public BSRect rc;
    public IntPtr lParam;
}

public static class BloodShardTaskbarRestoreV5 {
    private const int SW_SHOW = 5;
    private const uint ABM_SETSTATE = 10;

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowW(string lpClassName, string lpWindowName);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowExW(IntPtr hwndParent, IntPtr hwndChildAfter, string lpszClass, string lpszWindow);

    [DllImport("user32.dll")]
    private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    [DllImport("user32.dll")]
    private static extern bool EnableWindow(IntPtr hWnd, bool bEnable);

    [DllImport("user32.dll")]
    private static extern bool InvalidateRect(IntPtr hWnd, IntPtr lpRect, bool bErase);

    [DllImport("user32.dll")]
    private static extern bool UpdateWindow(IntPtr hWnd);

    [DllImport("shell32.dll")]
    private static extern IntPtr SHAppBarMessage(uint dwMessage, ref BSAppBarData pData);

    public static int RestoreAll(int savedAbmState) {
        int count = 0;

        IntPtr primary = FindWindowW("Shell_TrayWnd", null);
        if (primary != IntPtr.Zero) {
            EnableWindow(primary, true);
            if (savedAbmState >= 0) {
                BSAppBarData abd = new BSAppBarData {
                    cbSize = Marshal.SizeOf(typeof(BSAppBarData)),
                    hWnd = primary,
                    lParam = (IntPtr)savedAbmState
                };
                SHAppBarMessage(ABM_SETSTATE, ref abd);
            }
            ShowWindow(primary, SW_SHOW);
            InvalidateRect(primary, IntPtr.Zero, true);
            UpdateWindow(primary);
            count++;
        }

        IntPtr secondary = IntPtr.Zero;
        while (true) {
            secondary = FindWindowExW(IntPtr.Zero, secondary, "Shell_SecondaryTrayWnd", null);
            if (secondary == IntPtr.Zero) {
                break;
            }
            EnableWindow(secondary, true);
            ShowWindow(secondary, SW_SHOW);
            InvalidateRect(secondary, IntPtr.Zero, true);
            UpdateWindow(secondary);
            count++;
        }

        return count;
    }
}
"@
}

$statePath = Join-Path (Join-Path $env:LOCALAPPDATA "BloodShard") "taskbar_state.json"
$savedAbm = -1
if (Test-Path -LiteralPath $statePath) {
    try {
        $json = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
        if ($null -ne $json.saved_abm_state) {
            $savedAbm = [int]$json.saved_abm_state
        }
    } catch { }
}

$restored = [BloodShardTaskbarRestoreV5]::RestoreAll($savedAbm)

$removedState = $false
if (Test-Path -LiteralPath $statePath) {
    Remove-Item -LiteralPath $statePath -Force
    $removedState = $true
}

if ($removedState) {
    Write-Output "Restored $restored Windows taskbar window(s) (abm=$savedAbm); removed $statePath"
} else {
    Write-Output "Restored $restored Windows taskbar window(s) (no taskbar_state.json present)"
}

exit 0
