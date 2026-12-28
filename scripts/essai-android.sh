#!/usr/bin/env bash
# Essaie des APK dans un émulateur Android (phase 147) : installe, lance, touche l'écran, passe
# en arrière-plan, revient, puis vérifie que le jeu tourne toujours.
# Usage : scripts/essai-android.sh DOSSIER_APK DOSSIER_CAPTURES [DOSSIER_SERVEUR]
# DOSSIER_SERVEUR : l'exécutable `server`, et un dossier par jeu en ligne avec ses `assets/`.
# Demande le kit Android (ANDROID_HOME) et la virtualisation (KVM).
set -euo pipefail
apks=$1
out=$2
serveurs=${3:-}
mkdir -p "$out"
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
# avdmanager et emulator ne choisissent pas toujours le même dossier par défaut.
export ANDROID_AVD_HOME="$HOME/.android/avd"
mkdir -p "$ANDROID_AVD_HOME"
outils=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
image="system-images;android-34;google_apis;x86_64"

if ! adb get-state >/dev/null 2>&1; then
  { yes 2>/dev/null || true; } | sdkmanager --install "$image" emulator platform-tools | tail -3
  echo no | avdmanager create avd --force --name se --package "$image" --device pixel_6 >/dev/null
  emulator -avd se -no-window -no-audio -no-boot-anim -no-snapshot -accel on -memory 4096 \
    -gpu "${SE_EMU_GPU:-lavapipe}" >"$out/emulateur.txt" 2>&1 &
  if ! timeout 480 bash -c 'until [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d "\r")" = 1 ]; do sleep 2; done'; then
    echo "ÉCHEC : l'émulateur n'a pas démarré"
    tail -60 "$out/emulateur.txt"
    exit 1
  fi
fi
grep -iE "gpu|vulkan|renderer" "$out/emulateur.txt" | head -20 || true
adb shell settings put global window_animation_scale 0
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
# La carte graphique de l'émulateur est simulée par le processeur : un petit écran laisse à une
# scène en 3D le temps de se dessiner.
adb shell wm size 480x854
adb shell wm density 160

# Le jeu a-t-il été déclaré bloqué (« isn't responding ») ? Dit pourquoi, ce qui occupait la machine
# et où en était le fil principal : la fenêtre d'Android peut ensuite fermer le jeu sous un doigt.
blocages() {
  local complet=$1 paquet=$2 trace
  grep -q "ANR in $paquet" "$complet" || return 0
  echo "ATTENTION : Android a déclaré $paquet bloqué"
  grep -A25 "ANR in $paquet" "$complet" | cut -c1-180 | head -60 || true
  { adb root >/dev/null 2>&1 && sleep 3 && adb wait-for-device; } || true
  for trace in $(adb shell "ls /data/anr/ 2>/dev/null" | tr -d '\r'); do
    adb exec-out cat "/data/anr/$trace" >"$out/blocage-$paquet-$trace.txt" || true
    grep -q "Cmd line: $paquet" "$out/blocage-$paquet-$trace.txt" || continue
    echo "--- $trace, fils du jeu"
    sed -n "/Cmd line: $paquet/,/^----- end/p" "$out/blocage-$paquet-$trace.txt" \
      | grep -E '^"|^  (native|at|#)|^    #' | cut -c1-180 | head -200 || true
  done
}

