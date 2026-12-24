@echo off
setlocal
set "SYS=%SystemRoot%\System32\"
"%SYS%chcp.com" 65001 >nul
title Dernier Virage : rejoindre
cd /d "%~dp0"

rem Programme : a cote de ce fichier (zip), sinon dans le dossier de compilation du PC fixe.
set "BIN=%~dp0"
if not exist "%BIN%client.exe" set "BIN=%~dp0..\..\..\demo-build\target\release\"
if not exist "%BIN%client.exe" (
  echo Programme client.exe introuvable. Extraire tout le zip avant de jouer.
  pause
  exit /b 1
)
rem Port de HEBERGER.bat.
set PORT=5101

echo.
echo   DERNIER VIRAGE : rejoindre la partie d'un autre PC
echo.
echo   L'autre PC doit avoir ouvert HEBERGER.bat, sur le meme reseau.
echo   Recopier l'adresse qu'il affiche, par exemple 192.168.1.20
echo.
set "ESSAIS=0"
:adresse
set /a ESSAIS+=1
if %ESSAIS% gtr 5 exit /b 1
set "ADRESSE="
set /p "ADRESSE=Adresse du PC hote : "
if not defined ADRESSE goto adresse
set "ADRESSE=%ADRESSE:"=%"
if not defined ADRESSE goto adresse
set "ADRESSE=%ADRESSE: =%"
if not defined ADRESSE goto adresse
rem Sans port donne, celui de HEBERGER.bat.
if "%ADRESSE::=%"=="%ADRESSE%" set "ADRESSE=%ADRESSE%:%PORT%"

set "MDP="
set /p "MDP=Mot de passe affiche par l'hote : "
if defined MDP set "MDP=%MDP:"=%"

set "PSEUDO=Joueur"
set /p "PSEUDO=Votre pseudo (Entree : Joueur) : "
set "PSEUDO=%PSEUDO:"=%"

"%BIN%client.exe" --connect "%ADRESSE%" --name "%PSEUDO%" --password "%MDP%" --assets assets --size 1600x900 --title "Dernier Virage" %JOUER_OPTIONS%
if errorlevel 1 (
  echo.
  echo Partie introuvable ou interrompue. Verifier l'adresse et le mot de passe, que les deux PC sont sur le
  echo meme reseau, et que l'hote a accepte la demande du pare-feu Windows.
  pause
)
