#!/usr/bin/env bash
# Guette les essais qui approchent de leur limite (10 minutes) sur une machine Linux de la CI, et
# note ce que fait chacun de leurs fils : un gel rare ne se rejoue pas à la demande.
# Usage : scripts/ci-guet.sh FICHIER [SECONDES] (à lancer à côté des essais, gdb installé)
set -uo pipefail
sortie=$1
limite=${2:-540}
vus=" "
while sleep 10; do
  while read -r pid age processeur commande; do
    case "${commande%% *}" in */target/*/out/*) ;; *) continue ;; esac
    case "$vus" in *" $pid "*) continue ;; esac
    [ "$age" -ge "$limite" ] || continue
    vus="$vus$pid "
    {
      echo "=== $commande : $age s, $processeur % d'un cœur en moyenne, charge $(cut -d' ' -f1-3 /proc/loadavg)"
      top -H -b -n 1 -p "$pid" | sed -n '7,20p'
      sudo -n timeout 60 gdb -p "$pid" -batch -nx -ex "set pagination off" -ex "thread apply all bt 20" 2>&1 \
        | grep -E '^(Thread|#)' | cut -c1-200 | head -400
    } >>"$sortie"
  done < <(ps -eo pid=,etimes=,pcpu=,args= ww)
done
