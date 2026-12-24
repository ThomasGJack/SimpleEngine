"""Décor du port : ponton, quais, phare, coffre, ballon de levage, bouées, rochers, épave.

    python decor.py [nom …]      (avec le module bpy)"""
import math
import random
import sys

import bateaux  # noqa: F401  (chemins et matières communes)
import formes as f
from bateaux import SORTIE, commun
from formes import boite, matiere, objet, tour, tranches, tube


def bois(rng, k=0):
    teintes = [(0.30, 0.20, 0.12), (0.26, 0.175, 0.11), (0.34, 0.235, 0.15), (0.22, 0.15, 0.095)]
    i = rng.randrange(4) if rng else k
    return matiere(f"bois_{i}", teintes[i], 0.85)


def planches(rng, x0, x1, y0, y1, z, largeur=0.19, sens="x", ep=0.05):
    """Platelage : planches en travers, de teintes et de hauteurs à peine différentes."""
    a, b = (y0, y1) if sens == "x" else (x0, x1)
    n = max(1, round((b - a) / largeur))
    pas = (b - a) / n
    for i in range(n):
        c = a + pas * (i + 0.5)
        h = z - ep / 2 - rng.random() * 0.006
        if sens == "x":
            boite("planche", ((x0 + x1) / 2, c, h), (x1 - x0, pas - 0.014, ep), bois(rng))
        else:
            boite("planche", (c, (y0 + y1) / 2, h), (pas - 0.014, y1 - y0, ep), bois(rng))


def ponton():
    """Catway flottant : 3 m de large, 24 m de long vers +Y, dessus à z = 0."""
    f.vider()
    m = commun()
    rng = random.Random(3)
    planches(rng, -1.5, 1.5, 0, 24, 0.0)
    acier = matiere("acier_galva", (0.42, 0.44, 0.46), 0.5, 0.9)
    flotteur = matiere("flotteur", (0.12, 0.13, 0.14), 0.7)
    for x in (-1.47, 1.47):
        boite("longeron", (x, 12, -0.14), (0.08, 24, 0.18), acier, 0.01)
        boite("defense", (x * 1.035, 12, -0.10), (0.05, 24, 0.10), matiere("caoutchouc", (0.03, 0.03, 0.03), 0.9), 0.02)
    for y in range(1, 24, 3):
        boite("flotteur", (0, y + 0.5, -0.42), (2.6, 2.0, 0.44), flotteur, 0.06)
    for y in (4, 12, 20):
        for x in (-1.62, 1.62):
            tour("pieu", [(0, 1.62), (0.10, 1.60), (0.14, 1.45), (0.14, -11.5)], acier, "Z", (x * 1.05, y, 0), 14)
            tour("bague", [(0.15, -0.06), (0.21, -0.06), (0.21, 0.06), (0.15, 0.06)], matiere("caoutchouc", (0, 0, 0)), "Z", (x * 1.05, y, 0.03), 16)
    for y in (2, 7, 9.5, 14.5, 17, 22):
        for x in (-1.3, 1.3):
            tube("taquet", [(x, y - 0.17, 0.10), (x, y - 0.1, 0.11), (x, y + 0.1, 0.11), (x, y + 0.17, 0.10)], [0.012, 0.022, 0.022, 0.012], m["inox"], 8)
            boite("pied", (x, y, 0.045), (0.05, 0.12, 0.1), m["inox"], 0.01)
    # Bornes lumineuses.
    for y in (5.5, 12.8, 20.5):
        boite("borne", (-1.25, y, 0.42), (0.16, 0.16, 0.84), m["blanc"], 0.02)
        boite("lampe", (-1.25, y, 0.80), (0.172, 0.172, 0.07), m["feu_b"], 0.01)
    # Bouée de sauvetage sur son support.
    tube("support", [(1.25, 11.0, 0), (1.25, 11.0, 1.15)], 0.03, m["inox"], 8)
    anneau = [(1.20, 11.0 + 0.27 * math.cos(a), 0.95 + 0.27 * math.sin(a)) for a in [2 * math.pi * k / 24 for k in range(24)]]
    for i in range(4):
        tube("bouee", anneau[i * 6:i * 6 + 7] + (anneau[:1] if i == 3 else []), 0.055, matiere("orange", (0.9, 0.16, 0.01), 0.6) if i % 2 else m["blanc"], 10)
    f.exporter(SORTIE / "ponton.glb")


