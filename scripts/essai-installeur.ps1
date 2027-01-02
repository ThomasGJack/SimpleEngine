# Essaie l'installeur Windows comme une personne : mise à jour depuis une version publiée, dossier
# avec espace et accents, raccourci unique vers l'accueil, double-clic sur un projet, éditeur resté ouvert,
# désinstallation. Fait pour une machine jetable (GitHub Actions) : le script refuse de tourner si
# SimpleEngine est déjà installé, car les raccourcis et le registre sont communs à toutes les
# installations.
# Usage : pwsh scripts/essai-installeur.ps1 -Setup SimpleEngine-Setup-X.exe -Ancien SimpleEngine-Setup-0.2.0.exe [-Out essais]
param(
    [Parameter(Mandatory = $true)][string]$Setup,
    [Parameter(Mandatory = $true)][string]$Ancien,
    [string]$Out = "essais-installeur"
)
$ErrorActionPreference = "Stop"
$Setup = (Resolve-Path $Setup).Path
$Ancien = (Resolve-Path $Ancien).Path
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SimpleEngine"
$progid = "HKCU:\Software\Classes\SimpleEngine.Project"
$menu = Join-Path ([Environment]::GetFolderPath("Programs")) "SimpleEngine"
$desk = Join-Path ([Environment]::GetFolderPath("Desktop")) "SimpleEngine.lnk"
if ((Test-Path $key) -or (Test-Path $menu) -or (Test-Path $desk)) {
    Write-Host "ECHEC : SimpleEngine est déjà installé ici, l'essai remplacerait ses raccourcis" -ForegroundColor Red
    exit 2
}
# Pas le dossier temporaire : son chemin court (RUNNER~1) ne ressemble pas à celui des processus.
$base = Join-Path $env:USERPROFILE "Essais d'été à Orléans"
if (Test-Path $base) { Write-Host "ECHEC : $base existe déjà" -ForegroundColor Red; exit 2 }
$dir = Join-Path $base "Simple Engine"
$game = Join-Path $base "Mes jeux créés\Pong"
New-Item -ItemType Directory -Force (Split-Path $game) | Out-Null
# Réglages de l'éditeur à part.
$env:SIMPLEENGINE_DATA = Join-Path $base "données"

