"""Sculpte les trois montagnes du jeu : crêtes, ravines et cirques creusés par l'eau.

    python decors/outils/montagnes.py      # réécrit terrains/col.heights.png et les couches ; le jouable ne bouge pas

Le soulèvement (une carte par sommet) lutte contre l'érosion des torrents (loi de puissance du cours
d'eau, résolue de façon implicite) et contre les éboulements. Rien ne change à moins de 60 m d'une
route, d'une plateforme ou d'un décor. Rejouable : le calcul repart toujours du relevé d'origine
(`decors/releve/`). Sert aussi aux montagnes lointaines (`lointains.py`).
À lancer moteur arrêté, puis `terrain_bake`, puis `habiller_terrain.py`.
"""
import json
import pathlib

import numpy as np
from PIL import Image
from scipy import ndimage as nd

DECORS = pathlib.Path(__file__).resolve().parents[1]
TERRAINS = DECORS.parent / "assets/terrains"
RELEVE = DECORS / "releve"
# Centre (x, z), rayon, hauteur visée. Le nom ne sert qu'à s'y retrouver.
SOMMETS = {"nord": ((-20, -625), 215, 268), "est": ((440, -430), 235, 205), "ouest": ((-480, -410), 235, 225)}
PLATEAU, RAYON_PLATEAU = (-20, -350), 260


def charge(dossier=TERRAINS):
    t = json.loads((dossier / "col.seterrain").read_text(encoding="utf8"))
    bas, haut = t["height_range"]
    return t, np.asarray(Image.open(dossier / t["heights"])).astype(float) / 65535 * (haut - bas) + bas


def lisse(x, a=0.0, b=1.0):
    x = np.clip((x - a) / (b - a), 0, 1)
    return x * x * (3 - 2 * x)


_PERM = np.random.default_rng(7).permutation(65536).astype(np.int64)


def _hasard(i, j, graine):
    return _PERM[(_PERM[(i + graine * 131) & 65535] + j) & 65535] / 65535.0


def bruit(x, z, graine=0):
    """Bruit de valeur lissé, −1 à 1, sans limite de domaine."""
    i, j = np.floor(x).astype(np.int64), np.floor(z).astype(np.int64)
    u, v = x - i, z - j
    u, v = u * u * u * (u * (u * 6 - 15) + 10), v * v * v * (v * (v * 6 - 15) + 10)
    a = _hasard(i, j, graine) * (1 - u) + _hasard(i + 1, j, graine) * u
    b = _hasard(i, j + 1, graine) * (1 - u) + _hasard(i + 1, j + 1, graine) * u
    return (a * (1 - v) + b * v) * 2 - 1


def fbm(x, z, taille, octaves=5, graine=0, gain=0.5, crete=False):
    """Somme de bruits ; `taille` : période du plus grand motif, en mètres. `crete` : arêtes vives (0 à 1)."""
    s, a, n = 0.0, 1.0, 0.0
    c, d = 0.8, 0.6      # chaque octave tourne : pas d'alignement sur la grille
    x, z = np.asarray(x, float) / taille, np.asarray(z, float) / taille
    for k in range(octaves):
        b = bruit(x + 17.3 * k, z - 9.1 * k, graine + k)
        s, n = s + a * ((1 - np.abs(b)) ** 2 if crete else b), n + a
        a *= gain
        x, z = (c * x - d * z) * 2.03, (d * x + c * z) * 2.03
    return s / n


def eboule(h, pas, talus, tours):
    """Ce qui dépasse la pente `talus` glisse vers le bas."""
    h = h.copy()
    for _ in range(tours):
        bouge = np.zeros_like(h)
        for a, b in ((0, 1), (1, 0), (1, 1), (1, -1)):
            ici = (slice(0, h.shape[0] - a), slice(max(0, -b), h.shape[1] - max(0, b)))
            la = (slice(a, None), slice(max(0, b), h.shape[1] - max(0, -b)))
            d = h[la] - h[ici]
            trop = np.sign(d) * np.maximum(np.abs(d) - talus * pas * np.hypot(a, b), 0) * 0.15
            bouge[ici] += trop
            bouge[la] -= trop
        h += bouge
    return h


