"""Vie autour de la station « LE COL » : trottoir, étals, fleurs, borne de recharge, pneus, bois, chaise du pompiste…

Mêmes règles et mêmes aides que `station.py` (avant = +Y). Une même planche de teintes et une même planche
d'affiches servent partout. `python decors/modeles/vie.py` réécrit `decors/poses/vie.json`.
"""
import sys

if __name__ == "__main__":
    import pathlib
    sys.path[:0] = [str(pathlib.Path(__file__).resolve().parents[1] / d) for d in ("outils", "modeles")]
import commun
from commun import *

_deja, _seule = set(commun.MODELES), "station" not in sys.modules
from station import (AU, Peint, Produits, affiche, chiffres, fil, lettres, lumineuse, montagne, pave, pneu, repere, salir, teint, tour)  # noqa: E402

if _seule:      # famille fabriquée seule : les modèles de `station` restent déclarés par `station`
    for _n in set(commun.MODELES) - _deja:
        del commun.MODELES[_n]
    del sys.modules["station"]


PETALES = {"rouge": (0.72, 0.03, 0.03), "rose": (0.80, 0.16, 0.30), "blanc": (0.95, 0.93, 0.88), "orange": (0.90, 0.28, 0.03)}


def feuillage(m, centres, rayon, nombre, fleurs=("rouge", "rouge", "rose"), part=0.3, tombe=0.0):
    """Touffe dense autour de `centres` : cœur sombre, feuilles larges, fleurs à cinq pétales en surface.
    `tombe` fait retomber le bas. Les couleurs sont portées par les sommets : une seule matière."""
    h, mat = m.hasard, m.matiere("teintes", traversable=True)
    som, faces, coul = [], [], []

    def ajoute(pts, fs, c):
        n = len(som)
        som.extend(pts)
        faces.extend(tuple(n + i for i in f) for f in fs)
        coul.extend([c] * len(pts))

    for cx, cy, cz in centres:
        for i in range(nombre):
            a, t = h.uniform(0, TAU), h.uniform(-1.0 if tombe else -0.15, 1)
            fleur = h.random() < part
            e = math.sqrt(max(0.05, 1 - t * t * 0.85)) * (h.uniform(0.92, 1.04) if fleur else h.uniform(0.45, 0.98))
            q = Vector((cx + rayon * e * math.cos(a), cy + rayon * e * math.sin(a), cz + (rayon * 0.8 if t > 0 else rayon + tombe) * t))
            dehors = Vector((math.cos(a), math.sin(a), 0.9 * t + 0.3)).normalized()
            if not fleur:
                d = (dehors + Vector((h.uniform(-.6, .6), h.uniform(-.6, .6), h.uniform(-.5, .3)))).normalized()
                cote = d.cross(Vector((h.uniform(-.4, .4), h.uniform(-.4, .4), 1))).normalized()
                l, g = h.uniform(0.065, 0.10), h.uniform(0.028, 0.040)
                k = h.uniform(0.55, 1.1) * (0.45 + 0.55 * e)
                ajoute([q, q + d * l * 0.35 + cote * g, q + d * l * 0.8 + cote * g * 0.6, q + d * l, q + d * l * 0.8 - cote * g * 0.6, q + d * l * 0.35 - cote * g],
                       [(0, 1, 2, 3, 4, 5)], (0.13 * k, 0.30 * k, 0.055 * k))
            else:
                n = (dehors + Vector((h.uniform(-.4, .4), h.uniform(-.4, .4), h.uniform(-.2, .4)))).normalized()
                x = n.cross(Vector((0, 0, 1)) if abs(n.z) < 0.95 else Vector((1, 0, 0))).normalized()
                y, r, k = n.cross(x), h.uniform(0.026, 0.036), h.uniform(0.75, 1.0)
                ajoute([q + n * 0.02 + (x * math.cos(TAU * j / 10) + y * math.sin(TAU * j / 10)) * (r if j % 2 else r * 0.6) for j in range(10)],
                       [tuple(range(10))], tuple(v * k for v in PETALES[h.choice(fleurs)]))
    o = teint(m.maille(som, faces, mat, lisse=False), "blanc")
    c = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
    o.data.color_attributes.active_color = c
    for i, q in enumerate(coul):
        c.data[i].color = (*q, 1)