def quai():
    """Tronçon de quai : 10 m le long de X, 4 m de large, dessus à z = 0, eau du côté +Y."""
    f.vider()
    m = commun()
    rng = random.Random(8)
    for ix in range(5):
        for iy in range(2):
            t = rng.choice([0.30, 0.33, 0.36])
            boite("dalle", (-4 + ix * 2, 1.0 + iy * 2 - 4 + 0.85, -0.10), (1.985, 1.985 if iy == 0 else 1.7, 0.2),
                  matiere(f"dalle_{t}", (t, t * 0.97, t * 0.91), 0.9), 0.015)
    boite("bord", (0, -0.15, -0.16), (10, 0.3, 0.42), matiere("granit", (0.42, 0.41, 0.40), 0.75), 0.03)
    # Mur en gros blocs, plus sombre sous la ligne d'eau.
    for rang in range(12):
        z = -0.37 - rang * 1.0
        n = 5
        for i in range(n + rang % 2):
            x0 = -5 + i * 2 - (rang % 2)
            a, b = max(-5, x0), min(5, x0 + 2)
            t = rng.uniform(0.20, 0.30) * (0.55 if z < -1.2 else 1.0)
            t = round(t * 40) / 40
            vert = 1.12 if z < -1.2 else 1.0
            boite("bloc", ((a + b) / 2, -0.35 + rng.uniform(-0.03, 0.03), z - 0.5), (b - a - 0.03, 0.7, 0.97),
                  matiere(f"bloc_{t}_{vert}", (t, t * vert * 0.98, t * 0.92), 0.92), 0.04, pas=1)
    for x in (-3.3, 3.3):
        tour("bollard", [(0, 0.46), (0.17, 0.45), (0.21, 0.40), (0.19, 0.34), (0.11, 0.30), (0.12, 0.05), (0.20, 0.0)], matiere("fonte", (0.05, 0.05, 0.055), 0.5, 0.5), "Z", (x, -0.55, 0), 18)
    tour("pneu", [(0.18, -0.09), (0.30, -0.10), (0.36, -0.05), (0.36, 0.05), (0.30, 0.10), (0.18, 0.09), (0.18, -0.09)],
         matiere("caoutchouc", (0.03, 0.03, 0.03), 0.9), "Y", (0, 0.10, -0.75), 24)
    f.exporter(SORTIE / "quai.glb")


def phare():
    f.vider()
    m = commun()
    rouge = matiere("rouge_phare", (0.62, 0.03, 0.02), 0.45)
    blanc = matiere("chaux", (0.82, 0.81, 0.77), 0.8)
    pierre = matiere("pierre", (0.34, 0.33, 0.31), 0.9)
    tour("socle", [(0, 0.9), (2.5, 0.9), (2.6, 0.75), (2.8, 0.0), (2.8, -1)], pierre, cotes=16, lisse=20)
    r = lambda z: 1.75 - 0.055 * (z - 0.9)
    for i in range(5):
        a, b = 0.9 + i * 2.1, 0.9 + (i + 1) * 2.1
        tour("fut", [(r(a), a), (r(b), b)], rouge if i % 2 else blanc, cotes=40)
    tour("corniche", [(1.1, 11.3), (1.75, 11.6), (1.9, 11.65), (1.9, 11.8), (0, 11.8)], pierre, cotes=40)
    tour("lanterne_bas", [(0.95, 11.8), (0.95, 12.4), (0.98, 12.4), (0.98, 12.45), (0, 12.45)], rouge, cotes=24)
    tour("vitrage", [(0.9, 12.45), (0.9, 13.7)], m["verre"], cotes=24)
    for k in range(8):
        a = 2 * math.pi * k / 8
        tube("montant", [(0.92 * math.cos(a), 0.92 * math.sin(a), 12.4), (0.92 * math.cos(a), 0.92 * math.sin(a), 13.72)], 0.03, rouge, 6)
    tour("optique", [(0, 12.6), (0.28, 12.7), (0.42, 13.05), (0.28, 13.4), (0, 13.5)], m["feu_b"], cotes=20)
    tour("coupole", [(1.1, 13.68), (1.08, 13.8), (0.8, 14.25), (0.35, 14.55), (0.12, 14.62), (0.12, 14.8), (0, 14.85)], rouge, cotes=32)
    tube("paratonnerre", [(0, 0, 14.8), (0, 0, 15.9)], [0.03, 0.01], m["inox"], 6)
    for h in (12.25, 12.75):
        tube("garde_corps", [(1.8 * math.cos(a), 1.8 * math.sin(a), h) for a in [2 * math.pi * k / 40 for k in range(40)]], 0.025, m["inox"], 6, ferme=True)
    for k in range(16):
        a = 2 * math.pi * k / 16
        tube("barreau", [(1.8 * math.cos(a), 1.8 * math.sin(a), 11.8), (1.8 * math.cos(a), 1.8 * math.sin(a), 12.75)], 0.02, m["inox"], 6)
    boite("porte", (0, 1.70, 1.95), (0.95, 0.16, 2.05), matiere("bois_porte", (0.05, 0.13, 0.2), 0.6), 0.02)
    boite("linteau", (0, 1.72, 3.05), (1.25, 0.2, 0.2), pierre, 0.03)
    for z in (4.6, 7.4, 10.0):
        boite("fenetre", (0, r(z) - 0.02, z), (0.42, 0.12, 0.7), matiere("fume", (0.02, 0.03, 0.04), 0.08), 0.02)
        boite("appui", (0, r(z) + 0.03, z - 0.4), (0.55, 0.16, 0.08), pierre, 0.01)
    for i in range(3):
        boite("marche", (0, 2.75 + 0.28 * i, 0.60 - 0.3 * i), (1.5, 0.34, 0.3), pierre, 0.02)
    f.exporter(SORTIE / "phare.glb")


