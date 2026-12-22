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
  se_sync.py <dossier_data> --roadmap-file F --archive-file A   # + phases terminées archivées
"""
from __future__ import annotations

import json
import os
import re
import sys
import tempfile
import time
import urllib.error
import urllib.request

DEPOT = "ThomasGJack/SimpleEngine"
API = f"https://api.github.com/repos/{DEPOT}"
RAW_ROADMAP = f"https://raw.githubusercontent.com/{DEPOT}/main/ROADMAP.md"
# Phases terminées, sorties de ROADMAP.md depuis le 21 décembre 2026 (absent avant : ancien format).
RAW_ARCHIVE = f"https://raw.githubusercontent.com/{DEPOT}/main/docs/roadmap-archive.md"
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


def vague_ligne(ligne: str) -> dict | None:
    """Une ligne du tableau « ## Ordre » : | nom de la vague | 110, 111, ... |"""
    cases = [c.strip() for c in ligne.strip().strip("|").split("|")]
    if len(cases) < 2 or not cases[1] or set(cases[0]) <= set("-: ") or cases[0].lower() == "vague":
        return None
    numeros = re.findall(r"\d+", re.sub(r"\([^)]*\)", "", cases[1]))
    return {"nom": nettoyer(cases[0]), "phases": numeros} if numeros else None


def roadmap(md: str) -> dict:
    blocs: list[dict] = []
    vagues: list[dict] = []
    phase = None
    section = ""
    horizon = False  # blocs placés sous « # Feuille de route 3 » : à l'horizon, pas commencés
    for ligne in md.splitlines():
        if ligne.startswith("# ") and "feuille de route" in ligne.lower() and blocs:
            horizon = True
            continue
        m = BLOC.match(ligne)
        if m:
            blocs.append({"lettre": m.group(1), "titre": nettoyer(m.group(2)), "phases": [], **({"horizon": True} if horizon else {})})
            phase = None
            continue
        if ligne.startswith("## ") and not blocs:
            section = ligne[3:].strip().lower()
            continue
        if section == "ordre" and ligne.startswith("|") and not blocs:
            v = vague_ligne(ligne)
            if v:
                vagues.append(v)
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
    return {"total": total, "faites": faites, "blocs": blocs, "vagues": vagues}


def cle_phase(p: dict) -> tuple:
    m = re.match(r"(\d+)\s*(bis)?", p["numero"])
    return (int(m.group(1)), 1 if m.group(2) else 0) if m else (10**9, 0)


def fusionner(actuelle: dict, archive: dict | None) -> dict:
    """Réunit ROADMAP.md (phases à faire) et l'archive (phases terminées).

    Les blocs de ROADMAP.md viennent d'abord, dans leur ordre ; un bloc présent
    dans les deux fichiers (même lettre) réunit ses phases, triées par numéro.
    Les blocs seulement archivés suivent. Sans archive : ancien format, inchangé.
    """
    if not archive or not archive["blocs"]:
        return actuelle
    par_lettre = {b["lettre"]: b for b in archive["blocs"]}
    blocs = []
    for b in actuelle["blocs"]:
        ancien = par_lettre.pop(b["lettre"], None)
        if ancien:
            vus = {p["numero"] for p in b["phases"]}
            phases = b["phases"] + [p for p in ancien["phases"] if p["numero"] not in vus]
            b = {**b, "phases": sorted(phases, key=cle_phase)}
        blocs.append(b)
    blocs.extend(par_lettre.values())
    total = sum(len(b["phases"]) for b in blocs)
    faites = sum(1 for b in blocs for p in b["phases"] if p["fait"])
    return {"total": total, "faites": faites, "blocs": blocs, "vagues": actuelle.get("vagues", [])}


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    dossier = sys.argv[1]
    fichier_roadmap = None
    if "--roadmap-file" in sys.argv:
        fichier_roadmap = sys.argv[sys.argv.index("--roadmap-file") + 1]
    fichier_archive = None
    if "--archive-file" in sys.argv:
        fichier_archive = sys.argv[sys.argv.index("--archive-file") + 1]

    erreurs = 0
    maintenant = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())

    try:
        archive_md = None
        if fichier_roadmap:
            with open(fichier_roadmap, encoding="utf-8") as f:
                md = f.read()
            if fichier_archive:
                with open(fichier_archive, encoding="utf-8") as f:
                    archive_md = f.read()
        else:
            md = lire(RAW_ROADMAP, accept="text/plain").decode("utf-8")
            try:
                archive_md = lire(RAW_ARCHIVE, accept="text/plain").decode("utf-8")
            except urllib.error.HTTPError as e:
                if e.code != 404:  # 404 : ancien format, tout est dans ROADMAP.md
                    raise
        r = fusionner(roadmap(md), roadmap(archive_md) if archive_md else None)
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
