#!/usr/bin/env python3
"""Catalogue des étoiles visibles à l'œil nu (phase 211), à partir de Wikidata (licence CC0).

    python3 tools/ciel/etoiles.py            # interroge Wikidata, environ cinq minutes
    python3 tools/ciel/etoiles.py reponses   # relit les réponses gardées dans ce dossier

Écrit `crates/astro/src/etoiles.csv`, de la plus brillante à la plus faible :
ascension droite et déclinaison (millièmes de degré, équateur de 2000), magnitude et indice de
couleur B−V (centièmes), puis le nom français des étoiles connues.

Pourquoi Wikidata : voir docs/decisions.md, « Soleil, lune et étoiles exacts ».
"""
import collections
import csv
import io
import json
import math
import pathlib
import re
import sys
import time
import urllib.parse
import urllib.request

OUT = pathlib.Path(__file__).resolve().parents[2] / "crates/astro/src/etoiles.csv"
FAINTEST = 6.5
# Amas ouvert, globulaire, ou d'étoiles : Wikidata donne à certains le type de leur chef de file.
CLUSTERS = ["Q11387", "Q11276", "Q168845"]
BANDS = {"V": "Q4892529", "B": "Q6746395", "G": "Q66659648", "K": "Q2520419"}
# Couleurs B−V et V−K des étoiles selon leur type spectral (O5 à M5, par demi-type) : ordres de
# grandeur connus de tout manuel, utiles seulement quand la mesure manque.
TYPES = "OBAFGKM"
COLORS = [
    (-0.33, -0.9), (-0.30, -0.8), (-0.17, -0.45), (0.0, 0.0), (0.15, 0.38), (0.30, 0.75),
    (0.44, 1.1), (0.65, 1.6), (0.86, 2.0), (1.0, 2.3), (1.45, 3.5), (1.58, 4.0), (1.63, 6.0),
]

# Noms français des étoiles connues, avec leur place approchée (degrés) : les libellés de Wikidata
# sont souvent des désignations (« Alpha Leonis A »). Le nom va à la plus brillante des environs.
NAMES = [
    (101.3, -16.7, "Sirius"), (96.0, -52.7, "Canopus"), (219.9, -60.8, "Alpha du Centaure"),
    (213.9, 19.2, "Arcturus"), (279.2, 38.8, "Véga"), (79.2, 46.0, "Capella"),
    (78.6, -8.2, "Rigel"), (114.8, 5.2, "Procyon"), (88.8, 7.4, "Bételgeuse"),
    (24.4, -57.2, "Achernar"), (211.0, -60.4, "Hadar"), (297.7, 8.9, "Altaïr"),
    (186.6, -63.1, "Acrux"), (69.0, 16.5, "Aldébaran"), (247.4, -26.4, "Antarès"),
    (201.3, -11.2, "Spica"), (116.3, 28.0, "Pollux"), (344.4, -29.6, "Fomalhaut"),
    (191.9, -59.7, "Mimosa"), (310.4, 45.3, "Deneb"), (152.1, 12.0, "Régulus"),
    (104.7, -29.0, "Adhara"), (113.6, 31.9, "Castor"), (187.8, -57.1, "Gacrux"),
    (263.4, -37.1, "Shaula"), (81.3, 6.3, "Bellatrix"), (81.6, 28.6, "Elnath"),
    (138.3, -69.7, "Miaplacidus"), (84.1, -1.2, "Alnilam"), (85.2, -1.9, "Alnitak"),
    (83.0, -0.3, "Mintaka"), (86.9, -9.7, "Saïph"), (332.1, -47.0, "Alnair"),
    (193.5, 56.0, "Alioth"), (165.9, 61.8, "Dubhe"), (165.5, 56.4, "Merak"),
    (178.5, 53.7, "Phecda"), (183.9, 57.0, "Megrez"), (201.0, 54.9, "Mizar"),
    (206.9, 49.3, "Alkaïd"), (51.1, 49.9, "Mirfak"), (107.1, -26.4, "Wezen"),
    (276.0, -34.4, "Kaus Australis"), (125.6, -59.5, "Avior"), (264.3, -43.0, "Sargas"),
    (89.9, 44.9, "Menkalinan"), (252.2, -69.0, "Atria"), (99.4, 16.4, "Alhena"),
    (306.4, -56.7, "Peacock"), (95.7, -18.0, "Mirzam"), (141.9, -8.7, "Alphard"),
    (37.95, 89.26, "Polaire"), (31.8, 23.5, "Hamal"), (10.9, -18.0, "Diphda"),
    (283.8, -26.3, "Nunki"), (2.1, 29.1, "Alphératz"), (17.4, 35.6, "Mirach"),
    (263.7, 12.6, "Rasalhague"), (222.7, 74.2, "Kochab"), (47.0, 41.0, "Algol"),
    (177.3, 14.6, "Denebola"), (155.0, 19.8, "Algieba"), (305.6, 40.3, "Sadr"),
    (10.1, 56.5, "Schédar"), (2.3, 59.1, "Caph"), (31.0, 42.3, "Almach"),
    (269.2, 51.5, "Eltanin"), (233.7, 26.7, "Alphecca"), (120.9, -40.0, "Naos"),
    (326.0, 9.9, "Enif"), (346.0, 28.1, "Scheat"), (346.2, 15.2, "Markab"),
    (319.6, 62.6, "Alderamin"), (194.0, 38.3, "Cor Caroli"), (56.9, 24.1, "Alcyone"),
    (292.7, 28.0, "Albireo"), (3.3, 15.2, "Algenib"),
]


