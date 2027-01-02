#!/usr/bin/env python3
"""Partage les essais du workspace entre plusieurs machines, programme d'essai par programme.

    scripts/ci-parts.py 3/10      ce que la part 3 compile et lance, une option de Cargo par ligne
    scripts/ci-parts.py --verifier 10   chaque programme est dans une part et une seule

Assembler les 770 programmes d'essai prend la moitié de la compilation. Chaque machine ne
compile donc que les siens. Les deux premières parts se partagent les essais écrits dans nos
bibliothèques ; les autres, les fichiers `crates/*/tests/*.rs`, répartis selon les durées de
`scripts/ci-durees.txt`. Un fichier absent de cette liste compte comme un essai court.

Le dépôt entier reste sélectionné (`--workspace`) : avec `-p`, Cargo changerait les options des
bibliothèques, et on n'essaierait plus le même moteur.
"""

import json
import pathlib
import subprocess
import sys

RACINE = pathlib.Path(__file__).resolve().parent.parent
# Parts réservées aux essais des bibliothèques et des programmes.
UNITAIRES = 2
# Assembler un programme d'essai, et le lancer quand sa durée est inconnue (secondes).
ASSEMBLAGE = 2.0
INCONNU = 5.0
# `publier` se passe du jeu, sans rien dire, s'il n'est pas construit : `headless` le construit.
ENSEMBLE = [("publier", "headless")]


def noms():
    """Noms des fichiers d'essai que `cargo test --workspace` compile."""
    meta = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked"],
            cwd=RACINE, check=True, capture_output=True, text=True,
        ).stdout
    )
    membres = set(meta["workspace_members"])
    options = {n["id"]: set(n["features"]) for n in meta["resolve"]["nodes"]}
    trouves = set()
    for paquet in meta["packages"]:
        if paquet["id"] not in membres:
            continue
        for cible in paquet["targets"]:
            besoin = set(cible.get("required-features") or [])
            if cible["kind"] == ["test"] and cible["test"] and besoin <= options[paquet["id"]]:
                trouves.add(cible["name"])
    return trouves


def durees():
    """Durée mesurée de chaque fichier d'essai (secondes de machine)."""
    liste = {}
    for ligne in (RACINE / "scripts/ci-durees.txt").read_text(encoding="utf-8").splitlines():
        ligne = ligne.split("#")[0].split()
        if len(ligne) == 2:
            liste[ligne[0]] = float(ligne[1])
    return liste


def repartir(nombre):
    """Listes des fichiers d'essai de chaque part après les parts unitaires."""
    mesures = durees()
    groupes = {nom: [nom] for nom in noms()}
    for a, b in ENSEMBLE:
        if a in groupes and b in groupes:
            groupes[b] += groupes.pop(a)
    poids = {
        chef: sum(ASSEMBLAGE + mesures.get(nom, INCONNU) for nom in groupe)
        for chef, groupe in groupes.items()
    }
    parts = [[0.0, i, []] for i in range(nombre)]
    for chef in sorted(groupes, key=lambda c: (-poids[c], c)):
        part = min(parts)
        part[0] += poids[chef]
        part[2] += groupes[chef]
    return parts


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--verifier":
        total = int(sys.argv[2])
        parts = repartir(total - UNITAIRES)
        vus = [nom for _, _, liste in parts for nom in liste]
        if sorted(vus) != sorted(noms()):
            sys.exit("ERREUR : un fichier d'essai manque ou revient deux fois.")
        for secondes, i, liste in parts:
            print(f"part {i + 1 + UNITAIRES} : {len(liste)} fichiers, {secondes:.0f} s prévues")
        return
    try:
        part, total = (int(n) for n in sys.argv[1].split("/"))
    except (IndexError, ValueError):
        sys.exit("Usage : scripts/ci-parts.py PART/NOMBRE, ou --verifier NOMBRE")
    if not 1 <= part <= total or total <= UNITAIRES:
        sys.exit(f"ERREUR : part {part}/{total} impossible (il en faut plus de {UNITAIRES}).")
    if part <= UNITAIRES:
        print("--lib\n--bins\n--partition\n" f"slice:{part}/{UNITAIRES}")
        return
    liste = repartir(total - UNITAIRES)[part - 1 - UNITAIRES][2]
    print("\n".join(f"--test\n{nom}" for nom in sorted(liste)))


main()
