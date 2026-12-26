"""Habille le circuit produit par le moteur : enrobé, herbe, roche, vrais arbres et panneaux.

    python habiller.py [dossier assets]

À lancer après `circuit_dessine` : reprend `models/race/circuit_*.glb` et `terrain_*.glb`, garde leurs formes
(la voiture roule sur le même sol) et remplace leurs matières unies ; puis remplace dans la scène les arbres et
les rochers simples par ceux des autres démos. Demande numpy, scipy et pillow ; rien n'est téléchargé.
"""

import json
import math
import random
import shutil
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import distance_transform_edt, gaussian_filter1d
from scipy.spatial import cKDTree

ICI = Path(__file__).resolve().parent
DEMOS = ICI.parents[1]
DECORS = DEMOS / "dernier-virage/assets/models/decors"
sys.path[:0] = [str(DEMOS / "piste-essais/terrain"), str(DEMOS / "dernier-virage/decors/outils")]

from glb import Glb, Matiere, normales  # noqa: E402
from matieres import bruit, cartes, matiere  # noqa: E402

ASSETS = Path(sys.argv[1]) if len(sys.argv) > 1 else ICI.parent / "assets"
RACE = ASSETS / "models/race"
rnd = random.Random(11)


@matiere("enrobe_circuit", 4.0, taille=1024)
def _enrobe_circuit(n, r):
    """Enrobé de circuit : grain fin, sombre, peu contrasté."""
    from matieres_goudron import _enrobe
    c, h, rugosite = _enrobe(n, r, 4.0)
    moyenne = c.mean((0, 1))
    return (moyenne + (c - moyenne) * .55) * np.array([.72, .72, .74]), h, rugosite


M = {
    "chaussee": Matiere("enrobe", cartes=cartes("enrobe_circuit", 1024)),
    "bas_cote": Matiere("gravier", cartes=cartes("sol_gravier", 1024)),
    "herbe": Matiere("herbe", cartes=cartes("sol_prairie", 1024)),
    "roche": Matiere("roche", cartes=cartes("roche_moussue", 1024)),
    "glissiere": Matiere("glissiere", (.62, .64, .66), .42, .55),
    "poteau": Matiere("poteau", (.40, .41, .42), .6, .4),
    "peinture_blanche": Matiere("peinture_blanche", (.74, .74, .71), .55),
    "peinture_rouge": Matiere("peinture_rouge", (.44, .020, .016), .5),
}


def lire(chemin):
    """Morceaux d'un .glb du moteur : {matière: (sommets, normales, triangles)}."""
    brut = chemin.read_bytes()
    n = struct.unpack("<I", brut[12:16])[0]
    doc, blob = json.loads(brut[20:20 + n]), brut[28 + n:]

    def tableau(i, kind, large):
        a = doc["accessors"][i]
        v = doc["bufferViews"][a["bufferView"]]
        return np.frombuffer(blob, kind, a["count"] * large, v.get("byteOffset", 0) + a.get("byteOffset", 0)).reshape(-1, large)

    out = {}
    for m in doc["meshes"]:
        for p in m["primitives"]:
            mat = doc["materials"][p["material"]]
            out[mat["name"]] = (tableau(p["attributes"]["POSITION"], "<f4", 3).astype(float), tableau(p["attributes"]["NORMAL"], "<f4", 3),
                                tableau(p["indices"], "<u4", 1).reshape(-1, 3).astype(int), mat["pbrMetallicRoughness"])
    return out


def ondes(x, z, taille, graine):
    """Bruit doux de 0 à 1 sur une grille de `taille` mètres."""
    u, v = x / taille + 500, z / taille + 500
    i, j = np.floor(u), np.floor(v)
    a, b = u - i, v - j
    a, b = a * a * (3 - 2 * a), b * b * (3 - 2 * b)

    def tirage(p, q):
        n = np.sin(p * 127.1 + q * 311.7 + graine * 74.7) * 43758.5453
        return n - np.floor(n)

    return (tirage(i, j) * (1 - a) + tirage(i + 1, j) * a) * (1 - b) + (tirage(i, j + 1) * (1 - a) + tirage(i + 1, j + 1) * a) * b