def ask(query):
    """Lignes de la réponse ; trois essais, car le service coupe parfois."""
    for attempt in range(3):
        try:
            request = urllib.request.Request(
                "https://query.wikidata.org/sparql",
                data=urllib.parse.urlencode({"query": query}).encode(),
                headers={"User-Agent": "star-catalogue-builder/1.0", "Accept": "text/csv"},
            )
            with urllib.request.urlopen(request, timeout=90) as reply:
                text = reply.read().decode()
            if "TimeoutException" in text:
                raise TimeoutError("requête trop longue pour Wikidata")
            time.sleep(1)
            return list(csv.DictReader(io.StringIO(text)))
        except OSError as error:
            if attempt == 2:
                raise
            print("  nouvel essai :", error)
            time.sleep(10)


def fetch():
    """Toutes les étoiles assez brillantes, puis leurs mesures et leurs types."""
    found = set()

    def slices(band, edges, extra=""):
        for low, high in zip(edges, edges[1:]):
            rows = ask(
                f"""SELECT DISTINCT ?s WHERE {{
                ?m ps:P1215 ?mag . hint:Prior hint:rangeSafe true .
                FILTER(?mag > {low:.2f} && ?mag <= {high:.2f})
                ?m pq:P1227 wd:{BANDS[band]} . ?s p:P1215 ?m ; wdt:P6257 ?ra . {extra} }}"""
            )
            print(f"bande {band}, {low} à {high} : {len(rows)}")
            found.update(r["s"].rsplit("/", 1)[1] for r in rows)

    slices("V", [-2, 3.5, 4.5, 5, 5.4, 5.7, 5.9, 6.1, 6.25, 6.4, FAINTEST + 0.01])
    # Celles dont Wikidata n'a pas l'éclat visible : il sera déduit d'une autre couleur.
    missing = f"FILTER NOT EXISTS {{ ?s p:P1215/pq:P1227 wd:{BANDS['V']} }}"
    slices("G", [-2, 4, 5, 5.7, 6.1, 6.4, 6.6], missing)
    slices("K", [-5, 1, 2.5], missing)

    found = sorted(found)
    data = {"places": [], "mags": [], "types": [], "clusters": []}
    for kind in CLUSTERS:
        data["clusters"] += ask(
            f"SELECT DISTINCT ?s {{ ?s wdt:P31 wd:{kind} ; p:P1215/ps:P1215 ?v FILTER(?v < 7) }}"
        )
    for at in range(0, len(found), 600):
        these = "VALUES ?s { " + " ".join("wd:" + s for s in found[at : at + 600]) + " }"
        print(f"détails {at} à {at + 600} sur {len(found)}")
        data["places"] += ask(f"SELECT ?s ?ra ?dec {{ {these} ?s wdt:P6257 ?ra ; wdt:P6258 ?dec }}")
        data["mags"] += ask(
            f"SELECT ?s ?mag ?band {{ {these} ?s p:P1215 ?m . ?m ps:P1215 ?mag ; pq:P1227 ?band }}"
        )
        data["types"] += ask(f"SELECT ?s ?type {{ {these} ?s wdt:P215 ?type }}")
    return data