def erosion(h, monte, fixe, pas, tours, force=0.09, m=0.45, talus=1.15):
    """Soulève de `monte` m par tour et laisse couler l'eau. `fixe` : cellules qui ne bougent jamais."""
    h = h.copy()
    alea = np.random.default_rng(3)
    hh, w = h.shape
    fixe = fixe.copy()
    fixe[[0, -1]] = fixe[:, [0, -1]] = True          # l'eau sort par les bords
    n = h.size
    ici = np.arange(n)
    dec = [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)]
    for _ in range(tours):
        h = np.where(fixe, h, h + monte)
        p = np.pad(h, 1, mode="edge")
        pente = np.stack([(h - p[1 + a:1 + a + hh, 1 + b:1 + b + w]) / (pas * np.hypot(a, b)) for a, b in dec])
        # Un peu de hasard à chaque tour : les torrents ne suivent plus les huit directions de la grille.
        k = (pente * alea.uniform(0.55, 1.0, pente.shape)).argmax(0)
        fort = np.take_along_axis(pente, k[None], 0)[0]
        da, db = np.array(dec).T
        vers = ici + (da[k] * w + db[k]).ravel()
        vers = np.where((fort.ravel() <= 0) | fixe.ravel(), ici, vers)
        # Rang de chaque cellule dans son bassin, par sauts de pointeurs.
        rang, saut = (vers != ici).astype(np.int32), vers.copy()
        for _ in range(14):
            rang, saut = rang + rang[saut], saut[saut]
        ordre = np.argsort(rang, kind="stable")
        bornes = np.searchsorted(rang[ordre], np.arange(rang.max() + 2))
        niveaux = [ordre[bornes[r]:bornes[r + 1]] for r in range(1, rang.max() + 1)]
        aire = np.full(n, pas * pas, float)
        for q in reversed(niveaux):
            np.add.at(aire, vers[q], aire[q])
        plat = h.ravel()
        long = pas * np.where((da[k] * db[k]).ravel() != 0, 2 ** 0.5, 1)
        f = force * aire**m / long
        for q in niveaux:
            plat[q] = (plat[q] + f[q] * plat[vers[q]]) / (1 + f[q])
        h = plat.reshape(hh, w)
        h = np.where(fixe, h, eboule(h, pas, talus, 1))
    return h


def distance_jouable(x, z):
    """Mètres jusqu'à la plus proche route, plateforme ou construction (les plantes suivent le sol toutes seules)."""
    import port_terrain
    import sys
    sys.path.insert(0, str(DECORS / "outils"))
    import col
    pts = [col.Route(k).xz[::4] for k in range(4)] + [port_terrain.courbe(port_terrain.AXE)[::2]]
    dur = []
    for f in sorted((DECORS / "poses").glob("*.json")):
        if f.stem in ("vegetation", "lointains") or f.stem.startswith("ambiance") or "terrain" in f.stem or "route" in f.stem:
            continue
        for p in json.loads(f.read_text(encoding="utf8")):
            a = p.get("position") or p.get("composants", {}).get("Transform3d", {}).get("translation")
            if a and max(abs(a[0]), abs(a[2])) < 699:
                dur.append((a[0], a[2]))
    pts.append(np.array(dur))
    g = np.ones(x.shape, bool)
    p = np.concatenate(pts)
    ox, oz, pas = x[0, 0], z[0, 0], x[0, 1] - x[0, 0]
    g[np.clip(np.round((p[:, 1] - oz) / pas).astype(int), 0, g.shape[0] - 1), np.clip(np.round((p[:, 0] - ox) / pas).astype(int), 0, g.shape[1] - 1)] = False
    d = nd.distance_transform_edt(g) * pas
    for cx, cz, r in [(a, 50, 42) for a in (130, 230, 330, -110, -210, -310)] + [(60, -170, 45), (-60, -230, 45), (0, 0, 60)]:
        d = np.minimum(d, np.maximum(np.hypot(x - cx, z - cz) - r, 0))
    d = np.minimum(d, np.hypot(np.maximum(np.abs(x) - 200, 0), np.maximum(np.abs(z - 200) - 25, 0)))
    d = np.minimum(d, np.hypot(np.maximum(np.abs(x + 380) - 118, 0), np.maximum(np.abs(z - 272) - 104, 0)))
    return d


def soulevement(x, z):
    """Carte des trois montagnes, 0 à 1 fois leur hauteur, contours irréguliers."""
    dx, dz = 34 * fbm(x, z, 150, 3, 5), 34 * fbm(x, z, 150, 3, 9)
    u = np.zeros_like(x)
    for (cx, cz), r, haut in SOMMETS.values():
        d = np.hypot(x + dx - cx, z + dz - cz) / r
        u = np.maximum(u, haut * np.clip(1.12 - d, 0, 1) ** 1.05)
    return u


