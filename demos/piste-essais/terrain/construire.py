"""Construit le centre d'essai : modèles, collisions et scène de départ.

    python construire.py [dossier assets]

Demande numpy, scipy, pillow et shapely. Rien n'est téléchargé : les textures sont calculées.
Écrit models/piste/sol.glb, models/piste/collines.glb, models/piste/decor.glb et scenes/piste.sescene.
"""

import json
import math
import random
import sys
from pathlib import Path

import numpy as np
import shapely
from shapely import LineString, Point, Polygon, box
from shapely.ops import unary_union

ICI = Path(__file__).resolve().parent
sys.path[:0] = [str(ICI), str(ICI.parents[1] / "dernier-virage" / "decors" / "outils")]

import decor  # noqa: E402
import relief as R  # noqa: E402
from glb import Glb, Matiere, normales  # noqa: E402
from matieres import cartes, matiere  # noqa: E402

ASSETS = Path(sys.argv[1]) if len(sys.argv) > 1 else ICI.parent / "assets"
MONDE = 460.                                                   # demi-côté du terrain
PLAT = 165.                                                    # l'herbe est plate jusque-là


@matiere("pave_essai", 4.0, taille=1024)
def _pave_essai(n, r):
    """Pavés de granit, posés comme ceux du relief : 20 × 15 cm en quinconce."""
    from matieres import bruit
    x, z = np.meshgrid((np.arange(n) + .5) / n * 4.0, (np.arange(n) + .5) / n * 4.2)
    bord, t = R.pave(x, z)
    dessus = R.lisse(.002, .028, bord)
    grain = bruit(n, r, 40, None, .6)
    gris = (.30 + .20 * t + .14 * (grain - .5))[..., None] * np.array([1.0, .97, .92])
    joint = np.array([.15, .13, .11]) * (.8 + .4 * grain[..., None])
    c = joint + (gris - joint) * dessus[..., None]
    return c, .010 * dessus + .0015 * grain, .92 - .22 * dessus


M = {
    "enrobe": Matiere("enrobe", cartes=cartes("goudron", 1024)),
    "beton": Matiere("beton", cartes=cartes("beton", 512)),
    "paves": Matiere("paves", cartes=cartes("pave_essai")),
    "herbe": Matiere("herbe", cartes=cartes("sol_prairie", 1024)),
    "gravier": Matiere("gravier", cartes=cartes("sol_gravier", 1024)),
    "peinture": Matiere("peinture", (.80, .80, .78), .55),
    "jaune": Matiere("peinture_jaune", (.85, .52, .03), .55),
}
SOL = {"enrobe": "asphalt", "beton": "concrete", "paves": "granite", "herbe": "grass", "gravier": "gravel"}
sol, lointain, collisions = Glb(), Glb(), {}


def plaque(zone):
    """Triangles à plat d'un polygone, vus de dessus."""
    zone = shapely.set_precision(zone, .001)
    out = []
    for p in shapely.get_parts(zone):
        if p.geom_type != "Polygon" or p.area < 1e-5:
            continue
        for t in shapely.get_parts(shapely.constrained_delaunay_triangles(p)):
            out.append(np.asarray(t.exterior.coords)[:3])
    xz = np.concatenate(out) if out else np.zeros((0, 2))
    f = xz.reshape(-1, 3, 2)
    a, b = f[:, 1] - f[:, 0], f[:, 2] - f[:, 0]
    dos = a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0] > 0           # normale vers le haut
    f[dos] = f[dos][:, ::-1]
    return f.reshape(-1, 2)


def poser(nom, m, v, t, uv=None, couleurs=None, n=None, choc=None, objet=None):
    """Ajoute au modèle, et aux collisions du sol `choc` (nom de la surface)."""
    sol.ajouter(objet or nom, M[m], v, t, uv, couleurs, n)
    if choc:
        heurter(choc, v, t)


def heurter(surface, v, t):
    collisions.setdefault(surface, []).append((np.asarray(v, float), np.asarray(t)))


