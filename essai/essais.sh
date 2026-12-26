#!/bin/bash
# Variantes de la lumière de la pièce de référence, à lancer depuis la racine du clone (Git Bash).
X=target/release/examples
mkdir -p essai/r
run() { # nom, variante, réglages
  SE_TMP_TRACE=essai/v/$2_trace.wgsl SE_TMP_LIGHT=essai/v/$2_light.wgsl $X/banc_piece.exe --what image --size 1920x1080 --samples 16 --settle ${4:-240} --quality high --rooms piece_reference_jour,piece_reference_nuit --set "$3" --png essai/r/$1 | grep -E "FLIP|temps réel|Error" | sed "s/^/$1 /"
}
for v in z a b c e g h i; do run $v $v '{}'; done
run bs b '{"ray_tracing":{"path_stratified":false}}'
run bn b '{"ray_tracing":{"path_cache":false}}'
run b60 b '{}' 60
run a60 a '{}' 60
for v in z a b e; do
  echo "== vitesse $v"
  SE_TMP_TRACE=essai/v/${v}_trace.wgsl SE_TMP_LIGHT=essai/v/${v}_light.wgsl $X/banc_ecart_lumiere.exe --scenes assets/scenes/lumiere/piece_reference_jour.sescene,assets/scenes/lumiere/piece_reference_nuit.sescene --size 1920x1080 --quality high --samples 16 --bounces 32 --frames 240 --settle 60 --start game
done
rm -f essai/r/*/*_reference.png