$script:failed = 0
$lines = [System.Collections.Generic.List[string]]::new()
function Check([string]$what, [bool]$ok, [string]$detail = "") {
    $line = "$(if ($ok) { 'OK   ' } else { 'ECHEC' }) $what$(if ($detail) { " ($detail)" })"
    if (-not $ok) { $script:failed++ }
    $lines.Add($line)
    Write-Host $line -ForegroundColor $(if ($ok) { "Green" } else { "Red" })
}
# L'installeur est une application fenêtrée : ses textes passent par des fichiers.
function Setup([string]$exe, [string[]]$arguments) {
    $o = Join-Path $Out "sortie.txt"; $e = Join-Path $Out "erreur.txt"
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -NoNewWindow `
        -RedirectStandardOutput $o -RedirectStandardError $e
    $null = $p.Handle
    if (-not $p.WaitForExit(600000)) { $p.Kill(); return @{ Code = -1; Text = "bloqué après 10 minutes" } }
    $text = "$(Get-Content -Raw -Encoding utf8 $o)$(Get-Content -Raw -Encoding utf8 $e)".Trim()
    return @{ Code = $p.ExitCode; Text = $text }
}
function Target([string]$lnk) {
    if (-not (Test-Path $lnk)) { return "raccourci absent" }
    return (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath
}
# Programmes lancés depuis l'installation de l'essai, et eux seuls.
function Started([string]$name) {
    @(Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($dir) })
}
function WaitFor([string]$name, [int]$seconds) {
    for ($i = 0; $i -lt $seconds; $i++) {
        $p = Started $name
        if ($p.Count -gt 0) { return $p[0] }
        Start-Sleep 1
    }
}
function Close($p) {
    if ($p -and -not $p.HasExited) { $p.Kill(); $p.WaitForExit(20000) | Out-Null }
    Start-Sleep 2
}
function Photo([string]$name) {
    try {
        Add-Type -AssemblyName System.Drawing, System.Windows.Forms
        $r = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $b = New-Object System.Drawing.Bitmap $r.Width, $r.Height
        [System.Drawing.Graphics]::FromImage($b).CopyFromScreen($r.Location, [System.Drawing.Point]::Empty, $r.Size)
        $b.Save((Join-Path $Out "$name.png"))
    } catch { Write-Host "capture $name impossible : $_" }
}
Add-Type -Namespace Win -Name Mouse -MemberDefinition @"
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
public struct RECT { public int L, T, R, B; }
"@
[Win.Mouse]::SetProcessDPIAware() | Out-Null
# Clic dans la fenêtre de l'accueil, en coordonnées de sa taille d'origine (880 × 560).
function Click($p, [int]$x, [int]$y) {
    $p.Refresh()
    $r = New-Object Win.Mouse+RECT
    [Win.Mouse]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
    $k = ($r.R - $r.L) / 880
    [Win.Mouse]::SetCursorPos($r.L + $x * $k, $r.T + $y * $k) | Out-Null
    Start-Sleep 1
    [Win.Mouse]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200
    [Win.Mouse]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Same([string]$a, [string]$b) {
    (Test-Path -LiteralPath $a) -and (Test-Path -LiteralPath $b) -and
        ((Get-Item -LiteralPath $a).FullName -eq (Get-Item -LiteralPath $b).FullName)
}
$q = "`"$dir`""

# 1. Une version publiée, puis la nouvelle par-dessus.
$r = Setup $Ancien @("--silent", "--dir", $q)
Check "installer la version publiée dans un dossier avec espace et accents" ($r.Code -eq 0) $r.Text
Copy-Item -Recurse (Join-Path $PSScriptRoot "..\examples\pong") $game
$r = Setup $Setup @("--silent", "--dir", $q)
Check "installer la nouvelle version par-dessus" ($r.Code -eq 0) $r.Text
$state = Get-Content -Raw -Encoding utf8 (Join-Path $dir "install.json") | ConvertFrom-Json
$current = $state.current
$exe = Join-Path $dir "versions\$current\bin\editor.exe"
Check "la nouvelle version devient la version courante" (Test-Path $exe) $current
$hub = Join-Path $dir "SimpleEngine Setup.exe"
# Sans elle, image noire ou fermeture sur un PC sans pilote Vulkan (DirectX 12).
$dxc = Join-Path $dir "versions\$current\bin\dxcompiler.dll"
Check "compilateur de shaders DirectX installé" (Test-Path $dxc)

# 2. Raccourcis et registre.
$menuLnk = Join-Path $menu "SimpleEngine.lnk"
foreach ($l in @(@("du bureau", $desk), @("du menu Démarrer", $menuLnk))) {
    $t = Target $l[1]
    Check "raccourci $($l[0]) : il ouvre l'accueil" (Same $t $hub) $t
}
$setupLnk = Join-Path $menu "SimpleEngine Setup.lnk"
Check "un seul raccourci dans le menu Démarrer" (-not (Test-Path $setupLnk))
Check "présent dans Applications installées" ((Test-Path $key) -and (Get-ItemProperty $key).DisplayVersion -eq $current)
Check "fichiers .seproj associés" (Test-Path $progid)
$r = Setup $hub @("--verify")
Check "fichiers intacts" ($r.Code -eq 0) $r.Text

# 3. Mise à jour faite par le hub de la 0.2.1 : il laisse son ancien programme, des raccourcis vers
# l'éditeur et celui de « SimpleEngine Setup ». L'éditeur remet le tout en ordre en s'ouvrant.
Set-Content -LiteralPath $hub "ancien hub"
$shell = New-Object -ComObject WScript.Shell
foreach ($l in @(@($desk, $exe), @($menuLnk, $exe), @($setupLnk, $hub))) {
    $s = $shell.CreateShortcut($l[0]); $s.TargetPath = $l[1]; $s.Save()
}
$json = Join-Path $dir "install.json"
[IO.File]::WriteAllText($json, ((Get-Content -Raw -Encoding utf8 $json) -replace '"one_shortcut": true', '"one_shortcut": false'))
Start-Process $desk
$editor = WaitFor "editor" 30
Start-Sleep 40
$alive = $editor -and -not $editor.HasExited
Check "l'éditeur s'ouvre par un ancien raccourci" ([bool]$alive) $(if ($alive) { $editor.Refresh(); "fenêtre « $($editor.MainWindowTitle) »" } else { "absent ou fermé après 40 s" })
Photo "editeur-ancien-raccourci"
$bundled = Join-Path $dir "versions\$current\bin\simpleengine-setup.exe"
Check "l'éditeur met à jour SimpleEngine Setup" ((Get-FileHash -LiteralPath $hub).Hash -eq (Get-FileHash -LiteralPath $bundled).Hash)
Check "les anciens raccourcis n'en font plus qu'un" ((Same (Target $desk) $hub) -and (Same (Target $menuLnk) $hub) -and -not (Test-Path $setupLnk)) (Target $desk)

# 4. Éditeur ouvert : rien ne doit être cassé.
if ($alive) {
    $r = Setup $Setup @("--silent", "--dir", $q)
    Check "réinstaller pendant que l'éditeur est ouvert : refusé avec un message" ($r.Code -ne 0 -and $r.Text) $r.Text
    $r = Setup $hub @("--verify")
    Check "après ce refus, fichiers intacts" ($r.Code -eq 0) $r.Text
    $r = Setup $hub @("--uninstall", "--silent")
    Check "désinstaller pendant que l'éditeur est ouvert : refusé avec un message" ($r.Code -ne 0 -and $r.Text) $r.Text
    Check "après ce refus, raccourcis toujours là" ((Test-Path $desk) -and (Test-Path $menuLnk) -and (Test-Path $key))
    $r = Setup $hub @("--verify")
    Check "après ce refus, fichiers toujours intacts" ($r.Code -eq 0) $r.Text
    Close $editor
}
# Le raccourci ouvre l'accueil, son bouton ouvre l'éditeur, puis l'accueil se ferme.
$name = [IO.Path]::GetFileNameWithoutExtension($hub)
Start-Process $desk
$window = WaitFor $name 20
Start-Sleep 12
Photo "accueil"
Check "le raccourci ouvre l'accueil, sans lancer l'éditeur" ([bool]($window -and -not $window.HasExited -and (Started "editor").Count -eq 0))
if ($window) { Click $window 200 320 }
Start-Sleep 1
Photo "accueil-ouverture"
$editor = WaitFor "editor" 30
for ($i = 0; $i -lt 90 -and $window -and -not $window.HasExited; $i++) { Start-Sleep 1 }
Check "« Ouvrir SimpleEngine » ouvre l'éditeur et ferme l'accueil" ([bool]($editor -and -not $editor.HasExited -and $window.HasExited)) "$i s"
Photo "accueil-editeur"
Close $editor
Close $window
# Raccourcis perdus et hub ouvert : une réinstallation remet tout en place.
Remove-Item -LiteralPath $desk, $menuLnk
$window = Start-Process $hub -PassThru
Start-Sleep 5
Photo "hub-raccourcis-absents"
$r = Setup $Setup @("--silent", "--dir", $q)
Check "réinstaller, éditeur fermé et SimpleEngine Setup ouvert" ($r.Code -eq 0) $r.Text
Check "les raccourcis perdus sont revenus" ((Test-Path $desk) -and (Test-Path $menuLnk))
Close $window

# Téléchargement depuis le hub, comme une mise à jour : « Installer à côté » de la 0.1.0, dans
# la liste des versions. Les captures montrent l'écran d'avancement.
$window = Start-Process $hub -ArgumentList "--versions" -PassThru
Start-Sleep 12
Photo "hub"
# Rang de la 0.1.0 dans la liste : une ligne de 48 par version stable publiée.
$published = [string[]]@((Invoke-RestMethod "https://api.github.com/repos/ThomasGJack/SimpleEngine/releases?per_page=30") |
    Where-Object { -not $_.prerelease -and -not $_.draft } | ForEach-Object { $_.tag_name })
Click $window 785 (230 + 48 * [Math]::Max(0, [Array]::IndexOf($published, "v0.1.0")))
for ($i = 1; $i -le 6; $i++) { Start-Sleep -Milliseconds 700; Photo "telechargement-$i" }
$there = $false
for ($i = 0; $i -lt 120 -and -not $there; $i++) {
    Start-Sleep 1
    $there = (Get-Content -Raw -Encoding utf8 (Join-Path $dir "install.json") | ConvertFrom-Json).versions.version -contains "0.1.0"
}
Check "télécharger une version depuis SimpleEngine Setup" $there
Start-Sleep 5
Photo "telechargement-fini"
Close $window

# 5. Double-clic sur un projet.
$project = Join-Path $game "pong.seproj"
Invoke-Item -LiteralPath $project
$editor = WaitFor "editor" 30
Start-Sleep 30
$alive = $editor -and -not $editor.HasExited
$title = if ($alive) { $editor.Refresh(); $editor.MainWindowTitle } else { "" }
Check "double-clic sur un .seproj : le projet s'ouvre" ([bool]$alive) $(if ($alive) { "fenêtre « $title »" } else { "absent ou fermé après 30 s" })
Photo "double-clic-projet"
Close $editor

$text = Get-Content -Raw -Encoding utf8 $project
[IO.File]::WriteAllText($project, ($text -replace 'engine = "[^"]*"', 'engine = "9.0.0"'))
Invoke-Item -LiteralPath $project
Start-Sleep 15
$window = WaitFor $name 15
Check "projet d'une version plus récente : une fenêtre l'explique, l'éditeur ne s'ouvre pas" ([bool]($window -and (Started "editor").Count -eq 0))
Photo "projet-trop-recent"
Close $window
foreach ($p in (Started "editor")) { Close $p }

# Machine sans pilote Vulkan dont un antivirus aurait retiré la DLL : un message, pas une image noire.
Rename-Item -LiteralPath $dxc "dxcompiler.retiree"
$env:WGPU_BACKEND = "dx12"
$editor = Start-Process $exe -PassThru
Start-Sleep 20
# Le message est une fenêtre de PowerShell, ouverte par l'éditeur.
$box = Get-Process powershell -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like "SimpleEngine*impossible" }
Check "sans cette DLL, un message l'explique" ([bool]$box) $(if ($box) { "fenêtre « $($box.MainWindowTitle) »" } elseif ($editor.HasExited) { "fermé sans rien dire" } else { "éditeur ouvert" })
Photo "sans-dxc"
Close $box
Close $editor
$env:WGPU_BACKEND = $null
Rename-Item -LiteralPath (Join-Path (Split-Path $dxc) "dxcompiler.retiree") "dxcompiler.dll"