def a_plat(nom, m, zone, y=0., couleurs=None, choc=None):
    xz = plaque(zone)
    v = np.stack([xz[:, 0], np.full(len(xz), y), xz[:, 1]], 1)
    t = np.arange(len(v)).reshape(-1, 3)
    poser(nom, m, v, t, couleurs=None if couleurs is None else couleurs(xz), n=np.tile([0, 1., 0], (len(v), 1)), choc=choc)


def grille(x, z, h):
    """Grille de sommets : colonnes en X, rangs en Z."""
    X, Z = np.meshgrid(x, z)
    v = np.stack([X, h(X, Z), Z], -1).reshape(-1, 3)
    a = (np.arange(len(z) - 1)[:, None] * len(x) + np.arange(len(x) - 1)).ravel()
    b, c, d = a + 1, a + len(x), a + len(x) + 1
    return v, np.concatenate([np.stack([a, c, b], 1), np.stack([b, c, d], 1)])


def pas(a, b, p):
    return np.linspace(a, b, max(2, round((b - a) / p) + 1))


def xs_de(x0, demi):
    return np.linspace(x0 - demi, x0 + demi, 41)


def utile(zs, xs, h):
    """Les rangs qui changent la forme : une partie plate n'en garde que deux."""
    y = h(*np.meshgrid(xs, zs))
    droit = np.abs(y[1:-1] * 2 - y[:-2] - y[2:]).max(1) < 1e-4
    return zs[np.concatenate([[True], ~droit, [True]])]


def teinte_herbe(xz):
    """De grandes nuances douces : la prairie ne se répète pas à l'œil."""
    x, z = xz[:, 0], xz[:, 1]
    n = (np.sin(x * .021 + 1.3) * np.sin(z * .017 + .4) + .6 * np.sin(x * .06 + z * .045)
         + .4 * np.sin(x * .13 - z * .11 + 2)) / 2
    k = .5 + .5 * n
    return np.stack([.62 + .20 * k, .74 + .12 * k, .42 + .14 * k], 1)


# --- Marques au sol, découpées dans l'enrobé -------------------------------------------------
def bande(points, large):
    return LineString(points).buffer(large / 2, cap_style="flat")


def marques():
    blanc = [R.stade(r + .075, 192).difference(R.stade(r - .075, 192)) for r in (R.DEDANS + .5, R.DEHORS - .5)]
    for x in (-R.RAYON, R.RAYON):
        blanc += [box(x - .06, z, x + .06, z + 3) for z in np.arange(-R.DROITE + 1, R.DROITE - 3, 9)]
    for k in range(34):
        a = np.pi * (k + .3) / 34
        d = np.array([np.cos(a), np.sin(a)])
        p = np.array([0, R.DROITE]) + d * R.RAYON
        q = np.array([-d[1], d[0]]) * 1.5
        blanc.append(bande([p - q, p + q], .12))
    for x, d in R.VOIES.values():
        for s in (-1, 1):
            u = x + s * (d - .2)
            blanc.append(box(u - .06, R.NORD, u + .06, R.SUD))
        blanc.append(box(x - d, R.SUD - .5, x + d, R.SUD))
        for k in range(3):                                     # flèche de départ
            blanc.append(Polygon([(x - .7, R.SUD - 4 - k * 3), (x, R.SUD - 6 - k * 3), (x + .7, R.SUD - 4 - k * 3),
                                  (x + .7, R.SUD - 4.6 - k * 3), (x, R.SUD - 6.6 - k * 3), (x - .7, R.SUD - 4.6 - k * 3)]))
    cx, cz, r = R.CERCLE
    jaune = [Point(cx, cz).buffer(q + .07, 64).difference(Point(cx, cz).buffer(q - .07, 64)) for q in (14, 24, r - 1)]
    for k in range(9):                                         # places du parc, devant l'atelier
        blanc.append(box(20 + 3 * k, 142, 20.1 + 3 * k, 147.5))
    return unary_union(blanc), unary_union(jaune)


