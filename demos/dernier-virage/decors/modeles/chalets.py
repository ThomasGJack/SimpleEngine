"""Chalets, mazot, bûcher, buvette et sa terrasse.

Chaque morceau se construit dans un `Lieu` : x le long de la façade, y vers l'extérieur, z en haut.
Poses : `python decors/modeles/chalets.py` écrit `decors/poses/chalets.json`.
"""

import math
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
from commun import TAU, Matrix, Vector, modele, rotation  # noqa: E402

SOLEIL = (0.40, 0.35, 0.41)  # mélèze bruni par le soleil
MIEL = (0.95, 0.92, 0.90)   # bois clair, neuf
LUEUR = (1.0, 0.56, 0.22)
CREUX = 0.05                 # retrait des menuiseries : la collision reste au nu du mur
SOUS_SOL = -0.6
LIN = (0.738, 0.713)         # endroit clair de « rondins », en mètres


class Lieu:
    """Repère local posé dans le modèle ; `lacet` en degrés autour de Z."""

    def __init__(self, m, origine=(0, 0, 0), lacet=0):
        self.m, self.lacet = m, lacet
        self.mat = Matrix.Translation(origine) @ rotation((0, 0, lacet))

    def lieu(self, origine, lacet=0):
        return Lieu(self.m, self.mat @ Vector(origine), self.lacet + lacet)

    def pose(self, o, varie=True):
        o.data.transform(self.mat)
        if varie:  # chaque pièce prend un autre endroit de la planche
            du, dv = self.m.hasard.random(), self.m.hasard.random()
            for b in o.data.uv_layers[0].data:
                b.uv = (b.uv[0] + du, b.uv[1] + dv)
        return o

    def boite(self, c, t, mat, biseau=0.0, rot=(0, 0, 0), uv=None):
        """Le fil suit la plus grande cote, sauf avis contraire."""
        uv = uv or "xyz"[max(range(3), key=lambda i: t[i])]
        return self.pose(self.m.boite(c, t, mat, biseau, rot, uv), uv != "boite")

    def cylindre(self, *a, **k):
        return self.pose(self.m.cylindre(*a, **k), False)

    def poutre(self, a, b, l, e, mat, biseau=0.0, roulis=0.0):
        return self.pose(self.m.poutre(a, b, l, e, mat, biseau, roulis))

    def tube(self, chemin, r, mat, cotes=6, **k):
        return self.pose(self.m.tube(chemin, r, mat, cotes, **k), False)

    def extrude(self, contour, h, mat, plan="xz", centre=(0, 0, 0), fil=None):
        """`fil="v"` : bois dont le fil monte."""
        o = self.m.extrude(contour, h, mat, plan, centre)
        if fil == "v":
            for b in o.data.uv_layers[0].data:
                b.uv = (b.uv[1], b.uv[0])
        return self.pose(o)

    def nappe(self, rangs, mat, dehors, lisse=True):
        """Nappe dont la première face regarde vers `dehors` (vecteur)."""
        a, b, c = Vector(rangs[0][0][0]), Vector(rangs[0][1][0]), Vector(rangs[1][1][0])
        if (b - a).cross(c - b).dot(Vector(dehors)) < 0:
            rangs = [r[::-1] for r in rangs]
        return self.pose(self.m.nappe(rangs, mat, lisse=lisse), False)

    def tour(self, profil, c, mat, cotes=12, fil=False, rot=(0, 0, 0)):
        """Pièce tournée d'axe Z : profil [(rayon, z)…] de bas en haut par l'extérieur.
        `fil` : u le long du profil (douelles, manches)."""
        rangs, long, ray = [], 0.0, max(r for r, _ in profil)
        for i, (r, z) in enumerate(profil):
            if i:
                long += math.dist(profil[i - 1], (r, z))
            rang = []
            for k in range(cotes + 1):
                a = TAU * k / cotes
                t = (long, a * ray) if fil else (a * ray, long)
                rang.append(((r * math.cos(a), r * math.sin(a), z), t))
            rangs.append(rang)
        o = self.m.nappe(rangs, mat)
        o.data.transform(Matrix.Translation(c) @ rotation(rot))
        return self.pose(o, False)

    # Collisions
    def choc_boite(self, c, t, rot=(0, 0, 0)):
        if tuple(rot) == (0, 0, 0) and self.lacet % 90 == 0:
            if self.lacet % 180:
                t = (t[1], t[0], t[2])
            self.m.choc_boite(self.mat @ Vector(c), t)
        else:
            r = Matrix.Translation(c) @ rotation(rot)
            self.choc_convexe([r @ Vector((x * t[0] / 2, y * t[1] / 2, z * t[2] / 2)) for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)])

    def choc_convexe(self, pts):
        self.m.choc_convexe([self.mat @ Vector(p) for p in pts])

    def choc_poutre(self, a, b, l, e):
        self.m.choc_poutre(self.mat @ Vector(a), self.mat @ Vector(b), l, e)

    def choc_cylindre(self, c, r, h):
        self.m.choc_cylindre(self.mat @ Vector(c), r, h)


# --- Murs percés ---
def facade(l, x0, x1, z0, z1, trous, mat, lame=None, debout=False, toit=None, creux=0.012, retrait=0.11, u0=0.0):
    """Mur dans le plan y = 0, percé de `trous` (xa, xb, za, zb). `lame` : largeur des madriers
    (couchés) ou des planches (`debout`), séparés par une rainure ; None : mur plein.
    `toit` = (z au bord du mur, demi-largeur, pente) : le haut suit un pignon."""
    s = (lambda a, b: (b, a)) if debout else (lambda a, b: (a, b))
    a0, b0 = s(x0, z0)
    a1, b1 = s(x1, z1)
    percees = [(*s(xa, za), *s(xb, zb)) for xa, xb, za, zb in trous]  # a0, b0, a1, b1
    nb = max(1, round((b1 - b0) / lame)) if lame else 1
    pas = (b1 - b0) / nb
    ch = min(0.018, pas * 0.12) if lame else 0
    som, faces, uvs = [], [], []
    for k in range(nb):
        bas, haut = b0 + k * pas, b0 + (k + 1) * pas
        relief = lambda b: -creux * max(0.0, 1 - min(b - bas, haut - b) / ch) if ch else 0.0
        du, dv = (l.m.hasard.random() * 3, l.m.hasard.random()) if lame else (u0, 0)
        lignes = sorted({round(v, 5) for v in [bas, haut] + ([bas + ch, haut - ch] if ch else [])
                         + [p[i] for p in percees for i in (1, 3) if bas < p[i] < haut]})
        index = {}

        def sommet(a, b):
            cle = (round(a, 4), round(b, 4))
            if cle not in index:
                index[cle] = len(som)
                x, z = s(a, b)
                som.append((x, relief(b), z))
                uvs.append((a + du, b + dv))
            return index[cle]

        for ba, bb in zip(lignes, lignes[1:]):
            mil = (ba + bb) / 2
            libres, a = [], a0
            for p in sorted(p for p in percees if p[1] < mil < p[3]):
                if p[0] > a:
                    libres.append((a, p[0]))
                a = max(a, p[2])
            if a < a1:
                libres.append((a, a1))
            for aa, ab in libres:
                pan = [(aa, ba), (ab, ba), (ab, bb), (aa, bb)]
                if toit:
                    zm, demi, pente = toit
                    for signe in (-1, 1):
                        pan = _coupe(pan, lambda q: zm + (demi - signe * s(*q)[0]) * pente - s(*q)[1])
                f = []
                for q in pan:
                    i = sommet(*q)
                    if i not in f:
                        f.append(i)
                if len(f) >= 3:
                    p0, p1, p2 = (Vector(som[i]) for i in f[:3])
                    faces.append(f if (p1 - p0).cross(p2 - p1).y > 0 else f[::-1])
    l.pose(l.m.maille(som, faces, mat, uvs=uvs), False)
    if retrait:
        for xa, xb, za, zb in trous:
            for p, q, n in (((xa, za), (xa, zb), (1, 0, 0)), ((xb, za), (xb, zb), (-1, 0, 0)),
                            ((xa, zb), (xb, zb), (0, 0, -1)), ((xa, za), (xb, za), (0, 0, 1))):
                d = math.dist(p, q)
                l.nappe([[((p[0], 0, p[1]), (0, 0)), ((p[0], -retrait, p[1]), (0, retrait))],
                         [((q[0], 0, q[1]), (d, 0)), ((q[0], -retrait, q[1]), (d, retrait))]], mat, n)


def _coupe(pan, dedans):
    """Garde la part du polygone où `dedans` est positif."""
    r = []
    for i, q in enumerate(pan):
        p = pan[i - 1]
        a, b = dedans(p), dedans(q)
        if (a < 0) != (b < 0):
            t = a / (a - b)
            r.append((p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t))
        if b >= 0:
            r.append(q)
    return r


def tetes(l, x, y, z0, z1, lame, mat, e=0.20):
    """Madriers à têtes croisées au coin (x, y) : un rang sur deux par mur, décalés d'un demi."""
    sx, sy = math.copysign(1, x), math.copysign(1, y)
    ep, c, h = 0.15, 0.022, lame - 0.006
    contour = [(-ep / 2, 0), (ep / 2, 0), (ep / 2, h - c), (ep / 2 - c, h), (-ep / 2 + c, h), (-ep / 2, h - c)]
    for k in range(round((z1 - z0) / lame)):
        # Longueurs inégales, comme à la scie.
        a, b = (e + l.m.hasard.uniform(-0.012, 0.012) for _ in range(2))
        z = z0 + k * lame
        l.extrude(contour, a, mat, "yz", (x if sx > 0 else x - a, y - sy * ep / 2, z))
        if k:
            l.extrude(contour, b, mat, "xz", (x - sx * ep / 2, y + b if sy > 0 else y, z - lame / 2))


# --- Menuiseries ---
def fenetre(l, x, z, w, h, k, allumee=False, volets=True, appui=None, porte=False, cadre=0.09):
    """Fenêtre à deux vantaux et petits bois dans un trou centré sur x, bas à z. `k` : matières."""
    b, v = k["bois"], k["volet"]
    cx, haut = x, z + h
    for s in (-1, 1):  # dormant et chambranle
        l.boite((cx + s * (w / 2 - 0.025), -0.045, z + h / 2), (0.05, 0.05, h), b)
        l.boite((cx + s * (w / 2 + cadre / 2), 0.012, z + h / 2), (cadre, 0.03, h + (0 if porte else 0.02)), b)
        l.boite((cx + s * 0.029, -0.032, z + h / 2), (0.052, 0.036, h - 0.1), b)
        l.boite((cx + s * (w / 2 - 0.07), -0.036, z + h / 2), (0.045, 0.036, h - 0.1), b)
        larg = w / 2 - 0.05
        plein = 0.5 if porte else 0
        for zz, e in ((z + 0.08, 0.075), (haut - 0.08, 0.06)):
            l.boite((cx + s * (0.05 + larg) / 2, -0.036, zz), (larg, 0.034, e), b)
        if plein:
            l.boite((cx + s * (0.05 + larg) / 2, -0.04, z + plein / 2 + 0.05), (larg - 0.02, 0.022, plein), b, uv="z")
        nb = 3 if h > 1.7 else 2 if h > 0.95 else 1
        libre = h - plein - 0.14
        for i in range(1, nb + 1):
            l.boite((cx + s * (0.05 + larg) / 2, -0.036, z + plein + 0.09 + libre * i / (nb + 1)), (larg - 0.04, 0.024, 0.022), b)
        # Rideau froncé, tiré sur le côté.
        lr = w * (0.30 if allumee else 0.36)
        rang = [[((cx + s * (w / 2 - 0.02 - lr * i / 6), -0.12 - 0.022 * (i % 2), zz), (lr * i / 5, zz)) for i in range(7)]
                for zz in (z + 0.06, haut - 0.03)]
        l.nappe([[(q, k.get("lin", uv)) for q, uv in r] for r in rang], k["rideau"], (0, 1, 0))
    l.boite((cx, -0.045, haut - 0.025), (w, 0.05, 0.05), b)
    l.boite((cx, -0.045, z + 0.02), (w, 0.05, 0.04), b)
    l.boite((cx, 0.018, haut + 0.07), (w + 2 * cadre + 0.10, 0.045, 0.14), b)
    if not porte:
        l.boite((cx, 0.04, z - 0.03), (w + 2 * cadre + 0.06, 0.13, 0.06), appui or b)
    l.nappe([[((cx - w / 2, -0.045, zz), (0, zz)), ((cx + w / 2, -0.045, zz), (w, zz))] for zz in (z, haut)], k["verre"], (0, 1, 0))
    # Fond de pièce : une boîte peu profonde, éclairée ou sombre.
    f = k["lueur"] if allumee else k["fond"]
    x0, x1, y1 = cx - w / 2 - 0.02, cx + w / 2 + 0.02, -0.32
    l.nappe([[((x0, -0.1, zz), (0, zz)), ((x0, y1, zz), (0.2, zz)), ((x1, y1, zz), (w + 0.2, zz)), ((x1, -0.1, zz), (w + 0.4, zz))]
             for zz in (z - 0.02, haut + 0.02)], f, (1, 0, 0), lisse=False)
    if volets:
        for s in (-1, 1):
            volet(l, cx + s * (w / 2 + cadre + 0.012 + w / 4), z, w / 2, h, v, k["fer"], -s)