@modele("vie_trottoir", "Trottoir de béton de la boutique, 13 × 1,75 m, joints, caniveau à grille et bordure usée ; collision : le terrain")
def vie_trottoir(m):
    beton, p = m.matiere("beton", (0.86, 0.85, 0.82), traversable=True), Peint(m)
    h = 0.035
    n = 7
    for k in range(n):      # sept dalles séparées par un joint creux de 1 cm
        a, b = -6.5 + 13 * k / n + 0.005, -6.5 + 13 * (k + 1) / n - 0.005
        xs, ys = [a + (b - a) * i / 4 for i in range(5)], (3.56, 3.7, 4.2, 4.75, 5.12)
        o = m.nappe([[(Vector((x, y, h)), (x, y)) for x in xs] for y in ys], beton)
        ton = m.hasard.uniform(0.86, 1.0)
        m.teinter(o, lambda x, y, z: (ton * (0.70 if y < 3.6 else 1.0) * (0.93 if abs(x + 0.75) < 0.9 else 1.0),) * 3)
        pave(m, (a, 3.56, -0.12), (b, 5.12, h - 0.004), beton)
        bord = 0.004 * m.hasard.randrange(3)
        o = m.boite(((a + b) / 2, 5.32 - bord, h / 2 - 0.05), (b - a, 0.14, h + 0.1), beton, 0.012)
        m.teinter(o, lambda *_: (0.95, 0.93, 0.88))
    gris = m.matiere("teintes", traversable=True)
    teint(m.boite((0, 5.185, -0.04), (12.98, 0.13, 0.08), gris), "noir")
    for k in range(130):    # barreaux de la grille du caniveau
        teint(m.boite((-6.45 + 12.9 * k / 129, 5.185, h - 0.012), (0.028, 0.13, 0.02), gris), "gris")
    # Bande jaune de bordure, usée : dix-huit morceaux dont certains ont disparu.
    for k in range(26):
        if k % 9 == 4:
            continue
        x = -6.4 + 12.8 * (k + 0.5) / 26
        teint(m.boite((x, 5.32, h + 0.0015), (12.8 / 26 - m.hasard.uniform(0, 0.06), 0.10, 0.001), gris), "ocre" if k % 4 == 1 else "jaune")
    del p


@modele("vie_paillasson", "Paillasson de coco « BIENVENUE », 1,1 × 0,7 m")
def vie_paillasson(m):
    mat = m.matiere("teintes", traversable=True)
    teint(m.boite((0, 0, 0.012), (1.1, 0.7, 0.024), mat, 0.006), "ocre")
    for a, b, l, q in ((0, 0.31, 1.04, 0.03), (0, -0.31, 1.04, 0.03), (0.5, 0, 0.03, 0.62), (-0.5, 0, 0.03, 0.62)):
        teint(m.boite((a, b, 0.0245), (l, q, 0.002), mat), "vert_sombre")
    with repere(m, Matrix.Translation((0, 0, 0.026)) @ Matrix.Rotation(math.pi, 4, "Z") @ Matrix.Rotation(math.pi / 2, 4, "X") @ Matrix.Rotation(math.pi, 4, "Y")):
        o = lettres(m, "BIENVENUE", 0.115, (0, 0, 0), mat, "noir", 0, gras=0.03)
    haut = [v.co.z for v in o.data.vertices]
    o.data.transform(Matrix.Translation((0, 0, 0.0262 - max(haut))))


@modele("vie_etal", "Étal de vitrine : cageots inclinés de pommes, bocaux, pains et cartes, 2,3 × 0,62 m", tolerance=0.125)  # le jour sous le plateau
def vie_etal(m):
    bois, p, prod, h = m.matiere("bois_clair"), Peint(m), Produits(m), m.hasard
    for x in (-1.09, 1.09):
        for y in (-0.26, 0.26):
            m.boite((x, y, 0.30), (0.06, 0.06, 0.60), bois, 0.004, uv="z")
    m.boite((0, 0, 0.60), (2.3, 0.62, 0.04), bois, 0.005, uv="x")
    m.boite((0, 0, 0.18), (2.24, 0.56, 0.03), bois, 0.005, uv="x")
    m.choc_boite((0, 0, 0.61), (2.3, 0.62, 0.05))
    m.choc_boite((0, 0, 0.285), (2.16, 0.42, 0.2))
    for k in range(8):
        prod.boite(-0.98 + 0.28 * k, h.uniform(-0.05, 0.05), 0.195, 0.24, 0.42, h.uniform(0.2, 0.34), (h.randrange(8), h.randrange(6)))
    fruits = ("rouge", "vert", "orange", "jaune")
    for i in range(4):
        x0 = -0.86 + 0.573 * i
        with repere(m, Matrix.Translation((x0, 0.04, 0.64)) @ Matrix.Rotation(math.radians(-12), 4, "X")):
            for s in (-1, 1):
                m.boite((0, 0.22 * s, 0.07), (0.53, 0.014, 0.12), bois, 0.002, uv="x")
                m.boite((0.258 * s, 0, 0.07), (0.014, 0.44, 0.12), bois, 0.002, uv="y")
            m.boite((0, 0, 0.012), (0.52, 0.44, 0.012), bois, uv="x")
            m.choc_boite((0, 0, 0.09), (0.53, 0.45, 0.17))
            if i in (0, 2):
                for a in range(6):
                    for b in range(5):
                        c = fruits[(i + (a > 2)) % 4]
                        p.tour([(0.001, -0.036), (0.030, -0.026), (0.041, 0.0), (0.032, 0.028), (0.001, 0.03)],
                               (-0.215 + 0.086 * a + h.uniform(-.006, .006), -0.17 + 0.086 * b, 0.075 + 0.012 * ((a + b) % 2)), c, 8)
            elif i == 1:
                for a in range(5):
                    for b in range(3):
                        c = ("rouge_sombre", "ocre", "orange", "vert_sombre", "jaune")[(a + b) % 5]
                        p.cylindre((-0.2 + 0.1 * a, -0.14 + 0.14 * b, 0.085), 0.04, 0.11, c, 10)
                        p.cylindre((-0.2 + 0.1 * a, -0.14 + 0.14 * b, 0.148), 0.042, 0.018, "creme", 10)
            else:
                for a in range(5):
                    p.tour([(0.001, -0.2), (0.03, -0.17), (0.044, -0.05), (0.044, 0.06), (0.03, 0.17), (0.001, 0.2)], (-0.2 + 0.1 * a, 0, 0.08), "ocre", 8, (90, 0, h.uniform(-5, 5)))
        p.boite((x0, 0.3, 0.72), (0.2, 0.008, 0.09), "noir", 0, (-14, 0, 0))
        lettres(m, ("2,90 €", "4,50 €", "3,20 €", "1,40 €")[i], 0.045, (x0, 0.318, 0.72), p.mat, "blanc", 0)
    prod.fini()


