#!/usr/bin/env python3
"""Builds site/public/roadmap-en.json from site/i18n/roadmap-en.tsv.

The English page (/en/) reads the live roadmap (French, refreshed from ROADMAP.md every
15 minutes) and replaces each title or summary with its English version, but only when
the French text is still the one that was translated: each translation carries a short
fingerprint of its French source. A phase that was renamed or added since then shows in
French until roadmap-en.tsv is updated. Nothing is ever shown empty.

Usage (from the repository root):
  python site/i18n/roadmap_en.py roadmap.json [other_roadmap.json ...]
      roadmap.json: the French data as se_sync.py writes it (several files are accepted,
      e.g. the live one and the one built from a branch: every French version is signed).
  python site/i18n/roadmap_en.py --check roadmap.json
      lists what is missing or outdated, writes nothing.
"""
from __future__ import annotations

import json
import os
import re
import sys

ICI = os.path.dirname(os.path.abspath(__file__))
TSV = os.path.join(ICI, "roadmap-en.tsv")
SORTIE = os.path.join(ICI, "..", "public", "roadmap-en.json")


def empreinte(texte: str) -> str:
    """FNV-1a 32 bits on UTF-16 code units, same as empreinte() in app.js."""
    h = 0x811C9DC5
    donnees = texte.encode("utf-16-le")
    for i in range(0, len(donnees), 2):
        h ^= donnees[i] | (donnees[i + 1] << 8)
        h = (h * 0x01000193) & 0xFFFFFFFF
    return format(h, "08x")


def cle_vague(nom: str) -> str:
    m = re.match(r"^\s*(\d+)\s*[—–-]", nom)
    return m.group(1) if m else "encours"


def lire_tsv() -> dict:
    tr = {"V": {}, "B": {}, "P": {}}
    with open(TSV, encoding="utf-8") as f:
        for ligne in f:
            if not ligne.strip() or ligne.startswith("#"):
                continue
            champs = ligne.rstrip("\n").split("\t")
            sorte, cle = champs[0], champs[1].strip()
            tr[sorte][cle] = [c.strip() for c in champs[2:]]
    return tr


def main() -> int:
    args = sys.argv[1:]
    verifier = "--check" in args
    fichiers = [a for a in args if a != "--check"]
    if not fichiers:
        print(__doc__)
        return 2
    tr = lire_tsv()
    sortie = {"vagues": {}, "blocs": {}, "phases": {}}
    manque = []

    def ajouter(table: dict, cle: str, champ: str, anglais: str, francais: str) -> None:
        if not anglais:
            return
        e = table.setdefault(cle, {})
        e[champ] = anglais
        signes = e.setdefault("h" + champ, [])
        h = empreinte(francais)
        if h not in signes:
            signes.append(h)

    for chemin in fichiers:
        with open(chemin, encoding="utf-8") as f:
            r = json.load(f)
        for v in r.get("vagues", []):
            k = cle_vague(v["nom"])
            t = tr["V"].get(k)
            if t:
                ajouter(sortie["vagues"], k, "t", t[0], v["nom"])
            else:
                manque.append(f"V {k} {v['nom']}")
        for b in r["blocs"]:
            t = tr["B"].get(b["lettre"])
            if t:
                ajouter(sortie["blocs"], b["lettre"], "t", t[0], b["titre"])
            else:
                manque.append(f"B {b['lettre']} {b['titre']}")
            for p in b["phases"]:
                t = tr["P"].get(p["numero"])
                if not t:
                    manque.append(f"P {p['numero']} {p['titre']}")
                    continue
                ajouter(sortie["phases"], p["numero"], "t", t[0], p["titre"])
                if p.get("resume") and len(t) > 1 and t[1]:
                    ajouter(sortie["phases"], p["numero"], "r", t[1], p["resume"])

    for ligne in dict.fromkeys(manque):
        print("à traduire :", ligne)
    if verifier:
        return 0
    with open(SORTIE, "w", encoding="utf-8", newline="\n") as f:
        json.dump(sortie, f, ensure_ascii=False, separators=(",", ":"))
        f.write("\n")
    print(f"écrit : {os.path.normpath(SORTIE)} ({len(sortie['phases'])} phases)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