echecs=0
for apk in "$apks"/*.apk; do
  nom=$(basename "$apk" .apk)
  paquet=$("$outils/aapt2" dump packagename "$apk")
  journal="$out/$nom.txt"
  echo "=== $nom ($paquet)"
  adb install -r "$apk"
  # Jeu en ligne : son serveur tourne sur cette machine.
  serveur=
  assets="$serveurs/$(echo "$nom" | tr '[:upper:]' '[:lower:]')/assets"
  if [ -n "$serveurs" ] && [ -d "$assets" ]; then
    "$serveurs/server" --config "$assets"/*.seserver --headless --no-database --no-admin-web \
      --save-dir "$out/$nom-monde" $([ -d "$assets/resources" ] && echo --resources "$assets/resources") \
      >"$out/$nom-serveur.txt" 2>&1 &
    serveur=$!
  fi
  if [ "$nom" = Course ]; then
    # Retour pendant que les modèles se lisent : le jeu s'arrête tout de suite.
    adb logcat -c
    adb shell am start -W -n "$paquet/android.app.NativeActivity" | grep -E "Status|LaunchState"
    dit() { adb logcat -d -s RustStdoutStderr:V | grep -c "$1" || true; }
    for _ in $(seq 60); do [ "$(dit "shaders gardés")" -gt 0 ] && break; sleep 0.5; done
    sleep 2
    adb exec-out screencap -p >"$out/$nom-0-chargement.png"
    [ "$(dit "ouverture 3D")" -eq 0 ] || echo "ATTENTION : $nom a déjà fini de charger, la fermeture n'est pas essayée"
    debut=$(date +%s%N)
    adb shell input keyevent KEYCODE_BACK
    for _ in $(seq 100); do [ -z "$(adb shell pidof "$paquet" || true)" ] && break; sleep 0.1; done
    ms=$((($(date +%s%N) - debut) / 1000000))
    echo "$nom quitté pendant son chargement : arrêté en $ms ms"
    adb logcat -d >"$out/$nom-fermeture.txt"
    blocages "$out/$nom-fermeture.txt" "$paquet"
    if [ "$ms" -gt 4000 ] || grep -q "ANR in $paquet" "$out/$nom-fermeture.txt"; then
      echo "ÉCHEC : $nom attend avant de se fermer pendant son chargement"
      adb logcat -d -s RustStdoutStderr:V | tail -20
      echecs=$((echecs + 1))
      adb shell am force-stop "$paquet"
    fi
  fi
  adb logcat -c
  adb shell am start -W -n "$paquet/android.app.NativeActivity"
  images() { adb logcat -d -s RustStdoutStderr:V | grep -c "FPS — tick" || true; }
  for _ in $(seq 60); do [ "$(images)" -ge 3 ] && break; sleep 2; done
  if [ "$(images)" -eq 0 ]; then
    echo "$nom : aucune image après deux minutes, ce que fait chaque fil :"
    adb root >/dev/null 2>&1 && sleep 3 && adb wait-for-device
    adb shell "debuggerd -b \$(pidof $paquet)" | grep -vE "^ *$" | cut -c1-160 | head -250 || true
    grep -iE "error|fail|fatal|vulkan" "$out/emulateur.txt" | tail -20 || true
  fi
  adb exec-out screencap -p >"$out/$nom-1.png"
  taille=$(adb shell wm size | grep -oE '[0-9]+x[0-9]+' | tail -1)
  # Le jeu est couché : la largeur est le grand côté.
  l=${taille#*x} h=${taille%x*}
  # Un doigt sur chaque moitié, l'un après l'autre.
  doigts() {
    adb shell input swipe $((l / 5)) $((h * 6 / 10)) $((l / 5)) $((h * 3 / 10)) 1500 &
    sleep 1
    adb exec-out screencap -p >"$out/$nom-2-doigt.png"
    wait $!
    adb shell input tap $((l / 2)) $((h / 2))
    sleep 1
  }
  # Course s'ouvre sur un menu : ses boutons sont sous ces doigts, qui attendent la partie.
  if [ "$nom" != Course ]; then doigts; else
    # Le menu du jeu ouvre « Jouer entre amis », dont un bouton mène au serveur du jeu : la partie
    # en ligne prend la même fenêtre.
    adb shell input tap $((h * 250 / 720)) $((h * 452 / 720))
    sleep 4
    adb exec-out screencap -p >"$out/$nom-5-entre-amis.png"
    # Le code d'un ami : le clavier couvre le bas de l'écran, et la ligne tapée se lit au-dessus.
    # Touches du clavier de Google en paysage, en parts de l'écran.
    touche() { adb shell input tap $((l * $1 / 1000)) $((h * $2 / 1000)); sleep 1; }
    touche 500 525
    ouvert() { [ "$(adb shell dumpsys input_method | grep -c "mInputShown=true")" -gt 0 ]; }
    for _ in $(seq 30); do ouvert && break; sleep 1; done
    sleep 3
    adb exec-out screencap -p >"$out/$nom-5b-clavier.png"
    if ouvert; then
      for lettre in "795 680" "95 500" "895 590" "450 680"; do touche $lettre; done
      adb exec-out screencap -p >"$out/$nom-6-saisie.png"
      adb shell dumpsys input_method | grep -oE "mInputShown=\w+|mIsInputViewShown=\w+|mFullscreenMode=\w+" | sort -u || true
      touche 924 770
      adb exec-out screencap -p >"$out/$nom-7-corrige.png"
      adb shell input keyevent KEYCODE_BACK
      sleep 2
      adb exec-out screencap -p >"$out/$nom-8-clavier-ferme.png"
    else
      echo "ÉCHEC : $nom, le clavier ne s'ouvre pas sur un champ de texte"
      echecs=$((echecs + 1))
      adb shell dumpsys input_method | grep -E "mServedView|mCurFocusedWindow|mInputShown|mShowRequested|mShowExplicitly|hintText|inputType|mIsInputViewShown|mWindowVisible" | head -30 || true
      adb logcat -d | grep -iE "InputMethod|ImeTracker" | tail -30 || true
    fi
    adb logcat -d -s RustStdoutStderr:V | grep -E "clavier du|UI :" || true
    adb shell input tap $((l / 2)) $((h * 510 / 720))
    for _ in $(seq 90); do
      adb logcat -d -s RustStdoutStderr:V | grep -q "FPS — tick .* RTT" && break
      sleep 2
    done
    # Le temps que les boutons trouvent leur place à côté du classement et du compteur.
    sleep 8
    adb exec-out screencap -p >"$out/$nom-4-en-ligne.png"
    doigts
  fi
  if [ "$nom" = Arene ]; then
    # Phase 132 : téléphone couché qui tourne vers la droite, un doigt posé sur la zone de visée.
    # Android déduit la pesanteur du gyroscope et de l'accéléromètre : couché d'un coup, sans
    # tourner, le téléphone lui paraît penché pendant plusieurs secondes.
    adb emu sensor set acceleration 9.81:0:0
    sleep 15
    adb exec-out screencap -p >"$out/$nom-4-visee.png"
    adb shell input motionevent DOWN $((l * 6 / 10)) $((h * 4 / 10))
    sleep 2
    adb emu sensor set gyroscope -0.4:0:0
    sleep 2
    adb emu sensor get gyroscope
    adb emu sensor set gyroscope 0:0:0
    sleep 2
    adb shell input motionevent UP $((l * 6 / 10)) $((h * 4 / 10))
    adb exec-out screencap -p >"$out/$nom-5-gyroscope.png"
    adb shell dumpsys sensorservice | grep -iE "gyro|gravity" | cut -c1-200 | head -20 || true
  fi
  avant=$(images)
  processus=$(adb shell pidof "$paquet" || true)
  # Plusieurs allers-retours : une surface rendue au mauvais moment ne casse pas à chaque fois.
  for pause in 3 1 2 1 4; do
    adb shell input keyevent KEYCODE_HOME
    sleep "$pause"
    adb shell am start -W -n "$paquet/android.app.NativeActivity" | grep -E "Status|LaunchState"
    sleep 3
  done
  # Nouvelles images, ou deux minutes au plus.
  for _ in $(seq 60); do [ "$(images)" -gt $((avant + 1)) ] && break; sleep 2; done
  adb exec-out screencap -p >"$out/$nom-3-retour.png"
  apres=$(images)
  vivant=$(adb shell pidof "$paquet" || true)
  # Un réglage du téléphone change : la partie continue, l'activité n'est pas recréée.
  departs() { adb logcat -d -s RustStdoutStderr:V | grep -c "plateforme :" || true; }
  debut=$(departs)
  adb shell settings put system font_scale 1.3
  adb shell cmd uimode night yes >/dev/null
  sleep 6
  adb shell settings put system font_scale 1.0
  if [ "$(departs)" -ne "$debut" ]; then
    echo "ÉCHEC : $nom repart de zéro quand un réglage du téléphone change"
    echecs=$((echecs + 1))
  fi
  adb logcat -d >"$out/$nom-complet.txt"
  adb logcat -d -s RustStdoutStderr:V >"$journal"
  blocages "$out/$nom-complet.txt" "$paquet"
  if grep -q "\[gpu\] erreur" "$journal"; then
    echo "ÉCHEC : $nom, la carte graphique refuse un dessin"
    grep -A12 "\[gpu\] erreur" "$journal" | head -40
    echecs=$((echecs + 1))
  fi
  grep -E " (W|E|F) (vulkan|gfxstream|goldfish|GraphicBuffer|BufferQueue|SurfaceFlinger|RenderEngine|libEGL)" "$out/$nom-complet.txt" | sort -u -k6 | tail -30 || true
  adb shell dumpsys meminfo "$paquet" | grep -E "TOTAL PSS|TOTAL:" || true
  tail -40 "$journal"
  if [ "$vivant" != "$processus" ]; then
    echo "$nom : application fermée en arrière-plan puis relancée ($processus puis $vivant)"
    grep -E "ActivityManager|lowmemorykiller|lmkd|ANR|tombstoned|libc +:|Zygote" "$out/$nom-complet.txt" \
      | grep -E "$paquet|$processus" | tail -30 || true
    grep -E "F DEBUG" "$out/$nom-complet.txt" | cut -c1-200 | tail -60 || true
    echecs=$((echecs + 1))
  fi
  if [ -z "$vivant" ] || [ "$apres" -le "$avant" ]; then
    echo "ÉCHEC : $nom ne tourne plus après le retour (processus « $vivant », $avant puis $apres relevés de FPS)"
    grep -E "FATAL|DEBUG|AndroidRuntime|libsimpleengine|panicked" "$out/$nom-complet.txt" | head -60 || true
    echecs=$((echecs + 1))
  fi
  adb shell am force-stop "$paquet"
  if [ -n "$serveur" ]; then
    grep -E "^[+-] " "$out/$nom-serveur.txt" || true
    tail -3 "$out/$nom-serveur.txt"
    if ! grep -qE "^\+ " "$out/$nom-serveur.txt"; then
      echo "ÉCHEC : $nom n'a pas rejoint son serveur"
      echecs=$((echecs + 1))
    fi
    if ! grep "FPS — tick" "$journal" | tail -1 | grep -q RTT; then
      echo "ÉCHEC : $nom n'est plus en ligne après son retour à l'écran"
      echecs=$((echecs + 1))
    fi
    kill "$serveur" && wait "$serveur" || true
  fi
done
# Le système détruit l'activité dès qu'elle est cachée (réglage lu au démarrage d'Android) : le
# jeu doit s'arrêter seul, sans être déclaré bloqué.
adb root >/dev/null && sleep 3 && adb wait-for-device
adb shell settings put global always_finish_activities 1
sleep 2
adb shell stop
adb shell setprop sys.boot_completed 0
adb shell start
timeout 240 bash -c 'until [ "$(adb shell getprop sys.boot_completed | tr -d "\r")" = 1 ]; do sleep 2; done'
sleep 10
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
for apk in "$apks"/*.apk; do
  nom=$(basename "$apk" .apk)
  paquet=$("$outils/aapt2" dump packagename "$apk")
  echo "=== $nom, activité détruite par le système"
  adb logcat -c
  adb shell am start -W -n "$paquet/android.app.NativeActivity" | grep -E "Status|LaunchState"
  for _ in $(seq 60); do adb logcat -d -s RustStdoutStderr:V | grep -q "FPS — tick" && break; sleep 2; done
  processus=$(adb shell pidof "$paquet" || true)
  adb shell input keyevent KEYCODE_HOME
  for _ in $(seq 10); do [ -z "$(adb shell pidof "$paquet" || true)" ] && break; sleep 1; done
  adb logcat -d -s RustStdoutStderr:V | tail -4
  if [ -z "$processus" ] || [ -n "$(adb shell pidof "$paquet" || true)" ]; then
    echo "ÉCHEC : $nom ne s'arrête pas quand le système détruit son activité (processus « $processus »)"
    adb shell dumpsys activity activities | grep -E "AlwaysFinish|$paquet" | head -12 || true
    adb shell "debuggerd -b \$(pidof $paquet)" | cut -c1-160 | head -20 || true
    echecs=$((echecs + 1))
  fi
done
exit "$echecs"