def colors_of(spectral):
    """B−V et V−K typiques d'un type spectral ; `None` s'il ne se lit pas."""
    match = re.search(r"([OBAFGKM])(\d(?:\.\d)?)?", spectral)
    if not match:
        return None
    at = TYPES.index(match[1]) + float(match[2] or 5) / 10
    at = min(max((at - 0.5) * 2, 0), len(COLORS) - 1.001)
    low, part = int(at), at - int(at)
    return [a + (b - a) * part for a, b in zip(COLORS[low], COLORS[low + 1])]


def build(data):
    place = {}
    for row in data["places"]:
        place.setdefault(row["s"], (float(row["ra"]), float(row["dec"])))
    mags = collections.defaultdict(lambda: collections.defaultdict(list))
    band_of = {code: band for band, code in BANDS.items()}
    for row in data["mags"]:
        band = band_of.get(row["band"].rsplit("/", 1)[1])
        if band:
            mags[row["s"]][band].append(float(row["mag"]))
    types = {}
    for row in data["types"]:
        types.setdefault(row["s"], row["type"])

    clusters = {row["s"] for row in data["clusters"]}
    stars = []
    for star, (ra, dec) in place.items():
        if star in clusters:
            continue
        # Galaxies, planètes et supernovas n'ont pas de type spectral.
        spectral = colors_of(types.get(star, ""))
        # Une saisie de Wikidata a deux fois la même coordonnée.
        if spectral is None or ra == dec:
            continue
        mag = {band: sorted(values)[len(values) // 2] for band, values in mags[star].items()}
        bv = spectral[0]
        # Gaia (bande G) → V, par la couleur.
        from_g = mag["G"] + 0.02 + 0.25 * max(bv, 0) ** 2 if "G" in mag else None
        if "V" in mag:
            v = mag["V"]
            # Une nova est notée à son maximum : elle ne brille ainsi que quelques jours. Aucune
            # étoile ordinaire n'est à ce point plus brillante en visible qu'en infrarouge.
            if "K" in mag and v < mag["K"] - 1.5:
                continue
            if "B" in mag and -0.5 < mag["B"] - v < 4:
                bv = mag["B"] - v
        elif from_g is not None:
            v = from_g
        elif "K" in mag:
            v = mag["K"] + spectral[1]
            if v > 4.5:
                continue
        else:
            continue
        if v <= FAINTEST:
            stars.append([v, ra % 360, dec, bv])
    stars.sort()
    return without_doubles(stars)


def degrees_apart(a, b):
    """Écart entre deux étoiles proches, en degrés."""
    turn = (a[1] - b[1] + 180) % 360 - 180
    return math.hypot(turn * math.cos(math.radians(a[2])), a[2] - b[2])


def without_doubles(stars):
    """Une étoile double est là plusieurs fois : entière, et par ses composantes. L'œil n'en sépare
    pas les morceaux à moins d'une minute d'arc : seule la plus brillante fiche reste."""
    kept = []
    for star in stars:
        if all(abs(other[2] - star[2]) > 0.02 or degrees_apart(other, star) > 0.02 for other in kept):
            kept.append(star)
    return kept


def names_of(stars):
    """Nom de chaque étoile connue, par rang dans la liste."""
    named = {}
    for ra, dec, name in NAMES:
        close = (at for at, star in enumerate(stars) if degrees_apart(star, (0, ra, dec)) < 0.3)
        at = next(close, None)
        if at is None or at in named or stars[at][0] > 3.6:
            sys.exit(f"{name} : aucune étoile brillante à {ra}, {dec}")
        named[at] = name
    return named


def main():
    if len(sys.argv) > 1:
        folder = pathlib.Path(sys.argv[1])
        keep = folder / "wikidata.json"
        if keep.exists():
            data = json.loads(keep.read_text())
        else:
            data = fetch()
            folder.mkdir(parents=True, exist_ok=True)
            keep.write_text(json.dumps(data))
    else:
        data = fetch()
    stars = build(data)
    lines = []
    names = names_of(stars)
    for at, (v, ra, dec, bv) in enumerate(stars):
        name = names.get(at)
        line = f"{round(ra * 1000) % 360000},{round(dec * 1000)},{round(v * 100)},{round(bv * 100)}"
        lines.append(line + (f",{name}" if name else ""))
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(len(lines), "étoiles")


if __name__ == "__main__":
    main()
