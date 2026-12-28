"""Assemble `assets/scenes/lac.sescene` : ciel, eau, sol, village, lampes, forêt, fleurs, caméra.
`python3 scene.py [nom heure œil visée]` écrit aussi une vue fixe pour les essais."""

import json
import sys

import numpy as np

from outils import CACHE, ICI, bruit, lisse
from relief import CENTRE, COTE, PONTON, TERRASSE, au_quai, rive, sentier, sol

SCENES = ICI.parent / "assets" / "scenes"
r = np.random.default_rng(31)
entites = []


def entite(nom, **c):
    entites.append({"id": len(entites) + 1, "components": {"Name": nom, **c}})


def modele(nom, fichier, x=0., y=0., z=0., tour=0., taille=1., penche=(0., 0.)):
    t = {"translation": [round(float(v), 3) for v in (x, y, z)]}
    if tour or penche != (0., 0.):
        t["rotation"] = [round(float(penche[0]), 1), round(float(tour), 1), round(float(penche[1]), 1)]
    if taille != 1.:
        t["scale"] = [round(float(taille), 3)] * 3
    entite(nom, Transform3d=t, Model3d={"model": f"models/{fichier}.glb"})


def semer(n, x0, x1, z0, z1, poids, ecart, essais=60):
    """Points au hasard selon `poids(x, z)` (0 à 1), jamais plus près que `ecart`."""
    cases, gardes = {}, []
    X = np.stack([r.uniform(x0, x1, n * essais), r.uniform(z0, z1, n * essais)], 1)
    X = X[poids(X[:, 0], X[:, 1]) > r.random(len(X))]
    for p in X:
        c = (int(p[0] // ecart), int(p[1] // ecart))
        if any(np.hypot(*(p - q)) < ecart for i in (-1, 0, 1) for j in (-1, 0, 1) for q in cases.get((c[0] + i, c[1] + j), ())):
            continue
        cases.setdefault(c, []).append(p)
        gardes.append(p)
        if len(gardes) == n:
            break
    return np.array(gardes)


def hors_village(x, z, marge=5.):
    u, v = au_quai(x, z)
    return ~((u > -6 - marge) & (u < 63 + marge) & (v > -4) & (v < 52 + marge))


def pre(x, z):
    """Le pré ouvert où passe la caméra (1 dedans)."""
    return lisse(56, 42, np.hypot(x + 24, (z - 12) * 1.55))


def ciel(heure):
    entite("Ciel", Environment={"time_of_day": heure, "day_length": 0, "weather": "clear", "season": "summer", "wind": [1.6, .7], "roughness": .3},
           LivingSky={"cover": {"cumulus": .42, "stratus": 0., "cirrus": .55, "rain": 0.}, "temperature": 19., "humidity": .36, "instability": .45, "speed": 1., "seed": 12})
    entite("Lac", Transform3d={"translation": [-8, 0, -62]},
           Water={"kind": "river", "size": [210, 170], "wave_height": .022, "flow": [.05, .02], "depth": 7})


def monde():
    for m in ("montagnes", "tour_du_lac", "sol_ouest", "sol_est", "village"):
        modele(m.replace("_", " ").capitalize(), m)
    for x, y, z, lm, portee in json.loads((CACHE / "lampes.json").read_text()):
        entite("Lampe", Transform3d={"translation": [x, y, z]},
               PointLight={"color": [1., .60, .28], "range": portee, "lumens": lm, "shadows": lm >= 700})


def foret():
    h = lambda p: sol(p[:, 0], p[:, 1])

    def bois(x, z):
        d = rive(x, z)
        return lisse(6, 12, d) * hors_village(x, z) * (1 - pre(x, z)) * (.35 + .65 * lisse(-.35, .1, bruit(x / 28, z / 28, 101)))

    proche = lambda x, z: bois(x, z) * (np.hypot(x + 5, z - 5) < 105)
    p = semer(620, -110, 100, -95, 110, proche, 3.3)
    for (x, z), y in zip(p, h(p)):
        k = r.random()
        bord = pre(x, z) > .01 or rive(x, z) < 14
        nom = (("bouleau_1", "bouleau_2", "epicea_jeune", "buisson", "epicea_2")[r.integers(5)] if bord and k < .6
               else ("epicea_1", "epicea_2", "epicea_3", "epicea_jeune")[r.choice(4, p=[.34, .3, .24, .12])])
        modele("Arbre", nom, x, y - .1, z, r.uniform(0, 360), r.uniform(.8, 1.25))
    p = semer(3400, -250, 250, -285, 218, lambda x, z: bois(x, z) * (np.hypot(x + 5, z - 5) >= 105), 4.2, 14)
    for (x, z), y in zip(p, h(p)):
        modele("Épicéa", "epicea_loin", x, y - .3, z, r.uniform(0, 360), r.uniform(.75, 1.35))
    # Les pentes : la forêt peinte sur les montagnes, en vrais arbres jusqu'à 750 m.
    masque = np.load(CACHE / "foret.npy")
    n = masque.shape[0]

    def pentes(x, z):
        i = np.clip(((np.stack([z - CENTRE[1], x - CENTRE[0]]) / COTE + .5) * n).astype(int), 0, n - 1)
        tour = (x > -254) & (x < 254) & (z > -288) & (z < 220)
        return masque[i[0], i[1]] / 255. * ~tour * lisse(780, 620, np.hypot(x, z + 60)) * (z < 420)

    p = semer(6500, -760, 760, -800, 420, pentes, 5.5, 14)
    for (x, z), y in zip(p, sol(p[:, 0], p[:, 1], False)):
        modele("Épicéa", "epicea_loin", x, y - 1.2, z, r.uniform(0, 360), r.uniform(.8, 1.5))
    # Arbres choisis qui encadrent les vues.
    for nom, x, z, t, e in (("bouleau_1", -31, 3.2, 40, 1.), ("bouleau_2", -28.6, 1.6, 200, 1.05), ("epicea_3", -36, 24, 10, 1.1),
                            ("epicea_1", -31, 27, 90, 1.), ("epicea_jeune", -27, 22.5, 0, 1.), ("bouleau_2", 1.5, 19, 300, 1.1), ("buisson", -.5, 15.8, 120, .9),
                            ("bouleau_1", -13, 24, 10, 1.05), ("tilleul", 5.8, 12.5, 30, .85)):
        modele("Arbre", nom, x, float(sol(x, z)) - .08, z, t, e)


def loin_du_trajet(x, z, large=.95):
    """Rien ne pousse contre l'objectif de la caméra."""
    d = np.full(np.shape(x), 9.)
    for ((ax, _, az), _), ((bx, _, bz), _) in zip(TRAJET[:-1], TRAJET[1:]):
        t = np.clip(((x - ax) * (bx - ax) + (z - az) * (bz - az)) / ((bx - ax) ** 2 + (bz - az) ** 2), 0, 1)
        d = np.minimum(d, np.hypot(x - ax - t * (bx - ax), z - az - t * (bz - az)))
    return d > large


def bord():
    """Rochers, roseaux, fougères, fleurs et touffes autour du trajet."""
    def tas(n, liste, x0, x1, z0, z1, w, ecart, e0, e1, enfonce=.0):
        p = semer(n, x0, x1, z0, z1, w, ecart)
        for (x, z), y in zip(p, sol(p[:, 0], p[:, 1])):
            modele("Plante" if enfonce < .05 else "Rocher", liste[r.integers(len(liste))], x, y - enfonce, z, r.uniform(0, 360), r.uniform(e0, e1))

    zone = (-42, 9, -6, 30)
    hv = lambda x, z: hors_village(x, z, -4)
    libre = lambda x, z: (sentier(x, z) < .15) * hv(x, z) * loin_du_trajet(x, z)
    rivage = lambda x, z: np.exp(-((rive(x, z) - .5) / 1.3) ** 2) * hv(x, z) * (np.abs(x - PONTON[0]) > 1.6)
    tas(150, ("rocher_4", "rocher_3", "rocher_4"), *zone, rivage, .35, .5, 1.3, .06)
    tas(16, ("rocher_2", "rocher_3"), *zone, rivage, 2.2, .6, 1.1, .12)
    tas(130, ("rocher_4",), *zone, lambda x, z: (sentier(x, z) > .05) * (sentier(x, z) < .5) * hv(x, z), .3, .25, .8, .05)
    tas(70, ("roseaux",), -70, 6, -12, 6, lambda x, z: np.exp(-((rive(x, z) + .5) / .7) ** 2) * (bruit(x / 5, z / 5, 111) > .05) * (np.abs(x - PONTON[0]) > 2.5), .7, .8, 1.25)
    tas(60, ("fougere",), -60, 20, -5, 45, lambda x, z: (1 - pre(x, z)) * (rive(x, z) > 7) * hors_village(x, z, 0), 1., .8, 1.5)
    # Fleurs par nappes, plus serrées le long du sentier.
    for i, (nom, n, e) in enumerate((("marguerites", 420, .3), ("lupins", 240, .4), ("boutons_or", 380, .3), ("trefles", 260, .3))):
        w = lambda x, z, i=i: libre(x, z) * (rive(x, z) > 2.2) * lisse(-.12, .3, bruit(x / 4.2, z / 4.2, 120 + i)) * (.35 + .65 * np.exp(-(np.abs(z - 11) / 7) ** 2))
        tas(n, (nom,), *zone, w, e, .8, 1.3)
    herbe = lambda x, z: libre(x, z) * (rive(x, z) > .9) * (.25 + .75 * lisse(.5, 3.5, np.abs(z - 11)))
    tas(1100, ("touffe_verte", "touffe_graines", "touffe_seche", "touffe_verte"), *zone, herbe, .28, .7, 1.25)
    bords = lambda x, z: (sentier(x, z) < .4) * (sentier(x, z) > .01) * hv(x, z)
    tas(260, ("touffe_verte", "trefles", "touffe_verte"), *zone, bords, .22, .45, .8)
    for nom, x, z, t, e, y in (("rocher_1", -13.5, 8.1, 40, .62, .2), ("rocher_2", -11.6, 8.5, 200, .7, .15), ("rocher_1", -26, 1.0, 120, .8, .5)):
        modele("Rocher", nom, x, float(sol(x, z)) - y, z, t, e)


def herbes():
    """Herbe du moteur, de part et d'autre du sentier."""
    vert = [.105, .15, .036]
    for x0, x1, z0, z1 in ((-62, -30, 5.5, 10.), (-30, -5, 4.2, 9.9), (-62, -29, 14.5, 44), (-29, -4, 12.6, 44), (-4, 3, 11.0, 30)):
        entite("Herbe", Transform3d={"translation": [(x0 + x1) / 2, TERRASSE + .0, (z0 + z1) / 2]},
               GrassField={"area": [x1 - x0, z1 - z0], "density": 260, "height": .34, "radius": 34, "color": vert})


def camera(oeil, vise):
    entite("Caméra", Transform3d={"translation": list(oeil)}, Camera3d={"fov": 42, "near": .12, "far": 9000, "target": list(vise)})


# Le travelling : œil (x, y, z) puis point visé, à intervalles réguliers.
TRAJET = [
    ((-27.5, 1.32, 13.6), (8, 3.0, -8)),
    ((-22.5, 1.34, 12.9), (10, 3.6, -7)),
    ((-16.5, 1.42, 12.2), (13, 4.2, -5)),
    ((-10.0, 1.55, 11.3), (17, 4.6, -4)),
    ((-3.5, 1.85, 9.6), (23, 4.6, -6)),
    ((2.8, 2.15, 6.9), (29, 4.2, -8)),
    ((8.6, 2.35, 3.0), (33, 4.0, -8)),
    ((13.6, 2.45, .4), (36, 4.0, -9)),
    ((17.6, 2.6, -1.6), (30, 4.6, -26)),
    ((19.4, 3.0, -4.6), (4, 7.0, -50)),
    ((18.2, 3.6, -8.6), (-22, 9.0, -52)),
    ((14.8, 4.2, -12.4), (-34, 11.0, -44)),
]
DUREE = 30.


def travelling(nom="travelling", pas=.05):
    """Le trajet en clés serrées : une courbe lisse, la même à chaque tournage."""
    from scipy.interpolate import CubicSpline
    k = np.linspace(0, DUREE, len(TRAJET))
    t = np.arange(0, DUREE + pas / 2, pas)
    piste = {}
    for champ, i in (("eye", 0), ("look_at", 1)):
        c = CubicSpline(k, np.array([p[i] for p in TRAJET], float), bc_type="natural")(t)
        piste[champ] = [{"t": round(float(a), 3), "value": [round(float(q), 4) for q in v], "ease": "linear"} for a, v in zip(t, c)]
    dossier = ICI.parent / "assets" / "cine"
    dossier.mkdir(exist_ok=True)
    (dossier / f"{nom}.secine").write_text(json.dumps({"version": 1, "name": "Travelling de référence", "duration": DUREE, "fps": 60, "camera": piste}, ensure_ascii=False) + "\n")


def ecrire(nom):
    SCENES.mkdir(exist_ok=True)
    (SCENES / f"{nom}.sescene").write_text('{"version": 2, "entities": [\n' + ",\n".join(json.dumps(e, ensure_ascii=False) for e in entites) + "\n]}\n")
    print(nom, len(entites), "entités")


if __name__ == "__main__":
    nom, heure, oeil, vise = (sys.argv[1:] + [None] * 4)[:4]
    ciel(float(heure or 17.6))
    monde()
    foret()
    bord()
    herbes()
    travelling()
    if not nom:
        entite("Travelling", CinePlayback={"cine": "cine/travelling.secine", "loop": True})
    lire = lambda t: [float(v) for v in t.split(",")]
    camera(lire(oeil) if oeil else TRAJET[0][0], lire(vise) if vise else TRAJET[0][1])
    ecrire(nom or "lac")