def volet(l, x, z, w, h, mat, fer, dedans):
    """Volet ouvert à plat : quatre planches, un losange découpé, deux barres et ses pentures."""
    pl, y, m, d = w / 4, 0.055, z + h * 0.70, 0.05
    for i in range(4):
        a, b = x - w / 2 + i * pl + 0.0025, x - w / 2 + (i + 1) * pl - 0.0025
        if i == 1:
            c = [(a, z), (b, z), (b, m - d * 1.4), (b - d, m), (b, m + d * 1.4), (b, z + h), (a, z + h)]
        elif i == 2:
            c = [(a, z), (b, z), (b, z + h), (a, z + h), (a, m + d * 1.4), (a + d, m), (a, m - d * 1.4)]
        else:
            c = [(a, z), (b, z), (b, z + h), (a, z + h)]
        l.extrude(c, 0.026, mat, "xz", (0, y, 0), fil="v")
    l.boite((x, y - 0.026 - 0.011, z + h * 0.70), (w * 0.6, 0.012, 0.16), fer)
    for f in (0.16, 0.86):
        l.boite((x, y + 0.009, z + h * f), (w - 0.03, 0.02, 0.075), mat)
        l.boite((x + dedans * (w * 0.14), y + 0.022, z + h * f), (w * 0.72, 0.007, 0.028), fer)


def porte(l, x, z, w, h, k, ajour=True):
    """Porte de planches à écharpe, petite vitre, serrure et linteau."""
    b, v = k["bois"], k["volet"]
    for s in (-1, 1):
        l.boite((x + s * (w / 2 - 0.035), -0.035, z + h / 2), (0.07, 0.07, h), b)
        l.boite((x + s * (w / 2 + 0.06), 0.015, z + h / 2), (0.12, 0.05, h), b)
    l.boite((x, -0.035, z + h - 0.035), (w, 0.07, 0.07), b)
    l.boite((x, 0.03, z + h + 0.10), (w + 0.42, 0.08, 0.20), b, 0.01)
    li, n = w - 0.14, 6
    for i in range(n):
        a = x - li / 2 + li * i / n
        l.boite((a + li / n / 2, -0.055, z + h / 2 - 0.03), (li / n - 0.005, 0.03, h - 0.07), v)
    for zz in (z + 0.22, z + h * 0.52):
        l.boite((x, -0.03, zz), (li - 0.02, 0.024, 0.13), v)
        l.boite((x - 0.1, -0.015, zz), (li - 0.25, 0.008, 0.04), k["fer"])
    if ajour:
        zv, t = z + h * 0.77, 0.36
        l.boite((x, -0.036, zv), (t, 0.012, t), k["lueur"])
        for s in (-1, 1):
            l.boite((x + s * t / 2, -0.028, zv), (0.05, 0.04, t + 0.05), b)
            l.boite((x, -0.028, zv + s * t / 2), (t + 0.05, 0.04, 0.05), b)
        l.boite((x, -0.028, zv), (0.022, 0.034, t), b)
        l.boite((x, -0.028, zv), (t, 0.034, 0.022), b)
    l.boite((x + li / 2 - 0.08, -0.022, z + 1.02), (0.045, 0.02, 0.20), k["fer"])
    l.tube([(x + li / 2 - 0.08, -0.03, z + 1.05), (x + li / 2 - 0.08, 0.018, z + 1.05), (x + li / 2 - 0.19, 0.018, z + 1.05)], 0.009, k["fer"], 6)


# --- Toits ---
def toit(l, w, y0, y1, zm, p, k, dg=1.2, dd=1.2, murs=None, pannes=(0, 0.5, 1), aisseliers=(), faite_libre=False, gouttiere=True, neige=True, pas=0.62):
    """Deux pans, faîte le long de y. `w` : écart des murs porteurs ; `zm` : dessous des chevrons au
    nu du mur ; `p` : pente ; `dg`, `dd` : débords à gauche et à droite ; `murs` = (y arrière, y avant)."""
    b, couv = k["bois"], k["toit"]
    c = math.cos(math.atan(p))
    z = lambda x: zm + (w / 2 - abs(x)) * p
    volige, dessus, uvh = 0.12 / c, 0.155 / c, Vector((0, 0, 1))
    murs = murs or (y0, y1)
    for s, d in ((-1, dg), (1, dd)):
        X = w / 2 + d
        n = uvh * c + Vector((s, 0, 0)) * (p * c)
        rang, long = [], (X + 0.045) / c
        for tt in (0.0, long):  # pan lisse : les rangs sont dans l'image, des gradins font des arcs vus de loin
            xx = X + 0.045 - tt * c
            q = Vector((s * xx, 0, z(xx) + dessus)) + n * 0.03
            rang.append([((q.x, y, q.z), (y, tt)) for y in (y0 - 0.035, y1 + 0.035)])
        bas = Vector((s * (X + 0.045), 0, z(X + 0.045) + dessus - 0.01))
        l.nappe([[((bas.x, y, bas.z), (y, -0.03)) for y in (y0 - 0.035, y1 + 0.035)]] + rang, couv, (s, 0, 0))
        rang, nb = [], round(X / c / 0.2)  # sous-face : voliges à clin
        for i in range(nb):
            for tt, h in ((X / c * i / nb, 0.0), (X / c * (i + 1) / nb, 0.009)):
                xx = X - tt * c
                rang.append([((s * xx, y, z(xx) + volige - h), (y, tt)) for y in (y0, y1)])
        l.nappe(rang, b, (0, 0, -1))
        for y in (y0 + 0.018, y1 - 0.018):  # planches de rive, en deux épaisseurs
            e = 1 if y > (y0 + y1) / 2 else -1
            l.poutre((s * (X + 0.02), y, z(X + 0.02) + 0.045), (0, y, z(0) + 0.045), 0.034, 0.23, b)
            l.poutre((s * (X + 0.035), y + e * 0.025, z(X + 0.035) + 0.125), (0, y + e * 0.025, z(0) + 0.125), 0.03, 0.09, b)
        l.boite((s * (X - 0.012), (y0 + y1) / 2, z(X) + 0.075), (0.028, y1 - y0 - 0.07, 0.15), b)
        nc = round((y1 - y0 - 0.3) / pas)
        for i in range(nc + 1):  # chevrons : entiers sous l'avancée, seulement la queue ailleurs
            y = y0 + 0.15 + (y1 - y0 - 0.3) * i / nc
            dehors = y < murs[0] + 0.02 or y > murs[1] - 0.02
            xa = 0.02 if dehors else w / 2 - 0.25
            l.poutre((s * (X - 0.03), y, z(X - 0.03) + 0.06 / c), (s * xa, y, z(xa) + 0.06 / c), 0.09, 0.12, b)
        # Entre-chevrons : ferment le vide entre le mur et la volige, sur les quatre côtés.
        l.boite((s * (w / 2 - 0.03), sum(murs) / 2, zm + 0.06 / c), (0.04, murs[1] - murs[0], 0.13 / c + 0.02), b)
        for y in (murs[0] + 0.03, murs[1] - 0.03):
            l.poutre((s * (w / 2 - 0.02), y, z(w / 2 - 0.02) + 0.06 / c), (0, y, z(0) + 0.06 / c), 0.04, 0.125, b)
        if gouttiere:  # chéneau de bois et ses crochets
            gx, gz = s * (X + 0.09), z(X) + 0.075
            arc = [(math.cos(a), math.sin(a)) for a in (math.pi + math.pi * i / 7 for i in range(8))]
            for r, dehors in ((0.075, (s, 0, 0)), (0.058, (-s, 0, 0))):
                l.nappe([[((gx + r * ca, y, gz + r * sa), (y, r * 3 * i / 7)) for y in (y0 - 0.05, y1 + 0.12)] for i, (ca, sa) in enumerate(arc)][::s or 1],
                        b, (-1 if r > 0.06 else 1, 0, 0))
            for q in (-1, 1):
                l.nappe([[((gx + q * r, y, gz), (y, r)) for y in (y0 - 0.05, y1 + 0.12)] for r in (0.058, 0.075)], b, (0, 0, 1))
            for i in range(5):
                y = y0 + 0.3 + (y1 - y0 - 0.6) * i / 4
                l.tube([(gx - s * 0.088, y, gz + 0.03)] + [(gx + 0.083 * ca * s, y, gz + 0.083 * sa) for ca, sa in arc[::2]] + [(gx + s * 0.083, y, gz + 0.02)], 0.007, k["fer"], 4)
        if neige:  # rondin d'arrêt de neige
            xx = X - 0.75
            q = Vector((s * xx, 0, z(xx) + dessus)) + n * 0.12
            l.tube([(q.x, y0 + 0.12, q.z), (q.x, y1 - 0.12, q.z)], 0.055, b, 7)
            for i in range(5):
                y = y0 + 0.4 + (y1 - y0 - 0.8) * i / 4
                l.poutre((s * (xx - 0.35), y, z(xx - 0.35) + dessus + 0.03), (q.x + s * 0.07, y, q.z - 0.09), 0.03, 0.012, k["fer"])
        l.choc_convexe([(s * x, y, z(x) + h) for x in (0, X + 0.02) for y in (y0, y1) for h in (volige, dessus + 0.02 / c)])
        for f in pannes:
            if f == 0 and s > 0:
                continue
            x, lp = s * w / 2 * f, 0.20
            if f == 1:
                x -= s * lp / 2
            y = (y0 + 0.10, y1 - 0.10)
            hp = z(x) - (lp / 2 * p if f == 1 else 0) - 0.13
            l.boite((x, sum(y) / 2, hp), (lp, y[1] - y[0], 0.26), b, 0.02, uv="y")
            for e in () if faite_libre and f == 0 else aisseliers:  # jambe de force entre le mur et la panne
                m = murs[1] if e > 0 else murs[0]
                po = min(abs((y1 if e > 0 else y0) - m) - 0.3, 0.85)
                l.poutre((x, m - e * 0.02, hp - 0.13 - po), (x, m + e * po, hp - 0.10), 0.12, 0.13, b, 0.008)
                l.boite((x, m + e * 0.05, hp - 0.13 - po / 2 - 0.12), (0.14, 0.10, po + 0.30), b, 0.012)
    zf = z(0) + dessus + 0.035 / c  # faîtière
    l.nappe([[((x, y, zf + dz), (y, abs(x) + dz)) for y in (y0 - 0.05, y1 + 0.05)] for x, dz in
             ((-0.24, -0.24 * p - 0.01), (-0.24, -0.24 * p + 0.03), (0, 0.035), (0.24, -0.24 * p + 0.03), (0.24, -0.24 * p - 0.01))], couv, (-1, 0, 0))


def cheminee(l, x, y, z0, z1, a, b, k):
    """Souche de pierre, couronne, quatre dés et dalle de chapeau."""
    p = k["pierre"]
    l.boite((x, y, (z0 + z1) / 2), (a, b, z1 - z0), p, uv="boite")
    l.boite((x, y, z1 + 0.04), (a + 0.16, b + 0.16, 0.08), k["fer"], 0.012)
    l.boite((x, y, z1 + 0.11), (a - 0.12, b - 0.12, 0.06), p, uv="boite")
    for sx in (-1, 1):
        for sy in (-1, 1):
            l.boite((x + sx * (a / 2 - 0.09), y + sy * (b / 2 - 0.09), z1 + 0.20), (0.16, 0.16, 0.24), p, uv="boite")
    l.boite((x, y, z1 + 0.36), (a + 0.22, b + 0.22, 0.07), k["fer"], 0.015)
    l.boite((x, y, z1 + 0.45), (0.34, 0.30, 0.13), p, 0.03, uv="boite")
    l.choc_boite((x, y, (z0 + z1 + 0.08) / 2), (a, b, z1 - z0 + 0.08))
    l.choc_boite((x, y, z1 + 0.36), (a + 0.2, b + 0.2, 0.07))


# --- Ouvrages de bois ---
def garde_corps(l, a, b, k, h=0.98, poteaux=2, largeur=0.185):
    """Garde-corps de `a` à `b` (points au sol) en planches découpées."""
    a, b = Vector(a), Vector(b)
    d = b - a
    g = l.lieu(a, math.degrees(math.atan2(d.y, d.x)))
    w, bo = d.length, k["bois"]
    g.boite((w / 2, 0, h), (w, 0.13, 0.055), bo, 0.012)
    g.boite((w / 2, 0.0, h - 0.10), (w, 0.05, 0.09), bo)
    g.boite((w / 2, 0.0, 0.13), (w, 0.05, 0.09), bo)
    n = max(1, round(w / largeur))
    pl = w / n
    # Demi-découpe : un losange et un cœur entre deux planches.
    bord = [(0, 0.06), (0, 0.26), (0.030, 0.32), (0, 0.38), (0, 0.50), (0.042, 0.61), (0.024, 0.655), (0, 0.63), (0, h - 0.045)]
    for i in range(n):
        x0, x1 = i * pl + 0.003, (i + 1) * pl - 0.003
        c = [(x1 - e, z) for e, z in bord] + [(x0 + e, z) for e, z in reversed(bord)]
        g.extrude(c, 0.024, bo, "xz", (0, 0.049, 0), fil="v")
    for i in range(poteaux):
        x = w * i / max(1, poteaux - 1)
        g.boite((x, 0, h / 2 + 0.02), (0.11, 0.11, h + 0.04), bo, 0.010)
    g.choc_boite((w / 2, 0.012, h / 2 + 0.03), (w, 0.07, h - 0.06))