# --- Route -----------------------------------------------------------------------------------
scene = ASSETS / "scenes/course.sescene"
doc = json.loads(scene.read_text())
modele = next(e["components"]["Model3d"]["model"] for e in doc["entities"] if e["components"].get("RacePiece", {}).get("kind") == "route")
empreinte = Path(modele).stem.removeprefix("circuit_")
route, terrain = lire(RACE / f"circuit_{empreinte}.glb"), lire(RACE / f"terrain_{empreinte}.glb")

v, n, t, _ = route["chaussee"]
gauche, droite = v[0::2], v[1::2]                              # le ruban va par paires de sommets
assert len(gauche) == len(droite), "ruban de la chaussée inattendu"
milieu = (gauche + droite) / 2
s = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(milieu, axis=0), axis=1))])
large = np.linalg.norm(droite - gauche, axis=1)
assert .95 < (large / np.median(large)).min(), "ruban de la chaussée inattendu"
travers = (droite - gauche) / large[:, None]
libre = large.min() / 2 - 1.5


def trajectoire():
    """Écart au milieu de la trajectoire de course : une bande élastique tendue entre les bords."""
    e = np.zeros(len(milieu) - 1)
    m, r = milieu[:-1], travers[:-1]
    for _ in range(6000):
        p = m + r * e[:, None]
        cible = (np.roll(p, 1, 0) + np.roll(p, -1, 0)) / 2
        e = np.clip(e + .9 * ((cible - p) * r).sum(1), -libre, libre)
    e = gaussian_filter1d(e, 3, mode="wrap")
    return np.append(e, e[0])


ligne = trajectoire()
k = np.linspace(0, 1, 19)
P = gauche[:, None] + (droite - gauche)[:, None] * k[None, :, None]
u = (k - .5)[None] * large[:, None]
x, z = P[..., 0], P[..., 2]
teinte = .80 + .22 * (.5 * ondes(x, z, 23, 11) + .3 * ondes(x, z, 9, 12) + .2 * ondes(x, z, 4, 13))
gomme = sum(np.exp(-((u - ligne[:, None] - c) / .55) ** 2) for c in (-.8, .8))
teinte *= 1 - .30 * np.minimum(1, gomme) * (.7 + .3 * ondes(x, z, 31, 5))
c = np.stack([teinte] * 3, -1)
uv = np.stack([u, np.repeat(s[:, None], len(k), 1)], -1)
i, j = np.meshgrid(np.arange(len(s) - 1), np.arange(len(k) - 1), indexing="ij")
a = (i * len(k) + j).ravel()
b, d, e = a + 1, a + len(k), a + len(k) + 1
tri = np.concatenate([np.stack([a, b, d], 1), np.stack([b, e, d], 1)])
nn = np.repeat(n[0::2][:, None], len(k), 1).reshape(-1, 3)
f = P.reshape(-1, 3)[tri]
if np.cross(f[:, 1] - f[:, 0], f[:, 2] - f[:, 0])[:, 1].mean() < 0:
    tri = tri[:, ::-1]
piste = Glb()
piste.ajouter("chaussee", M["chaussee"], P.reshape(-1, 3), tri, uv.reshape(-1, 2), c.reshape(-1, 3), nn)
for nom, (v, n, t, pbr) in route.items():
    if nom == "chaussee":
        continue
    m = M.get(nom) or Matiere(nom, tuple(pbr["baseColorFactor"][:3]), pbr["roughnessFactor"], pbr["metallicFactor"])
    couleur = None
    if nom in ("peinture_blanche", "peinture_rouge"):          # peinture usée par les roues
        couleur = np.repeat((.78 + .22 * ondes(v[:, 0], v[:, 2], 3, 4))[:, None], 3, 1)
    piste.ajouter(nom, m, v, t, None, couleur, n)
print("route", round(s[-1]), "m,", piste.ecrire(RACE / f"circuit_{empreinte}.glb"), "triangles")

# --- Terrain ---------------------------------------------------------------------------------
# Loin de la piste, la forêt teinte le sol : l'herbe ne se répète pas jusqu'à l'horizon.
arbre = cKDTree(milieu[:, [0, 2]])


def nuance(v):
    """Teinte de l'herbe : grandes nuances, plus sèche en hauteur, sous-bois sombre au loin."""
    x, z = v[:, 0], v[:, 2]
    k = .5 * ondes(x, z, 71, 1) + .3 * ondes(x, z, 27, 2) + .2 * ondes(x, z, 9, 3)
    c = np.stack([.54 + .24 * k, .70 + .16 * k, .44 + .16 * k], 1)
    loin = np.clip((arbre.query(v[:, [0, 2]])[0] - 60) / 160, 0, 1)[:, None]
    return c * (1 - loin) + np.array([.30, .42, .22]) * (.75 + .5 * k[:, None]) * loin