def drape(voie, points, m="peinture"):
    """Marque posée sur un relief : polygone convexe en (u, z), redécoupé pour suivre la forme."""
    x0, _ = R.VOIES[voie]
    h = next(f for v, a, b, *_, f in R.ZONES if v == voie and b <= points[0][1] <= a)
    forme = Polygon(points)
    u0, z0, u1, z1 = forme.bounds
    for z in np.arange(math.floor(z0 / .25) * .25, z1, .25):
        for u in np.arange(math.floor(u0 / .25) * .25, u1, .25):
            q = forme.intersection(box(u, z, u + .25, z + .25))
            if q.area < 1e-4 or q.geom_type != "Polygon":
                continue
            xz = plaque(q)
            v = np.stack([xz[:, 0] + x0, h(xz[:, 0], xz[:, 1]) + .006, xz[:, 1]], 1)
            sol.ajouter("marques", M[m], v, np.arange(len(v)).reshape(-1, 3))


# --- Sol à plat ------------------------------------------------------------------------------
goudron = R.goudron()
blanc, jaune = marques()
a_plat("piste", "enrobe", goudron.difference(unary_union([blanc, jaune])))
a_plat("marques", "peinture", blanc.intersection(goudron))
a_plat("marques", "jaune", jaune.intersection(goudron))
xz = plaque(goudron)
heurter("enrobe", np.stack([xz[:, 0], 0 * xz[:, 0], xz[:, 1]], 1), np.arange(len(xz)).reshape(-1, 3))

# --- Voies en relief -------------------------------------------------------------------------
for voie, z1, z0, px, pz, m, h in R.ZONES:
    x0, demi = R.VOIES[voie]
    g = lambda X, Z, h=h, x0=x0: h(X - x0, Z)  # noqa: E731
    xs, zs = pas(x0 - demi, x0 + demi, px), utile(pas(z0, z1, pz), xs_de(x0, demi), g)
    v, t = grille(xs, zs, g)
    uv = np.stack([(v[:, 0] - x0) / 4.0, v[:, 2] / 4.2], 1) * 4.0 if m == "paves" else None
    couleurs = None
    if h is R.ville:                                           # coussins et ralentisseurs rouges
        z = v[:, 2]
        rouge = (v[:, 1] > .004) & ((np.abs(z - 38) < 2) | (np.abs(z - 22) < 2) | (np.abs(z - 2) < 2.4))
        couleurs = np.where(rouge[:, None], [.95, .30, .20], [1, 1, 1])
    if h is R.alternees:                                       # chaque bosse peinte en jaune
        couleurs = np.where((v[:, 1] > .012)[:, None], [1., .66, .16], [1, 1, 1])
    n = normales(v, t)
    poser("obstacles", m, v, t, uv, couleurs, n)
    # Collision des pavés deux fois moins fine : un pneu ne sent pas mieux.
    fin = grille(pas(x0 - demi, x0 + demi, .20), utile(pas(z0, z1, .15), xs_de(x0, demi), g), g) if px <= .1 else (v, t)
    heurter(m, *fin)
    for x in (x0 - demi, x0 + demi):                           # flancs
        y = g(np.full(len(zs), x), zs)
        if np.abs(y).max() < .02:
            continue
        bas = np.where(y >= 0, -.05, .0)
        w = np.concatenate([np.stack([np.full(len(zs), x), y, zs], 1), np.stack([np.full(len(zs), x), bas, zs], 1)])
        i, k = np.arange(len(zs) - 1), len(zs)
        t = np.concatenate([np.stack([i, i + 1, i + k], 1), np.stack([i + 1, i + 1 + k, i + k], 1)])
        t = np.concatenate([t, t[:, ::-1]])
        poser("obstacles", "beton", w, t)
        if np.abs(y).max() > .3:
            heurter("beton", w, t)
xg, demi = R.VOIES[R.GRAVIER[0]]
a_plat("piste", "gravier", R.rectangle(*R.GRAVIER), choc="gravier")
for z0, long in ((78, 2.0), (-20, 2.0), (56, 0)):
    for k in range(4):
        u = -2.55 + 1.7 * k
        a = z0 + long if long else 61.3
        drape("ville", [(u - .35, a), (u + .35, a), (u, a - 1.2)])

