"""Le sol naturel autour du parking, de la station, des chalets et de la ligne de départ.

`sol_prairie` : un seul grand habillage en coordonnées du monde (origine de la carte), posé 1 à 3 cm
au-dessus du terrain, sans collision. Trois couches : herbe rase pleine, terre et gravier découpés
par-dessus. Les couleurs de sommets donnent la teinte à grande échelle ; au bord, elles rejoignent la
couleur cuite du terrain. Un seul modèle, exprès : la caméra y est toujours dedans et le moteur garde
donc le maillage complet (la simplification effacerait les teintes d'une surface plate).

Les autres modèles sont des groupes de plantes et de cailloux de 3 à 7 m, posés aux endroits libres.

Poses : `python decors/modeles/sol.py` écrit `poses/sol.json`.
"""
import functools
import io
import json
import math
import pathlib
import random
import struct
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
import numpy as np  # noqa: E402
from PIL import Image  # noqa: E402
from scipy.ndimage import distance_transform_edt, map_coordinates  # noqa: E402

DECORS = pathlib.Path(__file__).resolve().parents[1]
TERRAINS = DECORS.parent / "assets/terrains"
DALLES = ((-45, -30, 45, 30), (45, -14, 57, 14), (-52, -11, -45, 1))        # x0, z0, x1, z1
BATIMENTS = ("station_boutique", "garage", "buvette", "chalet_grand", "chalet_petit", "abri_bois", "mazot")
CADRE = (-122.0, -84.0, 122.0, 92.0)


# --- Terrain tel qu'il est affiché aujourd'hui (retouches comprises) ---
@functools.cache
def _hauteurs():
    t = json.loads((TERRAINS / "col.seterrain").read_text(encoding="utf8"))
    b, h = t["height_range"]
    return t, np.asarray(Image.open(TERRAINS / t["heights"])).astype(float) / 65535 * (h - b) + b


def sol(x, z):
    """Hauteur sur les triangles mêmes du terrain affiché."""
    t, h = _hauteurs()
    i = (np.asarray(x, float) - t["origin"][0]) / t["resolution"]
    j = (np.asarray(z, float) - t["origin"][1]) / t["resolution"]
    a, b = np.floor(i).astype(int), np.floor(j).astype(int)
    u, v = i - a, j - b
    bas = h[b, a] + (h[b, a + 1] - h[b, a]) * u + (h[b + 1, a] - h[b, a]) * v
    haut = h[b + 1, a + 1] + (h[b + 1, a] - h[b + 1, a + 1]) * (1 - u) + (h[b, a + 1] - h[b + 1, a + 1]) * (1 - v)
    return np.where(u + v <= 1, bas, haut)


def _glb(f):
    """(descripteur, lecture d'un accesseur) d'un .glb."""
    d = pathlib.Path(f).read_bytes()
    n = struct.unpack("<I", d[12:16])[0]
    j, b = json.loads(d[20:20 + n]), d[28 + n:]

    def lit(k):
        a = j["accessors"][k]
        v = j["bufferViews"][a["bufferView"]]
        t = {5126: "<f4", 5125: "<u4", 5123: "<u2", 5121: "u1"}[a["componentType"]]
        c = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
        q = np.frombuffer(b, t, a["count"] * c, v.get("byteOffset", 0) + a.get("byteOffset", 0)).reshape(-1, c)
        return q / np.iinfo(q.dtype).max if a.get("normalized") else q

    def image(k):
        v = j["bufferViews"][j["images"][j["textures"][k]["source"]]["bufferView"]]
        o = v.get("byteOffset", 0)
        return lineaire(np.asarray(Image.open(io.BytesIO(b[o:o + v["byteLength"]])).convert("RGB")) / 255)
    return j, lit, image