def coffre():
    """Coffre au trésor, 1,0 × 0,62 × 0,66 m, posé à z = 0."""
    f.vider()
    fer = matiere("laiton", (0.62, 0.42, 0.13), 0.32, 1.0)
    b = matiere("chene", (0.17, 0.075, 0.028), 0.6)
    boite("caisse", (0, 0, 0.19), (1.0, 0.62, 0.38), b, 0.015)
    n = 14
    demi = [(math.cos(math.pi * k / n), math.sin(math.pi * k / n)) for k in range(n + 1)]
    tranches("couvercle", [[(x, 0.31 * c, 0.39 + 0.27 * s) for c, s in demi] for x in (-0.5, 0.5)], b, lisse=40)
    for x in (-0.44, -0.16, 0.16, 0.44):
        tranches("cercle", [[(x + d, 0.322 * c, 0.39 + 0.282 * s) for c, s in demi] for d in (-0.035, 0.035)], fer, lisse=40)
        boite("ferrure", (x, 0, 0.19), (0.07, 0.644, 0.385), fer, 0.006)
    boite("bord", (0, 0, 0.385), (1.02, 0.64, 0.035), fer, 0.008)
    boite("serrure", (0, 0.33, 0.35), (0.17, 0.035, 0.2), fer, 0.015)
    for x in (-0.5, 0.5):
        tube("poignee", [(x * 1.02, -0.11, 0.26), (x * 1.12, -0.1, 0.22), (x * 1.12, 0.1, 0.22), (x * 1.02, 0.11, 0.26)], 0.017, fer, 8)
    # Pièces qui dépassent.
    rng = random.Random(5)
    for _ in range(26):
        x, y = rng.uniform(-0.42, 0.42), rng.choice((-1, 1)) * rng.uniform(0.28, 0.325)
        tour("piece", [(0, 0.006), (0.034, 0.006), (0.036, 0.0), (0, 0)], matiere("or", (1.0, 0.68, 0.16), 0.2, 1.0), "Y", (x, y, 0.41), 12)
    f.exporter(SORTIE / "coffre.glb")


def ballon():
    """Ballon de levage orange, 1,1 m, accroché au-dessus d'un coffre (origine : attache)."""
    f.vider()
    m = commun()
    orange = matiere("orange", (0.95, 0.20, 0.01), 0.42)
    profil = [(0.08, 0.35), (0.22, 0.45), (0.42, 0.68), (0.53, 0.95), (0.50, 1.2), (0.34, 1.4), (0.12, 1.48), (0, 1.49)]
    tour("toile", profil, orange, cotes=24, lisse=60)
    for k in range(6):
        a = 2 * math.pi * k / 6
        c, s = math.cos(a), math.sin(a)
        tube("sangle", [(0, 0, 0)] + [(r * 1.015 * c, r * 1.015 * s, z) for r, z in profil[1:-1]], 0.013, m["noir"], 6)
    tour("bande", [(0.535, 0.88), (0.54, 0.92), (0.535, 0.99)], m["blanc"], cotes=24)
    f.exporter(SORTIE / "ballon.glb")


def bouee():
    """Bouée de chenal, ligne d'eau à z = 0."""
    f.vider()
    m = commun()
    jaune = matiere("jaune_bouee", (0.95, 0.55, 0.01), 0.4)
    tour("corps", [(0, -0.6), (0.35, -0.55), (0.62, -0.2), (0.66, 0.1), (0.60, 0.28), (0.3, 0.36), (0, 0.36)], jaune, cotes=28)
    tour("ceinture", [(0.665, -0.02), (0.70, 0.02), (0.70, 0.10), (0.655, 0.14)], m["noir"], cotes=28)
    for k in range(4):
        a = math.pi / 4 + math.pi / 2 * k
        tube("pied", [(0.42 * math.cos(a), 0.42 * math.sin(a), 0.3), (0.10 * math.cos(a), 0.10 * math.sin(a), 1.7)], 0.025, jaune, 8)
    tour("feu", [(0.12, 1.68), (0.12, 1.74), (0.09, 1.76), (0.09, 1.92), (0, 1.97)], m["feu_b"], cotes=16)
    f.exporter(SORTIE / "bouee.glb")


