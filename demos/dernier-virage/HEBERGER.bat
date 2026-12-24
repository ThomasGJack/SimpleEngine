@echo off
setlocal
set "SYS=%SystemRoot%\System32\"
"%SYS%chcp.com" 65001 >nul
title Dernier Virage : heberger
cd /d "%~dp0"

rem Programmes : a cote de ce fichier (zip), sinon dans le dossier de compilation du PC fixe.
set "BIN=%~dp0"
if not exist "%BIN%client.exe" set "BIN=%~dp0..\..\..\demo-build\target\release\"
if not exist "%BIN%client.exe" (
  echo Programme client.exe introuvable. Extraire tout le zip avant de jouer.
  pause
  exit /b 1
)
rem Pas le port de JOUER.bat : sous Windows, deux serveurs pourraient partager le meme.
set PORT=5101

rem Adresse de ce PC, trouvee comme le fait le serveur : il refuse les joueurs qui en visent
rem une autre. Connect sur une socket UDP choisit la carte reseau et n'envoie rien.
set "IP="
for /f %%i in ('%SYS%WindowsPowerShell\v1.0\powershell.exe -NoProfile -Command "try { $u = New-Object Net.Sockets.UdpClient; $u.Connect('8.8.8.8', 53); $u.Client.LocalEndPoint.Address.ToString() } catch { }"') do set "IP=%%i"

echo.
echo   DERNIER VIRAGE : heberger une partie sur le reseau local
echo.
echo   ATTENTION : la partie sera ouverte aux PC de votre reseau qui ont le mot de passe
echo   (port UDP %PORT%). A faire chez soi, pas sur un Wi-Fi public.
echo.
echo   Windows va peut-etre demander une autorisation de pare-feu pour server.exe.
echo   C'est a vous de l'accepter, pour les reseaux prives seulement. En cas de refus, vous
echo   pourrez jouer, mais personne ne pourra vous rejoindre.
echo   Ce programme ne modifie pas le pare-feu.
echo.
echo   Pour jouer seul, fermer cette fenetre et ouvrir JOUER.bat.
echo.
pause
echo.
echo   1 : la course
echo   2 : la carte libre et ses jeux a plusieurs
echo.
set "CARTE=course"
set "CHOIX=1"
set /p "CHOIX=Votre choix (1 ou 2, Entree : 1) : "
if "%CHOIX:~0,1%"=="2" set "CARTE=demo"
echo.
set "PSEUDO=Joueur"
set /p "PSEUDO=Votre pseudo (Entree : Joueur) : "
set "PSEUDO=%PSEUDO:"=%"

rem Fenetre du serveur reduite mais visible : on voit que la partie est ouverte et on peut la
rem fermer. Ce serveur-ci seulement est ferme a la fin, par son numero.
rem Mot de passe a quatre chiffres, nouveau a chaque partie, ecrit dans un reglage a part.
set "MDP="
for /f %%i in ('%SYS%WindowsPowerShell\v1.0\powershell.exe -NoProfile -Command "$m = Get-Random -Minimum 1000 -Maximum 10000; $q = [char]34; $d = (Get-Location).Path + '\assets\'; $t = [IO.File]::ReadAllText($d + $env:CARTE + '.seserver') + [char]10 + '[lobby]' + [char]10 + 'password = ' + $q + $m + $q + [char]10; [IO.File]::WriteAllText($d + 'partie.seserver', $t); $m"') do set "MDP=%%i"
if not defined MDP (
  echo Impossible d'ecrire le reglage de la partie : ranger le jeu dans un dossier modifiable.
  pause
  exit /b 1
)
set "SRV="
for /f %%i in ('%SYS%WindowsPowerShell\v1.0\powershell.exe -NoProfile -Command "$r = @(); if ($env:CARTE -eq 'demo') { $r = '--resources','zones' }; (Start-Process -FilePath ($env:BIN + 'server.exe') -ArgumentList (@('--config','assets/partie.seserver','--bind','0.0.0.0','--port',$env:PORT,'--no-database','--no-admin-web') + $r) -WindowStyle Minimized -PassThru).Id"') do set "SRV=%%i"
if not defined SRV (
  echo Le serveur n'a pas demarre.
  pause
  exit /b 1
)
"%SYS%ping.exe" -n 4 127.0.0.1 >nul
"%SYS%tasklist.exe" /fi "PID eq %SRV%" | "%SYS%find.exe" "%SRV%" >nul
if errorlevel 1 (
  echo Le serveur s'est arrete : une partie est peut-etre deja ouverte sur ce PC.
  pause
  exit /b 1
)

echo.
echo   ==========================================================
echo   PARTIE OUVERTE SUR LE RESEAU LOCAL
if defined IP echo   Adresse a donner aux autres joueurs : %IP%
echo   Mot de passe de cette partie : %MDP%
if not defined IP echo   Adresse de ce PC introuvable : est-il relie au reseau ?
echo   Ils ouvrent REJOINDRE.bat, puis tapent cette adresse et ce mot de passe.
echo   ==========================================================
echo.
echo   Repondre d'abord a la demande du pare-feu, si elle est affichee.
echo   Quand vous quitterez le jeu, la partie se fermera pour tout le monde.
echo.
pause

"%BIN%client.exe" --connect 127.0.0.1:%PORT% --name "%PSEUDO%" --password %MDP% --assets assets --size 1600x900 --title "Dernier Virage" %JOUER_OPTIONS%
if errorlevel 1 pause
"%SYS%taskkill.exe" /pid %SRV% /f >nul 2>&1
