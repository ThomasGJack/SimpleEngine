@echo off
setlocal
set "SYS=%SystemRoot%\System32\"
"%SYS%chcp.com" 65001 >nul
title Dernier Virage
cd /d "%~dp0"

rem Sur le PC de developpement : la derniere version verifiee, sauf si JOUER_ICI est defini.
set "VERIFIEE=%~dp0..\..\..\demo-build\jouable\JOUER.bat"
if not defined JOUER_ICI if not exist "%~dp0client.exe" if exist "%VERIFIEE%" (
  call "%VERIFIEE%"
  exit /b
)

rem Programmes : a cote de ce fichier (zip), sinon dans le dossier de compilation du PC fixe.
set "BIN=%~dp0"
if not exist "%BIN%client.exe" set "BIN=%~dp0..\..\..\demo-build\target\release\"
if not exist "%BIN%client.exe" (
  echo Programme client.exe introuvable. Extraire tout le zip avant de jouer.
  pause
  exit /b 1
)
set PORT=5100

echo.
echo   DERNIER VIRAGE
echo.
if exist "assets\demo.seserver" echo   1 : la course
if exist "assets\demo.seserver" echo   2 : la carte libre, et ses jeux
echo.
rem La carte libre n'est proposee que si elle est la.
set "CARTE=course"
if not exist "assets\demo.seserver" goto carte_choisie
set "CHOIX=1"
set /p "CHOIX=Votre choix (1 ou 2, Entree : 1) : "
if "%CHOIX:~0,1%"=="2" set "CARTE=demo"
:carte_choisie
echo.
echo   Conduire : Z ou fleche haut, S ou fleche bas, Q et D ou fleches gauche et droite.
if "%CARTE%"=="demo" echo   F : monter dans la voiture la plus proche, ou en descendre.
if "%CARTE%"=="demo" echo   A pied : souris pour regarder, Maj pour courir, Espace pour sauter, 1 a 8 pour les gestes.
echo   Espace : frein a main.   A et E : clignotants.
if "%CARTE%"=="course" echo   R : revenir sur la route.   C : changer de vue.   L : phares.
if "%CARTE%"=="demo" echo   En voiture : V pour changer de vue, C pour les phares, R tenue 1 s pour redresser.
echo.
set "PSEUDO=Joueur"
set /p "PSEUDO=Votre pseudo (Entree : Joueur) : "
set "PSEUDO=%PSEUDO:"=%"

rem Ce serveur-ci seulement est ferme a la fin, par son numero.
set "SRV="
for /f %%i in ('%SYS%WindowsPowerShell\v1.0\powershell.exe -NoProfile -Command "$r = @(); if ($env:CARTE -eq 'demo') { $r = '--resources','zones' }; (Start-Process -FilePath ($env:BIN + 'server.exe') -ArgumentList (@('--config',('assets/' + $env:CARTE + '.seserver'),'--bind','127.0.0.1','--port',$env:PORT,'--no-database','--no-admin-web') + $r) -WindowStyle Minimized -PassThru).Id"') do set "SRV=%%i"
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

"%BIN%client.exe" --connect 127.0.0.1:%PORT% --name "%PSEUDO%" --assets assets --size 1600x900 --title "Dernier Virage" %JOUER_OPTIONS%
if errorlevel 1 pause
"%SYS%taskkill.exe" /pid %SRV% /f >nul 2>&1
