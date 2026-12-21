#!/usr/bin/env python3
"""Met à jour les données dynamiques du site se.simplegames.fr.

Lit sur GitHub (dépôt public ThomasGJack/SimpleEngine) :
  - les releases (téléchargements) et les chiffres du dépôt ;
  - ROADMAP.md, découpé en blocs et en phases.
Écrit des fichiers JSON dans le dossier donné (servis tels quels par Caddy) :
  releases.json, depot.json, roadmap.json.

Bibliothèque standard seulement. Écritures atomiques. Si GitHub ne répond pas, les
fichiers existants sont gardés (le site affiche la dernière valeur connue).

Usage :
  se_sync.py <dossier_data>                       # tout, depuis GitHub
  se_sync.py <dossier_data> --roadmap-file F      # feuille de route depuis un fichier local
"""
from __future__ import annotations

import json
import os
import re
import sys
import tempfile
import time
import urllib.request

DEPOT = "ThomasGJack/SimpleEngine"
API = f"https://api.github.com/repos/{DEPOT}"
RAW_ROADMAP = f"https://raw.githubusercontent.com/{DEPOT}/main/ROADMAP.md"
UA = "se-site-sync (+https://se.simplegames.fr)"


def lire(url: str, accept: str = "application/vnd.github+json") -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": accept})
    with urllib.request.urlopen(req, timeout=20) as r:
        return r.read()


def ecrire(dossier: str, nom: str, donnees) -> None:
    os.makedirs(dossier, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=dossier, prefix=f".{nom}.")
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(donnees, f, ensure_ascii=False, separators=(",", ":"))
    os.chmod(tmp, 0o644)
    os.replace(tmp, os.path.join(dossier, nom))


def releases() -> list[dict]:
    brut = json.loads(lire(f"{API}/releases?per_page=15"))
    sortie = []
    for r in brut:
        if r.get("draft"):
            continue
        sortie.append(
            {
                "tag": r.get("tag_name", ""),
                "nom": r.get("name") or r.get("tag_name", ""),
                "date": r.get("published_at") or r.get("created_at"),
                "prerelease": bool(r.get("prerelease")),
                "url": r.get("html_url", ""),
                "notes": (r.get("body") or "")[:6000],
                "fichiers": [
                    {
                        "nom": a.get("name", ""),
                        "taille": a.get("size", 0),
                        "url": a.get("browser_download_url", ""),
                        "telechargements": a.get("download_count", 0),
                    }
                    for a in r.get("assets", [])
                ],
            }
        )
    return sortie


def depot() -> dict:
    d = json.loads(lire(API))
    return {
        "etoiles": d.get("stargazers_count", 0),
        "forks": d.get("forks_count", 0),
        "issues": d.get("open_issues_count", 0),
        "maj": d.get("pushed_at"),
        "description": d.get("description") or "",
    }


BLOC = re.compile(r"^##\s+Bloc\s+([A-Z]+)\s+[—-]\s+(.+?)\s*$")
PHASE = re.compile(r"^###\s+\[( |x|X)\]\s+Phase\s+([0-9]+(?:\s*bis)?)\s+[—-]\s+(.+?)\s*$")
LIVRABLES = re.compile(r"^-\s+\*\*Livrables\s*:\*\*\s*(.+)$")


def nettoyer(texte: str) -> str:
    texte = re.sub(r"\*\(.*?\)\*", "", texte)  # notes en italique entre parenthèses
    texte = texte.replace("**", "").replace("`", "")
    texte = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", texte)
    return re.sub(r"\s+", " ", texte).strip()


def roadmap(md: str) -> dict:
    blocs: list[dict] = []
    phase = None
    for ligne in md.splitlines():
        m = BLOC.match(ligne)
        if m:
            blocs.append({"lettre": m.group(1), "titre": nettoyer(m.group(2)), "phases": []})
            phase = None
            continue
        if ligne.startswith("## ") and blocs:  # « Jalons » ou autre section : fin des blocs
            break
        m = PHASE.match(ligne)
        if m and blocs:
            phase = {
                "numero": m.group(2),
                "titre": nettoyer(m.group(3)),
                "fait": m.group(1).lower() == "x",
                "resume": "",
            }
            blocs[-1]["phases"].append(phase)
            continue
        m = LIVRABLES.match(ligne)
        if m and phase is not None and not phase["resume"]:
            resume = nettoyer(m.group(1))
            phase["resume"] = resume if len(resume) <= 260 else resume[:257].rsplit(" ", 1)[0] + "…"
    total = sum(len(b["phases"]) for b in blocs)
    faites = sum(1 for b in blocs for p in b["phases"] if p["fait"])
    return {"total": total, "faites": faites, "blocs": blocs}


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    dossier = sys.argv[1]
    fichier_roadmap = None
    if "--roadmap-file" in sys.argv:
        fichier_roadmap = sys.argv[sys.argv.index("--roadmap-file") + 1]

    erreurs = 0
    maintenant = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())

    try:
        if fichier_roadmap:
            with open(fichier_roadmap, encoding="utf-8") as f:
                md = f.read()
        else:
            md = lire(RAW_ROADMAP, accept="text/plain").decode("utf-8")
        r = roadmap(md)
        if r["total"] < 10:
            raise ValueError(f"feuille de route suspecte ({r['total']} phases lues)")
        r["lu_le"] = maintenant
        ecrire(dossier, "roadmap.json", r)
        print(f"roadmap : {r['faites']}/{r['total']} phases")
    except Exception as e:  # noqa: BLE001 - on garde l'ancien fichier
        erreurs += 1
        print(f"roadmap : échec ({e})", file=sys.stderr)

    if fichier_roadmap:
        return 1 if erreurs else 0

    for nom, fonction in (("releases.json", releases), ("depot.json", depot)):
        try:
            donnees = fonction()
            ecrire(dossier, nom, {"lu_le": maintenant, "donnees": donnees})
            print(f"{nom} : ok")
        except Exception as e:  # noqa: BLE001
            erreurs += 1
            print(f"{nom} : échec ({e})", file=sys.stderr)
    return 1 if erreurs == 3 else 0


if __name__ == "__main__":
    sys.exit(main())