@modele("vie_panier_fleurs", "Panier de géraniums suspendu à une potence de fer forgé ; accroche au mur en (0, 0, 2,7)", hauteur_joueur=1.6)
def vie_panier_fleurs(m):
    p = Peint(m)
    p.boite((0, 0.01, 2.6), (0.04, 0.02, 0.36), "noir", 0.003)
    p.tube([(0, 0.02, 2.72), (0, 0.2, 2.76), (0, 0.4, 2.74), (0, 0.46, 2.68)], 0.009, "noir", 6)
    p.tube([(0, 0.02, 2.48), (0, 0.12, 2.56), (0, 0.26, 2.7), (0, 0.34, 2.74)], 0.007, "noir", 6)
    c = (0, 0.44, 2.18)
    for k in range(3):
        a = TAU * k / 3 + 0.4
        p.tube([(0, 0.45, 2.68), (c[0] + 0.17 * math.cos(a), c[1] + 0.17 * math.sin(a), 2.22)], 0.004, "noir", 4)
    p.tour([(0.001, -0.15), (0.09, -0.12), (0.15, -0.04), (0.175, 0.04), (0.16, 0.045)], c, "brun", 14)
    p.cylindre((0, 0.44, 2.2), 0.16, 0.02, "noir", 14)
    feuillage(m, [(0, 0.44, 2.24)], 0.25, 520, ("rouge", "rouge", "rose"), 0.26, tombe=0.12)


@modele("vie_jardiniere", "Jardinière de fenêtre de 1,5 m, géraniums retombants ; accroche au mur en (0, 0, 0)", hauteur_joueur=0.1)
def vie_jardiniere(m):
    p = Peint(m)
    p.extrude([(0.02, 0.0), (0.18, 0.0), (0.21, 0.17), (0.0, 0.17)], 1.5, "brun", "yz", (-0.75, 0, 0))
    p.boite((0, 0.105, 0.165), (1.52, 0.23, 0.02), "brun", 0.004)
    feuillage(m, [(-0.63 + 0.18 * k, 0.12, 0.2) for k in range(8)], 0.15, 105, ("rouge", "rouge", "rose"), 0.25, tombe=0.05)


@modele("vie_presentoir_pneus", "Présentoir de huit pneus neufs sur deux étages, avec pancarte", tolerance=0.2, lisser=50)
def vie_presentoir_pneus(m):
    p, gomme = Peint(m), m.matiere("caoutchouc")
    l = 1.5
    for x in (-l / 2, l / 2):
        for y in (-0.22, 0.22):
            p.boite((x, y, 0.85), (0.04, 0.04, 1.7), "rouge", 0.003)
        for z in (0.16, 0.92, 1.66):
            p.boite((x, 0, z), (0.035, 0.42, 0.035), "rouge")
        p.poutre((x, -0.2, 0.2), (x, 0.2, 0.88), 0.012, 0.03, "rouge")
    for z in (0.16, 0.92):
        for y in (-0.15, 0.15):
            p.tube([(-l / 2, y, z), (l / 2, y, z)], 0.018, "gris_clair", 8)
        for k in range(4):      # chacun repose dans le creux des deux tubes
            pneu(m, gomme, (-0.55 + 0.367 * k, 0, z + 0.315), 0.33, 0.21, (0, 90, 0), 20)
        m.choc_boite((0, 0, z + 0.3), (l - 0.02, 0.5, 0.62))
    p.boite((0, 0.23, 1.62), (1.3, 0.02, 0.24), "jaune", 0.004)
    lettres(m, "PNEUS", 0.16, (0, 0.246, 1.62), p.mat, "noir", 0, gras=0.05)
    for x in (-l / 2, l / 2):
        m.choc_boite((x, 0, 0.85), (0.04, 0.48, 1.7))
    m.choc_boite((0, 0.23, 1.62), (1.3, 0.03, 0.24))