def massif(h0, x, z, pas):
    """Hauteurs des montagnes sur une grille quelconque ; `h0` : le sol d'avant, sans elles."""
    u = soulevement(x, z)
    fixe = u <= 0
    h = h0 + u * (0.55 + 0.35 * fbm(x, z, 120, 5, 3)) + 6 * fbm(x, z, 40, 4, 3) * (u > 0)
    h = erosion(h, u * 0.022, fixe, pas, 45, force=0.1)
    # Chaque sommet ramené à sa hauteur : la forme vient de l'érosion, l'altitude du jeu.
    num, den = 1e-6, 1e-6
    for (cx, cz), r, haut in SOMMETS.values():
        d = np.hypot(x - cx, z - cz)
        pic = np.where(d < r * 0.6, h - h0, 0).max()
        p = np.exp(-(d / r) ** 2 * 3) + 1e-9
        num, den = num + p * haut / pic, den + p
    h = np.where(fixe, h0, eboule(h0 + (h - h0) * num / den, pas, 1.0, 40))
    return h, u


_GRILLE = None


def montagne_en(x, z):
    """Hauteur des trois montagnes en tout point, même au-delà du bord (jusqu'à 170 m)."""
    global _GRILLE
    marge = 45                                       # cellules de 4 m autour de la carte
    if _GRILLE is None:
        k = np.arange(-marge, 351 + marge)
        gz, gx = np.meshgrid(k * 4.0 - 700, k * 4.0 - 700, indexing="ij")
        # Sol sans montagne : le plateau à 30 m, la plaine à 0.
        rp = np.hypot(gx - PLATEAU[0], gz - PLATEAU[1]) + 14 * fbm(gx, gz, 90, 3, 21)
        sol = 30 * (1 - lisse(rp, RAYON_PLATEAU - 45, RAYON_PLATEAU + 8))
        _GRILLE = massif(sol, gx, gz, 4.0)[0]
    # Lecture tordue : plus aucune arête droite.
    a, b = x + 11 * fbm(x, z, 70, 3, 51), z + 11 * fbm(x, z, 70, 3, 57)
    m = nd.map_coordinates(_GRILLE, [(b + 700) / 4 + marge, (a + 700) / 4 + marge], order=3, mode="nearest")
    # Détail : arêtes et ressauts de roche, plus forts en altitude.
    m = m + lisse(m, 30, 120) * 34 * (fbm(x, z, 125, 4, 41, crete=True, gain=0.45) - 0.45)
    return m + lisse(m, 35, 110) * (7.5 * (fbm(x, z, 42, 5, 31, crete=True) - 0.42) + 3.0 * fbm(x, z, 11, 3, 37))


def calcule():
    t, h = charge()
    _, origine = charge(RELEVE)
    n = h.shape[0]
    z, x = np.mgrid[0:n, 0:n] * 2.0 - 700
    d = distance_jouable(x, z)
    part = lisse(d, 60, 115) * lisse(soulevement(x, z), 0, 14)
    neuf = origine * (1 - part) + np.maximum(montagne_en(x, z), 0) * part
    # Seul ce qui dépend de la montagne change ; le reste garde le terrain actuel (port, route, ravin).
    return t, np.where(part > 0, neuf, h), part, d


def ecrit(t, h, part):
    bas, haut = float(h.min()), float(h.max())
    t["height_range"] = [bas, haut]
    t["revision"] += 1
    Image.fromarray(np.round((h - bas) / (haut - bas) * 65535).astype(np.uint16)).save(TERRAINS / t["heights"])
    gz, gx = np.gradient(h, 2.0)
    pente = np.degrees(np.arctan(np.hypot(gx, gz)))
    w0 = np.asarray(Image.open(TERRAINS / t["weights"][0])).astype(float)
    w1 = np.asarray(Image.open(TERRAINS / t["weights"][1])).astype(float)
    neige = lisse(h, 105, 165) * (1 - lisse(pente, 44, 54))
    roche = (1 - neige) * lisse(pente, 30, 40)
    herbe = 1 - neige - roche
    p = lisse(part)[..., None]
    c0 = np.stack([herbe, roche, 0 * roche, 0 * roche], -1) * 255
    c1 = np.zeros_like(w1)
    c1[..., 0] = neige * 255
    if w1.shape[2] == 4:
        c1[..., 3] = w1[..., 3]
    w0, w1 = w0 * (1 - p) + c0 * p, w1 * (1 - p) + c1 * p
    Image.fromarray(np.round(w0).astype(np.uint8)).save(TERRAINS / t["weights"][0])
    Image.fromarray(np.round(w1).astype(np.uint8)).save(TERRAINS / t["weights"][1])
    (TERRAINS / "col.seterrain").write_text(json.dumps(t, indent=2, ensure_ascii=False), encoding="utf8")


if __name__ == "__main__":
    t, h, part, d = calcule()
    ecrit(t, h, part)
    print("altitudes", h.min().round(1), "à", h.max().round(1), "; surface refaite :", round(float((part > 0).mean() * 196), 1), "ha")
