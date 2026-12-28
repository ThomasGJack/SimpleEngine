# Enregistre une démo / un banc d'essai en MP4 avec le compteur FPS en surimpression.
#
# Lance la démo avec SE_FPS_OVERLAY (titre affiché en haut à gauche), attend sa fenêtre,
# filme cette fenêtre seule par Windows Graphics Capture (filtre ffmpeg gfxcapture, même si
# elle est recouverte par d'autres fenêtres) pendant -Seconds secondes après -Warmup secondes
# de chauffe, puis arrête la démo. Encodage matériel (NVENC, AMF) si disponible, sinon
# libx264. Débit choisi pour rester sous -MaxMegabytes (défaut 18 Mo : sous la limite de
# 25 Mo de Discord et de 20 Mo du dossier de projet).
#
# Exemple :
#   ./scripts/enregistrer_bench.ps1 -Title "Lueur — éclairage global dynamique" `
#       -Out benchs/lueur.mp4 -Exe target/release/examples/lueur.exe `
#       -DemoArgs "--no-vsync","--seconds","60"
param(
    [Parameter(Mandatory)] [string] $Title,
    [Parameter(Mandatory)] [string] $Out,
    [Parameter(Mandatory)] [string] $Exe,
    [string[]] $DemoArgs = @(),
    [string] $WorkDir = (Get-Location).Path,
    [int] $Seconds = 25,
    [int] $Warmup = 4,
    [int] $Fps = 60,
    [int] $MaxMegabytes = 18,
    [int] $WindowTimeout = 120,
    # Taille de la zone de rendu imposée à la fenêtre (vide : taille choisie par la démo).
    [string] $Size = '1920x1080'
)
$ErrorActionPreference = 'Stop'

Add-Type -Namespace SeBench -Name Win -MemberDefinition @'
[System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
public struct RECT { public int Left, Top, Right, Bottom; }
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool GetClientRect(System.IntPtr h, out RECT r);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int cmd);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetWindowPos(System.IntPtr h, System.IntPtr after, int x, int y, int cx, int cy, uint flags);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
'@
[void][SeBench.Win]::SetProcessDPIAware()
# Fenêtre visible du jeu (classe « Window Class » de winit). `MainWindowHandle` donne parfois une
# fenêtre cachée du même processus : la vidéo était alors vide.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SeWindow {
    delegate bool Each(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder name, int size);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    public static IntPtr Of(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint owner;
            GetWindowThreadProcessId(h, out owner);
            if (owner != pid || !IsWindowVisible(h)) return true;
            var name = new StringBuilder(200);
            GetClassName(h, name, 200);
            if (name.ToString() != "Window Class") return true;
            found = h;
            return false;
        }, IntPtr.Zero);
        return found;
    }
}
'@

$ffmpeg = (Get-Command ffmpeg -ErrorAction Stop).Source
$encoders = & $ffmpeg -hide_banner -encoders 2>$null | Out-String
$bitrateK = [int]([math]::Floor($MaxMegabytes * 8 * 1000 / $Seconds * 0.92))
if ($encoders -match 'h264_nvenc') {
    $codec = @('-c:v', 'h264_nvenc', '-preset', 'p6', '-rc', 'cbr', '-b:v', "${bitrateK}k", '-maxrate', "${bitrateK}k", '-bufsize', "$($bitrateK * 2)k")
} elseif ($encoders -match 'h264_amf') {
    $codec = @('-c:v', 'h264_amf', '-quality', 'quality', '-rc', 'cbr', '-b:v', "${bitrateK}k")
} else {
    $codec = @('-c:v', 'libx264', '-preset', 'veryfast', '-b:v', "${bitrateK}k", '-maxrate', "${bitrateK}k", '-bufsize', "$($bitrateK * 2)k")
}

$env:SE_FPS_OVERLAY = $Title
# Sans console séparée : la fenêtre principale du processus est bien celle du rendu.
$log = [IO.Path]::ChangeExtension($Out, '.log')
$dir = Split-Path -Parent $Out
if ($dir) { New-Item -ItemType Directory -Force $dir | Out-Null }
$proc = Start-Process -FilePath $Exe -ArgumentList $DemoArgs -WorkingDirectory $WorkDir -PassThru `
    -NoNewWindow -RedirectStandardOutput $log -RedirectStandardError "$log.err"
try {
    $deadline = (Get-Date).AddSeconds($WindowTimeout)
    do {
        Start-Sleep -Milliseconds 250
        $proc.Refresh()
        if ($proc.HasExited) { throw "la démo s'est arrêtée avant d'ouvrir sa fenêtre (code $($proc.ExitCode))" }
        $h = [SeWindow]::Of($proc.Id)
    } while ($h -eq [IntPtr]::Zero -and (Get-Date) -lt $deadline)
    if ($h -eq [IntPtr]::Zero) { throw "aucune fenêtre après $WindowTimeout s" }
    if ($Size) {
        # Fenêtre restaurée (pas maximisée) puis redimensionnée pour que sa zone de rendu
        # fasse exactement $Size, sans la mettre au premier plan.
        $want = $Size -split 'x' | ForEach-Object { [int]$_ }
        [void][SeBench.Win]::ShowWindow($h, 4)
        Start-Sleep -Milliseconds 300
        $outer = New-Object SeBench.Win+RECT
        $inner = New-Object SeBench.Win+RECT
        [void][SeBench.Win]::GetWindowRect($h, [ref]$outer)
        [void][SeBench.Win]::GetClientRect($h, [ref]$inner)
        $dw = ($outer.Right - $outer.Left) - ($inner.Right - $inner.Left)
        $dh = ($outer.Bottom - $outer.Top) - ($inner.Bottom - $inner.Top)
        [void][SeBench.Win]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, $want[0] + $dw, $want[1] + $dh, 0x0004 -bor 0x0010)
    }
    Start-Sleep -Seconds $Warmup
    $rect = New-Object SeBench.Win+RECT
    [void][SeBench.Win]::GetClientRect($h, [ref]$rect)
    $w = ($rect.Right - $rect.Left) -band -2
    $hgt = ($rect.Bottom - $rect.Top) -band -2
    Write-Host "fenêtre filmée : ${w}x${hgt}, $Seconds s, $bitrateK kb/s"
    if ($w -lt 64 -or $hgt -lt 64) { throw "fenêtre trop petite ou cachée (${w}x${hgt})" }
    $grab = "gfxcapture=hwnd=$($h.ToInt64()):capture_cursor=0:max_framerate=${Fps}"
    $vf = "hwdownload,format=bgra,fps=${Fps},crop=${w}:${hgt}:(in_w-${w})/2:in_h-${hgt},format=yuv420p"
    if ($hgt -gt 1080) { $vf += ',scale=-2:1080' }
    & $ffmpeg -hide_banner -loglevel error -y -f lavfi -i $grab -t $Seconds -vf $vf @codec -movflags +faststart -an $Out
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg a échoué (code $LASTEXITCODE)" }
    $mb = [math]::Round((Get-Item $Out).Length / 1MB, 1)
    Write-Host "écrit : $Out ($mb Mo)"
} finally {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    Remove-Item Env:SE_FPS_OVERLAY -ErrorAction SilentlyContinue
}