def raide(v, n, t):
    """Triangles de roche : trop en pente pour l'herbe."""
    return n[t].mean(1)[:, 1] < .80 + .06 * (ondes(*v[t].mean(1)[:, [0, 2]].T, 13, 8) - .5)


sol = Glb()
for nom in ("sol", "horizon"):
    v, n, t, _ = terrain[nom]
    roche = raide(v, n, t)
    sol.ajouter(nom, M["herbe"], v, t[~roche], None, nuance(v), n)
    if roche.any():
        sol.ajouter(nom, M["roche"], v, t[roche], None, np.repeat((.62 + .4 * ondes(v[:, 0], v[:, 2], 37, 9))[:, None], 3, 1), n)
print("terrain", sol.ecrire(RACE / f"terrain_{empreinte}.glb"), "triangles")


# --- Herbe -----------------------------------------------------------------------------------
PAS, LOIN = .5, 62.                                            # mètres par pixel ; au-delà, jamais vue de près
coin = np.floor(milieu[:, [0, 2]].min(0)) - LOIN
taille = np.ceil((milieu[:, [0, 2]].max(0) + LOIN - coin) / PAS).astype(int)


def etaler(v, t, *images):
    """Remplit `images` (tableau, valeurs par sommet ou valeur seule) sous les triangles vus de dessus."""
    q = (v[:, [0, 2]] - coin) / PAS - .5
    for tri in t:
        p = q[tri]
        (x0, z0), (x1, z1) = np.maximum(np.ceil(p.min(0)), 0).astype(int), np.minimum(np.floor(p.max(0)), taille - 1).astype(int)
        (ax, az), (bx, bz), (cx, cz) = p
        aire = (bx - ax) * (cz - az) - (cx - ax) * (bz - az)
        if x1 < x0 or z1 < z0 or abs(aire) < 1e-9:
            continue
        x, z = np.meshgrid(np.arange(x0, x1 + 1), np.arange(z0, z1 + 1))
        b = ((x - ax) * (cz - az) - (cx - ax) * (z - az)) / aire
        c = ((bx - ax) * (z - az) - (x - ax) * (bz - az)) / aire
        dedans = (b >= -1e-6) & (c >= -1e-6) & (b + c <= 1 + 1e-6)
        for image, valeur in images:
            haut = valeur if np.isscalar(valeur) else (valeur[tri[0]] * (1 - b - c) + valeur[tri[1]] * b + valeur[tri[2]] * c)[dedans]
            image[z0:z1 + 1, x0:x1 + 1][dedans] = haut


v, n, t, _ = terrain["sol"]
t = t[arbre.query(v[t].mean(1)[:, [0, 2]])[0] < LOIN + 12]
altitude, nu = np.full(taille[::-1], np.nan), np.zeros(taille[::-1], bool)
etaler(v, t, (altitude, v[:, 1]))
etaler(v, t[raide(v, n, t)], (nu, True))
for nom in ("chaussee", "bas_cote"):
    etaler(route[nom][0], route[nom][2], (nu, True))
z, x = np.mgrid[:taille[1], :taille[0]]
x, z = coin[0] + (x + .5) * PAS, coin[1] + (z + .5) * PAS
loin = arbre.query(np.stack([x, z], -1))[0]
bord = distance_transform_edt(~nu) * PAS                       # l'herbe grignote le gravier par touffes
pousse = np.clip((bord - .2 - .9 * ondes(x, z, 1.7, 31)) / .9, 0, 1) * (.72 + .28 * ondes(x, z, 7, 32)) * (loin < LOIN)
pousse[np.isnan(altitude)] = 0
altitude = np.where(np.isnan(altitude) | (loin > LOIN + 3), np.nanmin(altitude), altitude)
bas, haut_max = float(altitude.min()), float(altitude.max())
code = np.round((altitude - bas) / (haut_max - bas) * 65535).astype(int)
Image.fromarray(np.stack([code >> 8, code & 255, np.round(pousse * 255).astype(int)], -1).astype(np.uint8)).save(RACE / "herbe.png")
milieu_herbe, etendue = coin + taille * PAS / 2, taille * PAS
print("herbe", taille, "pixels,", round(bas, 1), "à", round(haut_max, 1), "m")