def rochers():
    """Enrochement de 10 m le long de X, pour finir la digue (eau du côté +Y)."""
    f.vider()
    rng = random.Random(21)
    for i in range(46):
        x, prof = rng.uniform(-5, 5), rng.random()
        r = rng.uniform(0.55, 1.15)
        c = (x, prof * 3.6, 0.35 - prof * 3.0 + rng.uniform(-0.2, 0.2))
        t = rng.choice((0.20, 0.25, 0.30))
        verts, faces = [], []
        n, k = 5, 8
        for a in range(n + 1):
            for b in range(k):
                th, ph = math.pi * a / n, 2 * math.pi * b / k
                q = r * (rng.uniform(0.80, 1.08) if 0 < a < n else 0.9)
                verts.append((c[0] + q * math.sin(th) * math.cos(ph) * 1.15, c[1] + q * math.sin(th) * math.sin(ph), c[2] + q * math.cos(th) * 0.75))
        for a in range(n):
            for b in range(k):
                d = (b + 1) % k
                faces.append((a * k + b, a * k + d, (a + 1) * k + d, (a + 1) * k + b))
        objet("roche", verts, faces, matiere(f"roche_{t}", (t, t * 0.96, t * 0.9), 0.93), lisse=22)
    f.exporter(SORTIE / "rochers.glb")


def epave():
    """Vieille coque en bois couchée sur le fond, 11 m."""
    f.vider()
    b = matiere("bois_noye", (0.10, 0.085, 0.055), 0.95)
    rng = random.Random(2)
    table = [(-5.5, 1.2, 1.0), (-3, 1.9, 0.5), (0, 2.1, 0.25), (3, 1.6, 0.45), (5.5, 0.1, 1.5)]
    for i in range(23):
        y = -5.4 + i * 0.49
        w, z = f.interp(table, y)
        for c in (-1, 1):
            haut = 1.0 if c < 0 else rng.uniform(0.35, 0.95)
            arc = [(c * w * math.sin(a), y, z + 1.9 * (1 - math.cos(a))) for a in [math.pi / 2 * haut * k / 7 for k in range(8)]]
            tube("membrure", arc, 0.075, b, 6)
    for h in (0.35, 0.6, 0.85, 1.1, 1.35):
        for c in (-1, 1):
            if c > 0 and h > 0.9:
                continue
            tranches("bordage", [[(c * (w * math.sin(a) + 0.06), y, z + 1.9 * (1 - math.cos(a))) for a in (h - 0.085, h + 0.085)]
                                 for y in [-5.4 + 0.9 * k for k in range(rng.randint(8, 13))] for w, z in [f.interp(table, y)]], b, bouts=(False, False), epaisseur=0.05)
    tube("quille", [(0, y, f.interp(table, y)[1] - 0.1) for y in [-5.5 + k for k in range(12)]], 0.13, b, 6)
    tube("mat_brise", [(0.2, 0.5, 0.4), (2.6, 2.0, 2.4)], [0.16, 0.12], b, 8)
    tube("mat_tombe", [(3.2, -1, 0.15), (6.2, 3.5, 0.15)], [0.12, 0.08], b, 8)
    f.exporter(SORTIE / "epave.glb")


def tableau():
    """Panneau d'accueil, 2 m de haut."""
    f.vider()
    m = commun()
    for x in (-0.85, 0.85):
        boite("poteau", (x, 0, 1.0), (0.1, 0.1, 2.0), bois(None, 3), 0.01)
    for k in range(5):
        boite("lame", (0, 0.03, 1.05 + 0.19 * k), (1.7, 0.04, 0.18), bois(None, k % 3), 0.005)
    # Une ancre en relief.
    b = m["blanc"]
    tube("verge", [(0, 0.08, 1.12), (0, 0.08, 1.72)], 0.028, b, 8)
    tube("jas", [(-0.17, 0.08, 1.60), (0.17, 0.08, 1.60)], 0.024, b, 8)
    tube("pattes", [(0.30 * math.cos(a), 0.08, 1.40 + 0.29 * math.sin(a)) for a in [math.radians(200 + 14 * k) for k in range(11)]], 0.028, b, 8)
    tube("organeau", [(0.055 * math.cos(a), 0.08, 1.77 + 0.055 * math.sin(a)) for a in [2 * math.pi * k / 14 for k in range(14)]], 0.016, b, 6, ferme=True)
    f.exporter(SORTIE / "panneau.glb")


TOUS = {"ponton": ponton, "quai": quai, "phare": phare, "coffre": coffre, "ballon": ballon,
        "bouee": bouee, "rochers": rochers, "epave": epave, "panneau": tableau}

if __name__ == "__main__":
    for nom in sys.argv[1:] or TOUS:
        TOUS[nom]()
