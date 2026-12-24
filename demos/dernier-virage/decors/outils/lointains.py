"""Ceinture de montagnes lointaines : du bord de la carte (700 m) à 3,5 km. Aucune collision.

    python decors/outils/lointains.py      # écrit assets/models/decors/lointains.glb et poses/lointains.json

Le premier rang suit exactement le bord du terrain, la montagne du nord continue de l'autre côté, puis une
vallée boisée monte vers des massifs creusés par la même érosion que ceux du jeu.
"""
import json
import pathlib
import sys

import numpy as np
from scipy import ndimage as nd

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import habiller_terrain as ht  # noqa: E402
import montagnes as mt  # noqa: E402
from montagnes import fbm, lisse  # noqa: E402

SORTIE = mt.DECORS.parent / "assets/models/decors/lointains.glb"
PORTEE, PAS = 3600.0, 16.0
COLONNES, RANGS = 1008, 64
IMAGE = (4096, 1024)


def massifs():
    """Hauteurs sur une grille de 16 m."""
    n = int(2 * PORTEE / PAS) + 1
    z, x = np.mgrid[0:n, 0:n] * PAS - PORTEE
    bord = np.maximum(np.abs(x), np.abs(z)) - 700
    a = fbm(x, z, 1500, 3, 71)
    loin = bord + 260 * a + 90 * fbm(x, z, 420, 3, 75)
    monte = lisse(loin, 60, 1300) ** 0.9 * (0.55 + 0.95 * fbm(x, z, 900, 3, 83)) * (1 - 0.35 * lisse(bord, 2000, 2800))
    monte = np.maximum(monte, 0)
    fixe = bord < 40
    h = 560 * monte * (0.6 + 0.7 * fbm(x, z, 500, 4, 91))
    h = mt.erosion(np.where(fixe, 0, np.maximum(h, 0)), 26 * monte, fixe, PAS, 45, force=0.05)
    h = h * 640 / np.percentile(h[bord < 2400], 99.7)
    return np.where(fixe, 0, mt.eboule(h, PAS, 0.95, 40))


class Ceinture:
    def __init__(self):
        self.g = massifs()
        _, self.carte = mt.charge()

    def bord(self, x, z):
        """Hauteur du terrain au point du bord le plus proche."""
        c = np.clip(np.stack([z, x]), -700, 700)
        return nd.map_coordinates(self.carte, (c + 700) / 2, order=1, mode="nearest")

    def hauteur(self, x, z):
        d = np.maximum(np.maximum(np.abs(x), np.abs(z)) - 700, 0)
        # Lecture tordue, et arêtes plus fines que la grille.
        a, b = x + 30 * fbm(x, z, 260, 3, 61), z + 30 * fbm(x, z, 260, 3, 67)
        g = nd.map_coordinates(self.g, [(b + PORTEE) / PAS, (a + PORTEE) / PAS], order=1, mode="nearest")
        g = g + lisse(g, 40, 220) * (46 * (fbm(x, z, 210, 5, 101, crete=True) - 0.42) + 10 * fbm(x, z, 60, 3, 107))
        nord = np.where(d < 165, mt.montagne_en(np.clip(x, -860, 860), np.clip(z, -860, 860)), 0)
        nord = np.where(mt.soulevement(x, z) > 0, nord, 0)
        libre = np.maximum(g + 2.5 * fbm(x, z, 90, 4, 111) * lisse(d, 0, 60), nord)
        k = lisse(d, 0, 26)
        return self.bord(x, z) * (1 - k) + libre * k


def place(u, v):
    """(u, v) de 0 à 1 vers (x, z) : carré du bord agrandi ; v est serré près de la carte."""
    p = (u % 1.0) * 4
    c, t = np.floor(p), (p % 1.0) * 1400 - 700
    x = np.select([c == 0, c == 1, c == 2], [t, 700.0, -t], -700.0)
    z = np.select([c == 0, c == 1, c == 2], [-700.0, t, 700.0], -t)
    d = 2850 * (np.exp(2.6 * v) - 1) / (np.exp(2.6) - 1)
    # Loin de la carte, le carré s'arrondit.
    r = np.hypot(x, z) / 700
    e = (1 + d / 700) / (1 + (r - 1) * lisse(d, 200, 2200))
    return x * e, z * e