# --- Virage relevé ---------------------------------------------------------------------------
angles = np.linspace(0, np.pi, 193)
b = np.tan(R.devers(angles))
rangs = [("enrobe", R.DEDANS, 0.), ("enrobe", R.DEDANS + .425, 0), ("peinture", R.DEDANS + .575, 0),
         ("enrobe", R.RAYON - .06, 0), ("peinture", R.RAYON + .06, 0), ("enrobe", R.DEHORS - .575, 0),
         ("peinture", R.DEHORS - .425, 0), ("enrobe", R.DEHORS, 0)]


def ruban(r0, r1, h0, h1):
    pts = [np.stack([r * np.cos(angles), h, -R.DROITE - r * np.sin(angles)], 1) for r, h in ((r0, h0), (r1, h1))]
    i, k = np.arange(len(angles) - 1), len(angles)
    return np.concatenate(pts), np.concatenate([np.stack([i, i + k, i + 1], 1), np.stack([i + 1, i + k, i + k + 1], 1)])


long = angles * R.RAYON
for (_, r0, _), (m, r1, _) in zip(rangs, rangs[1:]):
    v, t = ruban(r0, r1, (r0 - R.DEDANS) * b, (r1 - R.DEDANS) * b)
    uv = np.stack([np.repeat([r0, r1], len(angles)), np.tile(long, 2)], 1)
    poser("piste", m, v, t, uv, None, normales(v, t))
v, t = ruban(R.DEDANS, R.DEHORS, 0 * b, R.LARGE * b)
heurter("enrobe", v, t)
haut = R.LARGE * b
talus = [(R.DEHORS, haut), (R.DEHORS + 1.2, haut * .985), (R.DEHORS + R.TALUS * .6, haut * .42), (R.DEHORS + R.TALUS, 0 * b)]
for (r0, h0), (r1, h1) in zip(talus, talus[1:]):
    v, t = ruban(r0, r1, h0, h1)
    # Un modèle à part : la carte du jeu écarte un décor haut et immense, et montre la piste.
lointain.ajouter("collines", M["herbe"], v, t, None, teinte_herbe(v[:, [0, 2]]), normales(v, t))
heurter("herbe", v, t)

# --- Prairie ---------------------------------------------------------------------------------
demi_tour = box(-R.DEHORS - R.TALUS - 1, -R.DROITE - R.DEHORS - R.TALUS - 1, R.DEHORS + R.TALUS + 1, -R.DROITE)
bord = unary_union([R.stade(R.DEHORS, 192), R.stade(R.DEHORS + R.TALUS, 192).intersection(demi_tour)])
occupe = unary_union([goudron, bord.difference(R.stade(R.DEDANS, 192)),
                      *[R.rectangle(v, a, c) for v, a, c, *_ in R.ZONES], R.rectangle(*R.GRAVIER)])
plat = R.stade(PLAT).difference(occupe)
carreaux = [box(x, z, x + 20, z + 20) for x in range(-180, 180, 20) for z in range(-340, 340, 20)]
bouts = [p for c in carreaux for p in shapely.get_parts(plat.intersection(c)) if p.geom_type == "Polygon" and p.area > .01]
for p in bouts:
    a_plat("prairie", "herbe", p, couleurs=teinte_herbe)
xz = plaque(plat)
heurter("herbe", np.stack([xz[:, 0], 0 * xz[:, 0], xz[:, 1]], 1), np.arange(len(xz)).reshape(-1, 3))


def colline(X, Z):
    """Campagne vallonnée, plate au bord du centre d'essai."""
    dz = np.maximum(np.abs(Z) - R.DROITE, 0)
    d = np.hypot(X, dz) - PLAT
    n = (np.sin(X * .0105 + .8) * np.cos(Z * .0090 - .5) + .5 * np.sin(X * .021 - Z * .018 + 1.7)
         + .25 * np.sin(X * .047 + Z * .039))
    return R.lisse(0, 170, d) * (9 + 9 * n)