@modele("vie_bois", "Filets de bûches à vendre sur palette, avec ardoise de prix", tolerance=0.1)  # le creux entre les bûches
def vie_bois(m):
    bois, bout, p, h = m.matiere("bois_gris_massif"), m.matiere("bois_clair", (1.0, 0.86, 0.66)), Peint(m), m.hasard
    for y in (-0.36, 0, 0.36):
        m.boite((0, y, 0.05), (1.2, 0.1, 0.1), bois, 0.003, uv="x")
    for k in range(6):
        m.boite((-0.53 + 0.212 * k, 0, 0.111), (0.15, 0.8, 0.022), bois, 0.002, uv="y")
    ecorce = m.matiere("bois_gris_massif", (0.78, 0.60, 0.44))
    for j in range(3):
        for i in range(3):
            cx, z0 = -0.39 + 0.39 * i + h.uniform(-0.01, 0.01), 0.125 + 0.315 * j
            for a, r in ((0, 0), (0, 1), (60, 1), (120, 1), (180, 1), (240, 1), (300, 1)):
                q = 0.112 * r
                x, z = cx + q * math.cos(math.radians(a + 30)), z0 + 0.16 + q * math.sin(math.radians(a + 30))
                rr, lg = h.uniform(0.047, 0.056), h.uniform(0.62, 0.7)
                n = 7
                sec = [(x + rr * h.uniform(0.86, 1.05) * math.cos(TAU * t / n), z + rr * h.uniform(0.86, 1.05) * math.sin(TAU * t / n)) for t in range(n)]
                m.nappe([[(Vector((sx, y, sz)), (y, 0.05 * t)) for t, (sx, sz) in enumerate(sec + sec[:1])] for y in (-lg / 2, lg / 2)], ecorce)
                for s in (-1, 1):
                    m.maille([(sx, s * lg / 2, sz) for sx, sz in sec], [tuple(range(n))[::-s]], bout, uvs=[(0.3 + (sx - x) * 1.6 + 0.0, 0.3 + (sz - z) * 1.6) for sx, sz in sec])
            for y in (-0.22, 0.22):     # sangle du filet
                p.tube([(cx + 0.172 * math.cos(TAU * t / 12), y, z0 + 0.16 + 0.168 * math.sin(TAU * t / 12)) for t in range(12)], 0.004, "orange", 4, True)
    m.choc_boite((0, 0, 0.065), (1.2, 0.82, 0.13))
    m.choc_boite((0, 0, 0.6), (1.14, 0.66, 0.96))
    p.boite((0.28, 0.40, 0.42), (0.44, 0.02, 0.32), "noir", 0.003, (-8, 0, 0))
    lettres(m, "BOIS SEC", 0.06, (0.28, 0.428, 0.49), p.mat, "blanc", 0.012)
    lettres(m, "7 €", 0.1, (0.28, 0.40, 0.36), p.mat, "jaune", 0.022)


@modele("vie_lavage", "Poste de lave-glace : distributeur d'essuie-tout, seau, raclettes et gants, à fixer contre un poteau", tolerance=0.1)  # le seau est creux
def vie_lavage(m):
    p = Peint(m)
    p.boite((0, 0, 0.55), (0.34, 0.26, 1.1), "bleu", 0.02)
    p.boite((0, 0.132, 0.92), (0.24, 0.006, 0.2), "blanc", 0.002)
    lettres(m, "VITRES", 0.05, (0, 0.139, 0.96), p.mat, "bleu", 0)
    p.boite((0, 0.136, 0.87), (0.17, 0.006, 0.02), "noir")
    p.boite((0, 0.15, 0.845), (0.13, 0.002, 0.05), "blanc", 0, (12, 0, 0))
    p.boite((0, 0, 1.12), (0.4, 0.32, 0.05), "gris_fonce", 0.01)
    # Seau accroché devant, deux raclettes dedans.
    p.tour([(0.1, 0), (0.135, 0.24), (0.145, 0.245), (0.145, 0.255), (0.125, 0.25), (0.1, 0.17), (0.001, 0.17)], (0, 0.275, 0.42), "noir", 16)
    p.tube([(-0.14, 0.275, 0.66), (-0.1, 0.33, 0.58), (0, 0.41, 0.55), (0.1, 0.33, 0.58), (0.14, 0.275, 0.66)], 0.004, "acier", 5)
    for x, a in ((-0.05, 12), (0.06, -14)):
        with repere(m, Matrix.Translation((x, 0.27, 0.6)) @ Matrix.Rotation(math.radians(a), 4, "Y")):
            p.cylindre((0, 0, 0.27), 0.011, 0.62, "gris_clair", 8)
            p.boite((0, 0, 0.59), (0.24, 0.035, 0.03), "bleu", 0.005)
            p.boite((0, 0.02, 0.60), (0.23, 0.03, 0.04), "jaune", 0.008)
            p.boite((0, -0.022, 0.60), (0.24, 0.005, 0.045), "noir")
    # Corbeille attenante.
    p.boite((0.34, 0, 0.36), (0.3, 0.28, 0.7), "vert_sombre", 0.02)
    p.boite((0.34, 0, 0.74), (0.32, 0.3, 0.06), "gris_fonce", 0.01)
    p.boite((0.34, 0.142, 0.6), (0.2, 0.008, 0.1), "noir")
    m.choc_boite((0, 0, 0.56), (0.35, 0.27, 1.13))
    m.choc_boite((0.34, 0, 0.38), (0.3, 0.29, 0.76))
    m.choc_cylindre((0, 0.275, 0.55), 0.125, 0.24)