def buches(l, x0, x1, z0, z1, y0, y1, bout, ecorce, r=0.075, deux=False):
    """Pile de bûches couchées selon y, coupes visibles en y1 (et y0 si `deux`)."""
    h = l.m.hasard
    dz = r * 1.78
    for j in range(max(1, int((z1 - z0) / dz))):
        x, z, avant = x0 + (j % 2) * r * 0.5, z0 + r + j * dz, 0
        while x < x1 - r * 1.1:
            rr = r * h.uniform(0.86, 1.06)
            a0, genre = h.random() * TAU, h.random()
            if genre < 0.45:  # rondin
                demi, sens = rr, 0
                pts = [(math.cos(a0 + TAU * i / 8) * rr, math.sin(a0 + TAU * i / 8) * rr) for i in range(8)]
                coeur = (0, 0)
            else:  # quartier fendu, pointe en bas ou en haut
                sens = -avant or (-1 if genre < 0.75 else 1)
                ouv = math.radians(h.uniform(78, 100))
                R = rr * 1.75
                demi = R * math.sin(ouv / 2)
                if avant * sens < 0:
                    x -= demi * 0.75  # tête-bêche avec le quartier précédent
                coeur = (0, sens * R * 0.52)
                pts = [coeur] + [(coeur[0] + math.sin(-ouv / 2 + ouv * i / 4) * R, coeur[1] - sens * math.cos(-ouv / 2 + ouv * i / 4) * R)
                                 for i in range(5)]
                if sens < 0:
                    pts = pts[::-1]
            cx, dy = min(x + demi, x1 - demi), h.uniform(-0.03, 0.02)
            ya, yb = y0 + h.uniform(0, 0.03), y1 + dy
            n = len(pts)
            long, tours = 0.0, [0.0]
            for i in range(n):
                long += math.dist(pts[i], pts[(i + 1) % n])
                tours.append(long)
            dep = h.random()
            haut = [(cx + pts[i % n][0], yy, z + pts[i % n][1]) for yy in (yb, ya) for i in range(n + 1)]
            uv = [(tours[i] + dep, yy) for yy in (yb, ya) for i in range(n + 1)]
            f = [(i, i + 1, n + 1 + i + 1, n + 1 + i) for i in range(n)]
            aire = sum(pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1] for i in range(n))
            if aire < 0:
                f = [t[::-1] for t in f]
            l.pose(l.m.maille(haut, f, ecorce, uvs=uv), False)
            case = (h.randrange(4) * 0.2 + 0.1, h.randrange(4) * 0.2 + 0.1)
            ech = 0.085 / (rr if genre < 0.45 else rr * 1.75)
            uvb = [(case[0] + (px - coeur[0]) * ech, case[1] + (pz - coeur[1]) * ech) for px, pz in pts]
            for yy, sg in ((yb, 1), (ya, -1))[:2 if deux else 1]:
                fb = list(range(n)) if aire * sg < 0 else list(range(n))[::-1]
                l.pose(l.m.maille([(cx + px, yy, z + pz) for px, pz in pts], [fb], bout, uvs=uvb), False)
            x, avant = cx + demi * 0.98, sens


def lanterne(l, x, z, k, nom):
    """Lanterne d'applique et sa lampe."""
    l.boite((x, 0.02, z + 0.12), (0.07, 0.02, 0.16), k["fer"])
    l.tube([(x, 0.02, z + 0.16), (x, 0.12, z + 0.20), (x, 0.17, z + 0.13)], 0.009, k["fer"], 5)
    l.cylindre((x, 0.17, z + 0.115), 0.085, 0.05, k["fer"], 6, haut=0.02)
    l.cylindre((x, 0.17, z), 0.048, 0.17, k["lueur"], 6, haut=0.062)
    l.cylindre((x, 0.17, z - 0.095), 0.05, 0.02, k["fer"], 6)
    p = l.mat @ Vector((x, 0.30, z))
    l.m.lumiere(nom, p, kind="point", lumens=450, color=[1.0, 0.72, 0.42], size=[0.05, 0.05])


def matieres_chalet(m, couleur_volet, bois=SOLEIL, toit=None, pierre="moellons"):
    b = m.matiere("bois_clair", bois, 1.6)
    t = m.matiere("ardoise", toit)
    v = m.matiere("acier_peint", couleur_volet, taille=128)
    # Le fer forgé prend l'ardoise et le fond des pièces le bois : pas de matière de plus.
    return {"bois": b, "toit": m.matiere("ardoises_col", toit), "volet": v, "fer": t, "pierre": m.matiere(pierre), "fond": b, "rideau": v,
            "verre": m.matiere("verre", (0.20, 0.25, 0.28), opacite=0.42),
            "lueur": m.matiere("plastique", (1.0, 0.72, 0.42), emission=(0.95, 0.52, 0.20))}


def cotes(w, d, retrait=0.0):
    """Les quatre façades : nom, origine, lacet, longueur."""
    return (("avant", (0, d / 2 + retrait, 0), 0, w), ("gauche", (-w / 2 - retrait, 0, 0), 90, d),
            ("arriere", (0, -d / 2 - retrait, 0), 180, w), ("droite", (w / 2 + retrait, 0, 0), -90, d))


# --- Chalets ---
@modele("chalet_grand", "Chalet alpin de 10 × 8 m : rez de pierre, étage en madriers, balcon et escalier")
def chalet_grand(m):
    W, D, R, Z, P = 10.0, 8.0, 2.80, 5.60, 0.49
    k = matieres_chalet(m, (0.30, 0.045, 0.03))
    b = k["bois"]
    # Rideaux de lin : un point clair de la matière des bûches, pour ne pas en ajouter une.
    k["rideau"] = bout = m.matiere("rondins")
    k["lin"] = LIN
    g = Lieu(m)
    baies = {  # façade : rez, étage, comble ; (x, z, largeur, hauteur, allumée, volets)
        "avant": ([(-1.75, 1.0, 1.0, 1.2, True, True), (2.75, 1.0, 1.0, 1.2, False, True)],
                  [(-3.0, 3.72, 1.1, 1.25, False, True), (3.0, 3.72, 1.1, 1.25, True, True)], [(0, 6.02, 0.9, 0.95, False, False)]),
        "gauche": ([(-2.0, 1.05, 0.9, 1.1, False, True), (1.8, 1.05, 0.9, 1.1, True, True)],
                   [(-2.0, 3.75, 1.0, 1.15, False, True), (1.8, 3.75, 1.0, 1.15, False, True)], []),
        "arriere": ([(-2.6, 1.3, 0.8, 0.8, False, False), (2.6, 1.3, 0.8, 0.8, False, False)],
                    [(-2.6, 3.75, 1.0, 1.15, False, True), (2.6, 3.75, 1.0, 1.15, True, True)],[]),
        "droite": ([(2.75, 1.05, 0.9, 1.1, False, True)], [(-1.0, 3.75, 1.0, 1.15, True, True), (2.2, 3.75, 1.0, 1.15, False, True)], []),
    }
    u0 = 0
    for nom, o, lac, w in cotes(W, D):
        rez, etage, comble = baies[nom]
        trou = lambda f: (f[0] - f[2] / 2, f[0] + f[2] / 2, f[1], f[1] + f[3])
        bas = g.lieu(o, lac).lieu((0, 0.04, 0))
        extra = [(-0.05 - 0.55 + 0.75, 0.15 + 1.05, 0.08, 2.20)] if nom == "avant" else []
        facade(bas, -w / 2 - 0.04, w / 2 + 0.04, SOUS_SOL, R, [trou(f) for f in rez] + extra, k["pierre"], u0=u0)
        u0 += w
        l = g.lieu(o, lac)
        pf = [(-0.7, 0.7, R + 0.06, R + 2.16)] if nom == "avant" else []
        facade(l, -w / 2, w / 2, R, Z, [trou(f) for f in etage] + pf, b, lame=0.2)
        if nom in ("avant", "arriere"):
            facade(l, -w / 2, w / 2, Z, Z + W / 2 * P, [trou(f) for f in comble], b, lame=0.17, debout=True, toit=(Z, W / 2, P))
            l.boite((0, 0.02, Z), (w, 0.07, 0.20), b, 0.012)
        l.boite((0, 0.035, R - 0.02), (w + 0.12, 0.11, 0.20), b, 0.012)
        for f in rez:
            fenetre(bas, f[0], f[1], f[2], f[3], k, f[4], f[5], appui=k["fer"])
        for f in etage + comble:
            fenetre(l, f[0], f[1], f[2], f[3], k, f[4], f[5])
        if nom == "avant":
            porte(bas, 0.675, 0.08, 1.05, 2.12, k)
            fenetre(l, 0, R + 0.06, 1.4, 2.1, k, True, False, porte=True)
            lanterne(bas, -0.12, 1.92, k, "entree")
            bas.boite((0.675, 0.30, 0.03), (1.7, 0.62, 0.14), k["fer"], 0.015, uv="boite")
            bas.choc_boite((0.675, 0.30, 0.03), (1.7, 0.62, 0.14))
    for sx in (-1, 1):
        for sy in (-1, 1):
            tetes(g, sx * W / 2, sy * D / 2, R + 0.0, Z, 0.2, b)
    toit(g, W, -D / 2 - 1.1, D / 2 + 1.75, Z, P, k, murs=(-D / 2, D / 2), aisseliers=(-1, 1), faite_libre=True)
    cheminee(g, 2.3, -1.4, 6.3, 9.0, 0.95, 0.75, k)
    g.choc_boite((0, 0, (R + SOUS_SOL) / 2), (W + 0.08, D + 0.08, R - SOUS_SOL))
    g.choc_convexe([(x, y, z) for y in (-D / 2, D / 2) for x, z in ((-W / 2, R - 0.3), (W / 2, R - 0.3), (-W / 2, Z + 0.1), (W / 2, Z + 0.1), (0, Z + W / 2 * P + 0.13))])

    # Balcon : devant, avec retour à droite vers l'escalier.
    y0, y1, xd, yr = D / 2 + 0.06, D / 2 + 1.25, W / 2 + 1.12, D / 2 - 1.15
    for i in range(8):
        pl = (y1 - y0) / 8
        g.boite((0.56, y0 + pl * (i + 0.5), R + 0.0), (W + 1.16, pl - 0.006, 0.045), b)
    for i in range(8):
        pl = (y0 - yr) / 8
        g.boite((W / 2 + 0.60, yr + pl * (i + 0.5), R), (1.06, pl - 0.006, 0.045), b)
    for i in range(8):
        x = -W / 2 + 0.12 + i * (W - 0.24) / 7
        g.poutre((x, D / 2 - 0.1, R - 0.12), (x, y1 - 0.03, R - 0.12), 0.13, 0.19, b, 0.012)
    for y in (yr + 0.09, D / 2 - 0.12):
        g.poutre((W / 2 - 0.1, y, R - 0.12), (xd - 0.02, y, R - 0.12), 0.13, 0.19, b, 0.012)
    g.boite((0.56, y1 - 0.03, R - 0.10), (W + 1.16, 0.07, 0.20), b, 0.01)
    g.boite((xd - 0.02, (yr + y1) / 2, R - 0.10), (0.07, y1 - yr, 0.20), b, 0.01)
    g.choc_boite((0.56, (y0 + y1) / 2, R), (W + 1.16, y1 - y0, 0.046))
    g.choc_boite((W / 2 + 0.60, (yr + y0) / 2, R), (1.08, y0 - yr + 0.02, 0.046))
    g.choc_boite((0.56, y1 - 0.03, R - 0.09), (W + 1.16, 0.07, 0.21))
    garde_corps(g, (xd - 0.03, y1 - 0.05, R), (-W / 2 + 0.03, y1 - 0.05, R), k, poteaux=5)
    garde_corps(g, (-W / 2 + 0.03, y1 - 0.05, R), (-W / 2 + 0.03, D / 2 + 0.22, R), k)
    garde_corps(g, (xd - 0.03, yr + 0.06, R), (xd - 0.03, y1 - 0.05, R), k)
    for x, y in ((xd - 0.08, y1 - 0.1), (xd - 0.08, yr + 0.12)):
        g.boite((x, y, (R - 0.2) / 2 - 0.1), (0.16, 0.16, R), b, 0.015)
        g.boite((x, y, -0.2), (0.34, 0.34, 0.62), k["pierre"], 0.02, uv="boite")
        g.choc_boite((x, y, R / 2 - 0.1), (0.16, 0.16, R - 0.2))

    # Escalier droit le long du mur : 16 hauteurs de 17,5 cm, giron de 27 cm.
    n, gi, h = 16, 0.27, R / 16
    xe, le = W / 2 + 0.62, 0.90
    pied = yr - gi * (n - 1)
    for i in range(1, n):
        g.boite((xe, yr - gi * (i - 0.5), R + 0.022 - h * i - 0.022), (le, gi + 0.06, 0.06), b, 0.006)
    q = lambda y, dz: R + (y - yr) * h / gi + dz
    for s in (-1, 1):
        g.poutre((xe + s * (le / 2 + 0.025), yr + 0.03, q(yr, -0.10)), (xe + s * (le / 2 + 0.025), pied - 0.10, q(pied, -0.20)), 0.05, 0.27, b, 0.006)
    g.boite((xe, pied - 0.22, 0.0), (1.15, 0.55, 0.12), k["fer"], 0.015, uv="boite")
    xm = xe + le / 2 + 0.025
    g.poutre((xm, yr + 0.02, q(yr, 0.90)), (xm, pied - 0.02, q(pied, 0.90)), 0.07, 0.06, b, 0.01)
    g.choc_poutre((xm, yr + 0.02, q(yr, 0.90)), (xm, pied - 0.02, q(pied, 0.90)), 0.07, 0.06)
    for dz in (0.30, 0.60):
        g.poutre((xm, yr + 0.02, q(yr, dz)), (xm, pied - 0.02, q(pied, dz)), 0.035, 0.12, b)
        g.choc_poutre((xm, yr + 0.02, q(yr, dz)), (xm, pied - 0.02, q(pied, dz)), 0.05, 0.12)
    for i in range(5):
        y = yr - 0.02 - (yr - pied) * i / 4 + (0.05 if i == 4 else 0)
        g.boite((xm, y, q(y, 0.42)), (0.08, 0.08, 1.0), b, 0.008)
        g.choc_boite((xm, y, q(y, 0.42)), (0.08, 0.08, 1.0))
    # Rampe au nez des marches moins 5 cm, pour monter sans accroc.
    g.choc_convexe([(xe + s * le / 2, y, q(y, dz)) for s in (-1, 1) for y in (yr + 0.02, pied) for dz in (-0.06, -0.10)])

    # Bois de chauffage sous l'avancée, sur deux lambourdes.
    a = g.lieu((0, D / 2 + 0.05, 0))
    for y in (0.10, 0.36):
        a.boite((-4.02, y, 0.04), (1.72, 0.07, 0.10), b)
    for x in (-4.86, -3.18):
        a.boite((x, 0.24, 0.62), (0.06, 0.40, 1.26), b)
    buches(a, -4.82, -3.21, 0.09, 1.16, 0.02, 0.45, bout, b, 0.08)
    a.choc_boite((-4.02, 0.24, 0.61), (1.72, 0.40, 1.00))