def lineaire(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


@functools.cache
def _terrain_cuit():
    """Couleurs moyennes (linéaires) du terrain affiché, tous les 2 m : herbe teintée par sommet de
    `habiller_terrain.py`, ou image unique d'une cuisson simple du moteur."""
    nx, nz = int(CADRE[2] - CADRE[0]) // 2 + 1, int(CADRE[3] - CADRE[1]) // 2 + 1
    g = np.full((nz, nx, 3), np.nan)
    for f in sorted(TERRAINS.glob("col_baked/chunk_*_lod0.glb")):
        cx, cz = (int(v) for v in f.stem.split("_")[1:3])
        x0, z0 = -700 + 200 * cx, -700 + 200 * cz
        if x0 > CADRE[2] or x0 + 200 < CADRE[0] or z0 > CADRE[3] or z0 + 200 < CADRE[1]:
            continue
        j, lit, image = _glb(f)
        prim = j["meshes"][0]["primitives"][0]
        img = image(j["materials"][prim["material"]]["pbrMetallicRoughness"]["baseColorTexture"]["index"])
        p = lit(prim["attributes"]["POSITION"])
        if "COLOR_0" in prim["attributes"]:
            c = lit(prim["attributes"]["COLOR_0"])[:, :3] * img.reshape(-1, 3).mean(0)
        else:
            q = np.stack([(p[:, 2] - z0) / 200 * (img.shape[0] - 1), (p[:, 0] - x0) / 200 * (img.shape[1] - 1)])
            c = np.stack([map_coordinates(img[..., k], q, order=1) for k in range(3)], -1)
        i, k = np.rint((p[:, 2] - CADRE[1]) / 2).astype(int), np.rint((p[:, 0] - CADRE[0]) / 2).astype(int)
        m = (i >= 0) & (i < nz) & (k >= 0) & (k < nx)
        g[i[m], k[m]] = c[m]
    trous = np.isnan(g[..., 0])
    if trous.all():
        return np.tile((0.033, 0.059, 0.0118), (nz, nx, 1))
    i = distance_transform_edt(trous, return_distances=False, return_indices=True)
    return g[i[0], i[1]]


def couleur_terrain(x, z):
    g = _terrain_cuit()
    q = np.stack([(np.asarray(z, float) - CADRE[1]) / 2, (np.asarray(x, float) - CADRE[0]) / 2])
    return np.stack([map_coordinates(g[..., k], q, order=1, mode="nearest") for k in range(3)], -1)


# --- Bruits et distances ---
def lisse(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def bruit(x, z, periode, graine=0, octaves=2):
    """Bruit de valeurs lissé, de 0 à 1, sur le plan."""
    forme = np.shape(x)
    s, total, x, z = 0.0, 0.0, np.ravel(np.asarray(x, float)), np.ravel(np.asarray(z, float))
    for o in range(octaves):
        g = np.random.default_rng([graine, o]).random((256, 256))
        p, k = periode / 2 ** o, 0.5 ** o
        # Tourné d'une octave à l'autre : pas de grille visible.
        a = 0.6 + 1.1 * o + graine
        u, v = (x * math.cos(a) - z * math.sin(a)) / p + 100, (x * math.sin(a) + z * math.cos(a)) / p + 100
        s = s + k * map_coordinates(g, np.stack([v, u]), order=2, mode="grid-wrap")
        total += k
    return np.clip(0.5 + (s / total - 0.5) * 1.45, 0, 1).reshape(forme)


def boite(x, z, x0, z0, x1, z1):
    """Distance signée à un rectangle : négative dedans."""
    dx, dz = np.maximum(x0 - x, x - x1), np.maximum(z0 - z, z - z1)
    return np.hypot(np.maximum(dx, 0), np.maximum(dz, 0)) + np.minimum(np.maximum(dx, dz), 0)


def _signee(masque):
    """Distance signée (m) au bord d'un masque au pas de 0,25 m."""
    return (distance_transform_edt(~masque) - distance_transform_edt(masque)) * 0.25


def _lit(carte, x, z):
    x, z = np.broadcast_arrays(np.asarray(x, float), np.asarray(z, float))
    q = np.stack([(z.ravel() - CADRE[1]) * 4, (x.ravel() - CADRE[0]) * 4])
    return map_coordinates(carte, q, order=1, mode="nearest").reshape(x.shape)


def _quadrille():
    return np.meshgrid(np.arange(CADRE[0], CADRE[2] + 0.1, 0.25), np.arange(CADRE[1], CADRE[3] + 0.1, 0.25))


@functools.cache
def _carte_dalle():
    gx, gz = _quadrille()
    return _signee(np.minimum.reduce([boite(gx, gz, *d) for d in DALLES]) < 1e-6)


def d_dalle(x, z):
    return _lit(_carte_dalle(), x, z)


@functools.cache
def _poses(nom):
    f = DECORS / f"poses/{nom}.json"
    return json.loads(f.read_text(encoding="utf8")) if f.exists() else []


@functools.cache
def _fiche(nom):
    return json.loads((DECORS / f"fiches/{nom}.json").read_text(encoding="utf8"))


@functools.cache
def emprises(marge=140):
    """(modèle, x, z, lacet, x0, z0, x1, z1) de tout ce qui est posé dans la zone."""
    r = []
    for famille in ("station", "chalets", "mobilier", "rochers", "vegetation"):
        for p in _poses(famille):
            if "modele" not in p or "guirlande_10m" in p["modele"]:
                continue
            x, _, z = p["position"]
            if abs(x) < marge and -95 < z < 110:
                f, e = _fiche(p["modele"]), p.get("echelle", 1)
                r.append((p["modele"], x, z, math.radians(p.get("lacet", 0)), f["bas"][0] * e, f["bas"][2] * e, f["haut"][0] * e, f["haut"][2] * e))
    return r


def d_objet(x, z, o):
    _, px, pz, a, x0, z0, x1, z1 = o
    dx, dz = np.asarray(x, float) - px, np.asarray(z, float) - pz
    return boite(dx * math.cos(a) - dz * math.sin(a), dx * math.sin(a) + dz * math.cos(a), x0, z0, x1, z1)


def d_batiments(x, z):
    return np.minimum.reduce([d_objet(x, z, o) for o in emprises() if o[0] in BATIMENTS])


@functools.cache
def _carte_route():
    """Là où la route et l'accès (accotements de gravier compris) sortent de terre, d'après leurs modèles."""
    gx, _ = _quadrille()
    masque = np.zeros(gx.shape, bool)
    for p in _poses("route"):
        if not p.get("modele", "").startswith("route_") or abs(p["position"][0]) > 170 or p["position"][2] < -125:
            continue
        j, lit, _ = _glb(DECORS.parent / f"assets/models/decors/{p['modele']}.glb")
        for prim in j["meshes"][0]["primitives"]:
            s, t = lit(prim["attributes"]["POSITION"]) + np.array(p["position"]), lit(prim["indices"]).reshape(-1, 3)
            a, b, c = (s[t[:, k]] for k in range(3))
            n = np.ceil(np.maximum.reduce([np.linalg.norm(b - a, axis=1), np.linalg.norm(c - a, axis=1), np.linalg.norm(c - b, axis=1)]) / 0.2)
            for k in np.unique(n):
                m, k = n == k, int(k)
                u, v = np.meshgrid(np.arange(k + 1) / k, np.arange(k + 1) / k)
                garde = u + v <= 1.0001
                u, v = u[garde][:, None, None], v[garde][:, None, None]
                q = (a[m] + (b[m] - a[m]) * u + (c[m] - a[m]) * v).reshape(-1, 3)
                q = q[(q[:, 0] > CADRE[0]) & (q[:, 0] < CADRE[2]) & (q[:, 2] > CADRE[1]) & (q[:, 2] < CADRE[3])]
                q = q[q[:, 1] > sol(q[:, 0], q[:, 2]) + 0.02]
                masque[np.rint((q[:, 2] - CADRE[1]) * 4).astype(int), np.rint((q[:, 0] - CADRE[0]) * 4).astype(int)] = True
    return _signee(masque)


def d_route(x, z):
    """Distance au bord visible de la route et de l'accès ; négative dessus."""
    return _lit(_carte_route(), x, z)


def d_ligne(x, z, pts):
    """Distance à une ligne brisée adoucie, et côté (signe) pour les ornières."""
    pts = np.array(pts, float)
    for _ in range(3):                                  # Chaikin
        q = np.empty((2 * len(pts), 2))
        q[0], q[-1] = pts[0], pts[-1]
        q[1:-1:2], q[2:-1:2] = pts[:-1] * 0.75 + pts[1:] * 0.25, pts[:-1] * 0.25 + pts[1:] * 0.75
        pts = q
    d = np.full(np.shape(x), 1e9)
    for a, b in zip(pts[:-1], pts[1:]):
        v = b - a
        t = np.clip(((x - a[0]) * v[0] + (z - a[1]) * v[1]) / max(v @ v, 1e-9), 0, 1)
        d = np.minimum(d, np.hypot(x - a[0] - t * v[0], z - a[1] - t * v[1]))
    return d


# Chemin de terre à deux ornières (largeur entre roues 1,5 m), puis sentiers à pied (demi-largeur).
CHEMIN = [(-24, 29.5), (-24.5, 36), (-27, 42), (-31, 47), (-33.5, 52), (-33.2, 56)]
SENTIERS = [
    ([(-33, 53), (-36.5, 54.8), (-41, 55.8), (-46, 55.8), (-51, 60), (-53.5, 66), (-52, 70.5)], 0.55),
    ([(-29, 45), (-22, 52), (-17, 60), (-13.5, 69)], 0.5),
    ([(-13.5, 69), (-18, 70.5), (-20.6, 73)], 0.4),
    ([(37, 29.5), (39, 38), (41, 48), (42.5, 58), (43.5, 61.5)], 0.6),
    ([(43, 60), (47.5, 61.2), (51, 62)], 0.45),
    ([(24.5, -29.5), (23.5, -36), (20.5, -43), (18, -50)], 0.6),
    ([(-24.5, -29.5), (-24, -38), (-22, -50.5)], 0.45),
    ([(12.6, 29.5), (11.5, 32), (12.3, 37.2), (17.5, 38.2), (21.5, 38)], 0.6),
    ([(-46, 56), (-48, 48), (-49, 34), (-48.5, 20), (-50, 6)], 0.4),
    ([(57.5, 11), (62, 9), (68, 7.5), (69.5, 0), (68, -7), (58, -9)], 0.7),
    ([(-52.5, 3.2), (-60, 4.2), (-68, 3), (-69, -4)], 0.8),
    ([(32, 35), (36, 37), (39.5, 40)], 0.4),
]


def couvertures(x, z):
    """Part de terre et de gravier (0 à 1) en chaque point."""
    x, z = np.asarray(x, float), np.asarray(z, float)
    dalle, bat, route = d_dalle(x, z), d_batiments(x, z), d_route(x, z)
    fin, moy, gros = bruit(x, z, 1.6, 1), bruit(x, z, 5.5, 2), bruit(x, z, 21, 3, 3)
    ondule = lambda d, a: d + (fin - 0.5) * a + (moy - 0.5) * a
    terre = 0.95 * lisse(0.75, 0.84, 0.55 * gros + 0.33 * moy + 0.12 * fin)          # plaques nues
    for h in HERBES:
        terre = terre * lisse(0.0, 5.0, boite(x, z, *h[1]))
    # Sentiers.
    c = ondule(d_ligne(x, z, CHEMIN), 0.35)
    terre = np.maximum(terre, 1.0 * lisse(0.50, 0.18, np.abs(c - 0.78)) * lisse(0.2, 0.42, moy + 0.25))
    terre = np.maximum(terre, 0.55 * lisse(1.9, 0.9, c) * fin)
    for pts, l in SENTIERS:
        d = ondule(d_ligne(x, z, pts), 0.6)
        terre = np.maximum(terre, lisse(l + 0.55, l - 0.15, d) * (0.62 + 0.5 * moy))
    # Pied des murs, abords usés.
    terre = np.maximum(terre, 0.95 * lisse(1.5, 0.35, ondule(bat, 1.3)))
    fontaines = np.minimum.reduce([d_objet(x, z, o) for o in emprises() if o[0] in ("fontaine_bois", "bucher_pile")])
    terre = np.maximum(terre, 0.95 * lisse(1.7, 0.5, ondule(fontaines, 1.4)))
    # Derrière la bande de gravier du goudron, terre mêlée d'herbe.
    recul = 0.2 + 2.0 * bruit(x, z, 7, 5) ** 1.5
    terre = np.maximum(terre, 0.92 * lisse(recul + 0.9, recul - 0.4, ondule(dalle, 0.7)))
    terre = np.maximum(terre, 0.9 * lisse(1.7, 0.3, ondule(route, 1.4)) * (0.4 + 0.9 * moy))
    # Public de la ligne de départ : herbe usée le long de la route.
    foule = lisse(16, 9, np.abs(x - 20)) * np.maximum(lisse(7.0, 2.5, ondule(route, 3)), 0)
    terre = np.maximum(terre, foule * (0.35 + 0.8 * moy))
    # Terrasse de la buvette et tour de la station : gravier.
    terrasse = ondule(np.minimum(boite(x, z, 22.4, 29, 33.2, 37.4), boite(x, z, 13.2, 29, 23, 31.4)), 1.0)
    grav = 0.96 * lisse(0.9, -0.3, terrasse)
    terre = np.maximum(terre, lisse(1.9, 0.2, terrasse))
    abords = ondule(np.minimum(boite(x, z, 56, -10.5, 68.2, 11), boite(x, z, -68, -14, -51, 4)), 1.3)
    grav = np.maximum(grav, 0.85 * lisse(0.9, -0.5, abords) * (0.55 + 0.6 * moy))
    # Le gravier mord sur la dalle de 0,3 à 1,5 m.
    mord = 0.25 + 1.35 * lisse(0.25, 0.8, bruit(x, z, 4.2, 7))
    large = 0.55 + 1.3 * bruit(x, z, 6, 8)
    bande = lisse(-mord - 0.15, -mord + 0.75, dalle) * lisse(large + 0.7, large - 0.3, dalle)
    grav = np.maximum(grav, bande * (0.74 + 0.3 * fin))
    grav = np.maximum(grav, 0.8 * lisse(0.9, 0.0, ondule(route, 0.9)))
    gouttiere = lisse(0.75, 0.45, ondule(bat, 0.25)) * lisse(-0.3, 0.0, bat)
    grav = np.maximum(grav, 0.9 * gouttiere * (z > 40))
    # Rien sur le passage des voitures, ni dans les bâtiments ni devant leurs portes.
    libre = lisse(-0.5, -0.2, route) * lisse(-0.35, -0.2, bat)
    libre = libre * np.where((dalle < 0.4) & (z < -26), lisse(5.6, 7.2, np.abs(x)), 1)
    libre = libre * np.where(dalle < 0.12, lisse(0.25, 1.1, bat) * np.where((np.abs(z) < 6.5) & (x > 54), 0, 1)
                             * np.where((x < -50) & (z > -10.6) & (z < 0.6), 0, 1), 1)
    return np.clip(terre, 0, 1) * libre * lisse(-0.6, -0.2, dalle), np.clip(grav, 0, 1) * libre


def bord(x, z):
    """0 au bord extérieur, irrégulier, de l'habillage ; 1 à 14 m à l'intérieur."""
    d = -boite(np.asarray(x, float), np.asarray(z, float), *CADRE) - 9 * bruit(x, z, 26, 11)
    return d


def hauteur(x, z):
    """Dessus de l'herbe rase : terrain, relief fin de moins de 2,5 cm, enterré au bord."""
    f = 0.006 + 0.016 * bruit(x, z, 7, 21, 1)
    return sol(x, z) + f - 0.05 * lisse(3.0, 0.0, bord(x, z))


def sur_dalle(x, z, y):
    """Le gravier monte sur la dalle (y = 0,03) sans marche."""
    d = d_dalle(x, z)
    return np.where(d < 0.75, np.maximum(y, 0.043 - 0.018 * lisse(0.05, 0.75, d)), y)


def teinte_herbe(x, z):
    """Couleur moyenne voulue de l'herbe, linéaire."""
    grand, moy, fin = bruit(x, z, 38, 31, 3), bruit(x, z, 11, 32), bruit(x, z, 2.6, 33)
    base = np.stack([0.040 + 0 * grand, 0.064 + 0 * grand, 0.0145 + 0 * grand], -1)
    sec, frais, sombre = np.array([0.105, 0.098, 0.036]), np.array([0.034, 0.075, 0.014]), np.array([0.024, 0.042, 0.011])
    k = lambda v: v[..., None]
    c = base * (1 - k(lisse(0.52, 0.85, grand))) + sec * k(lisse(0.52, 0.85, grand))
    c = c * (1 - 0.8 * k(lisse(0.5, 0.15, grand))) + frais * 0.8 * k(lisse(0.5, 0.15, grand))
    c = c * (1 - 0.55 * k(lisse(0.6, 0.9, moy))) + sombre * 0.55 * k(lisse(0.6, 0.9, moy))
    c = c * (1 - 0.45 * k(lisse(0.42, 0.12, moy))) + sec * 0.45 * k(lisse(0.42, 0.12, moy))
    c = c * k(0.80 + 0.40 * fin)
    t = couleur_terrain(x, z)
    b = k(0.72 * lisse(1.0, 18.0, bord(x, z)))
    return t * (1 - b) + c * b


if __name__ != "__main__":
    from commun import *  # noqa: E402,F403
    from commun import matieres
    from matieres_sol import VIGNETTES

    HAUT = Vector((0, 0, 1))

    def moyenne(nom):
        """Couleur moyenne linéaire d'une matière : la teinte des sommets la ramène à la couleur voulue."""
        a = matieres.cartes(nom)["couleur"][..., :3].astype(float) / 255
        return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4).reshape(-1, 3).mean(0)

    def plaque(m, mat, pas, garder, y, couleur, zones=None):
        """Grille alignée sur le terrain, mêmes diagonales que lui ; `garder(x, z)` au centre des cases."""
        sommets, faces, index = [], [], {}
        for x0, z0, x1, z1 in zones or [CADRE]:
            gx, gz = np.arange(x0, x1, pas), np.arange(z0, z1, pas)
            cx, cz = np.meshgrid(gx, gz)
            g = garder(cx + pas / 2, cz + pas / 2)
            for a, b in zip(cx[g], cz[g]):
                q = []
                for u, v in ((a, b), (a + pas, b), (a, b + pas), (a + pas, b + pas)):
                    c = (round(u * 4), round(v * 4))
                    if c not in index:
                        index[c] = len(sommets)
                        sommets.append((u, v))
                    q.append(index[c])
                faces += [(q[0], q[2], q[1]), (q[1], q[2], q[3])]
        s = np.array(sommets)
        x, z = s[:, 0], s[:, 1]
        h, c = y(x, z), couleur(x, z)
        # Repère de Blender : y = -z.
        o = m.maille(np.stack([x, -z, h], -1).tolist(), faces, mat, uvs=np.stack([x, -z], -1).tolist())
        couche = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
        if c.shape[1] == 3:
            c = np.c_[c, np.ones(len(c))]
        couche.data.foreach_set("color", np.clip(c, 0, 1).astype(np.float32).ravel())
        o.data.color_attributes.active_color = couche
        print(f"  {mat.mat.name} : {len(faces)} triangles", flush=True)
        return o

    @modele("sol_prairie", "Habillage du sol naturel autour du parking : herbe rase, terre, gravier", lisser=180)
    def sol_prairie(m):
        herbe = m.matiere("sol_prairie", traversable=True)
        terre = m.matiere("sol_terre", traversable=True, decoupe=0.5)
        gravier = m.matiere("sol_gravier", traversable=True, decoupe=0.5)
        moy_h, moy_t, moy_g = (moyenne(n) for n in ("sol_prairie", "sol_terre", "sol_gravier"))

        def vide(x, z, r):
            """Hors zone, sous la dalle, sous la route ou dans un bâtiment."""
            return (bord(x, z) < 0) | (d_dalle(x, z) < -0.2 - r) | (d_route(x, z) < -0.35 - r) | (d_batiments(x, z) < -0.45 - r)

        # Mailles de 1 m près des lieux, de 2 m au large.
        pres = lambda x, z: (np.abs(np.floor(x / 2) * 2 + 1) < 60) & (np.abs(np.floor(z / 2) * 2 - 8) < 62)
        teinte = lambda x, z: teinte_herbe(x, z) / moy_h
        plaque(m, herbe, 1.0, lambda x, z: ~vide(x, z, 0.4) & pres(x, z), hauteur, teinte)
        plaque(m, herbe, 2.0, lambda x, z: ~vide(x, z, 0.9) & ~pres(x, z), hauteur, teinte)

        def fondu(k):
            return 1 / (2 - np.clip(k, 0, 1))

        def c_terre(x, z):
            t = np.array([0.118, 0.088, 0.054]) * (0.72 + 0.55 * bruit(x, z, 9, 41))[:, None]
            t = t * (1 - 0.35 * bruit(x, z, 2.3, 42))[:, None]
            return np.c_[t / moy_t, fondu(couvertures(x, z)[0])]

        def c_gravier(x, z):
            t = np.array([0.150, 0.136, 0.112]) * (0.70 + 0.42 * bruit(x, z, 5, 43))[:, None]
            return np.c_[np.minimum(t / moy_g, 1), fondu(couvertures(x, z)[1])]

        def garde(n):
            def f(x, z):
                e = 0.25
                c = np.maximum.reduce([couvertures(x + a, z + b)[n] for a, b in ((0, 0), (e, e), (-e, e), (e, -e), (-e, -e))])
                return (c > 0.04) & ~vide(x, z, 1.6 if n else 0.2) & (bord(x, z) > 2)
            return f

        plaque(m, terre, 0.5, garde(0), lambda x, z: hauteur(x, z) + 0.007, c_terre)
        plaque(m, gravier, 0.5, garde(1), lambda x, z: sur_dalle(x, z, hauteur(x, z) + 0.012), c_gravier)

    # --- Groupes de plantes ---
    SOBRES = ("touffe", "touffe_large", "gazon", "seche", "epis", "plantain")

    class Cartes:
        """Cartes découpées dans la planche `sol_flore`, éclairées comme le sol."""

        def __init__(self, r):
            self.r, self.som, self.faces, self.uvs, self.nor, self.coul = r, [], [], [], [], []

        def carte(self, p, a, larg, haut, nom, penche=0.0, teinte=(1, 1, 1)):
            """Carte plantée en `p`, tournée de `a`, penchée ; doublée dos à dos pour bien prendre la lumière."""
            i, j = divmod(VIGNETTES.index(nom), 4)
            lat, face = Vector((math.cos(a), math.sin(a), 0)), Vector((-math.sin(a), math.cos(a), 0))
            u0, u1 = (j + 0.01) / 4, (j + 0.99) / 4
            if self.r.random() < 0.5:
                u0, u1 = u1, u0
            v0, v1 = 1 - (i + 0.995) / 4, 1 - (i + 0.01) / 4
            tete = HAUT * haut * math.cos(penche) + face * haut * math.sin(penche)
            for s in (1, -1):
                e, b = face * 0.003 * s, len(self.som)      # plus d'écart : l'une ferait de l'ombre à l'autre
                self.som += [p - lat * larg / 2 + e, p + lat * larg / 2 + e, p + lat * larg / 2 + tete + e, p - lat * larg / 2 + tete + e]
                self.uvs += [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
                self.faces += [(b, b + 1, b + 2), (b, b + 2, b + 3)] if s < 0 else [(b, b + 2, b + 1), (b, b + 3, b + 2)]
                n = (HAUT + face * 0.7 * s).normalized()
                self.nor += [n] * 4
                self.coul += [tuple(c * 0.62 for c in teinte)] * 2 + [tuple(teinte)] * 2

        def touffe(self, p, larg, haut, nom, nb=2, teinte=None):
            a, v = self.r.uniform(0, math.pi), self.r.uniform(0.52, 0.80) if nom in SOBRES else self.r.uniform(0.72, 0.95)
            t = teinte or (v, v * self.r.uniform(0.93, 0.99), v * (0.74 if nom in SOBRES else 0.92))
            for k in range(nb):
                self.carte(p, a + math.pi * k / nb + self.r.uniform(-0.2, 0.2), larg, haut, nom, self.r.uniform(-0.22, 0.22), t)

        def pose(self, m):
            mat = m.matiere("sol_flore", decoupe=0.45, traversable=True)
            # Relief et rugosité de la planche sont unis : on s'en passe, deux images de moins en mémoire.
            nt = mat.mat.node_tree
            bsdf = nt.nodes["Principled BSDF"]
            for entree in ("Normal", "Roughness", "Metallic"):
                for lien in list(bsdf.inputs[entree].links):
                    nt.links.remove(lien)
            bsdf.inputs["Roughness"].default_value, bsdf.inputs["Metallic"].default_value = 0.85, 0.0
            o = m.maille(self.som, self.faces, mat, uvs=self.uvs)
            o.data.shade_smooth()
            o.data.normals_split_custom_set_from_vertices(self.nor)
            o["normales"] = True
            c = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
            for k, v in enumerate(self.coul):
                c.data[k].color = (*v, 1.0)
            o.data.color_attributes.active_color = c
            return o

    def semis(r, nombre, rayon, foyers=5):
        """Points en amas dans un disque, plus serrés autour de quelques foyers."""
        f = [(rayon * 0.75 * math.sqrt(r.random()), r.uniform(0, TAU)) for _ in range(foyers)]
        f = [(d * math.cos(a), d * math.sin(a)) for d, a in f]
        q = []
        while len(q) < nombre:
            x, y = r.choice(f)
            x, y = x + r.gauss(0, rayon * 0.24), y + r.gauss(0, rayon * 0.24)
            if x * x + y * y < rayon * rayon:
                q.append(Vector((x, y, -0.015)))
        return q

    def caillou(m, mat, p, ray, teinte, aplati=0.6):
        """Pierre à demi enterrée, facettée, sans collision."""
        r = m.hasard
        bm = bmesh.new()
        bmesh.ops.create_icosphere(bm, subdivisions=2 if ray > 0.07 else 1, radius=ray)
        axe = [Vector((r.gauss(0, 1), r.gauss(0, 1), r.gauss(0, 1))).normalized() for _ in range(7)]
        lim = [ray * r.uniform(0.55, 0.85) for _ in axe]
        for v in bm.verts:
            for n, l in zip(axe, lim):                  # tailles planes : cassures de roche
                d = v.co.dot(n)
                if d > l:
                    v.co -= n * (d - l)
            v.co.z *= aplati
        o = m._bm(bm, p + HAUT * ray * aplati * r.uniform(0.05, 0.35), (0, 0, r.uniform(0, 360)), mat, "boite")
        sombre = tuple(c * 0.45 for c in teinte)
        m.teinter(o, lambda x, y, z: teinte if z > ray * 0.12 else sombre)
        return o

    def pierres(m, nombre, rayon, tailles, points=None):
        mat = m.matiere("roche", taille=256, echelle=0.35, traversable=True)
        for p in points or semis(m.hasard, nombre, rayon, 3):
            v = m.hasard.uniform(0.55, 0.95)
            ray = tailles[0] + (tailles[1] - tailles[0]) * m.hasard.random() ** 2.6
            caillou(m, mat, p, ray, (v, v * m.hasard.uniform(0.94, 1.0), v * m.hasard.uniform(0.84, 0.97)), m.hasard.uniform(0.45, 0.75))

    # nom : (rayon, [(vignette, nombre, largeur, hauteur min, max)], cailloux)
    GROUPES = {
        "sol_touffes_1": (3.4, [("touffe", 34, 0.30, 0.13, 0.30), ("gazon", 60, 0.38, 0.12, 0.22), ("trefle", 10, 0.26, 0.10, 0.17)], 5),
        "sol_touffes_2": (3.4, [("touffe_large", 40, 0.36, 0.14, 0.32), ("gazon", 44, 0.38, 0.12, 0.22), ("plantain", 14, 0.28, 0.14, 0.24)], 4),
        "sol_touffes_3": (3.6, [("seche", 36, 0.34, 0.20, 0.42), ("epis", 26, 0.38, 0.38, 0.68), ("touffe", 24, 0.30, 0.15, 0.32)], 3),
        "sol_fleurs_1": (3.2, [("marguerite", 34, 0.32, 0.24, 0.42), ("bugle", 14, 0.24, 0.14, 0.24), ("gazon", 40, 0.38, 0.12, 0.2)], 0),
        "sol_fleurs_2": (3.2, [("pissenlit", 32, 0.27, 0.14, 0.27), ("trefle", 26, 0.27, 0.11, 0.2), ("gazon", 36, 0.38, 0.1, 0.18)], 0),
        "sol_fleurs_3": (3.0, [("gentiane", 34, 0.26, 0.12, 0.2), ("campanule", 18, 0.27, 0.22, 0.38), ("touffe", 26, 0.28, 0.12, 0.24)], 4),
        "sol_fleurs_4": (3.2, [("arnica", 24, 0.30, 0.26, 0.44), ("achillee", 18, 0.32, 0.28, 0.46), ("touffe_large", 34, 0.34, 0.14, 0.28)], 0),
        "sol_fleurs_5": (3.0, [("silene", 34, 0.28, 0.18, 0.32), ("campanule", 10, 0.27, 0.22, 0.36), ("gazon", 38, 0.38, 0.12, 0.2)], 3),
        "sol_chardons": (2.6, [("chardon", 20, 0.46, 0.45, 0.90), ("seche", 16, 0.32, 0.18, 0.34), ("touffe", 20, 0.30, 0.14, 0.3)], 6),
    }

    def groupe(m, rayon, plantes, cailloux):
        f = Cartes(m.hasard)
        for nom, nb, larg, h0, h1 in plantes:
            for p in semis(m.hasard, nb, rayon):
                h = m.hasard.uniform(h0, h1)
                g = 1.35 if nom in SOBRES else 1.1
                f.touffe(p, larg * g * m.hasard.uniform(0.8, 1.25), h * 1.12, nom, 2)
        f.pose(m)
        if cailloux:
            pierres(m, cailloux, rayon, (0.03, 0.10))

    for _nom, _g in GROUPES.items():
        modele(_nom, "Groupe de plantes de prairie, sans collision", lisser=30)(functools.partial(lambda m, g: groupe(m, *g), g=_g))

    def lisiere(m, plantes, cailloux):
        """Bande de 6 m le long de X ; +Y : côté herbe. La touffe grandit en s'éloignant du goudron."""
        r, f = m.hasard, Cartes(m.hasard)
        for nom, nb, larg, h0, h1 in plantes:
            for _ in range(nb):
                y = min(abs(r.gauss(0, 0.55)), 1.6) - 0.1
                x = r.uniform(-3, 3) + r.gauss(0, 0.2)
                f.touffe(Vector((x, y, -0.01)), larg * r.uniform(0.7, 1.2), r.uniform(h0, h1) * (0.6 + 0.4 * min(y + 0.2, 1)), nom, 2)
        f.pose(m)
        pierres(m, 0, 0, (0.018, 0.075), [Vector((r.uniform(-3, 3), r.gauss(0, 0.45), 0.005)) for _ in range(cailloux)])

    @modele("sol_lisiere_1", "Bord de goudron de 6 m : touffes, pissenlits, cailloux", lisser=30)
    def _l1(m):
        lisiere(m, [("gazon", 34, 0.30, 0.09, 0.18), ("touffe", 16, 0.26, 0.14, 0.30), ("pissenlit", 9, 0.24, 0.12, 0.24), ("plantain", 7, 0.24, 0.10, 0.2)], 26)

    @modele("sol_lisiere_2", "Bord de goudron de 6 m : herbes sèches, trèfle, achillée, cailloux", lisser=30)
    def _l2(m):
        lisiere(m, [("gazon", 26, 0.30, 0.09, 0.17), ("seche", 16, 0.28, 0.16, 0.34), ("trefle", 10, 0.24, 0.09, 0.16), ("achillee", 5, 0.28, 0.22, 0.36),
                    ("touffe_large", 10, 0.3, 0.12, 0.26)], 30)

    @modele("sol_cailloux_1", "Pierres et cailloux semés, jusqu'à 14 cm de haut, sans collision", lisser=30)
    def _c1(m):
        pierres(m, 46, 2.6, (0.025, 0.17))

    @modele("sol_cailloux_2", "Pierres affleurantes entre des touffes", lisser=30)
    def _c2(m):
        pierres(m, 24, 2.0, (0.03, 0.19))
        f = Cartes(m.hasard)
        for p in semis(m.hasard, 26, 2.0, 4):
            f.touffe(p, 0.3, m.hasard.uniform(0.12, 0.3), m.hasard.choice(("touffe", "seche", "gazon")), 2)
        f.pose(m)


# --- Poses ---
HERBES = [
    # nom, zone (x0, z0, x1, z1), brins au m², hauteur, enfoncement, rayon, couleur. Le brin du moteur est
    # large (7 à 11 cm au pied) : on enterre le bas pour ne montrer que le haut, plus fin.
    ("est", (50.5, 18, 78, 43), 95, 0.36, 0.25, 19, (0.062, 0.088, 0.024)),
    ("ouest", (-80, 16, -55, 35), 95, 0.36, 0.25, 19, (0.058, 0.085, 0.023)),
    ("nord_est", (29, -43, 58, -35), 95, 0.36, 0.25, 18, (0.062, 0.088, 0.024)),
    ("sud", (-16, 35.5, 7, 44), 95, 0.36, 0.25, 18, (0.066, 0.088, 0.026)),
]


def poses():
    r, sortie = random.Random(12), []
    obstacles = [o for o in emprises() if not o[0].startswith(("herbe", "fleurs", "fougere"))]

    # Cartes au pas de 0,5 m : l'essai de milliers de places devient une lecture.
    gx, gz = np.meshgrid(np.arange(CADRE[0], CADRE[2] + 0.1, 0.5), np.arange(CADRE[1], CADRE[3] + 0.1, 0.5))
    cartes = {"bord": bord(gx, gz), "dalle": d_dalle(gx, gz), "route": d_route(gx, gz), "nu": np.maximum(*couvertures(gx, gz)),
              "objet": np.minimum.reduce([d_objet(gx, gz, o) for o in obstacles])}

    def lit(carte, x, z):
        i, j = np.rint((np.asarray(z) - CADRE[1]) * 2).astype(int), np.rint((np.asarray(x) - CADRE[0]) * 2).astype(int)
        return cartes[carte][np.clip(i, 0, gx.shape[0] - 1), np.clip(j, 0, gx.shape[1] - 1)]

    def ajoute(nom, x, z, lacet, e=1.0, y=None):
        y = float(hauteur(x, z)) if y is None else y
        n = sum(p["nom"].startswith(f"sol/{nom[4:]}_") for p in sortie) + 1
        sortie.append({"nom": f"sol/{nom[4:]}_{n}", "modele": nom, "position": [round(x, 2), round(y, 3), round(z, 2)],
                       "lacet": round(lacet, 1), "echelle": round(e, 2)})

    sortie.append({"nom": "sol/prairie", "modele": "sol_prairie", "position": [0, 0, 0], "lacet": 0, "echelle": 1})

    # Bord du goudron. Lacet : +Y de Blender (−Z du moteur) vers l'extérieur de la dalle.
    cotes = [((-45, -30), (45, -30), 0), ((-45, 30), (45, 30), 180), ((-45, -30), (-45, -11), 90), ((-45, 1), (-45, 30), 90),
             ((45, -30), (45, -14), 270), ((45, 14), (45, 30), 270), ((45, -14), (57, -14), 0), ((45, 14), (57, 14), 180),
             ((57, -14), (57, -7), 270), ((57, 7), (57, 14), 270), ((-52, 1), (-45, 1), 180), ((-52, -11), (-45, -11), 0)]
    for (x0, z0), (x1, z1), lacet in cotes:
        long = math.hypot(x1 - x0, z1 - z0)
        nb = max(1, round(long / 5.2))
        for k in range(nb):
            t = (k + 0.5) / nb
            x, z = x0 + (x1 - x0) * t, z0 + (z1 - z0) * t
            if z == -30 and abs(x) < 9.4 or z == 30 and 12 < x < 33.5:
                continue
            dehors = r.uniform(-0.1, 0.45)
            a = math.radians(lacet)
            ajoute(r.choice(("sol_lisiere_1", "sol_lisiere_2")), x - math.sin(a) * dehors, z - math.cos(a) * dehors, lacet + r.uniform(-3, 3),
                   min(1.0, long / nb / 5.4), y=0.016)

    # Accotements autour de la ligne de départ : la bande borde le gravier de la route.
    for x in np.arange(-62, 74, 6.8):
        for cote in (-1, 1):
            x_ = x + r.uniform(-1.5, 1.5)
            zs = np.arange(-60, -60 + cote * 14, cote * 0.1)
            d = d_route(np.full(len(zs), x_), zs)
            dehors = np.nonzero(d > 0.35)[0]
            if not len(dehors) or abs(x_) < 13 and cote > 0:
                continue
            z = float(zs[dehors[0]])
            px, pz = (float(d_route(x_ + u, z + v) - d_route(x_ - u, z - v)) for u, v in ((1, 0), (0, 1)))
            if min(float(d_objet(x_, z, o)) for o in obstacles) > 0.8:
                ajoute(r.choice(("sol_lisiere_1", "sol_lisiere_2")), x_, z, math.degrees(math.atan2(-px, -pz)), 0.95)

    # Groupes : essais au hasard, gardés selon le lieu et ce qui les entoure.
    def libre(x, z, ray):
        if lit("bord", x, z) < 5 or lit("dalle", x, z) < ray * 0.72 or lit("route", x, z) < ray * 0.72 + 0.3 or lit("objet", x, z) < ray * 0.55:
            return False
        a = np.arange(8) * math.tau / 8
        for q in (0.35, 0.8):
            if (lit("nu", x + np.cos(a) * ray * q, z + np.sin(a) * ray * q) > 0.6).sum() > (0 if q < 0.5 else 2):
                return False
        # Sol à peu près plan sous le groupe.
        h = sol(x + np.cos(a) * ray, z + np.sin(a) * ray)
        return h.max() - h.min() < 0.16

    faits = []
    # Points de vue, donc de densité : lieu, rayon, part.
    lieux = [((52, 26), 24, 26), ((-30, 40), 19, 30), ((-41, 55), 20, 30), ((-10, 60), 24, 26), ((38, 50), 22, 26), ((60, -8), 24, 14),
             ((-58, 12), 20, 18), ((24, -42), 26, 30), ((-24, -42), 24, 22), ((8, 40), 14, 18), ((22, -68), 24, 14), ((0, 10), 125, 62)]
    genres = {"sol_touffes_1": 5, "sol_touffes_2": 5, "sol_touffes_3": 4, "sol_fleurs_1": 2.6, "sol_fleurs_2": 2.4, "sol_fleurs_3": 2,
              "sol_fleurs_4": 2, "sol_fleurs_5": 2, "sol_chardons": 0.7, "sol_cailloux_1": 1.0, "sol_cailloux_2": 1.6}
    rayons = {"sol_chardons": 2.6, "sol_cailloux_1": 2.6, "sol_cailloux_2": 2.0}
    for (cx, cz), ray, nb in lieux:
        n = 0
        for _ in range(nb * 40):
            if n >= nb:
                break
            d, a = ray * math.sqrt(r.random()), r.uniform(0, math.tau)
            x, z = cx + d * math.cos(a), cz + d * math.sin(a)
            # Les espèces vont par stations : le bruit choisit la couleur dominante du coin.
            nom = r.choices(list(genres), list(genres.values()))[0]
            if nom.startswith("sol_fleurs"):
                nom = f"sol_fleurs_{1 + int(min(4.99, 5 * float(bruit(x, z, 30, 51, 1))))}" if r.random() < 0.7 else nom
            e = r.uniform(0.8, 1.15)
            rg = rayons.get(nom, 3.2) * e
            if any(math.hypot(x - u, z - v) < (rg + w) * 0.62 for u, v, w in faits) or not libre(x, z, rg):
                continue
            faits.append((x, z, rg))
            ajoute(nom, x, z, r.uniform(0, 360), e)
            n += 1
        print((cx, cz), n, "groupes sur", nb)

    brins = 0
    for nom, (x0, z0, x1, z1), dens, h, bas, ray, c in HERBES:
        x, z = np.meshgrid(np.linspace(x0, x1, 15), np.linspace(z0, z1, 15))
        y = sol(x, z)
        if d_dalle(x, z).min() < 0.9 or min(float(d_objet(x, z, o).min()) for o in obstacles if o[0] in BATIMENTS) < 0.5:
            raise SystemExit(f"herbe « {nom} » : zone sur la dalle ou dans un bâtiment")
        print(f"herbe {nom} : sol de {y.min():.2f} à {y.max():.2f} m ; {4 * ray * ray * dens:.0f} brins calculés, "
              f"{(x1 - x0) * (z1 - z0) * dens:.0f} dans la zone")
        brins += 4 * ray * ray * dens
        sortie.append({"nom": f"sol/herbe_{nom}", "composants": {
            "GrassField": {"area": [round(x1 - x0, 2), round(z1 - z0, 2)], "density": dens, "height": h, "radius": ray, "color": list(c)},
            "Transform3d": {"translation": [round((x0 + x1) / 2, 2), round(float(np.median(y)) - bas, 3), round((z0 + z1) / 2, 2)],
                            "rotation": [0, 0, 0], "scale": [1, 1, 1]}}})
    tri = sum(_fiche(p["modele"])["triangles"] for p in sortie if "modele" in p)
    (DECORS / "poses/sol.json").write_text("[\n" + ",\n".join("  " + json.dumps(p, ensure_ascii=False) for p in sortie) + "\n]\n", encoding="utf8")
    print(f"{len(sortie)} poses, {tri} triangles, {brins:.0f} brins calculés par image")


if __name__ == "__main__":
    poses()