@modele("vie_distributeur", "Distributeur de boissons à façade lumineuse, 1 × 0,85 × 1,9 m")
def vie_distributeur(m):
    p, prod = Peint(m), Produits(m)
    fond = m.matiere("laque", (0.10, 0.36, 0.55), emission=(0.03, 0.16, 0.28))
    lampe = lumineuse(m, (0.86, 0.96, 1.0))
    l, d, h = 1.0, 0.8, 1.9
    p.boite((0, -0.02, h / 2 + 0.03), (l, d - 0.06, h - 0.06), "bleu_sombre", 0.02)
    p.boite((0, 0, 0.04), (l - 0.08, d - 0.12, 0.08), "noir")
    y = d / 2 - 0.04
    m.boite((0.13, y, 1.08), (0.70, 0.02, 1.2), m.matiere("laque", (0.8, 0.9, 1.0), emission=(0.34, 0.42, 0.48)))      # fond de vitrine éclairé
    for z in (0.47, 1.69):
        p.boite((0.13, y + 0.02, z), (0.74, 0.06, 0.03), "gris_clair", 0.004)
    for x in (-0.235, 0.495):
        p.boite((x, y + 0.02, 1.08), (0.03, 0.06, 1.25), "gris_clair", 0.004)
    for j in range(5):
        z = 0.52 + 0.235 * j
        p.boite((0.13, y + 0.035, z - 0.012), (0.70, 0.05, 0.012), "gris_clair")
        c = (m.hasard.randrange(8), 6 + m.hasard.randrange(2))
        for i in range(7):
            if i % 3 == 0:
                c = (m.hasard.randrange(8), 6 + m.hasard.randrange(2))
            prod.bouteille(-0.17 + 0.1 * i, y + 0.045, z, 0.032, 0.185, c, 8)
    m.boite((0.13, y + 0.012, 1.80), (0.72, 0.012, 0.16), fond)
    lettres(m, "FRAIS", 0.11, (0.13, y + 0.02, 1.80), lampe, relief=0.006, gras=0.05)
    # Colonne de paiement et trappe.
    p.boite((-0.37, y + 0.014, 1.2), (0.2, 0.012, 0.9), "gris_fonce", 0.004)
    p.boite((-0.37, y + 0.022, 1.52), (0.15, 0.006, 0.08), "ecran")
    chiffres(m, "1.50", 0.045, (-0.37, y + 0.0265, 1.52), m.matiere("plastique", (0.5, 1.0, 0.6), emission=(0.3, 1.0, 0.45)))
    for i in range(3):
        for j in range(4):
            p.boite((-0.415 + 0.045 * i, y + 0.024, 1.24 + 0.05 * j), (0.032, 0.01, 0.034), "gris_clair")
    p.boite((-0.37, y + 0.024, 1.1), (0.09, 0.012, 0.03), "noir")
    p.boite((-0.37, y + 0.024, 0.98), (0.1, 0.012, 0.1), "bleu_clair", 0.004)
    p.boite((0.13, y + 0.014, 0.28), (0.66, 0.02, 0.24), "noir", 0.01)
    p.boite((0.13, y + 0.028, 0.32), (0.58, 0.012, 0.13), "gris_fonce", 0.004)
    prod.fini()
    salir(m, (0, y - 0.018 + 0.001, 0.2), (0.98, 0.3), quoi="pied", force=0.5)
    m.choc_boite((0, 0, h / 2 + 0.02), (l, d, h))
    m.lumiere("facade", (0.13, y + 0.35, 1.2), kind="point", lumens=450, color=[0.78, 0.92, 1.0], range=4, shadows=False)