@modele("chalet_petit", "Petit chalet de 7 × 6 m : crépi et planches debout, galerie de façade, cheminée adossée")
def chalet_petit(m):
    W, D, S, R, Z, P = 7.0, 6.0, 0.30, 2.45, 3.30, 0.56
    k = matieres_chalet(m, (0.085, 0.15, 0.15), (0.56, 0.48, 0.50), (0.95, 0.72, 0.56))
    b = k["bois"]
    k["rideau"] = crepi = m.matiere("crepi")
    g = Lieu(m)
    baies = {"avant": ([(-1.95, 1.15, 1.2, 1.15, True, True), (2.25, 1.15, 1.0, 1.15, False, True)], []),
             "gauche": ([(-1.2, 1.2, 0.95, 1.1, False, True), (1.3, 1.2, 0.95, 1.1, True, True)], [(0, 3.15, 0.9, 0.9, False, True)]),
             "arriere": ([(-1.8, 1.45, 0.8, 0.75, False, True), (1.8, 1.45, 0.8, 0.75, False, True)], []),
             "droite": ([(1.6, 1.2, 0.95, 1.1, False, True)], [])}
    u0 = 0
    for nom, o, lac, w in cotes(W, D):
        murs, comble = baies[nom]
        trou = lambda f: (f[0] - f[2] / 2, f[0] + f[2] / 2, f[1], f[1] + f[3])
        l = g.lieu(o, lac)
        pied = l.lieu((0, 0.05, 0))
        pt = [(-0.10, 0.90, S + 0.02, S + 2.10)] if nom == "avant" else []
        facade(pied, -w / 2 - 0.05, w / 2 + 0.05, SOUS_SOL, 0.62, [(a - 0.12, c + 0.12, z, 0.62) for a, c, z, _ in pt], k["pierre"], u0=u0, retrait=0.05)
        for a, c in ((-w / 2 - 0.05, pt[0][0] - 0.12), (pt[0][1] + 0.12, w / 2 + 0.05)) if pt else ((-w / 2 - 0.05, w / 2 + 0.05),):
            l.boite(((a + c) / 2, 0.02, 0.635), (c - a, 0.10, 0.05), k["fer"], 0.008, uv="boite")  # arase
        u0 += w
        facade(l, -w / 2, w / 2, 0.62, R, [trou(f) for f in murs] + [(a, c, 0.62, z) for a, c, _, z in pt], crepi, u0=u0)
        pignon = nom in ("gauche", "droite")
        facade(l.lieu((0, 0.03, 0)), -w / 2 - 0.03, w / 2 + 0.03, R, Z + (D / 2 * P if pignon else 0), [trou(f) for f in comble], b, lame=0.16, debout=True,
               toit=(Z, D / 2, P) if pignon else None)
        l.boite((0, 0.045, R), (w + 0.12, 0.09, 0.16), b, 0.012)
        for f in murs:
            fenetre(l, *f[:4], k, f[4], f[5], appui=k["fer"])
        for f in comble:
            fenetre(l.lieu((0, 0.03, 0)), *f[:4], k, f[4], f[5])
        if pt:
            porte(l, 0.40, S + 0.02, 1.0, 2.08, k)
            lanterne(l, -0.43, 1.95, k, "entree")
    t = g.lieu((0, 0, 0), 90)  # faîte le long de la façade ; local −x = devant
    toit(t, D, -W / 2 - 0.75, W / 2 + 0.75, Z, P, k, dg=0.8, dd=0.8, murs=(-W / 2, W / 2), aisseliers=(-1, 1), pannes=(0, 1))
    g.choc_boite((0, 0, (R + SOUS_SOL) / 2), (W + 0.02, D + 0.02, R - SOUS_SOL))
    g.choc_convexe([(x, y, z) for x in (-W / 2 - 0.03, W / 2 + 0.03) for y, z in ((-D / 2 - 0.03, R - 0.04), (D / 2 + 0.03, R - 0.04), (-D / 2 - 0.03, Z + 0.1), (D / 2 + 0.03, Z + 0.1), (0, Z + D / 2 * P + 0.13))])

    # Terrasse de bois devant, deux marches de pierre.
    y0, y1 = D / 2 + 0.06, D / 2 + 1.75
    for i in range(12):
        pl = (y1 - y0) / 12
        g.boite((0, y0 + pl * (i + 0.5), S - 0.02), (W + 0.1, pl - 0.007, 0.04), b)
    for x in (-3.4, -1.7, 0, 1.7, 3.4):
        g.boite((x, (y0 + y1) / 2, S - 0.13), (0.12, y1 - y0 - 0.04, 0.18), b, uv="y")
        g.boite((x, y1 - 0.18, -0.2), (0.30, 0.30, 0.82), k["pierre"], 0.015, uv="boite")
    g.boite((0, y1 - 0.015, S - 0.12), (W + 0.1, 0.05, 0.20), b, 0.008)
    g.boite((0.4, y1 + 0.20, 0.02), (1.5, 0.42, 0.20), k["pierre"], 0.02, uv="boite")
    g.choc_boite((0, (y0 + y1) / 2, S - 0.02), (W + 0.1, y1 - y0, 0.042))
    g.choc_boite((0, y1 - 0.015, S - 0.12), (W + 0.1, 0.05, 0.20))
    for x in (-3.4, 3.4):
        g.choc_boite((x, (y0 + y1) / 2, S - 0.13), (0.12, y1 - y0, 0.18))
    g.choc_boite((0.4, y1 + 0.20, 0.02), (1.5, 0.42, 0.20))
    garde_corps(g, (W / 2, y0 + 0.12, S), (W / 2, y1 - 0.05, S), k)
    garde_corps(g, (W / 2, y1 - 0.05, S), (1.35, y1 - 0.05, S), k, poteaux=3)
    garde_corps(g, (-0.55, y1 - 0.05, S), (-W / 2, y1 - 0.05, S), k, poteaux=3)
    garde_corps(g, (-W / 2, y1 - 0.05, S), (-W / 2, y0 + 0.12, S), k)

    # Cheminée adossée au pignon droit : large au foyer, puis épaulée.
    p, x0 = k["pierre"], W / 2
    y, zf = 0.75, 6.15
    g.boite((x0 + 0.33, y, (2.2 + SOUS_SOL) / 2), (0.70, 1.5, 2.2 - SOUS_SOL), p, uv="boite")
    contour = [(y - 0.75, 2.2), (y + 0.75, 2.2), (y + 0.42, 2.75), (y - 0.42, 2.75)]
    o = m.extrude(contour, 0.70, p, "yz", (x0 - 0.02, 0, 0))
    del o
    cheminee(g, x0 + 0.33, y, 2.75, zf, 0.70, 0.84, k)
    g.choc_boite((x0 + 0.33, y, (2.2 + SOUS_SOL) / 2), (0.70, 1.5, 2.2 - SOUS_SOL))
    g.choc_convexe([(x0 + dx, a, z) for dx in (0, 0.68) for a, z in contour])


@modele("mazot", "Mazot : petit grenier de madriers sur quatre piles de pierre à palets")
def mazot(m):
    W, D, S, Z, P = 3.0, 3.4, 0.95, 3.05, 0.55
    k = matieres_chalet(m, (0.40, 0.35, 0.41), (0.33, 0.31, 0.38))
    b = k["bois"]
    k["volet"] = k["rideau"] = b
    g = Lieu(m)
    for x in (-1.2, 1.2):
        for y in (-1.4, 1.4):
            g.cylindre((x, y, 0.02), 0.27, 1.24, k["pierre"], 10, haut=0.17)
            g.cylindre((x, y, 0.68), 0.40, 0.09, k["fer"], 12, biseau=0.015)  # palet contre les rongeurs
            g.choc_cylindre((x, y, 0.02), 0.22, 1.24)
            g.choc_cylindre((x, y, 0.68), 0.39, 0.09)
    for x in (-1.2, 1.2):
        g.boite((x, 0.35, 0.83), (0.22, 4.3, 0.22), b, 0.015)
    for i in range(16):
        pl = 4.15 / 16
        g.boite((0, -1.7 + pl * (i + 0.5), S - 0.01), (W + 0.1, pl - 0.006, 0.05), b)
    g.choc_boite((0, 0.375, S - 0.01), (W + 0.1, 4.15, 0.05))
    for x in (-1.2, 1.2):
        g.choc_boite((x, 0.35, 0.83), (0.22, 4.3, 0.22))
    for nom, o, lac, w in cotes(W, D):
        l = g.lieu(o, lac)
        trous = [(-0.45, 0.45, S + 0.12, S + 1.72)] if nom == "avant" else [(-0.2, 0.2, 1.9, 2.25)] if nom == "gauche" else []
        facade(l, -w / 2, w / 2, S, Z, trous, b, lame=0.21, creux=0.016)
        if nom in ("avant", "arriere"):
            facade(l, -w / 2, w / 2, Z, Z + W / 2 * P, [], b, lame=0.21, creux=0.016, toit=(Z, W / 2, P))
        if nom == "avant":
            porte(l, 0, S + 0.12, 0.9, 1.6, k, ajour=False)
        if nom == "gauche":
            l.boite((0, -0.09, 2.07), (0.4, 0.02, 0.35), k["fer"])
            for x in (-0.09, 0.09):
                l.boite((x, -0.03, 2.07), (0.018, 0.018, 0.36), k["fer"])
    for sx in (-1, 1):
        for sy in (-1, 1):
            tetes(g, sx * W / 2, sy * D / 2, S, Z, 0.21, b, 0.17)
    toit(g, W, -D / 2 - 0.65, D / 2 + 1.0, Z, P, k, dg=0.7, dd=0.7, murs=(-D / 2, D / 2), aisseliers=(1,), faite_libre=True, pannes=(0, 1), neige=False)
    g.choc_convexe([(x, y, z) for y in (-D / 2, D / 2) for x, z in ((-W / 2, S), (W / 2, S), (-W / 2, Z + 0.1), (W / 2, Z + 0.1), (0, Z + W / 2 * P + 0.13))])
    # Échelle de meunier vers la galerie.
    for s in (-1, 1):
        g.poutre((0.75 + s * 0.27, 2.42, S + 0.02), (0.75 + s * 0.27, 3.0, -0.08), 0.045, 0.16, b, 0.005)
        g.choc_poutre((0.75 + s * 0.27, 2.42, S + 0.02), (0.75 + s * 0.27, 3.0, -0.08), 0.045, 0.16)
    for i in range(4):
        z = 0.20 + i * 0.20
        g.boite((0.75, 3.0 - (z + 0.08) * 0.553, z), (0.52, 0.17, 0.035), b)
        g.choc_boite((0.75, 3.0 - (z + 0.08) * 0.553, z), (0.52, 0.17, 0.035))
    for x0, x1 in ((-W / 2, 0.40), (1.10, W / 2)):
        for z in (S + 0.45, S + 0.88):
            g.boite(((x0 + x1) / 2, 2.40, z), (x1 - x0, 0.05, 0.10), b, 0.006)
            g.choc_boite(((x0 + x1) / 2, 2.40, z), (x1 - x0, 0.06, 0.12))
    for x in (-W / 2 + 0.05, -0.55, 0.40, 1.10, W / 2 - 0.05):
        g.boite((x, 2.40, S + 0.47), (0.09, 0.09, 0.96), b, 0.008)
        g.choc_boite((x, 2.40, S + 0.47), (0.09, 0.09, 0.96))