def fabrique():
    ce = Ceinture()
    # Géométrie : un rang glissé sous le terrain, puis les rangs libres.
    v = np.linspace(0, 1, RANGS)
    U, V = np.meshgrid(np.linspace(0, 1, COLONNES + 1), v)
    x, z = place(U, V)
    y = ce.hauteur(x, z)
    y[0] -= 0.25
    x = np.vstack([x[:1] * 0.994, x])
    z = np.vstack([z[:1] * 0.994, z])
    y = np.vstack([y[:1] - 6.0, y])
    U, V = np.vstack([U[:1], U]), np.vstack([V[:1], V])
    P = np.stack([x, y, z], -1)
    du = np.roll(P[:, :-1], -1, 1) - np.roll(P[:, :-1], 1, 1)
    du = np.concatenate([du, du[:, :1]], 1)
    dv = np.gradient(P, axis=0)
    N = np.cross(du, dv)
    N *= np.sign(N[..., 1:2])
    N /= np.linalg.norm(N, axis=-1, keepdims=True)
    N[0] = N[1]
    w = COLONNES + 1
    q = np.arange((RANGS + 1) * w).reshape(RANGS + 1, w)
    t = np.stack([q[:-1, :-1], q[:-1, 1:], q[1:, :-1], q[:-1, 1:], q[1:, 1:], q[1:, :-1]], -1).reshape(-1, 3)
    # Sens des triangles : face vers le haut.
    a, b, c = (P.reshape(-1, 3)[t[:, k]] for k in range(3))
    bas = np.cross(b - a, c - a)[:, 1] < 0
    t[bas] = t[bas][:, ::-1]

    # Images.
    W, H = IMAGE
    m = 3
    iu, iv = np.meshgrid((np.arange(-m, W + m) + 0.5) / W, (np.arange(-m, H + m) + 0.5) / H)
    X, Z = place(iu, np.clip(iv, 0, 1))
    h = ce.hauteur(X, Z)
    axe = lambda A, k: np.gradient(A, axis=k)
    lu = np.maximum(np.hypot(axe(X, 1), axe(Z, 1)), 0.3)
    lv = np.maximum(np.hypot(axe(X, 0), axe(Z, 0)), 0.3)
    doux = nd.gaussian_filter(h, 1.5)
    pente = np.degrees(np.arctan(np.hypot(axe(doux, 1) / lu, axe(doux, 0) / lv)))
    creux = np.clip((nd.gaussian_filter(h, 9) - h) / 14, -1, 1)
    ravine = np.clip((nd.gaussian_filter(h, 3) - h) / 4, -1, 1)
    d = np.maximum(np.abs(X), np.abs(Z)) - 700
    zero = np.zeros_like(h)
    haut = 235 * lisse(d, 60, 500)                    # neige et rocher plus haut que sur la carte
    f = {k: a.astype(ht.F) for k, a in dict(h=h - haut, pente=pente, creux=creux, ravine=ravine, montagne=lisse(h, 25, 90), est=np.abs(np.gradient(doux, axis=1)) + 1e-3, sud=np.abs(np.gradient(doux, axis=0)) + 1e-3, terre=zero, route=zero, roche=zero).items()}
    f["h"] = np.maximum(f["h"], 0)
    coul, fine, rug, autre = ht.aspect(X, Z, f, fin=False)
    # Forêts sombres sur le bas des pentes, en lisières déchirées.
    foret = lisse(0.7 * fbm(X, Z, 420, 4, 121) + 0.5 * fbm(X, Z, 60, 3, 125) + 0.25 * creux + 0.46 - 0.0021 * np.abs(h - 130), 0.02, 0.22)
    foret *= (1 - lisse(pente, 40, 50)) * (1 - lisse(h + 60 * fbm(X, Z, 200, 3, 129), 270, 350)) * lisse(d, 15, 70)
    arbres = fbm(X, Z, 26, 3, 133)
    coul = ht.mele(coul, (0.055, 0.10, 0.09), foret * 0.95) * (1 + 0.38 * arbres * foret)[..., None]
    fine = fine * 2.2 + 3.2 * arbres * foret + 0.9 * lisse(h, 120, 260) * fbm(X, Z, 45, 3, 137)
    gu, gv = np.clip(axe(fine, 1) / lu, -1.2, 1.2), np.clip(axe(fine, 0) / lv, -1.2, 1.2)
    nm = np.stack([-gu, gv, np.ones_like(gu)], -1)
    nm /= np.linalg.norm(nm, axis=-1, keepdims=True)
    s = np.s_[m:-m, m:-m]
    # L'image se répète en u ; en v, un demi-pixel de marge évite de lire l'autre bord.
    uv = np.stack([U, 0.5 / H + V * (1 - 1 / H)], -1).reshape(-1, 2)
    mat = {"name": "lointains", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.95}, "normalTexture": {"index": 1}}
    images = [ht.jpeg(np.clip(coul[s], 0, 1), 86), ht.jpeg(nm[s] * 0.5 + 0.5, 82)]
    ht.glb(SORTIE, [(P.reshape(-1, 3), N.reshape(-1, 3), uv, None, t, 0)], [mat], images)
    pose = [{"nom": "lointains/ceinture", "composants": {"Model3d": {"model": "models/decors/lointains.glb"},
             "Transform3d": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]}}}]
    (mt.DECORS / "poses/lointains.json").write_text(json.dumps(pose, ensure_ascii=False, indent=1) + "\n", encoding="utf8")
    print(len(t), "triangles ;", SORTIE.stat().st_size // 1000, "Ko ; sommet à", round(float(y.max())), "m")
    return P, h


if __name__ == "__main__":
    fabrique()