@modele("vie_borne_recharge", "Borne de recharge électrique à deux câbles, voyant et totem « RECHARGE »")
def vie_borne_recharge(m):
    p, gomme = Peint(m), m.matiere("caoutchouc", traversable=True)
    vert = m.matiere("plastique", (0.2, 1.0, 0.5), emission=(0.12, 1.0, 0.42))
    m.boite((0, 0, 0.0), (0.8, 0.6, 0.24), m.matiere("beton", taille=256), 0.015)
    p.boite((0, 0, 0.98), (0.56, 0.34, 1.74), "blanc", 0.04)
    p.boite((0, 0, 1.0), (0.565, 0.3, 1.5), "bleu_sombre", 0.03)
    p.boite((0, 0, 1.92), (0.6, 0.38, 0.1), "anthracite", 0.03)
    for s in (-1, 1):
        with repere(m, AU(0, 0, 0, 0 if s > 0 else 180)):
            m.boite((0, 0.172, 1.80), (0.44, 0.008, 0.035), vert)
            p.boite((0, 0.172, 1.42), (0.34, 0.012, 0.24), "noir", 0.006)
            m.boite((0, 0.1795, 1.42), (0.30, 0.004, 0.2), m.matiere("plastique", (0.15, 0.45, 0.85), emission=(0.10, 0.34, 0.68)))
            lettres(m, "LIBRE", 0.06, (0, 0.1855, 1.455), lumineuse(m), relief=0, gras=0.03)
            lettres(m, "150 kW", 0.04, (0, 0.1855, 1.37), lumineuse(m), relief=0)
            affiche(m, "recharge", (0, 0.171, 0.95), 0.36, finesse=512)
    for s in (-1, 1):       # prises et câbles, de part et d'autre
        x = 0.29 * s
        p.boite((x + 0.03 * s, 0, 1.22), (0.08, 0.13, 0.2), "noir", 0.012)
        p.poutre((x + 0.07 * s, 0, 1.24), (x + 0.15 * s, 0, 1.13), 0.055, 0.055, "gris_fonce", 0.01)
        pts = [(x + 0.15 * s, 0, 1.13), (x + 0.19 * s, 0.01, 0.95), (x + 0.2 * s, 0.03, 0.5), (x + 0.14 * s, 0.05, 0.24), (x + 0.08 * s, 0.05, 0.34), (x + 0.02 * s, 0.03, 0.6)]
        m.tube(pts, 0.015, gomme, 8)
    m.choc_boite((0, 0, 0.0), (0.8, 0.6, 0.24))
    m.choc_boite((0, 0, 1.04), (0.58, 0.35, 1.84))
    m.lumiere("voyant", (0, 0.5, 1.6), kind="point", lumens=120, color=[0.4, 1.0, 0.65], range=3, shadows=False)


@modele("vie_chevalet", "Chevalet de trottoir : carte à emporter d'un côté, café de l'autre, 1,1 m")
def vie_chevalet(m):
    p = Peint(m)
    for s, nom in ((1, "menu"), (-1, "cafe")):
        with repere(m, AU(0, 0, 0, 0 if s > 0 else 180) @ Matrix.Translation((0, 0.27, 0.0)) @ Matrix.Rotation(math.radians(13), 4, "X")):
            for x in (-0.33, 0.33):
                p.boite((x, 0, 0.56), (0.045, 0.03, 1.12), "brun", 0.004)
            for z in (0.16, 0.6 + 0.24, 1.09):
                p.boite((0, 0, z), (0.62, 0.028, 0.04), "brun", 0.003)
            p.boite((0, 0, 0.62), (0.62, 0.014, 0.9), "noir")
            affiche(m, nom, (0, 0.012, 0.76), 0.6, finesse=1024)
            lettres(m, "LE COL", 0.12, (0, 0.009, 0.31), p.mat, "creme", 0.004, gras=0.035)
    p.tube([(0.33, -0.17, 0.5), (0.33, 0, 0.44), (0.33, 0.17, 0.5)], 0.005, "acier", 5)
    for s in (-1, 1):
        m.choc_convexe([(x, s * y, z) for x in (-0.35, 0.35) for y, z in ((0.225, 0.13), (0.255, 0.14), (0.035, 1.09), (0.005, 1.08))])