# Tolérance : le hasard des bûches laisse des creux de 8 cm au bord de la pile, qui restent pleins au toucher.
@modele("abri_bois", "Abri à bois ouvert de 3,2 m, un pan, deux rangées de bûches", tolerance=0.09)
def abri_bois(m):
    b = m.matiere("bois_clair", SOLEIL, 1.6)
    g = Lieu(m)
    W, D = 3.2, 1.0
    pente = 0.22
    zt = lambda y: 2.02 + y * pente
    for x in (-W / 2 + 0.06, 0, W / 2 - 0.06):
        for y in (-D / 2 + 0.06, D / 2 - 0.06):
            g.boite((x, y, (zt(y) + 0.02) / 2 - 0.05), (0.12, 0.12, zt(y) + 0.10), b, 0.010)
        g.poutre((x, -D / 2 - 0.28, zt(-D / 2 - 0.28) + 0.13), (x, D / 2 + 0.42, zt(D / 2 + 0.42) + 0.13), 0.09, 0.13, b, 0.006)
        g.poutre((x, D / 2 - 0.08, 1.62), (x, D / 2 + 0.33, zt(D / 2 + 0.33) + 0.08), 0.07, 0.08, b)
    for y in (-D / 2 + 0.06, D / 2 - 0.06):
        g.boite((0, y, zt(y) + 0.0), (W + 0.3, 0.12, 0.14), b, 0.01)
        g.boite((0, y, 0.10), (W, 0.10, 0.12), b, 0.008)
    n = 11  # couverture de planches à clin, dans le sens de la pente
    long = Vector((0, D + 1.0, (D + 1.0) * pente))
    for i in range(2 * n - 1):
        x = -W / 2 - 0.22 + (W + 0.44) * (i + 1) / (2 * n)
        haut = 0.026 * (i % 2)
        y = -D / 2 - 0.42
        g.poutre((x, y, zt(y) + 0.215 + haut), (x, y + long.y, zt(y) + 0.215 + haut + long.z), 0.21, 0.024, b)
    g.choc_convexe([(x, y, zt(y) + dz) for x in (-W / 2 - 0.16, W / 2 + 0.16) for y in (-D / 2 - 0.42, D / 2 + 0.58) for dz in (0.20, 0.25)])
    for i in range(9):  # claire-voie au fond et sur les côtés
        z = 0.28 + i * 0.19
        g.boite((0, -D / 2 - 0.012, z), (W, 0.024, 0.14), b)
        for s in (-1, 1):
            if z < 1.75:
                g.boite((s * (W / 2 + 0.012), 0, z), (0.024, D, 0.14), b)
    e, bo = m.matiere("ecorce", taille=256), m.matiere("rondins", taille=256)
    for y in (-0.25, 0.18):
        g.boite((0, y, 0.12), (W - 0.1, 0.07, 0.09), b)
    buches(g, -W / 2 + 0.13, -0.08, 0.17, 1.62, -0.38, 0.30, bo, e, 0.082)
    buches(g, 0.08, W / 2 - 0.13, 0.17, 1.15, -0.38, 0.30, bo, e, 0.082)
    buches(g, 0.08, W / 2 - 0.13, 1.15 - 0.03, 1.40, -0.38, 0.25, bo, e, 0.082)
    g.choc_boite((W / 4 + 0.03, -0.04, 0.72), (W / 2 - 0.20, D - 0.32, 1.04))
    g.choc_boite((-W / 4 - 0.05, -0.04, 0.83), (W / 2 - 0.16, D - 0.32, 1.26))
    g.choc_boite((0, -D / 2 - 0.01, 1.02), (W, 0.035, 1.66))
    for s in (-1, 1):
        g.choc_boite((s * (W / 2 + 0.01), 0, 0.92), (0.04, D, 1.50))
    for x in (-W / 2 + 0.06, 0, W / 2 - 0.06):
        g.choc_boite((x, D / 2 - 0.06, 1.07), (0.12, 0.12, 2.0))


# --- Buvette ---
def bouteille(l, c, mat, h=0.30, r=0.037, cotes=8):
    l.tour([(0, 0), (r, 0.002), (r, h * 0.58), (r * 0.42, h * 0.76), (r * 0.36, h * 0.97), (r * 0.42, h), (0, h)], c, mat, cotes)


def verre(l, c, mat, h=0.13, r=0.034):
    l.tour([(0, 0), (r * 0.8, 0.001), (r, h), (r * 0.92, h), (r * 0.72, 0.012), (0, 0.012)], c, mat, 8)


def lettres(l, texte, c, haut, mat, ep=0.018):
    """Texte en relief, police fournie avec Blender, face vers +y."""
    import bpy
    t = bpy.data.curves.new("texte", "FONT")
    t.body, t.size, t.align_x, t.align_y = texte, haut * 1.4, "CENTER", "CENTER"
    t.extrude, t.resolution_u, t.space_character = ep / 2, 2, 1.12
    t.offset = 0.004
    o = bpy.data.objects.new("texte", t)
    bpy.context.scene.collection.objects.link(o)
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    # Vu de dehors (+y), le texte se lit de +x vers −x.
    me.transform(Matrix.Translation(c) @ rotation((90, 0, 180)))
    return l.pose(l.m.ajoute(me, mat), False)