# 6. Une seconde installation ailleurs : retirer la première garde les raccourcis de la seconde.
$second = Join-Path $base "Seconde"
$r = Setup $Setup @("--silent", "--dir", "`"$second`"")
Check "installer dans un second dossier" ($r.Code -eq 0) $r.Text
$r = Setup $hub @("--uninstall", "--silent")
Check "désinstaller" ($r.Code -eq 0) $r.Text
for ($i = 0; $i -lt 30 -and (Test-Path $dir); $i++) { Start-Sleep 1 }
Check "le dossier d'installation a disparu" (-not (Test-Path $dir)) $(if (Test-Path $dir) { (Get-ChildItem -Recurse $dir | Select-Object -First 5 -ExpandProperty FullName) -join ", " })
Check "les raccourcis de l'autre installation restent" ((Target $desk).StartsWith($second)) (Target $desk)
$r = Setup (Join-Path $second "SimpleEngine Setup.exe") @("--uninstall", "--silent")
Check "désinstaller la seconde" ($r.Code -eq 0) $r.Text
Check "raccourcis et registre nettoyés" (-not ((Test-Path $desk) -or (Test-Path $menu) -or (Test-Path $key) -or (Test-Path $progid)))
Check "le projet est toujours là" (Test-Path $project)

$lines | Set-Content -Encoding utf8 (Join-Path $Out "resultat.txt")
Remove-Item -ErrorAction SilentlyContinue (Join-Path $Out "sortie.txt"), (Join-Path $Out "erreur.txt")
Write-Host "$($lines.Count) vérifications, $script:failed en échec"
if ($script:failed -gt 0) { exit 1 }