@modele("vie_pompiste", "Coin du pompiste : chaise de bois à coussin, caisse retournée, radio, tasse et journal", tolerance=0.1)
def vie_pompiste(m):
    bois, p = m.matiere("bois_clair", (0.80, 0.62, 0.45)), Peint(m)
    for x in (-0.19, 0.19):
        m.poutre((x, 0.2, 0), (x * 0.95, 0.18, 0.45), 0.035, 0.035, bois)
        m.poutre((x, -0.23, 0), (x * 0.95, -0.18, 0.45), 0.035, 0.035, bois)
        m.poutre((x * 0.95, -0.18, 0.45), (x * 0.95, -0.27, 0.92), 0.035, 0.03, bois)
        m.poutre((x, 0.19, 0.2), (x, -0.205, 0.2), 0.02, 0.025, bois)
    m.boite((0, 0, 0.455), (0.43, 0.42, 0.025), bois, 0.006, uv="x")
    for z in (0.62, 0.75, 0.88):
        m.boite((0, -0.18 - (z - 0.45) * 0.19, z), (0.38, 0.015, 0.07), bois, 0.005, (11, 0, 0), uv="x")
    p.boite((0, 0.01, 0.485), (0.38, 0.37, 0.05), "rouge_sombre", 0.02)
    m.choc_boite((0, 0, 0.475), (0.42, 0.41, 0.07))
    for x in (-0.185, 0.185):
        for y in (-0.205, 0.19):
            m.choc_boite((x, y, 0.23), (0.05, 0.06, 0.44))
    m.choc_boite((0, -0.225, 0.75), (0.4, 0.04, 0.34), (11, 0, 0))
    # Caisse renversée qui sert de table.
    for z in (0.06, 0.17, 0.28, 0.39):
        for s in (-1, 1):
            m.boite((0.62, 0.17 * s, z), (0.5, 0.014, 0.09), bois, 0.002, uv="x")
            m.boite((0.62 + 0.243 * s, 0, z), (0.014, 0.33, 0.09), bois, 0.002, uv="y")
    m.boite((0.62, 0, 0.445), (0.52, 0.37, 0.018), bois, 0.003, uv="x")
    m.choc_boite((0.62, 0, 0.227), (0.52, 0.37, 0.455))
    p.boite((0.70, -0.06, 0.535), (0.26, 0.08, 0.16), "rouge", 0.02)       # radio
    p.cylindre((0.76, -0.018, 0.53), 0.05, 0.006, "creme", 14, (90, 0, 0))
    p.boite((0.64, -0.018, 0.56), (0.09, 0.006, 0.03), "ecran")
    p.tube([(0.80, -0.08, 0.61), (0.88, -0.1, 0.86)], 0.003, "acier", 4)
    p.tour([(0.001, 0.0), (0.03, 0.0), (0.036, 0.085), (0.031, 0.085), (0.029, 0.065), (0.001, 0.065)], (0.47, 0.06, 0.454), "blanc", 12)
    p.tube([(0.434, 0.06, 0.525), (0.412, 0.06, 0.51), (0.415, 0.06, 0.48), (0.438, 0.06, 0.472)], 0.005, "blanc", 5)
    p.boite((0.62, 0.09, 0.46), (0.2, 0.14, 0.01), "creme", 0.002, (0, 0, 17))


@modele("vie_cartons", "Livraison du matin : cartons, cageots et diable contre le mur", tolerance=0.1)
def vie_cartons(m):
    p, bois = Peint(m), m.matiere("bois_clair")
    for x, y, z, l, d, h, a in ((-0.5, 0, 0, 0.6, 0.42, 0.42, 3), (-0.48, 0.0, 0.42, 0.5, 0.38, 0.32, -6), (-0.52, 0, 0.74, 0.34, 0.3, 0.22, 11), (0.12, 0.02, 0, 0.44, 0.4, 0.3, -4)):
        p.boite((x, y, z + h / 2), (l, d, h), "carton", 0.004, (0, 0, a))
        p.boite((x, y, z + h + 0.001), (0.055, d + 0.002, 0.003), "creme", 0, (0, 0, a))
        with repere(m, AU(x, y, 0, a)):
            p.boite((0, d / 2 + 0.001, z + h - 0.05), (0.055, 0.003, 0.1), "creme")
            p.boite((l * 0.25, d / 2 + 0.002, z + h * 0.35), (0.12, 0.003, 0.08), "blanc")
        m.choc_boite((x, y, z + h / 2), (l, d, h), (0, 0, a))
    for j in range(2):      # cageots de bouteilles
        z = 0.302 + 0.17 * j
        for s in (-1, 1):
            m.boite((0.12, 0.02 + 0.15 * s, z + 0.075), (0.42, 0.012, 0.13), bois, 0.002, uv="x")
            m.boite((0.12 + 0.205 * s, 0.02, z + 0.075), (0.012, 0.29, 0.13), bois, 0.002, uv="y")
        m.boite((0.12, 0.02, z + 0.006), (0.42, 0.3, 0.012), bois, uv="x")
        for a in range(4):
            for b in range(3):
                p.cylindre((-0.03 + 0.1 * a, -0.075 + 0.095 * b, z + 0.085), 0.036, 0.14, ("vert_sombre", "brun")[j], 8)
    m.choc_boite((0.12, 0.02, 0.47), (0.43, 0.32, 0.34))
    # Diable appuyé au mur.
    for s in (-1, 1):
        p.tube([(0.66 + 0.17 * s, 0.1, 0.12), (0.66 + 0.17 * s, -0.12, 1.12), (0.66 + 0.17 * s, -0.2, 1.24)], 0.014, "rouge", 8)
        p.cylindre((0.66 + 0.22 * s, 0.05, 0.12), 0.12, 0.05, "noir", 16, (0, 90, 0), biseau=0.012)
        p.cylindre((0.66 + 0.22 * s, 0.05, 0.12), 0.06, 0.056, "gris_clair", 12, (0, 90, 0))
        m.choc_poutre((0.66 + 0.17 * s, 0.1, 0.12), (0.66 + 0.17 * s, -0.12, 1.12), 0.04, 0.04)
        m.choc_boite((0.66 + 0.22 * s, 0.05, 0.12), (0.05, 0.18, 0.22))
    for z in (0.4, 0.7, 1.0):
        y = 0.1 - 0.22 * (z - 0.12)
        p.tube([(0.49, y, z), (0.83, y, z)], 0.01, "rouge", 6)
    p.boite((0.66, 0.2, 0.012), (0.38, 0.22, 0.012), "gris", 0, (0, 0, 0))