@modele("buvette", "Buvette de 6 × 4 m : comptoir sous auvent relevé, étagères garnies, tireuse, menu, guirlande")
def buvette(m):
    W, D, S, Z, P, E = 6.0, 4.0, 0.10, 2.60, 0.46, 0.09
    b = m.matiere("bois_clair", (0.80, 0.74, 0.74), 1.6)
    t = m.matiere("ardoise", (0.95, 0.72, 0.56))
    rouge = m.matiere("acier_peint", (0.36, 0.05, 0.035), taille=128)
    metal = m.matiere("galvanise", (0.9, 0.9, 0.92), rugosite=0.35)
    vitre = m.matiere("verre", (0.75, 0.82, 0.84), opacite=0.35)
    vert = m.matiere("verre", (0.05, 0.13, 0.05), taille=128)
    lueur = m.matiere("plastique", (1.0, 0.8, 0.55), emission=(1.0, 0.68, 0.32))
    menu = m.matiere("menu_buvette", taille=1024)
    k = {"bois": b, "toit": m.matiere("ardoises_col", (0.95, 0.72, 0.56)), "fer": metal}
    g = Lieu(m)
    comptoir, pr = (-2.45, 2.45, 1.02, 2.24), (-2.45, -1.45, S, S + 2.10)  # en x local de chaque façade
    cote = (-0.7, 0.7, 1.15, 2.0)
    trous = {"avant": [comptoir], "arriere": [pr], "gauche": [cote], "droite": []}
    for nom, o, lac, w in cotes(W, D):
        l = g.lieu(o, lac)
        dedans = g.lieu(o, lac).lieu((0, -E, 0), 180)
        trs = trous[nom]
        inv = [(-c, -a, z0, z1) for a, c, z0, z1 in trs]
        haut = Z + W / 2 * P if nom in ("avant", "arriere") else Z
        toi = (Z, W / 2, P) if nom in ("avant", "arriere") else None
        facade(l, -w / 2, w / 2, -0.10, haut, trs, b, lame=0.18, toit=toi, retrait=E)
        facade(dedans, -w / 2 + E, w / 2 - E, 0, haut, inv, b, lame=0.18, toit=toi, creux=0.006, retrait=0)
        # Collisions : morceaux de mur autour des ouvertures.
        if trs:
            a, c, z0, z1 = trs[0]
            for x0, x1, za, zb in ((-w / 2, a, 0, Z), (c, w / 2, 0, Z), (a, c, 0, z0), (a, c, z1, Z)):
                if zb - za > 0.12:
                    l.choc_boite(((x0 + x1) / 2, -E / 2, (za + zb) / 2), (x1 - x0, E, zb - za))
        else:
            l.choc_boite((0, -E / 2, Z / 2), (w, E, Z))
        if toi:
            l.choc_convexe([(x, y, z) for y in (-E, 0) for x, z in ((-w / 2, Z), (w / 2, Z), (0, haut))])
        for s in (-1, 1):  # cornières de bois
            l.boite((s * (w / 2 - 0.05), 0.012, Z / 2 - 0.05), (0.13, 0.028, Z + 0.08), b)
    # Soubassement et plancher.
    pierre = t
    g.boite((0, 0, -0.26), (W + 0.10, D + 0.10, 0.60), pierre, uv="boite")
    for i in range(20):
        pl = (D - 2 * E) / 20
        g.boite((0, -D / 2 + E + pl * (i + 0.5), S - 0.02), (W - 2 * E, pl - 0.004, 0.04), b)
    g.choc_boite((0, 0, -0.24), (W + 0.06, D + 0.06, 0.68))
    g.boite((1.95, -D / 2 - 0.30, 0.0), (1.3, 0.50, 0.10), pierre, 0.015, uv="boite")
    g.choc_boite((1.95, -D / 2 - 0.30, 0.0), (1.3, 0.50, 0.10))
    toit(g, W, -D / 2 - 0.55, D / 2 + 1.0, Z, P, k, dg=0.6, dd=0.6, murs=(-D / 2, D / 2), aisseliers=(-1,), gouttiere=False, neige=False)

    # Comptoir : plateau épais, côté client et côté service.
    y = D / 2 - 0.02
    for i in range(4):
        g.boite((0, y - 0.32 + 0.20 * i + 0.05, 1.045), (5.0, 0.196, 0.055), b, 0.008)
    g.choc_boite((0, y + 0.03, 1.045), (5.0, 0.80, 0.055))
    for x in (-2.2, -0.75, 0.75, 2.2):
        g.poutre((x, D / 2 - 0.02, 0.72), (x, D / 2 + 0.32, 1.01), 0.07, 0.09, b, 0.006)
    g.boite((0, D / 2 + 0.03, 2.33), (5.2, 0.07, 0.18), b, 0.01)

    # Auvent relevé : volet de planches à charnières, tenu par deux bras.
    a = math.radians(9)
    dy, dz = math.cos(a), math.sin(a)
    base = Vector((0, D / 2 + 0.07, 2.30))
    au = lambda t, h=0.0: (base.y + t * dy - h * dz, base.z + t * dz + h * dy)
    for i in range(8):
        t0 = 0.02 + 1.18 * i / 8
        ya, za = au(t0 + 0.07)
        g.boite((0, ya, za), (4.85, 0.142, 0.026), rouge if i % 2 else b, rot=(math.degrees(a), 0, 0), uv="x")
    for x in (-2.0, 0, 2.0):
        g.poutre((x, *au(0.03, -0.035)), (x, *au(1.17, -0.035)), 0.09, 0.04, b)
    for x in (-2.38, 2.38):
        g.tube([(x, D / 2 + 0.02, 1.62), (x, *au(0.95, -0.05))], 0.011, metal, 6)
        g.boite((x, D / 2 + 0.012, 1.62), (0.05, 0.02, 0.12), metal)
    for x in (-1.6, 0.0, 1.6):
        g.boite((x, *au(0.06, 0.018)), (0.06, 0.16, 0.008), metal, rot=(math.degrees(a), 0, 0))
    g.choc_convexe([(x, *au(t, h)) for x in (-2.42, 2.42) for t in (0.02, 1.2) for h in (-0.02, 0.014)])

    # Enseigne sur le pignon.
    g.boite((0, D / 2 + 0.05, 2.99), (2.5, 0.05, 0.56), rouge, 0.008)
    for z in (2.70, 3.28):
        g.boite((0, D / 2 + 0.07, z), (2.6, 0.07, 0.05), b, 0.006)
    for s in (-1, 1):
        g.boite((s * 1.275, D / 2 + 0.07, 2.99), (0.05, 0.07, 0.62), b, 0.006)
    lettres(g, "BUVETTE", (0, D / 2 + 0.084, 2.99), 0.36, lueur)

    # Porte de service, ouverte à plat contre le mur arrière (x local de la façade arrière).
    ar = g.lieu((0, -D / 2, 0), 180)
    for i in range(6):
        ar.boite((-1.38 + 0.155 * (i + 0.5), 0.055, S + 1.04), (0.15, 0.028, 2.04), b)
    for z in (0.42, 1.08, 1.82):
        ar.boite((-0.915, 0.08, z), (0.86, 0.022, 0.11), b)
        ar.boite((-1.20, 0.095, z), (0.42, 0.008, 0.04), metal)
    ar.choc_boite((-0.915, 0.06, S + 1.04), (0.93, 0.06, 2.04))
    for x in (pr[0] - 0.045, pr[1] + 0.02):
        ar.boite((x, 0.012, S + 1.05), (0.09 if x < -2 else 0.05, 0.03, 2.10), b)
    ar.boite((-1.95, 0.02, S + 2.16), (1.25, 0.045, 0.13), b)
    # Fenêtre de côté.
    ga = g.lieu((-W / 2, 0, 0), 90)
    for s in (-1, 1):
        ga.boite((s * 0.665, -E / 2, 1.575), (0.07, 0.07, 0.85), b)
        ga.boite((s * 0.75, 0.012, 1.575), (0.10, 0.03, 1.05), b)
        ga.boite((0, -E / 2, 1.575 + s * 0.39), (1.4, 0.07, 0.07), b)
        ga.boite((0, 0.012, 1.575 + s * 0.475), (1.4, 0.03, 0.10), b)
    ga.boite((0, -E / 2, 1.575), (0.05, 0.05, 0.80), b)
    ga.nappe([[((-0.65, -E / 2, z), (0, z)), ((0.65, -E / 2, z), (1.3, z))] for z in (1.17, 1.98)], vitre, (0, 1, 0))
    ga.choc_boite((0, -E / 2, 1.575), (1.4, 0.05, 0.85))

    # Arrière-bar : meuble bas, plan, étagères sur consoles.
    f = g.lieu((0, -D / 2 + E, 0))
    f.boite((-0.85, 0.25, S + 0.43), (3.7, 0.46, 0.80), b, uv="x")
    f.boite((-0.85, 0.27, S + 0.86), (3.8, 0.54, 0.05), b, 0.008)
    f.choc_boite((-0.85, 0.26, S + 0.44), (3.74, 0.50, 0.88))
    for i in range(5):
        x = -2.33 + 0.74 * i
        f.boite((x, 0.488, S + 0.43), (0.70, 0.022, 0.70), rouge, 0.006)
        f.boite((x + 0.26, 0.508, S + 0.60), (0.02, 0.02, 0.14), metal)
    for z in (1.50, 1.90):
        f.boite((-0.02, 0.13, z), (2.0, 0.24, 0.032), b, 0.004)
        f.choc_boite((-0.02, 0.13, z), (2.0, 0.24, 0.034))
        for x in (-0.9, 0.0, 0.86):
            f.poutre((x, 0.0, z - 0.19), (x, 0.20, z - 0.02), 0.03, 0.035, b)
    h = m.hasard
    for z, nb in ((1.916, 17), (1.516, 9)):
        for i in range(nb):
            bouteille(f, (-0.92 + i * 0.107, 0.13 + h.uniform(-0.02, 0.02), z), (vert, vert, rouge, vitre)[h.randrange(4)], h.uniform(0.26, 0.31))
    for i in range(14):
        verre(f, (0.10 + (i % 7) * 0.115, 0.08 + 0.11 * (i // 7), 1.516), vitre)
    # Menu au mur, tourné vers le client.
    f.boite((-1.95, 0.018, 1.90), (1.32, 0.03, 1.32), b)
    f.nappe([[((-1.95 + 0.61 - 1.22 * i, 0.036, 1.90 - 0.61 + 1.22 * j), (i, j)) for i in (0, 1)] for j in (0, 1)], menu, (0, 1, 0))
    # Machine à café.
    f.boite((-1.75, 0.27, S + 1.09), (0.72, 0.42, 0.34), metal, 0.03, uv="boite")
    f.boite((-1.75, 0.31, S + 0.91), (0.70, 0.46, 0.05), metal, 0.01, uv="boite")
    f.boite((-1.75, 0.485, S + 1.12), (0.60, 0.02, 0.12), rouge, 0.004)
    for x in (-1.93, -1.57):
        f.cylindre((x, 0.50, S + 1.03), 0.035, 0.05, metal, 10)
        f.poutre((x, 0.51, S + 1.015), (x, 0.64, S + 1.005), 0.024, 0.024, b)
    for i in range(6):
        f.tour([(0, 0), (0.024, 0.001), (0.038, 0.055), (0.034, 0.055), (0.02, 0.01), (0, 0.01)], (-1.98 + i * 0.09, 0.20 + 0.09 * (i % 2), S + 1.26), metal, 8)

    f.choc_boite((-1.75, 0.28, S + 1.08), (0.72, 0.46, 0.38))

    # Sur le comptoir : tireuse, verres, caisse, présentoir.
    z = 1.073
    g.cylindre((1.35, 1.92, z + 0.20), 0.045, 0.40, metal, 14)
    g.cylindre((1.35, 1.92, z + 0.012), 0.075, 0.024, metal, 14)
    g.cylindre((1.35, 1.92, z + 0.43), 0.055, 0.22, metal, 14, rot=(0, 90, 0), biseau=0.006)
    for s in (-1, 1):
        x = 1.35 + s * 0.065
        g.tube([(x, 1.90, z + 0.43), (x, 1.80, z + 0.43), (x, 1.785, z + 0.36)], 0.012, metal, 6)
        g.tour([(0, 0), (0.010, 0), (0.017, 0.09), (0.012, 0.13), (0, 0.135)], (x, 1.87, z + 0.46), rouge if s > 0 else b, 8)
    g.boite((1.35, 1.76, z + 0.012), (0.34, 0.22, 0.024), metal, 0.004, uv="boite")
    g.choc_boite((1.35, 1.92, z + 0.26), (0.14, 0.09, 0.52))
    for i in range(9):
        verre(g, (1.72 + (i % 3) * 0.085, 1.74 + 0.085 * (i // 3), z), vitre)
    g.boite((-1.75, 1.82, z + 0.05), (0.36, 0.32, 0.10), metal, 0.01, uv="boite")
    g.boite((-1.75, 1.80, z + 0.19), (0.30, 0.03, 0.19), metal, 0.006, rot=(-20, 0, 0), uv="boite")
    g.tour([(0, 0), (0.15, 0.002), (0.17, 0.02), (0.15, 0.02), (0, 0.012)], (-0.6, 1.95, z), metal, 16)
    g.tour([(0.13, 0.02), (0.135, 0.05), (0.12, 0.058), (0, 0.06)], (-0.6, 1.95, z), b, 14)
    for i in range(4):
        bouteille(g, (0.35 + i * 0.09, 1.78, z), vert if i % 2 else rouge, 0.24, 0.031)

    # Lumières : deux suspensions et une guirlande le long des rives.
    for x in (-1.2, 1.2):
        g.tube([(x, 0.7, 2.28), (x, 0.7, Z + (W / 2 - abs(x)) * P + 0.1)], 0.006, metal, 4)
        g.tour([(0.17, 2.10), (0.05, 2.24), (0.03, 2.30), (0, 2.30)], (x, 0.7, 0), rouge, 14)
        g.tour([(0, 2.09), (0.035, 2.11), (0.035, 2.15), (0.015, 2.19), (0, 2.19)], (x, 0.7, 0), lueur, 8)
        m.lumiere(f"suspension_{'g' if x < 0 else 'd'}", (x, 0.7, 2.05), kind="point", lumens=900, color=[1.0, 0.76, 0.48], size=[0.08, 0.08])
    fil = vert
    yg, chemin = D / 2 + 1.06, []
    for s in (-1, 1):
        for i in range(17):
            f_ = i / 16
            x = s * (3.55 * (1 - f_))
            creux = 0.12 * math.sin(math.pi * (f_ * 4 % 1))
            chemin.append((x, yg, Z + (W / 2 - abs(x)) * P - 0.06 - creux, i))
        cotes_ = chemin if s < 0 else chemin[17:]
        g.tube([p[:3] for p in cotes_[-17:]], 0.006, fil, 4)
    for x, y_, z_, i in chemin:
        if i % 2 == 0 and not (x == 0 and i == 0):
            g.tour([(0, -0.105), (0.026, -0.085), (0.028, -0.06), (0.014, -0.03), (0, -0.03)], (x, y_, z_), lueur, 6)
            g.cylindre((x, y_, z_ - 0.018), 0.014, 0.036, fil, 6)
    m.lumiere("guirlande", (0, D / 2 + 1.15, 3.1), kind="point", lumens=600, color=[1.0, 0.72, 0.42], size=[0.3, 0.3])
    m.point("service", (0, 0.9, S))
    m.point("client", (0, D / 2 + 0.9, 0))
    m.point("porte", (1.95, -D / 2 - 0.7, 0))


# --- Terrasse ---
@modele("table_haute", "Mange-debout rond en bois et acier, plateau à 1,10 m")
def table_haute(m):
    b, f = m.matiere("bois_clair", MIEL, 1.6, taille=256), m.matiere("galvanise", (0.13, 0.13, 0.14), taille=256)
    g = Lieu(m)
    for i in range(5):  # plateau de cinq planches, chantourné
        x0, x1 = -0.35 + 0.14 * i + 0.002, -0.35 + 0.14 * (i + 1) - 0.002
        r = 0.35
        xs = [x0 + (x1 - x0) * j / 4 for j in range(5)]
        y = lambda x: math.sqrt(max(r * r - x * x, 0.0009))
        g.extrude([(x, -y(x)) for x in xs] + [(x, y(x)) for x in reversed(xs)], 0.035, b, "xy", (0, 0, 1.075), fil="v")
    g.tour([(0.352, 1.078), (0.360, 1.078), (0.360, 1.104), (0.352, 1.104)], (0, 0, 0), f, 28)
    g.boite((0, 0, 1.066), (0.5, 0.05, 0.016), f)
    g.boite((0, 0, 1.066), (0.05, 0.5, 0.016), f)
    g.cylindre((0, 0, 0.55), 0.035, 1.04, f, 14)
    g.tour([(0, 0), (0.23, 0), (0.24, 0.012), (0.20, 0.028), (0.06, 0.045), (0.036, 0.10)], (0, 0, 0), f, 24)
    g.tour([(0.17, 0.30), (0.18, 0.31), (0.17, 0.32), (0.16, 0.31), (0.17, 0.30)], (0, 0, 0), f, 18)
    for i in range(3):
        a = TAU * i / 3
        g.tube([(0.03 * math.cos(a), 0.03 * math.sin(a), 0.31), (0.165 * math.cos(a), 0.165 * math.sin(a), 0.31)], 0.008, f, 5)
    g.choc_cylindre((0, 0, 1.09), 0.355, 0.045)
    g.choc_cylindre((0, 0, 0.55), 0.05, 1.05)
    g.choc_cylindre((0, 0, 0.015), 0.22, 0.03)


@modele("tabouret", "Tabouret haut en bois, repose-pied en acier, assise à 77 cm")
def tabouret(m):
    b, f = m.matiere("bois_clair", MIEL, 1.6, taille=256), m.matiere("galvanise", (0.13, 0.13, 0.14), taille=256)
    g = Lieu(m)
    g.tour([(0, 0.73), (0.155, 0.73), (0.17, 0.742), (0.17, 0.758), (0.155, 0.77), (0.08, 0.763), (0, 0.76)], (0, 0, 0), b, 20)
    pieds = []
    for i in range(4):
        a = TAU * (i + 0.5) / 4
        d = Vector((math.cos(a), math.sin(a), 0))
        g.tube([d * 0.215, d * 0.16 + Vector((0, 0, 0.36)), d * 0.10 + Vector((0, 0, 0.735))], [0.016, 0.020, 0.018], b, 8)
        pieds.append(d * 0.175 + Vector((0, 0, 0.27)))
    for i in range(4):
        g.tube([pieds[i], pieds[(i + 1) % 4]], 0.009, f, 6)
        a, c = pieds[i] * 0.86, pieds[(i + 1) % 4] * 0.86
        g.tube([(a.x, a.y, 0.48), (c.x, c.y, 0.48)], 0.009, b, 6)
    g.choc_cylindre((0, 0, 0.75), 0.165, 0.04)
    for i in range(4):
        a = TAU * (i + 0.5) / 4
        d = Vector((math.cos(a), math.sin(a), 0))
        g.choc_convexe([d * r + Vector((x, y, z)) for r, z in ((0.215, 0), (0.10, 0.73)) for x in (-0.016, 0.016) for y in (-0.016, 0.016)])


def _pied_parasol(g, mat, metal, b):
    g.boite((0, 0, 0.05), (0.52, 0.52, 0.10), mat, 0.02, uv="boite")
    g.cylindre((0, 0, 0.24), 0.034, 0.30, metal, 12)
    g.tour([(0.05, 0.10), (0.05, 0.112), (0.035, 0.118)], (0, 0, 0), metal, 12)
    g.tube([(0.03, 0, 0.32), (0.075, 0, 0.32)], 0.007, metal, 5)
    g.cylindre((0, 0, 1.36), 0.024, 2.60, b, 10)
    g.choc_boite((0, 0, 0.05), (0.52, 0.52, 0.10))
    g.choc_cylindre((0, 0, 1.36), 0.032, 2.60)


@modele("parasol", "Parasol de terrasse ouvert, toile écrue et rouge de 3 m")
def parasol(m):
    beton, metal = m.matiere("beton", taille=256), m.matiere("galvanise", taille=256)
    b = m.matiere("bois_clair", MIEL, 1.6, taille=256)
    ecru, rouge = (m.matiere("toile", c, traversable=True) for c in ((0.86, 0.78, 0.62), (0.42, 0.05, 0.035)))
    g = Lieu(m)
    _pied_parasol(g, beton, metal, b)
    R, zh, zb = 1.5, 2.66, 2.18
    c8 = [TAU * i / 8 for i in range(8)]
    for i, a in enumerate(c8):
        mat, a2 = (ecru, rouge)[i % 2], a + TAU / 8
        rangs = []
        for t in (0.02, 0.35, 0.7, 1.0):
            rang = []
            for j in range(5):
                f = j / 4
                p = (Vector((math.cos(a), math.sin(a), 0)) * (1 - f) + Vector((math.cos(a2), math.sin(a2), 0)) * f) * R * t
                z = zh - (zh - zb) * t - 0.05 * math.sin(math.pi * f) * t * (1.2 - t) - 0.05 * math.sin(math.pi * t)
                rang.append(((p.x, p.y, z), (f * t * 1.15, R * t)))
            rangs.append(rang)
        g.nappe(rangs, mat, (0, 0, 1))
        bord = [q for q, _ in rangs[-1]]
        d = Vector((math.cos((a + a2) / 2), math.sin((a + a2) / 2), 0))
        g.nappe([[(Vector(q) + d * 0.012 * k - Vector((0, 0, (0.13 + 0.045 * math.sin(math.pi * j / 4)) * k)), (j * 0.28, 0.17 * k)) for j, q in enumerate(bord)]
                 for k in (1, 0)], mat, d)
        bout = Vector((math.cos(a) * R, math.sin(a) * R, zb - 0.02))
        g.tube([(0, 0, zh - 0.05), Vector((0, 0, zh - 0.05)).lerp(bout, 0.5) - Vector((0, 0, 0.058)), bout], 0.010, b, 4)
        g.tube([(0, 0, 2.02), Vector((0, 0, zh - 0.05)).lerp(bout, 0.5) - Vector((0, 0, 0.058))], 0.008, b, 4)
    g.cylindre((0, 0, 2.02), 0.045, 0.07, b, 10)
    g.tour([(0, 2.62), (0.035, 2.66), (0.028, 2.69), (0.03, 2.72), (0, 2.76)], (0, 0, 0), b, 8)


@modele("parasol_ferme", "Parasol de terrasse replié, sangle nouée")
def parasol_ferme(m):
    beton, metal = m.matiere("beton", taille=256), m.matiere("galvanise", taille=256)
    b = m.matiere("bois_clair", MIEL, 1.6, taille=256)
    ecru, rouge = (m.matiere("toile", c) for c in ((0.86, 0.78, 0.62), (0.42, 0.05, 0.035)))
    g = Lieu(m)
    _pied_parasol(g, beton, metal, b)
    profil = [(0.02, 2.67), (0.055, 2.5), (0.085, 2.1), (0.062, 1.72), (0.10, 1.42), (0.125, 1.16)]
    for i in range(8):
        a = TAU * i / 8
        # Chaque laize fait un pli plat autour du mât.
        forme = [(0, 0.62), (0.25, 1.0), (0.5, 1.12), (0.75, 1.0), (1, 0.62)]
        rangs = [[((r * e * math.cos(a + TAU / 8 * f + 0.5 * f), r * e * math.sin(a + TAU / 8 * f + 0.5 * f), z - 0.05 * (e - 0.6) * (j == 5)),
                   (f * 0.35, z)) for f, e in forme] for j, (r, z) in enumerate(profil)]
        g.nappe(rangs, (ecru, rouge)[i % 2], (math.cos(a + 0.2), math.sin(a + 0.2), 0))
    g.tour([(0.068, 1.70), (0.078, 1.70), (0.078, 1.74), (0.068, 1.74)], (0, 0, 0), ecru, 12)
    g.tour([(0, 2.62), (0.035, 2.66), (0.028, 2.69), (0.03, 2.72), (0, 2.76)], (0, 0, 0), b, 8)
    g.choc_cylindre((0, 0, 1.9), 0.075, 1.45)


@modele("table_terrasse", "Table de terrasse 120 × 75 cm, lattes de bois et piètement d'acier")
def table_terrasse(m):
    b, f = m.matiere("bois_clair", MIEL, 1.6, taille=256), m.matiere("galvanise", (0.13, 0.13, 0.14), taille=256)
    g = Lieu(m)
    for i in range(7):
        g.boite((0, -0.375 + 0.107 * (i + 0.5), 0.735), (1.2, 0.099, 0.026), b, 0.005)
    for s in (-1, 1):
        g.boite((s * 0.46, 0, 0.710), (0.04, 0.70, 0.024), f)
        for t in (-1, 1):
            g.poutre((s * 0.46, t * 0.31, 0.0), (s * 0.46, t * 0.24, 0.70), 0.035, 0.035, f)
            g.cylindre((s * 0.46, t * 0.31, 0.006), 0.026, 0.012, f, 8)
        g.boite((s * 0.46, 0, 0.17), (0.03, 0.58, 0.03), f)
    g.boite((0, 0, 0.17), (0.92, 0.03, 0.03), f)
    g.boite((0, 0, 0.710), (0.9, 0.04, 0.022), f)
    g.choc_boite((0, 0, 0.725), (1.2, 0.75, 0.05))
    g.choc_boite((0, 0, 0.17), (0.92, 0.04, 0.04))
    for s in (-1, 1):
        g.choc_boite((s * 0.46, 0, 0.17), (0.05, 0.60, 0.05))
        for t in (-1, 1):
            g.choc_convexe([(s * 0.46 + dx, y + dy, z) for y, z in ((t * 0.31, 0), (t * 0.24, 0.70)) for dx in (-0.018, 0.018) for dy in (-0.018, 0.018)])


@modele("chaise_terrasse", "Chaise pliante de terrasse, lattes de bois et cadre d'acier")
def chaise_terrasse(m):
    b, f = m.matiere("bois_clair", MIEL, 1.6, taille=256), m.matiere("galvanise", (0.13, 0.13, 0.14), taille=256)
    g = Lieu(m)  # l'assise regarde +Y
    for s in (-1, 1):
        x = s * 0.20
        g.tube([(x, 0.23, 0.0), (x, -0.13, 0.46), (x, -0.215, 0.62), (x, -0.26, 0.86)], 0.011, f, 6)
        g.tube([(x - s * 0.028, -0.24, 0.0), (x - s * 0.028, 0.18, 0.44)], 0.011, f, 6)
        g.boite((x - s * 0.014, 0.01, 0.445), (0.012, 0.40, 0.022), f)
        g.cylindre((x - s * 0.014, 0.036, 0.25), 0.013, 0.045, f, 8, rot=(0, 90, 0))
    for y in (-0.225, 0.215):
        g.tube([(-0.19, y, 0.03 if y > 0 else 0.03), (0.19, y, 0.03)], 0.008, f, 5)
    for i in range(5):
        g.boite((0, -0.155 + 0.083 * i, 0.466), (0.43, 0.070, 0.018), b, 0.005)
    for z in (0.67, 0.80):
        y = -0.215 - (z - 0.62) * 0.1875
        g.boite((0, y + 0.014, z), (0.43, 0.018, 0.085), b, 0.005, rot=(-10.6, 0, 0))
    g.choc_boite((0, 0.011, 0.466), (0.43, 0.405, 0.022))
    g.choc_boite((0, -0.226, 0.735), (0.43, 0.022, 0.22), rot=(-10.6, 0, 0))
    for s in (-1, 1):
        for a, c in (((0.23, 0.0), (-0.13, 0.45)), ((-0.24, 0.0), (0.18, 0.44))):
            g.choc_convexe([(s * 0.188 + dx, y + dy, z) for y, z in (a, c) for dx in (-0.024, 0.024) for dy in (-0.012, 0.012)])


@modele("menu_chevalet", "Chevalet de trottoir à deux ardoises, menu à la craie")
def menu_chevalet(m):
    b, a = m.matiere("bois_clair", MIEL, 1.6, taille=256), m.matiere("menu_buvette", taille=896)
    metal = m.matiere("galvanise", taille=128)
    m.options.setdefault("lisser", 35)
    for lac in (0, 180):
        g = Lieu(m, (0, 0, 0), lac)
        inc = math.atan2(0.27, 1.12)
        q = lambda x, u, h=0.0: (x, 0.29 - math.sin(inc) * u + math.cos(inc) * h, math.cos(inc) * u + math.sin(inc) * h)
        for s in (-1, 1):
            g.poutre(q(s * 0.33, 0.0), q(s * 0.33, 1.14), 0.05, 0.028, b, 0.005)
        for u in (0.16, 1.09):
            g.boite(q(0, u), (0.62, 0.028, 0.06), b, 0.005, rot=(math.degrees(inc), 0, 0))
        g.boite(q(0, 0.625), (0.63, 0.010, 0.88), b, rot=(math.degrees(inc), 0, 0))
        g.nappe([[(q(0.31 - 0.62 * i, 0.195 + 0.865 * j, 0.008), (i, j)) for i in (0, 1)] for j in (0, 1)], a, (0, 1, 0.2))
        g.boite(q(0.22, 1.13, 0.016), (0.07, 0.006, 0.05), metal, rot=(math.degrees(inc), 0, 0))
        g.choc_convexe([q(x, u, h) for x in (-0.355, 0.355) for u in (0.08, 1.14) for h in (-0.012, 0.012)])
    Lieu(m).tube([(0.35, -0.20, 0.38), (0.35, -0.08, 0.33), (0.35, 0.08, 0.33), (0.35, 0.20, 0.38)], 0.004, metal, 4)


@modele("caisse_bouteilles", "Caisse de bois à douze bouteilles de limonade sans marque")
def caisse_bouteilles(m):
    b, vert = m.matiere("bois_clair", MIEL, 1.6, taille=256), m.matiere("verre", (0.05, 0.14, 0.055))
    metal = m.matiere("galvanise", taille=128)
    g = Lieu(m)
    for s in (-1, 1):
        for z in (0.045, 0.125, 0.205):
            g.boite((0, s * 0.146, z), (0.42, 0.011, 0.070), b, 0.002)
        g.boite((s * 0.201, 0, 0.055), (0.018, 0.281, 0.09), b, 0.002, uv="y")
        g.boite((s * 0.201, 0, 0.215), (0.018, 0.281, 0.05), b, 0.002, uv="y")
        for t in (-1, 1):  # poignée ajourée entre les deux montants
            g.boite((s * 0.201, t * 0.10, 0.145), (0.018, 0.081, 0.09), b, uv="y")
            g.boite((s * 0.183, t * 0.130, 0.12), (0.018, 0.018, 0.22), b)
    for i in range(3):
        g.boite((0, -0.095 + 0.095 * i, 0.012), (0.38, 0.088, 0.010), b)
    for i in range(1, 4):
        g.boite((-0.19 + 0.095 * i, 0, 0.11), (0.006, 0.28, 0.10), b, uv="y")
    for y in (-0.047, 0.047):
        g.boite((0, y, 0.11), (0.38, 0.006, 0.10), b)
    for i in range(4):
        for j in range(3):
            c = (-0.1425 + 0.095 * i, -0.094 + 0.094 * j, 0.018)
            bouteille(g, c, vert, 0.27, 0.036)
            g.cylindre((c[0], c[1], 0.290), 0.0165, 0.010, metal, 8)
    g.choc_boite((0, 0, 0.12), (0.42, 0.303, 0.24))
    g.choc_boite((0, 0, 0.25), (0.33, 0.23, 0.08))


# --- Dehors ---
@modele("bucher_pile", "Stère de bois de 2,2 m entre quatre piquets")
def bucher_pile(m):
    b, e, bo = m.matiere("bois_clair", SOLEIL, 1.6, taille=256), m.matiere("ecorce", taille=256), m.matiere("rondins", taille=256)
    g = Lieu(m)
    for y in (-0.15, 0.15):
        g.boite((0, y, 0.045), (2.2, 0.08, 0.09), b)
    for x in (-1.13, 1.13):
        for y in (-0.15, 0.15):
            g.poutre((x, y, -0.3), (x * 1.02, y, 1.35), 0.07, 0.07, b, 0.012)
    buches(g, -1.09, 1.09, 0.09, 1.12, -0.25, 0.25, bo, e, 0.092, deux=True)
    buches(g, -0.95, 0.78, 1.09, 1.30, -0.25, 0.25, bo, e, 0.092, deux=True)
    g.choc_boite((0, 0, 0.58), (2.06, 0.48, 0.96))
    g.choc_boite((-0.08, 0, 1.13), (1.62, 0.48, 0.16))
    for x in (-1.13, 1.13):
        for y in (-0.15, 0.15):
            g.choc_poutre((x, y, 0), (x * 1.02, y, 1.35), 0.07, 0.07)


@modele("tonneau", "Tonneau de mélèze cerclé, debout")
def tonneau(m):
    b = m.matiere("bardage", (0.85, 0.72, 0.58), 0.62)
    f = m.matiere("galvanise", (0.22, 0.20, 0.19), taille=128)
    g = Lieu(m)
    r = lambda z: 0.29 + 0.055 * (1 - ((z - 0.45) / 0.45) ** 2)
    zs = [0, 0.1, 0.22, 0.34, 0.45, 0.56, 0.68, 0.8, 0.9]
    g.tour([(0, 0.03), (r(0) - 0.03, 0.03), (r(0) - 0.025, 0.0)] + [(r(z), z) for z in zs] + [(r(0.9) - 0.025, 0.9), (r(0.86) - 0.03, 0.865)],
           (0, 0, 0), b, 28, fil=True)
    for i in range(5):  # fond de planches, en retrait
        R = r(0.86) - 0.028
        x0, x1 = -R + 2 * R * i / 5 + 0.001, -R + 2 * R * (i + 1) / 5 - 0.001
        xs = [x0 + (x1 - x0) * j / 3 for j in range(4)]
        y = lambda x: math.sqrt(max(R * R - x * x, 1e-4))
        g.pose(m.maille([(x, s * y(x), 0.868) for s in (-1, 1) for x in xs], [(j, j + 1, j + 5, j + 4) for j in range(3)], b,
                        uvs=[(s * y(x), 0.05 + (x - x0) * 0.4 + 0.093 * i) for s in (-1, 1) for x in xs]), False)
    for z, h in ((0.045, 0.045), (0.24, 0.038), (0.66, 0.038), (0.855, 0.045)):
        g.tour([(r(z - h / 2) - 0.004, z - h / 2), (r(z - h / 2) + 0.004, z - h / 2), (r(z + h / 2) + 0.004, z + h / 2), (r(z + h / 2) - 0.004, z + h / 2)],
               (0, 0, 0), f, 28)
        for a in (0.05, 0.16):
            g.cylindre(((r(z) + 0.004) * math.cos(a), (r(z) + 0.004) * math.sin(a), z), 0.006, 0.010, f, 6, rot=(0, 90, math.degrees(a)))
    g.choc_cylindre((0, 0, 0.45), 0.335, 0.5)
    g.choc_cylindre((0, 0, 0.45), 0.297, 0.9)


@modele("fontaine_bois", "Fontaine de village : bassin creusé dans un tronc, borne et goulot")
def fontaine_bois(m):
    b, e = m.matiere("bois_clair", (0.48, 0.46, 0.52), 1.6, taille=256), m.matiere("bois_gris", taille=256)
    metal = m.matiere("galvanise", (0.35, 0.33, 0.30), taille=128)
    eau = m.matiere("verre", (0.18, 0.30, 0.30), opacite=0.62, traversable=True)
    pierre = m.matiere("moellons", taille=256)
    g = Lieu(m)
    L, R, zc = 2.6, 0.36, 0.56
    # Coupe du tronc : dessus scié plat à 14 cm au-dessus de l'axe ; bassin en U dedans.
    a0 = math.asin(0.14 / R)
    n = 14
    dehors = [(R * math.cos(a), R * math.sin(a)) for a in (a0 - (math.pi + 2 * a0) * i / n for i in range(n + 1))]
    ondule = lambda x, i: 1 + 0.012 * math.sin(x * 3 + i) + 0.01 * math.sin(x * 7 + i * 2)
    xs = [-L / 2 + L * i / 8 for i in range(9)]
    long = [math.pi * R * i / n for i in range(n + 1)]
    g.nappe([[((x, y * (ondule(x, i) if 0 < i < n else 1), zc + z * (ondule(x, i) if 0 < i < n else 1)), (x, long[i])) for i, (y, z) in enumerate(dehors)] for x in xs],
            b, (0, 1, 0))
    LI, yi, fond = L / 2 - 0.16, 0.255, -0.17
    dedans = [(yi, 0.14), (yi - 0.02, 0.02), (yi - 0.09, fond + 0.02), (0, fond), (-yi + 0.09, fond + 0.02), (-yi + 0.02, 0.02), (-yi, 0.14)]
    g.nappe([[((x, y * f, zc + z), (x, i * 0.13)) for i, (y, z) in enumerate(dedans)] for x, f in ((-LI + 0.05, 0.94), (LI - 0.05, 0.94))], b, (0, -1, 0))
    for s in (-1, 1):
        # Bout du bassin, bout du tronc, dessus.
        som = [(s * (LI - (0.05 if z < 0.1 else 0.0)), y * 0.94, zc + z) for y, z in dedans]
        g.pose(m.maille(som, [tuple(range(7)) if s < 0 else tuple(range(6, -1, -1))], b, uvs=[(p[1], p[2]) for p in som]), False)
        som = [(s * L / 2, y, zc + z) for y, z in dehors]
        ordre = tuple(range(n + 1))
        g.pose(m.maille(som, [ordre[::-1] if s < 0 else ordre], b, uvs=[(p[1], p[2]) for p in som]), False)
        yb = R * math.cos(a0)
        g.nappe([[((x, s * y, zc + 0.14), (x, y)) for x in (-L / 2, L / 2)] for y in (yi * 0.93, yb)], b, (0, 0, 1))
        g.nappe([[((s * x, y, zc + 0.1398), (x, y)) for x in (LI - 0.01, L / 2)] for y in (-yi, yi)], b, (0, 0, 1))
        g.boite((s * 0.78, 0, 0.11), (0.30, 0.62, 0.26), pierre, 0.03, uv="boite")
    g.nappe([[((x, y, zc + 0.065), (x, y)) for y in (-yi * 0.93, yi * 0.93)] for x in (-LI + 0.02, LI - 0.02)], eau, (0, 0, 1))
    # Borne équarrie, chapeau en pointe, goulot et filet d'eau.
    py = -0.50
    g.boite((0, py, 0.60), (0.24, 0.24, 1.45), e, 0.02)
    g.cylindre((0, py, 1.375), 0.20, 0.13, e, 4, haut=0.03, rot=(0, 0, 45))
    g.tube([(0, py + 0.08, 0.98), (0, py + 0.30, 0.99), (0, py + 0.40, 0.97), (0, py + 0.42, 0.93)], 0.021, metal, 8)
    g.tour([(0.045, 0), (0.045, 0.012), (0.02, 0.014)], (0, py + 0.12, 0.98), metal, 10, rot=(-90, 0, 0))
    g.tube([(0, py + 0.42, 0.935), (0, py + 0.43, 0.80), (0, py + 0.43, zc + 0.06)], [0.012, 0.010, 0.012], eau, 6)
    g.boite((0, 0.03, -0.01), (3.1, 1.5, 0.06), pierre, 0.01, uv="boite")
    # Collision : le bassin garde son creux.
    for s in (-1, 1):
        g.choc_convexe([(x, s * y, zc + z) for x in (-L / 2, L / 2) for y, z in ((0.25, 0.14), (0.34, 0.13), (0.355, 0.0), (0.25, -0.24), (0.17, -0.14), (0.24, 0.02))])
        g.choc_convexe([(x, y, zc + z) for x in (s * L / 2, s * (LI - 0.02)) for y, z in dehors])
        g.choc_boite((s * 0.78, 0, 0.11), (0.30, 0.60, 0.26))
    g.choc_convexe([(x, y, zc + z) for x in (-L / 2, L / 2) for y, z in ((-0.17, -0.16), (0.17, -0.16), (0.30, -0.19), (-0.30, -0.19), (0.22, -0.28), (-0.22, -0.28), (0.1, -0.345), (-0.1, -0.345))])
    g.choc_boite((0, py, 0.65), (0.24, 0.24, 1.36))
    g.choc_boite((0, py + 0.27, 0.985), (0.05, 0.30, 0.05))
    m.point("eau", (0, py + 0.43, zc + 0.07))


# --- Poses sur la carte (repère moteur) ---
def poses():
    import col
    r, compte = [], {}

    def pose(modele_, x, z, lacet=0.0, y=0.0):
        compte[modele_] = compte.get(modele_, 0) + 1
        p = {"nom": f"decors/{modele_}_{compte[modele_]}", "modele": modele_,
             "position": [round(x, 2), round(y, 3), round(z, 2)], "lacet": round(lacet % 360, 1), "echelle": 1}
        r.append(p)
        return p

    def terrain(x, z, a, demi_l, demi_p):
        """Hauteurs du sol sous l'emprise tournée."""
        c, s = math.cos(a), math.sin(a)
        return [float(col.sol(x + u * c + v * s, z - u * s + v * c))
                for u in (-demi_l, 0, demi_l) for v in (-demi_p, 0, demi_p)]

    def batir(modele_, x, z, vise, demi=(5.2, 5.0), autour=()):
        """Bâtiment dont la façade regarde le point `vise` ; `autour` : objets en repère du modèle
        (x à droite… vu de derrière, y devant), avec leur lacet relatif."""
        a = math.atan2(x - vise[0], z - vise[1])
        for q, dx, dy, la, d in ((modele_, 0, 0, 0, demi), *((*o, (1.2, 0.5)) for o in autour)):
            c, s = math.cos(a), math.sin(a)
            px, pz = x + dx * c - dy * s, z - dx * s - dy * c
            h = terrain(px, pz, a + math.radians(la), *d)
            if max(h) - min(h) > 0.45:
                print(f"attention : {q} en ({px:.0f}, {pz:.0f}), dénivelé {max(h) - min(h):.2f} m")
            pose(q, px, pz, math.degrees(a) + la, sum(h) / len(h))

    grand = (("abri_bois", -8.6, -1.5, 0), ("fontaine_bois", -3.5, 9.0, 180))
    # En vue du parking.
    batir("chalet_grand", -40, 62, (-5, 10), autour=grand)
    batir("chalet_petit", -14, 76, (0, 10), (3.9, 4.0), (("bucher_pile", -5.6, 0.5, 90), ("tonneau", -4.2, 2.6, 0)))
    batir("chalet_petit", 45, 67, (15, 15), (3.9, 4.0), (("abri_bois", 7.0, -1.0, 0),))
    batir("mazot", -53, 74, (-30, 40), (1.7, 2.2))
    # Hameau du plateau, façades vers la route.
    batir("chalet_grand", -75, -343, (-60, -372), autour=grand)
    batir("chalet_petit", -108, -338, (-105, -384), (3.9, 4.0), (("bucher_pile", -5.6, 0.5, 90),))
    batir("chalet_petit", -152, -416, (-140, -384), (3.9, 4.0), (("abri_bois", 7.0, -1.0, 0),))
    batir("chalet_grand", -58, -412, (-70, -378), autour=grand[1:])
    batir("mazot", -91, -331, (-90, -380), (1.7, 2.2))
    # Vallée est.
    batir("chalet_grand", 250, -58, (225, -98), autour=grand)
    batir("chalet_petit", 240, -205, (283, -204), (3.9, 4.0), (("bucher_pile", -5.6, 0.5, 90),))
    batir("mazot", 234, -50, (225, -98), (1.7, 2.2))

    # Buvette et terrasse, au sud du parking, comptoir vers le nord.
    pose("buvette", 18, 34)
    for x, z in ((18.2, 28.3), (21.6, 28.8)):
        pose("table_haute", x, z)
        for k, a in enumerate((20, 150, 265)):
            t = math.radians(a + 40 * (x > 20))
            pose("tabouret", x + 0.62 * math.sin(t), z + 0.62 * math.cos(t), a + 7 * k)
    for i, (x, z) in enumerate(((25.6, 30.4), (29.6, 30.6), (25.4, 34.6), (29.4, 34.4))):
        pose("table_terrasse", x, z, 3 * (i - 1.5))
        pose("parasol" if i != 3 else "parasol_ferme", x + 1.05, z, 11 * i)
        for dx, dz, la in ((-0.28, 0.72, 0), (0.30, 0.86, 14), (-0.26, -0.74, 180), (0.28, -0.72, 176)):
            if (i, la) != (3, 176):
                pose("chaise_terrasse", x + dx, z + dz, la + 4 * i)
    pose("menu_chevalet", 22.5, 31.4, 18)
    for x, z, la in ((17.3, 36.35, 0), (16.75, 36.33, 8), (17.0, 36.72, -84)):
        pose("caisse_bouteilles", x, z, la)
    pose("tonneau", 14.45, 33.0, 0)
    pose("tonneau", 14.40, 33.8, 40)
    pose("bucher_pile", 14.35, 35.6, 90)
    pose("fontaine_bois", 10.4, 33.6, 0)
    return r


if __name__ == "__main__":
    import json
    fichier = pathlib.Path(__file__).resolve().parents[1] / "poses/chalets.json"
    liste = poses()
    fichier.write_text("[\n" + ",\n".join("  " + json.dumps(p, ensure_ascii=False) for p in liste) + "\n]\n", encoding="utf8")
    print(f"{len(liste)} poses dans {fichier}")