# --- Décor -----------------------------------------------------------------------------------
def decor(nom):
    (ASSETS / "models/decors").mkdir(parents=True, exist_ok=True)
    cible = ASSETS / f"models/decors/{nom}.glb"
    if not cible.exists():
        shutil.copyfile(DECORS / f"{nom}.glb", cible)
    return f"models/decors/{nom}.glb"


REMPLACE = {
    "sapin": (("epicea_isole", "epicea_adulte", "bouleau"), .85), "sapin_haut": (("epicea_adulte", "meleze"), 1.0),
    "rocher": (("rocher_1", "rocher_3"), .8), "buisson": (("buisson_1",), 1.0),
}
sommets, _, triangles, _ = terrain["sol"]
haut = sommets[triangles].mean(1)
bosse = cKDTree(haut[:, [0, 2]])
pente = normales(sommets, triangles)[triangles].mean(1)[:, 1]
pris = []
for e in doc["entities"]:
    c = e["components"]
    nom = c.get("Name")
    if nom in REMPLACE and "RacePiece" in c:
        modeles, echelle = REMPLACE[nom]
        c["Model3d"]["model"] = decor(rnd.choice(modeles))
        c["Transform3d"]["scale"] = [round(q * echelle, 2) for q in c["Transform3d"]["scale"]]
        pris.append(c["Transform3d"]["translation"])
numero = max(e["id"] for e in doc["entities"])


def ajouter(nom, **composants):
    global numero
    numero += 1
    doc["entities"].append({"id": numero, "components": {"Name": nom, **composants}})


# La forêt des pentes : des bouquets entiers, posés à la main du générateur (jamais refaits par le moteur).
lo, hi = sommets[:, [0, 2]].min(0) + 6, sommets[:, [0, 2]].max(0) - 6
poses, essais = [], 0
while len(poses) < 620 and essais < 40000:
    essais += 1
    p = np.array([rnd.uniform(lo[0], hi[0]), rnd.uniform(lo[1], hi[1])])
    if arbre.query(p)[0] < 38 or any(abs(p[0] - q[0]) < 8.5 and abs(p[1] - q[1]) < 8.5 for q in poses):
        continue
    if ondes(p[0], p[1], 60, 21) < .33:                        # clairières
        continue
    r = bosse.query(p)[1]
    if pente[r] < .72:
        continue
    taille = round(rnd.uniform(.9, 1.45), 2)
    ajouter("Bouquet", Transform3d={"translation": [round(float(p[0]), 2), round(float(haut[r, 1]) - .4, 2), round(float(p[1]), 2)],
                                    "rotation": [0, rnd.randrange(360), 0], "scale": [taille] * 3},
            Model3d={"model": decor(rnd.choice(("bouquet_epicea_1", "bouquet_epicea_2", "bouquet_fond_1", "bouquet_fond_2", "bouquet_meleze")))})
    poses.append(p)
for e in doc["entities"]:
    c = e["components"]
    if "Environment" in c:
        c["Environment"] |= {"season": "summer", "roughness": .05}
        c["RenderSettings"] = {"exposure": {"compensation": 0.0}}
    if "RaceCamera" in c:
        c["Camera3d"]["near"] = .08
depart = milieu[0]
ajouter("Sonde de reflets", Transform3d={"translation": [round(float(q), 2) for q in depart + [0, 1.4, 0]]}, ReflectionProbe={})
ajouter("Herbe", Transform3d={"translation": [round(float(milieu_herbe[0]), 2), 0, round(float(milieu_herbe[1]), 2)]},
        GrassField={"area": [float(q) for q in etendue], "density": 88, "height": .27, "radius": 55, "color": [.080, .117, .024],
                    "ground": {"map": "models/race/herbe.png", "low": round(bas, 4), "high": round(haut_max, 4)}})
for nom in list(REMPLACE):
    (RACE / f"{nom}.glb").unlink(missing_ok=True)
scene.write_text('{\n"version": ' + str(doc["version"]) + ',\n"entities": [\n' + ",\n".join(
    json.dumps(e, ensure_ascii=False, separators=(",", ":")) for e in doc["entities"]) + "\n]\n}\n")
print(len(doc["entities"]), "entités,", len(poses), "bouquets")