@modele("vie_panneau_station", "Panneau bleu de parking pour la recharge, sur poteau de 2,4 m")
def vie_panneau_station(m):
    p = Peint(m)
    p.cylindre((0, 0, 1.2), 0.03, 2.4, "gris_clair", 12)
    p.boite((0, 0.035, 2.05), (0.56, 0.02, 0.62), "blanc", 0.01)
    p.boite((0, 0.046, 2.05), (0.52, 0.006, 0.58), "bleu", 0.004)
    lettres(m, "P", 0.34, (0.0, 0.054, 2.13), p.mat, "blanc", 0, gras=0.06)
    lettres(m, "recharge", 0.075, (0, 0.054, 1.83), p.mat, "blanc", 0, gras=0.03)
    m.choc_cylindre((0, 0, 1.2), 0.03, 2.4)
    m.choc_boite((0, 0.036, 2.05), (0.56, 0.03, 0.62))


# --- Poses ---
VOITURE = {"lisiere": {"collision": [((0, 0.17, 0.0), (0.86, 0.30, 2.28)), ((0, 0.72, 0.15), (0.68, 0.24, 1.05))], "y": 0.44}}


def poses():
    """Repère moteur. La boutique a sa façade à x = 59, tournée vers −X ; l'auvent est centré en x = 50,5."""
    faits, compte = [], {}

    def pose(mod, x, z, lacet, y=0.0, nom=None):
        compte[mod] = compte.get(mod, 0) + 1
        faits.append({"nom": f"vie/{nom or mod.removeprefix('vie_')}_{compte[mod]}", "modele": mod, "position": [round(x, 3), round(y, 3), round(z, 3)], "lacet": lacet})

    F = 90      # avant vers −X, comme la boutique
    pose("vie_trottoir", 62.5, 0, F)
    pose("vie_paillasson", 58.35, 0.75, F, 0.035)
    pose("vie_etal", 59.78, 3.45, F, 0.03)
    pose("vie_etal", 59.78, -3.0, F, 0.03)
    for z in (1.98, -0.42):
        pose("vie_panier_fleurs", 59.0, z, F)
    pose("vie_jardiniere", 58.93, 3.0, F, 0.52)
    pose("vie_jardiniere", 58.93, -2.0, F, 0.52)
    pose("vie_jardiniere", 58.93, -3.7, F, 0.52)
    pose("vie_chevalet", 57.3, 2.35, 70, 0.0)
    pose("vie_pompiste", 58.2, -1.75, 100, 0.035)
    pose("vie_distributeur", 58.5, 6.85, F)
    pose("vie_bois", 61.0, 6.75, 180, 0.0)
    pose("vie_presentoir_pneus", 57.0, -7.6, F)
    pose("vie_lavage", 50.5, -4.35, F)
    pose("vie_lavage", 50.5, 4.35, F)
    pose("vie_cartons", 63.2, 6.55, 180)
    pose("vie_borne_recharge", 57.2, -11.2, F)
    pose("vie_panneau_station", 57.6, -12.6, F)
    pose("banc", 58.3, 8.75, F)
    pose("poubelle_bois", 58.4, 7.75, F)
    pose("bac_fleurs", 58.3, 10.3 + 1.3, F)
    # Une voiture au plein, moteur arrêté, côté boutique : simple modèle, collision en deux boîtes.
    v = VOITURE["lisiere"]
    faits.append({"nom": "vie/voiture_au_plein", "composants": {
        "Model3d": {"model": "models/voitures/lisiere.glb"},
        "Transform3d": {"translation": [52.35, v["y"], -1.1], "rotation": [0, 180, 0], "scale": [1, 1, 1]},
        "Collider3d": {"shape": {"compound": {"parts": [{"shape": {"box": {"half_extents": list(d)}}, "offset": list(c)} for c, d in v["collision"]]}}, "friction": 0.7}}})
    return faits


if __name__ == "__main__":
    lignes = ",\n".join("  " + json.dumps(q, ensure_ascii=False) for q in poses())
    (DECORS / "poses/vie.json").write_text("[\n" + lignes + "\n]\n", encoding="utf8")