stade_plat = R.stade(PLAT)
v, t = grille(pas(-MONDE, MONDE, 10), pas(-MONDE, MONDE, 10), colline)
centre = v[t].mean(1)[:, [0, 2]]
dehors = ~shapely.contains_xy(R.stade(PLAT - 14), centre[:, 0], centre[:, 1])
t = t[dehors]
# Sous le bord du plat, la grille passe 3 cm plus bas : une seule surface visible à la fois.
v[shapely.contains_xy(R.stade(PLAT - .5), v[:, 0], v[:, 2]), 1] -= .03
garde, rang = np.unique(t, return_inverse=True)
v, t = v[garde], rang.reshape(-1, 3)
# Un modèle à part : la carte du jeu écarte un décor haut et immense, et montre la piste.
lointain.ajouter("collines", M["herbe"], v, t, None, teinte_herbe(v[:, [0, 2]]), normales(v, t))
heurter("herbe", v, t)

# --- Fichiers --------------------------------------------------------------------------------
(ASSETS / "models/piste").mkdir(parents=True, exist_ok=True)
(ASSETS / "scenes").mkdir(parents=True, exist_ok=True)
print("sol.glb", sol.ecrire(ASSETS / "models/piste/sol.glb"), "triangles")
print("collines.glb", lointain.ecrire(ASSETS / "models/piste/collines.glb"), "triangles")
entites = []


def entite(nom, **c):
    entites.append({"id": len(entites) + 1, "components": {"Name": nom, **c}})
    return len(entites)


def place(x, y, z, yaw=0, s=None):
    return {"translation": [round(float(k), 3) for k in (x, y, z)]} | (
        {"rotation": [0, round(float(yaw), 1), 0]} if yaw else {}) | ({"scale": s} if s else {})


def forme(v, t):
    v, inverse = np.unique(np.round(v, 3), axis=0, return_inverse=True)
    t = inverse.ravel()[t]
    t = t[(t[:, 0] != t[:, 1]) & (t[:, 1] != t[:, 2]) & (t[:, 0] != t[:, 2])]
    return {"mesh": {"vertices": v.tolist(), "triangles": t.tolist()}}


entite("Ciel", RenderSettings={"exposure": {"compensation": 0.0}}, Environment={"time_of_day": 10.2, "day_length": 0, "weather": "clear", "season": "summer",
                            "wind": [2.5, 1.0], "roughness": .05})
entite("Sol", Transform3d=place(0, 0, 0), Model3d={"model": "models/piste/sol.glb"})
entite("Collines", Transform3d=place(0, 0, 0), Model3d={"model": "models/piste/collines.glb"})
for surface, morceaux in collisions.items():
    base, vs, ts = 0, [], []
    for v, t in morceaux:
        vs.append(v), ts.append(t + base)
        base += len(v)
    entite(f"Sol {surface}", Transform3d=place(0, 0, 0), RigidBody3d={"kind": "fixed"},
           Collider3d={"layer": "terrain", "shape": forme(np.concatenate(vs), np.concatenate(ts))},
           RealMaterial={"material": SOL[surface]})
gx = R.VOIES["gue"][0]
entite("Eau du gué", Transform3d=place(gx, R.EAU, 45),
       Water={"kind": "river", "size": [7.6, 46], "wave_height": .015, "flow": [.05, 0], "depth": .35, "color": [.05, .10, .08]})
decor.poser(ASSETS, entite, place, forme, colline, occupe)
decor.voiture(entite, place)
(ASSETS / "scenes/piste.sescene").write_text(
    "{\n\"version\": 2,\n\"entities\": [\n" + ",\n".join(
        json.dumps(e, ensure_ascii=False, separators=(",", ":")) for e in entites) + "\n]\n}\n")
print(len(entites), "entités", sum((ASSETS / f).stat().st_size for f in (
    "models/piste/sol.glb", "models/piste/decor.glb", "scenes/piste.sescene")) // 1000, "ko")
