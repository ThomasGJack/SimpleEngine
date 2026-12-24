"""Végétation alpine : arbres en rameaux découpés, buissons, herbes et fleurs.

Arbres : chaque branche est un petit toit (4 à 10 triangles) qui porte un rameau dessiné, à trous
(`outils/matieres_foret.py`). Le contour du toit suit celui du rameau : peu de pixels vides à
dessiner, et la silhouette reste juste quand le moteur remplit les trous dans les lointains.
Les normales des rameaux s'écartent peu de la vraie face : gonflées davantage, elles fuient l'œil et
le moteur y met le reflet rasant du ciel (feuillage givré). Le volume vient des couleurs de sommets.
Le moteur retourne la normale des faces vues de dos : chaque face est donc tournée vers
l'extérieur. Les couleurs de sommets assombrissent le cœur et varient d'une branche à l'autre.

Herbes et fleurs : lames pleines (losanges de 2 triangles), même principe.

Niveaux de détail : le moteur ne retire jamais un sommet de bord ouvert, et ces plantes n'ont que
des bords. D'où les modèles `bouquet_*` (5 arbres légers, tronc enfoncé pour suivre la pente),
posés au-delà des endroits où l'on passe.

Poses : `python decors/modeles/vegetation.py` écrit `poses/vegetation.json`.
"""
import json
import math
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
from commun import *  # noqa: E402,F403

HAUT = Vector((0, 0, 1))


def autour(a, z=0.0):
    return Vector((math.cos(a), math.sin(a), z))


class Lames:
    """Amasse des lames puis en fait un seul maillage à normales choisies."""

    def __init__(self, colonnes, centre=(0, 0, 0), monte=0.45):
        self.colonnes, self.centre, self.monte = colonnes, Vector(centre), monte
        self.som, self.faces, self.uvs, self.nor, self.cou = [], [], [], [], []

    def dehors(self, p):
        """Direction « vers l'extérieur » : loin de l'axe, un peu vers le ciel."""
        d = Vector((p.x - self.centre.x, p.y - self.centre.y, 0))
        d = d.normalized() if d.length > 1e-4 else Vector((0, 0, 0))
        return (d + HAUT * self.monte).normalized()

    def poly(self, pts, faces, uvs, melange=0.35, normale=None, couleurs=None):
        """`melange` : part de la vraie normale de la face dans la normale éclairée."""
        c = sum(pts, Vector()) / len(pts)
        ext = normale or self.dehors(c)
        g = Vector()
        for f in faces:
            g += (pts[f[1]] - pts[f[0]]).cross(pts[f[2]] - pts[f[0]])
        if g.dot(ext) < 0:
            g, faces = -g, [tuple(reversed(f)) for f in faces]
        g = g.normalized() if g.length > 1e-9 else ext
        b = len(self.som)
        self.som += pts
        self.faces += [tuple(b + i for i in f) for f in faces]
        self.uvs += uvs
        self.cou += couleurs or [(1, 1, 1)] * len(pts)
        for p in pts:
            e = normale or self.dehors(p)
            self.nor.append((e * (1 - melange) + g * melange).normalized())

    def lame(self, a, b, cote, col, v=(0.03, 0.97), ventre=0.38, pli=0.0, **k):
        """Losange de `a` à `b`, de demi-largeur `cote` (vecteur), plié de `pli` m vers le bas."""
        c = a.lerp(b, ventre) - HAUT * pli
        u, d = (col + 0.5) / self.colonnes, 0.44 / self.colonnes
        vm = v[0] + (v[1] - v[0]) * ventre
        self.poly([a, c + cote, b, c - cote], [(0, 1, 2), (0, 2, 3)],
                  [(u, v[0]), (u + d, vm), (u, v[1]), (u - d, vm)], **k)

    def dent(self, a, b, pointe, col, v=(0.03, 0.97), **k):
        """Triangle : base `a`-`b` sur la branche, une pointe."""
        u, d = (col + 0.5) / self.colonnes, 0.44 / self.colonnes
        self.poly([a, b, pointe], [(0, 1, 2)], [(u - d, v[0]), (u + d, v[0]), (u, v[1])], **k)

    def ruban(self, pts, cotes, col, v=(0.03, 0.97), **k):
        """Brin courbe : suite de points et de demi-largeurs, fini en pointe."""
        u, d, n = (col + 0.5) / self.colonnes, 0.40 / self.colonnes, len(pts) - 1
        som, uvs, faces = [], [], []
        for i, (p, c) in enumerate(zip(pts[:-1], cotes)):
            som += [p - c, p + c]
            vi = v[0] + (v[1] - v[0]) * i / n
            uvs += [(u - d, vi), (u + d, vi)]
            if i:
                j = 2 * i
                faces += [(j - 2, j - 1, j + 1), (j - 2, j + 1, j)]
        som.append(pts[-1])
        uvs.append((u, v[1]))
        faces.append((2 * n - 2, 2 * n - 1, 2 * n))
        self.poly(som, faces, uvs, **k)

    def pose(self, m, mat):
        o = m.maille(self.som, self.faces, mat, uvs=[(u * mat.metres, v * mat.metres) for u, v in self.uvs])
        o.data.shade_smooth()
        o.data.normals_split_custom_set_from_vertices(self.nor)
        o["normales"] = True
        if any(c != (1, 1, 1) for c in self.cou):
            c = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
            o.data.color_attributes.active_color = c
            c.data.foreach_set("color", [min(max(v, 0), 1) for t in self.cou for v in (*t, 1)])
        return o


# --- Rameaux découpés ---
def profil(s):
    """Demi-largeur du rameau dessiné, de 0 à 1 (voir `matieres_foret.py`)."""
    return 0.25 + 0.75 * s / 0.4 if s < 0.4 else (1 - s) / 0.6


class Rameaux(Lames):
    def __init__(self, r, centre=(0, 0, 0), monte=0.45):
        super().__init__(1, centre, monte)
        self.r = r

    def rameau(self, axe, lat, demi, stations=(0, 0.4, 1), chute=0.35, ton=(1, 1, 1), sombre=0.45, melange=0.8):
        """Toit plié le long de `axe(s)`. `lat` : vecteur de côté ; `demi` : demi-largeur (m) ;
        `chute` : pente des deux pans ; `sombre` : lumière restant au pied de la branche."""
        u0 = self.r.choice((0.2, 0.6))
        lum = lambda s, bord=0.0: tuple(t * (sombre + (1 - sombre) * min(1, s ** 0.8 + bord)) for t in ton)
        for c in (-1, 1):
            pts, uvs, cou, faces = [], [], [], []
            for s in stations:
                w = profil(s)
                pts.append(axe(s))
                uvs.append((u0, s))
                cou.append(lum(s))
                if w > 0:
                    pts.append(axe(s) + lat * c * demi * w - HAUT * demi * w * chute)
                    uvs.append((u0 + c * 0.196 * w, s))
                    cou.append(lum(s, 0.25))
            for k in range(len(stations) - 1):
                i = 2 * k
                faces += [(i, i + 1, i + 3), (i, i + 3, i + 2)] if profil(stations[k + 1]) > 0 else [(i, i + 1, i + 2)]
            self.poly(pts, faces, uvs, melange=melange, couleurs=cou)

    def rideau(self, axe, haut, stations=(0.06, 0.5, 0.95), ton=(1, 1, 1), lum=0.6):
        """Ramilles qui pendent sous la branche : c'est l'épaisseur vue de côté et d'en bas."""
        pts, uvs, faces = [], [], []
        for s in stations:
            pts += [axe(s) + HAUT * 0.01, axe(s) - HAUT * haut * (1 - 0.35 * s)]
            uvs += [(0.803, s), (0.99, s)]
        for k in range(len(stations) - 1):
            i = 2 * k
            faces += [(i, i + 1, i + 3), (i, i + 3, i + 2)]
        c = [tuple(t * lum * (0.55 + 0.45 * uvs[i][1]) * (0.8 if i % 2 else 1) for t in ton) for i in range(len(pts))]
        self.poly(pts, faces, uvs, melange=0.8, couleurs=c)

    def kite(self, base, bout, lat, demi, chute, ton, sombre=0.5):
        """Rameau des lointains : deux triangles pliés sur l'axe."""
        u0, m = self.r.choice((0.2, 0.6)), base.lerp(bout, 0.42)
        fonce = tuple(t * sombre for t in ton)
        for c in (-1, 1):
            p = m + lat * c * demi - HAUT * demi * chute
            self.poly([base, p, bout], [(0, 1, 2)], [(u0, 0.0), (u0 + c * 0.19, 0.42), (u0, 1.0)], melange=0.75,
                      couleurs=[fonce, tuple(0.92 * t for t in ton), ton])

    def ton(self, ecart=0.13, chaud=0.10):
        """Nuance d'une branche : clarté et verdeur."""
        l, k = self.r.uniform(1 - ecart, 1), self.r.uniform(-chaud, chaud)
        return (l * min(1, 0.92 + k), l, l * min(1, 0.92 - k))


def libre(o):
    """Petite pièce de même matière que le tronc, mais sans collision (rameau, chicot)."""
    o["traversable"] = True
    return o


# --- Troncs ---
def tronc(m, mat, h, r, cotes=8, penche=0.0, bout=0.012, anneaux=7, fut=1.0):
    """Tronc conique, empattement au pied, légère flexion. Renvoie `axe(z)` et `rayon(z)`."""
    a = m.hasard.uniform(0, TAU)
    ph = m.hasard.uniform(0, TAU)

    def axe(z):
        t = max(z, 0) / h
        return Vector((math.cos(a), math.sin(a), 0)) * penche * (t * t + 0.12 * math.sin(5 * t + ph) * t) + HAUT * z

    def rayon(z):
        t = min(max(z, 0) / h, 1)
        return bout + (r - bout) * (1 - t) ** fut + r * 0.38 * math.exp(-max(z, 0) / (r * 1.3))

    zs = [-0.3, 0.0, r * 0.9, r * 2.6] + [r * 2.6 + (h - r * 2.6) * (k / anneaux) ** 1.15 for k in range(1, anneaux + 1)]
    m.tube([axe(z) for z in zs], [rayon(z) for z in zs], mat, cotes=cotes, bouts=False)
    return axe, rayon


def choc_tronc(m, axe, rayon, hauts):
    """Cylindres empilés, au rayon moyen du tronc : écart de l'ordre du centimètre."""
    for a, b in zip(hauts, hauts[1:]):
        c = axe((a + b) / 2)
        m.choc_cylindre((c.x, c.y, (a + b) / 2), rayon((a + b) / 2) * 0.97, b - a)


# --- Conifères ---
def ecorce_arbre(m, teinte=None, taille=256):
    return m.matiere("ecorce_foret", teinte=teinte, taille=taille)


def feuillage(m, essence, teinte=None, taille=512):
    """Rameaux découpés. Seuil bas : les petites images des lointains gardent leur masse."""
    return m.matiere(f"rameau_{essence}", teinte=teinte, taille=taille, traversable=True, decoupe=0.4)


def conifere(m, h, r_tronc, z0, rayon_max, pas, par_etage, feuilles, bois, forme=0.75, chute=0.5, releve=0.3,
             irregulier=0.18, penche=0.25, large=0.30, rideau=0.17, mortes=0, bute=0.35, un_cote=0.0):
    """`z0` : bas du houppier ; `pas` : écart entre étages en bas (il se resserre vers la cime) ;
    `forme` < 1 : arbre en colonne ; `un_cote` : part des branches perdue du côté de la forêt."""
    r = m.hasard
    axe, rayon = tronc(m, bois, h, r_tronc, penche=penche, anneaux=5)
    f = Rameaux(r)
    faible = r.uniform(0, TAU)
    z, tour = z0, r.uniform(0, TAU)
    while z < h - 0.55:
        t = (z - z0) / (h - z0)
        port = rayon_max * (1 - t) ** forme * min(1, bute + (1 - bute) * 5 * t + (0.4 if z0 < 1 else 0))
        etage = r.uniform(1 - irregulier, 1 + irregulier * 0.6)
        n = max(3, round(par_etage * (1 - 0.35 * t)))
        tour += 2.4
        for k in range(n):
            a = tour + TAU * k / n + r.uniform(-0.3, 0.3)
            l = port * etage * r.uniform(1 - irregulier * 1.4, 1 + irregulier) * (1 - (irregulier * 0.6 + un_cote) * max(0, math.cos(a - faible)))
            l = max(l, 0.28)
            roulis = r.uniform(-0.35, 0.35)
            base = axe(min(z + r.uniform(-0.45, 0.45) * pas * (1 - 0.6 * t), h - 0.3))
            d = autour(a)
            lat = (autour(a + math.pi / 2) + HAUT * roulis).normalized()
            p, q = 0.95 * t ** 1.5 - chute * (1 - t) * r.uniform(0.75, 1.25), releve * (1 - 0.6 * t)

            def branche(s):
                return base + d * (l * s) + HAUT * (l * (p * s + q * s * s))

            ton = f.ton()
            grand = l > 2.3
            f.rameau(branche, lat, l * large * (1.15 if l < 1 else 1) * r.uniform(0.9, 1.15), (0, 0.4, 0.72, 1) if grand else (0, 0.4, 1),
                     chute=0.42 * (1 - 0.5 * t), ton=ton, sombre=0.38 + 0.25 * t)
            if rideau and l > 1.0 and k % 3:
                f.rideau(branche, l * rideau * r.uniform(0.8, 1.3) + 0.08, (0.06, 0.5, 0.95) if grand else (0.06, 0.95), ton=ton)
        z += pas * (1 - 0.60 * t) * r.uniform(0.85, 1.15)
    # Flèche : pousse de l'année, dressée, et ses trois faces.
    bas = axe(h - 0.95)
    for k in range(3):
        cote = autour(k * TAU / 3 + 0.4)
        f.rameau(lambda s: bas + HAUT * (1.2 * s) + cote * 0.02, autour(k * TAU / 3 + 0.4 + math.pi / 2), 0.17, chute=0, sombre=0.8)
    for k in range(mortes):
        zb = r.uniform(1.9, z0 + 0.8)
        a, l = r.uniform(0, TAU), r.uniform(0.5, 1.7)
        b = axe(zb)
        libre(m.tube([b, b + autour(a, -0.12) * l * 0.55, b + autour(a + 0.15, -0.32) * l], [0.022, 0.014, 0.004],
                     bois, cotes=3, bouts=False))
    f.pose(m, feuilles)
    choc_tronc(m, axe, rayon, (0, 0.4, 2.6, 5.2) if h > 10 else (0, 0.3, min(2.2, h * 0.5)))


@modele("epicea_adulte", "Épicéa élancé de 18 m", plein=True)
def epicea_adulte(m):
    conifere(m, 18, 0.21, 1.7, 2.7, 0.60, 7, feuillage(m, "epicea"), ecorce_arbre(m), mortes=5)


@modele("epicea_adulte_2", "Épicéa de 15 m, un peu dégarni", plein=True)
def epicea_adulte_2(m):
    conifere(m, 15, 0.18, 2.3, 2.35, 0.58, 6, feuillage(m, "epicea"), ecorce_arbre(m), mortes=7, irregulier=0.27, penche=0.45, chute=0.6)


@modele("epicea_isole", "Épicéa isolé de 16 m, branches jusqu'au sol", plein=True)
def epicea_isole(m):
    conifere(m, 16, 0.27, 0.45, 3.7, 0.60, 9, feuillage(m, "epicea"), ecorce_arbre(m), forme=0.88, chute=0.42, irregulier=0.13, large=0.29)


@modele("epicea_lisiere", "Épicéa de lisière de 13 m, fourni d'un côté", plein=True)
def epicea_lisiere(m):
    conifere(m, 13, 0.17, 0.5, 2.75, 0.52, 7, feuillage(m, "epicea"), ecorce_arbre(m), forme=0.8, un_cote=0.35, penche=0.3)


@modele("epicea_vieux", "Vieil épicéa de 23 m, dégarni en bas", plein=True)
def epicea_vieux(m):
    conifere(m, 23, 0.31, 6.5, 3.0, 0.66, 7, feuillage(m, "epicea", (0.92, 0.95, 0.95)), ecorce_arbre(m, (0.92, 0.95, 1.0)),
             penche=0.55, irregulier=0.32, forme=0.58, chute=0.72, rideau=0.24, mortes=15)


@modele("epicea_jeune", "Jeune épicéa de 7 m", plein=True)
def epicea_jeune(m):
    conifere(m, 7, 0.095, 0.3, 1.75, 0.40, 7, feuillage(m, "epicea", (1.0, 1.0, 0.92)), ecorce_arbre(m, taille=128), penche=0.1,
             chute=0.28, irregulier=0.14, rideau=0.12, forme=0.9, large=0.33)


@modele("epicea_perche", "Perche d'épicéa de 11 m, étroite", plein=True)
def epicea_perche(m):
    conifere(m, 11, 0.10, 1.0, 1.35, 0.48, 6, feuillage(m, "epicea"), ecorce_arbre(m, taille=128), penche=0.35, irregulier=0.25, forme=0.7, large=0.36)


@modele("pousses", "Trois pousses d'épicéa, de 60 cm à 1,8 m")
def pousses(m):
    r, f = m.hasard, Rameaux(m.hasard)
    bois = ecorce_arbre(m, taille=128)
    for x, y, h in ((0, 0, 1.8), (0.95, 0.35, 1.1), (-0.45, 0.85, 0.6)):
        pied = Vector((x, y, 0))
        f.centre = pied
        libre(m.tube([pied - HAUT * 0.15, pied + HAUT * h * 0.95], [0.012 + 0.012 * h, 0.004], bois, cotes=4, bouts=False))
        n = max(9, round(17 * h))
        for k in range(n):
            t = (k + 0.3) / n
            a, l = 2.4 * k + r.uniform(-0.3, 0.3), h * 0.44 * (1 - t) ** 0.85 * r.uniform(0.8, 1.15) + 0.07
            b, d = pied + HAUT * h * (0.06 + 0.86 * t), autour(a)
            f.rameau(lambda s: b + d * l * s + HAUT * l * ((0.9 * t - 0.12) * s + 0.2 * s * s), autour(a + math.pi / 2), l * 0.36, ton=f.ton(), sombre=0.55)
        f.rameau(lambda s: pied + HAUT * h * (0.86 + 0.2 * s), autour(1.0), 0.05 * h, chute=0, sombre=0.9)
    f.pose(m, feuillage(m, "epicea", (1.0, 1.0, 0.86), 256))


@modele("meleze", "Mélèze de 16 m, clair et aéré", plein=True)
def meleze(m):
    conifere(m, 16, 0.20, 2.4, 2.9, 0.62, 6, feuillage(m, "meleze"), ecorce_arbre(m, (1.0, 0.86, 0.78)), penche=0.5, irregulier=0.28,
             forme=0.72, chute=0.22, releve=0.22, rideau=0.12, large=0.27, mortes=7)


@modele("meleze_jeune", "Jeune mélèze de 8 m", plein=True)
def meleze_jeune(m):
    conifere(m, 8, 0.10, 0.9, 1.8, 0.46, 6, feuillage(m, "meleze"), ecorce_arbre(m, (1.0, 0.86, 0.78), 128), penche=0.3, irregulier=0.24,
             forme=0.8, chute=0.12, releve=0.2, rideau=0.10, large=0.31)


# --- Arbres à charpente : pins et feuillus ---
def charpente(m, axe, rayon, bois, feuilles, membres, bouquet, centre, large=0.30, chute=0.35, monte=0.7, droit=0.5, pend=0.0):
    """`membres` : (hauteur, azimut, longueur, montée). `bouquet` : (nombre, longueur) des rameaux
    au bout de chaque membre et le long de lui. `droit` : part de montée des rameaux ;
    `pend` : fléchissement des rameaux vers le sol."""
    r, f = m.hasard, Rameaux(m.hasard, centre, monte)
    nb, lr = bouquet
    c0 = Vector(centre)
    for z, a, l, montee in membres:
        b, r0 = axe(z), rayon(z) * 0.5
        c = b + autour(a, montee * 0.7) * l * 0.5
        e = c + autour(a + r.uniform(-0.4, 0.4), montee * 1.2) * l * 0.5
        libre(m.tube([b, c, e], [r0, r0 * 0.6, 0.008], bois, cotes=4, bouts=False))
        for k in range(nb):
            s = 0.35 + 0.65 * (k + 0.8) / nb
            p = b.lerp(c, s * 2) if s < 0.5 else c.lerp(e, s * 2 - 1)
            ar = a + (k % 2 * 2 - 1) * r.uniform(0.3, 1.5) * (1.3 - 0.8 * s) if k < nb - 1 else a + r.uniform(-0.3, 0.3)
            d, lg, v = autour(ar), lr * r.uniform(0.75, 1.2), droit * r.uniform(0.5, 1.4)
            prof = min(1, (p - c0).length / 2.4)
            cote = (autour(ar + math.pi / 2) + HAUT * r.uniform(-0.7, 0.7)).normalized()
            f.rameau(lambda q: p + d * lg * q + HAUT * lg * (v * q - pend * q * q), cote, lg * large * r.uniform(0.9, 1.2),
                     chute=chute, ton=f.ton(0.2), sombre=0.45 + 0.2 * prof)
            if k % 2:
                f.rideau(lambda q: p + d * lg * q + HAUT * lg * (v * q - pend * q * q), lg * 0.3, (0.05, 0.95), ton=f.ton(0.2), lum=0.7)
    f.pose(m, feuilles)
    return f


@modele("pin_crochets", "Pin à crochets tordu de 7 m", plein=True)
def pin_crochets(m):
    r, bois = m.hasard, ecorce_arbre(m, (0.92, 0.90, 0.92))
    axe, rayon = tronc(m, bois, 6.6, 0.19, penche=1.5, fut=0.85, anneaux=6)
    membres = [(1.5 + 4.9 * (k / 14) ** 0.9, k * 2.4 + r.uniform(-0.4, 0.4), (2.3 - 1.45 * k / 14) * r.uniform(0.7, 1.15), 0.1 + 0.75 * k / 14) for k in range(15)]
    charpente(m, axe, rayon, bois, feuillage(m, "pin"), membres, (8, 0.85), axe(3.6), large=0.40, droit=0.75, chute=0.15)
    choc_tronc(m, axe, rayon, [0.3 * k for k in range(9)])


@modele("pin_drapeau", "Pin à crochets de crête, couché par le vent, 4,5 m", plein=True)
def pin_drapeau(m):
    r, bois = m.hasard, ecorce_arbre(m, (0.95, 0.92, 0.92))
    axe, rayon = tronc(m, bois, 4.3, 0.17, penche=1.9, fut=0.85, anneaux=6)
    v = axe(4.3)
    sens = math.atan2(v.y, v.x)
    membres = [(0.9 + 3.3 * (k / 11) ** 0.9, sens + r.uniform(-1.1, 1.1), (1.9 - 1.0 * k / 11) * r.uniform(0.75, 1.15), 0.05 + 0.4 * k / 11) for k in range(12)]
    charpente(m, axe, rayon, bois, feuillage(m, "pin"), membres, (8, 0.75), axe(2.2), large=0.40, droit=0.6, chute=0.15)
    choc_tronc(m, axe, rayon, [0.2 * k for k in range(9)])


@modele("bouleau", "Bouleau de 11 m, écorce blanche", plein=True)
def bouleau(m):
    r, bois = m.hasard, m.matiere("ecorce_bouleau", taille=256)
    axe, rayon = tronc(m, bois, 10.4, 0.125, penche=0.7, fut=0.9, anneaux=6)
    membres = [(2.6 + 7.5 * (k / 24) ** 0.95, k * 2.4 + r.uniform(-0.4, 0.4), (2.3 - 1.55 * (k / 24) ** 1.4) * r.uniform(0.75, 1.1) * min(1, 0.65 + k / 12),
                0.75 + 0.5 * k / 24) for k in range(25)]
    charpente(m, axe, rayon, bois, feuillage(m, "bouleau"), membres, (8, 1.05), axe(6.2), large=0.36, droit=0.35, pend=0.65)
    choc_tronc(m, axe, rayon, (0, 0.25, 1.6, 3.0))


@modele("sorbier", "Sorbier des oiseleurs de 7 m, grappes orangées", plein=True)
def sorbier(m):
    r, bois = m.hasard, m.matiere("beton", teinte=(0.42, 0.37, 0.32), taille=128)
    axe, rayon = tronc(m, bois, 6.4, 0.11, penche=0.4, fut=0.9, anneaux=5)
    membres = [(1.7 + 4.5 * (k / 15) ** 0.9, k * 2.4 + r.uniform(-0.3, 0.3), (2.0 - 1.2 * k / 15) * r.uniform(0.8, 1.1) * min(1, 0.7 + k / 10), 0.6 + 0.5 * k / 15) for k in range(16)]
    charpente(m, axe, rayon, bois, feuillage(m, "sorbier"), membres, (8, 1.0), axe(4.0), large=0.40, droit=0.45, pend=0.35)
    choc_tronc(m, axe, rayon, (0, 0.25, 1.6, 3.0))


# --- Lointains : bouquets de cinq arbres ---
def bouquet(m, essence, arbres, teinte=None, finesse=1.0):
    """`arbres` : (x, y, hauteur, rayon). Troncs enfoncés de 2,5 m : le bouquet se pose sur une pente.
    `finesse` < 1 : branches moins nombreuses et plus larges, pour l'autre bout de la vallée."""
    r, f = m.hasard, Rameaux(m.hasard)
    bois = ecorce_arbre(m, taille=128)
    for x, y, h, ray in arbres:
        pied = Vector((x, y, 0))
        f.centre = pied
        clair = r.uniform(0.78, 1.0)
        m.tube([pied - HAUT * 2.5, pied + HAUT * h * 0.8], [0.012 * h, 0.004 * h], bois, cotes=3, bouts=False)
        etages = round(h * 1.25 * finesse)
        for k in range(etages):
            t = (k / etages) ** 0.9
            z, n = h * (0.07 + 0.90 * t), max(3, round((6 - 2.6 * t) * finesse ** 0.5))
            for j in range(n):
                a = 2.4 * k + TAU * j / n + r.uniform(-0.3, 0.3)
                l = max(ray * (1 - t) ** 0.78 * r.uniform(0.8, 1.2) * min(1, 0.7 + 2 * t), 0.55)
                b = pied + HAUT * (z + r.uniform(-0.3, 0.3))
                ton = tuple(v * clair for v in f.ton())
                f.kite(b, b + autour(a) * l + HAUT * l * (0.9 * t ** 1.4 - 0.32 * (1 - t)), autour(a + math.pi / 2), (l * 0.42 + 0.08) / finesse ** 0.6, 0.95, ton)
        for j in range(2):
            f.kite(pied + HAUT * h * 0.92, pied + HAUT * h * 1.03, autour(j * TAU / 4), 0.16, 0, (clair,) * 3, 0.9)
    f.pose(m, feuillage(m, essence, teinte, 256))


@modele("bouquet_epicea_1", "Cinq épicéas des lointains")
def bouquet_epicea_1(m):
    bouquet(m, "epicea", ((0, 0, 19, 2.6), (3.6, 1.4, 15, 2.3), (-2.6, 3.0, 17, 2.4), (-2.9, -2.6, 13, 2.2), (1.9, -3.5, 16, 2.4)))


@modele("bouquet_epicea_2", "Cinq épicéas des lointains, d'âges mêlés")
def bouquet_epicea_2(m):
    bouquet(m, "epicea", ((0.5, 0.3, 14, 2.4), (-3.9, 0.6, 21, 2.7), (3.0, -3.0, 9, 1.8), (2.7, 3.4, 17, 2.4), (-1.4, -4.0, 11, 2.0)))


@modele("bouquet_meleze", "Mélèzes et jeunes arbres des lointains")
def bouquet_meleze(m):
    bouquet(m, "meleze", ((0, 0, 16, 2.6), (4.0, 1.0, 12, 2.3), (-2.5, 3.4, 14, 2.4), (-2.0, -3.6, 9, 2.0)))


@modele("bouquet_fond_1", "Cinq épicéas du fond de la vallée")
def bouquet_fond_1(m):
    bouquet(m, "epicea", ((0, 0, 19, 2.8), (3.6, 1.4, 15, 2.5), (-2.6, 3.0, 17, 2.6), (-2.9, -2.6, 13, 2.3), (1.9, -3.5, 16, 2.6)), finesse=0.5)


@modele("bouquet_fond_2", "Cinq arbres du fond de la vallée, d'âges mêlés")
def bouquet_fond_2(m):
    bouquet(m, "epicea", ((0.5, 0.3, 14, 2.5), (-3.9, 0.6, 21, 2.9), (3.0, -3.0, 9, 2.0), (2.7, 3.4, 17, 2.6), (-1.4, -4.0, 11, 2.2)), finesse=0.5)


# --- Bois mort ---
def eclats(m, mat, centre, ray, haut, n=9):
    """Cassure : échardes dressées sur le pourtour d'un tronc rompu."""
    for k in range(n):
        a = TAU * k / n
        p, q = centre + autour(a - 0.42) * ray, centre + autour(a + 0.42) * ray
        g = centre + autour(a) * ray * 0.25
        s = centre + autour(a) * ray * 0.82 + HAUT * haut * m.hasard.uniform(0.35, 1.0)
        libre(m.maille([p, q, g, s], [(0, 1, 3), (1, 2, 3), (2, 0, 3)], mat, lisse=False))


@modele("arbre_mort", "Tronc gris cassé à 7 m, chicots", plein=True)
def arbre_mort(m):
    r = m.hasard
    gris = m.matiere("bois_mort", teinte=(0.72, 0.69, 0.65), taille=256)

    def ray(z):
        return 0.20 - 0.013 * z + 0.10 * math.exp(-max(z, 0) / 0.3)

    zs = (-0.3, 0, 0.2, 0.55, 1.6, 3.0, 4.6, 6.2)
    pts = [Vector((0.03 * math.sin(z), 0.035 * z, z)) for z in zs]
    # Fil du bois vertical : u le long du tronc.
    cotes, rangs = 10, []
    for z, p in zip(zs, pts):
        rangs.append([(p + autour(TAU * k / cotes) * ray(z) * (1 + 0.07 * math.sin(3 * TAU * k / cotes + z * 0.4)),
                       (z, k / cotes * 1.0)) for k in range(cotes + 1)])
    m.nappe(rangs, gris)
    eclats(m, gris, pts[-1] - HAUT * 0.03, ray(6.2) * 1.02, 0.95)
    for k in range(13):
        z = r.uniform(2.0, 6.0)
        a, l = k * 2.4 + r.uniform(-0.3, 0.3), r.choice((0.25, 0.6, 1.1, 1.7))
        b = Vector((0.03 * math.sin(z), 0.035 * z, z))
        libre(m.tube([b, b + autour(a, 0.12) * (0.1 + l * 0.5), b + autour(a + 0.2, r.uniform(-0.3, 0.15)) * (0.12 + l)],
                     [0.045, 0.03, 0.008], gris, cotes=5, bouts=False))
    for a, b in ((0, 0.35), (0.35, 2.2), (2.2, 4.2), (4.2, 6.15)):
        z = (a + b) / 2
        m.choc_cylindre((0.03 * math.sin(z), 0.035 * z, z), ray(z) * 0.96, b - a)


def billot(m, ecorce, coupe, base, axe_u, long, r0, r1, cotes=14, bosses=0.05, pied=0.0):
    """Fût à section irrégulière de `base` le long de `axe_u`, bouts sciés à cernes.
    Renvoie les anneaux de points."""
    u = Vector(axe_u).normalized()
    x = u.cross(HAUT if abs(u.z) < 0.9 else Vector((1, 0, 0))).normalized()
    y = u.cross(x)
    ph = m.hasard.uniform(0, 6)
    ts = (0, 0.12, 0.3, 0.6, 1.0) if pied else (0, 0.25, 0.5, 0.75, 1.0)
    rangs, anneaux = [], []
    for t in ts:
        ray = r0 + (r1 - r0) * t
        ligne = []
        for k in range(cotes + 1):
            a = TAU * k / cotes
            g = 1 + bosses * math.sin(3 * a + ph) + bosses * 0.6 * math.sin(5 * a + 2 * ph)
            g += pied * math.exp(-t * 5) * max(0, math.cos(2.5 * a + ph)) ** 2
            ligne.append((Vector(base) + u * long * t + (x * math.cos(a) + y * math.sin(a)) * ray * g, (a * r0, long * t)))
        rangs.append(ligne)
        anneaux.append([p for p, _ in ligne[:-1]])
    m.nappe(rangs, ecorce)
    for anneau, s in ((anneaux[0], -1), (anneaux[-1], 1)):
        c = sum(anneau, Vector()) / cotes
        ray = max((p - c).length for p in anneau)
        uvs = [(0.3 + (p - c).dot(x) / ray * 0.29, 0.3 + (p - c).dot(y) / ray * 0.29) for p in anneau] + [(0.3, 0.3)]
        m.maille(anneau + [c], [(k, (k + 1) % cotes, cotes)[::s] for k in range(cotes)], coupe, uvs=uvs)
    return anneaux


@modele("souche", "Souche d'épicéa sciée, racines apparentes", plein=True)
def souche(m):
    ecorce, coupe = ecorce_arbre(m), m.matiere("cernes", taille=256)
    an = billot(m, ecorce, coupe, (0, 0, -0.15), (0.03, 0, 1), 0.60, 0.34, 0.27, pied=0.45)
    # Entaille d'abattage : la charnière arrachée dépasse au bord de la coupe.
    haut = sum(an[-1], Vector()) / len(an[-1])
    for k in range(5):
        p = haut + Vector((-0.05 + 0.035 * k, 0.03 + 0.008 * k, -0.01))
        libre(m.cylindre(p + HAUT * 0.03, 0.022, m.hasard.uniform(0.06, 0.12), coupe, 5, haut=0.004))
    for a, b in zip(an[1:], an[2:]):
        m.choc_convexe(a + b)


@modele("tronc_couche", "Épicéa abattu de 5 m, couché", plein=True)
def tronc_couche(m):
    r = m.hasard
    ecorce, coupe = ecorce_arbre(m), m.matiere("cernes", taille=256)
    an = billot(m, ecorce, coupe, (-2.5, 0, 0.225), (1, 0.0, -0.012), 5.0, 0.24, 0.175, bosses=0.035)
    for k in range(9):
        x = -1.6 + 3.9 * k / 8
        a = r.uniform(-0.3, math.pi + 0.3)
        d = Vector((0.35, math.cos(a), math.sin(a))).normalized()
        l = r.uniform(0.06, 0.32)
        libre(m.tube([Vector((x, 0, 0.21)) + d * 0.14, Vector((x, 0, 0.21)) + d * (0.2 + l)], [0.032, 0.02], ecorce, cotes=6))
    for a, b in ((0, 2), (2, 4)):
        m.choc_convexe(an[a] + an[b])


# --- Buissons ---
@modele("buisson_1", "Genévrier rampant, 1,8 m de large")
def buisson_1(m):
    r, f = m.hasard, Rameaux(m.hasard, monte=0.9)
    for k in range(34):
        a, e = k * 2.4, ((k + 0.5) / 34) ** 0.6
        d, l = autour(a), r.uniform(0.55, 0.8)
        b = d * 0.22 * e + HAUT * 0.02
        v = 1.25 * (1 - e) + 0.18
        f.rameau(lambda s: b + d * l * s * (0.35 + 0.75 * e) + HAUT * l * (v * s - 0.25 * s * s), autour(a + math.pi / 2), l * 0.36, ton=f.ton(0.2), sombre=0.4)
    f.pose(m, feuillage(m, "epicea", (0.82, 0.95, 1.0), 256))


@modele("buisson_2", "Rhododendron ferrugineux en fleur, 1,3 m de large")
def buisson_2(m):
    r = m.hasard
    f = Lames(8, monte=1.0)
    for k in range(46):
        a, e = k * 2.4, ((k + 0.5) / 46) ** 0.55
        ray = 0.62 * e * (1 + 0.14 * math.sin(2 * a))
        c = Vector((ray * math.cos(a), ray * math.sin(a), 0.72 * math.sqrt(max(0, 1 - e * e)) * r.uniform(0.85, 1.1) + 0.06))
        dehors = Vector((c.x, c.y, c.z * 0.9 + 0.15)).normalized()
        x = dehors.cross(HAUT + Vector((0.1, 0, 0))).normalized()
        y = dehors.cross(x)
        fleurie = r.random() < 0.42
        if k % 3 == 0:  # tige, du pied au rameau
            f.lame(Vector((c.x * 0.15, c.y * 0.15, -0.05)), c, autour(a + 1.57) * 0.009, 0, v=(0.03, 0.2))
        # Rosette de feuilles au bout du rameau, puis la grappe de fleurs.
        for j in range(8):
            b = TAU * j / 8 + r.uniform(-0.3, 0.3)
            d = (x * math.cos(b) + y * math.sin(b) + dehors * r.uniform(0.1, 0.8)).normalized()
            l = r.uniform(0.13, 0.19)
            p = c - dehors * 0.10 * (j % 3)
            f.lame(p, p + d * l, d.cross(dehors).normalized() * l * 0.23, r.choice((3, 3, 0)), ventre=0.55)
        if fleurie:
            for j in range(7):
                b = TAU * j / 6
                d = dehors if j == 6 else (x * math.cos(b) + y * math.sin(b) + dehors * 0.55).normalized()
                p = c + dehors * 0.035 + d * 0.02
                t = d.cross(HAUT + x * 0.3).normalized()
                f.lame(p, p + d * 0.065, t * 0.030, 7, ventre=0.7)
    f.pose(m, m.matiere("flore", taille=128, traversable=True))


# --- Herbes et fleurs ---
def brin(f, r, pied, a, h, large, courbe, col, n=3):
    d, lat = autour(a), autour(a + math.pi / 2)
    pts = [pied + d * courbe * h * (i / n) ** 2 + HAUT * h * (i / n) * (1 - 0.28 * courbe * i / n) for i in range(n + 1)]
    f.ruban(pts, [lat * large * (1 - 0.6 * i / n) / 2 for i in range(n)], col, normale=(d * 0.45 + HAUT).normalized())


def touffe(m, n, ray, haut, large, seches=0.12, courbe=(0.25, 0.9), seg=3):
    r, f = m.hasard, Lames(8)
    for k in range(n):
        a, e = k * 2.4, ray * math.sqrt((k + 0.5) / n)
        p = Vector((e * math.cos(a), e * math.sin(a), -0.03))
        c = 2 if r.random() < seches else r.choice((0, 0, 1))
        brin(f, r, p, a + r.uniform(-0.8, 0.8), haut * r.uniform(0.6, 1.1), large * r.uniform(0.7, 1.2), r.uniform(*courbe), c, seg)
    return f


@modele("herbe_haute_1", "Touffe d'herbe de 60 cm")
def herbe_haute_1(m):
    touffe(m, 48, 0.20, 0.62, 0.016).pose(m, m.matiere("flore", taille=128, traversable=True))


@modele("herbe_haute_2", "Touffe d'herbe montée en épis, à demi sèche")
def herbe_haute_2(m):
    r = m.hasard
    f = touffe(m, 32, 0.24, 0.46, 0.017, seches=0.3)
    for k in range(9):
        a = k * 2.4
        p = Vector((0.13 * math.cos(a), 0.13 * math.sin(a), 0))
        h, q = r.uniform(0.55, 0.75), autour(a) * r.uniform(0.08, 0.2)
        s = p + q + HAUT * h
        f.lame(p, s, autour(a + 1.57) * 0.004, 2, ventre=0.2)
        for j in range(3):
            f.lame(s - HAUT * 0.05, s + HAUT * 0.11 + q * 0.3, autour(a + j * TAU / 6) * 0.011, 2, v=(0.5, 0.97))
    f.pose(m, m.matiere("flore", taille=128, traversable=True))


@modele("herbe_bord", "Bande d'herbe de 3 m pour le bord de route")
def herbe_bord(m):
    r, f = m.hasard, Lames(8)
    for k in range(145):
        # Des paquets tous les 20 cm environ plutôt qu'un semis régulier.
        p = Vector((r.gauss(-1.4 + 0.2 * (k % 15), 0.07), r.gauss(0.05 * math.sin(k % 15 * 1.9), 0.09), -0.04))
        a, col = r.uniform(0, TAU), 2 if r.random() < 0.16 else r.choice((0, 1, 1))
        if k < 50:
            brin(f, r, p, a, r.uniform(0.24, 0.46), r.uniform(0.022, 0.034), r.uniform(0.4, 1.0), col, 2)
        else:
            h, w = r.uniform(0.12, 0.26), autour(a + 1.57) * r.uniform(0.010, 0.016)
            f.dent(p - w, p + w, p + HAUT * h + autour(a) * h * r.uniform(0.2, 0.8), col, normale=HAUT)
    f.pose(m, m.matiere("flore", taille=128, traversable=True))


@modele("fougere", "Fougère mâle, 80 cm")
def fougere(m):
    r, f = m.hasard, Lames(8, monte=1.2)
    for k in range(7):
        a = TAU * k / 7 + r.uniform(-0.25, 0.25)
        l, c = r.uniform(0.75, 0.95), r.uniform(0.85, 1.1)
        d, lat = autour(a), autour(a + math.pi / 2)

        def axe(s):
            return d * l * (0.16 * s + 0.60 * c * s * s) + HAUT * l * (1.55 * s - 0.98 * c * s * s)

        f.ruban([axe(0), axe(0.45), axe(1)], [lat * 0.007, lat * 0.005], 1)
        for j in range(12):
            s = 0.15 + 0.80 * j / 11
            lp = l * 0.30 * math.sin(math.pi * min(1, 0.22 + s * 0.78)) ** 0.8 + 0.02
            av = (axe(min(s + 0.05, 1)) - axe(s - 0.05)).normalized()
            for cote in (-1, 1):
                p = axe(s)
                q = p + lat * cote * lp + av * lp * 0.35 - HAUT * lp * 0.18
                w = av * l * 0.043
                u = (3 if j % 2 else 1, 0.42)
                uc = (u[0] + 0.5) / 8
                f.poly([p - w, p + w, q], [(0, 1, 2)], [(uc - 0.05, 0.1), (uc + 0.05, 0.1), (uc, 0.95)])
    f.pose(m, m.matiere("flore", taille=128, traversable=True))


@modele("fleurs_1", "Gentianes acaules, coussin bleu de 40 cm")
def fleurs_1(m):
    r, f = m.hasard, Lames(8)
    for k in range(11):
        a, e = k * 2.4, 0.19 * math.sqrt((k + 0.4) / 11)
        p = Vector((e * math.cos(a), e * math.sin(a), 0))
        for j in range(3):
            b = a + j * TAU / 3
            f.lame(p - HAUT * 0.01, p + autour(b, 0.35) * 0.065, autour(b + 1.57) * 0.012, 3, normale=HAUT)
        # Corolle : trompette à cinq lobes ouverts.
        g = (HAUT + autour(a) * r.uniform(0.1, 0.4)).normalized()
        x = g.cross(Vector((0.3, 1, 0))).normalized()
        y = g.cross(x)
        bas, col = p + g * 0.015, p + g * r.uniform(0.055, 0.075)
        for j in range(5):
            u, v = TAU * j / 5, TAU * (j + 1) / 5
            A, B = (col + (x * math.cos(t) + y * math.sin(t)) * 0.017 for t in (u, v))
            t = (u + v) / 2
            L = col + (x * math.cos(t) + y * math.sin(t)) * 0.036 + g * 0.012
            f.poly([bas, A, B, L], [(0, 1, 2), (1, 3, 2)], [(6.5 / 8, 0.1), (6.2 / 8, 0.6), (6.8 / 8, 0.6), (6.5 / 8, 0.95)], normale=(g + HAUT * 0.3).normalized())
    f.pose(m, m.matiere("flore", taille=128, traversable=True))


@modele("fleurs_2", "Marguerites, touffe de 35 cm")
def fleurs_2(m):
    r, f = m.hasard, Lames(8)
    for k in range(7):
        a, e = k * 2.4, 0.17 * math.sqrt((k + 0.4) / 7)
        p = Vector((e * math.cos(a), e * math.sin(a), 0))
        h = r.uniform(0.22, 0.36)
        s = p + autour(a) * 0.05 + HAUT * h
        for j in range(2):
            f.lame(p, s, autour(a + j * 1.57) * 0.0035, 1, ventre=0.5)
        g = (HAUT + autour(r.uniform(0, TAU)) * r.uniform(0.15, 0.6)).normalized()
        x = g.cross(Vector((0.3, 1, 0))).normalized()
        y = g.cross(x)
        for j in range(9):
            t = TAU * j / 9
            d, w = x * math.cos(t) + y * math.sin(t), (y * math.cos(t) - x * math.sin(t)) * 0.0088
            f.lame(s + d * 0.006, s + d * 0.034 - g * 0.003, w, 4, ventre=0.65, normale=g)
        c = [s + g * 0.0035 + (x * math.cos(TAU * j / 5) + y * math.sin(TAU * j / 5)) * 0.0095 for j in range(5)]
        f.poly(c, [(0, 1, 2), (0, 2, 3), (0, 3, 4)], [(5.5 / 8, 0.25)] * 5, normale=g)
    for k in range(18):
        a, e = k * 2.4, 0.18 * math.sqrt((k + 0.5) / 18)
        brin(f, r, Vector((e * math.cos(a), e * math.sin(a), -0.02)), a, r.uniform(0.12, 0.24), 0.012, 0.6, r.choice((0, 1)), 2)
    f.pose(m, m.matiere("flore", taille=128, traversable=True))


# --- Poses sur la carte ---
ZONES = [(130, 50), (230, 50), (330, 50), (-110, 50), (-210, 50), (-310, 50), (60, -170), (-60, -230)]
DEGAGES = [(56, 0), (-58, -5), (18, 34)]


PORT = (-380, 260, 95, 70)      # centre et demi-côtés : la zone du port et ses rives
CARTE = DECORS.parent / "assets/terrains"


class Sol:
    """Hauteur du terrain du jeu, ravin et bassin compris (`col.sol` garde le relevé d'origine)."""

    def __init__(self):
        from PIL import Image
        t = json.loads((CARTE / "col.seterrain").read_text(encoding="utf8"))
        bas, haut = t["height_range"]
        self.h = np.asarray(Image.open(CARTE / t["heights"])).astype(float) / 65535 * (haut - bas) + bas
        self.o, self.pas = t["origin"], t["resolution"]
        self.larg = np.array([self.h.shape[1] - 1, self.h.shape[0] - 1]) * self.pas

    def __call__(self, x, z):
        from scipy.ndimage import map_coordinates
        x, z = np.broadcast_arrays(np.asarray(x, float), np.asarray(z, float))
        c = [(z.ravel() - self.o[1]) / self.pas, (x.ravel() - self.o[0]) / self.pas]
        h = map_coordinates(self.h, c, order=1, mode="nearest").reshape(x.shape)
        return h if h.shape else float(h)

    def pente(self, p, pas=1.0):
        x, z = p[:, 0], p[:, 1]
        return np.degrees(np.arctan(np.hypot(self(x + pas, z) - self(x - pas, z), self(x, z + pas) - self(x, z - pas)) / (2 * pas)))


def poses(graine=7):
    """Forêt par massifs, en repère moteur. Près des endroits où l'on passe : arbres un par un, tronc
    solide, lisière étagée et sous-bois. Au-delà : bouquets de cinq arbres légers sur les flancs
    et au fond. Déterministe pour un terrain et des décors voisins donnés."""
    import col
    from scipy.ndimage import gaussian_filter, map_coordinates
    from scipy.spatial import cKDTree
    g = np.random.default_rng(graine)
    sol = Sol()
    routes = [col.Route(k) for k in range(len(col._t["splines"]))]
    axe, acces = cKDTree(routes[0].xz), cKDTree(np.concatenate([r.xz for r in routes[1:]]))
    chemin = DECORS / "poses/port_route.json"
    port = cKDTree(np.array(json.loads(chemin.read_text(encoding="utf8"))["points"])[:, :2]) if chemin.exists() else None
    (ox, oz), larg, pente = sol.o, sol.larg, sol.pente

    def nuage(taille):
        """Bruit lissé de 0 à 1 (rang), taches de `taille` mètres."""
        b = gaussian_filter(g.standard_normal((256, 256)), taille / (max(larg) / 256), mode="wrap")
        rang = b.ravel().argsort().argsort().reshape(b.shape) / b.size
        return lambda p: map_coordinates(rang, [(p[:, 1] - oz) / larg[1] * 255, (p[:, 0] - ox) / larg[0] * 255], order=1)

    # Emprise des décors des autres familles : pas d'arbre dans une maison ni dans une falaise.
    emprises = []
    for f in sorted((DECORS / "poses").glob("*.json")):
        if f.stem in ("vegetation", "sol", "goudron") or f.stem.endswith("_terrain"):
            continue
        liste = json.loads(f.read_text(encoding="utf8"))
        if isinstance(liste, dict):
            liste = next((v for v in liste.values() if isinstance(v, list)), [])
        for e in liste:
            if not isinstance(e, dict) or "modele" not in e:
                continue
            fiche = FICHES / f"{e['modele']}.json"
            # Route et glissières suivent la courbe : la distance à l'axe suffit, leur boîte est fausse.
            if not fiche.exists() or e["modele"].startswith(("route", "glissiere", "port_route", "port_galets")):
                continue
            d = json.loads(fiche.read_text(encoding="utf8"))
            ech, a = e.get("echelle", 1), math.radians(e.get("lacet", 0))
            if isinstance(ech, (int, float)) and max(d["taille"]) * ech < 120:
                emprises.append((e["position"][0], e["position"][2], a, d["bas"][0] * ech, d["haut"][0] * ech, d["bas"][2] * ech, d["haut"][2] * ech))

    def libre_ici(p, route, marge):
        x, z = p[:, 0], p[:, 1]
        ok = (axe.query(p)[0] > route) & (acces.query(p)[0] > 6.5)
        for cx, cz in ZONES:
            ok &= np.hypot(x - cx, z - cz) > 48
        ok &= np.hypot(np.maximum(np.abs(x) - 30, 0), z) > 72 if marge > 1 else ~((np.abs(x) < 50) & (np.abs(z) < 34))
        ok &= ~((np.abs(x) < 240) & (z > 160) & (z < 240))
        ok &= ~((np.abs(x - PORT[0]) < PORT[2]) & (np.abs(z - PORT[1]) < PORT[3]))
        if port is not None:
            ok &= port.query(p)[0] > (8.5 if marge > 1 else 5.0)
        # Aérodrome : aire des avions, piste prolongée de 200 m, places d'hélicoptère.
        ok &= ~((np.abs(x) < 145) & (z > 100) & (z < 245)) & ~((np.abs(x) < 410) & (np.abs(z - 200) < 26))
        for cx, cz in ((70, 248), (150, 310), (-60, 295), (-190, 260)):
            ok &= np.hypot(x - cx, z - cz) > 32
        for cx, cz in DEGAGES:
            ok &= np.hypot(x - cx, z - cz) > 15
        for ex, ez, a, x0, x1, z0, z1 in emprises:
            # Repère du décor : inverse de la rotation autour de Y.
            u = (x - ex) * math.cos(a) - (z - ez) * math.sin(a)
            w = (x - ex) * math.sin(a) + (z - ez) * math.cos(a)
            ok &= ~((u > x0 - marge) & (u < x1 + marge) & (w > z0 - marge) & (w < z1 + marge))
        return ok

    def seme(p, note, nombre, ecart):
        """Prend les meilleurs points en gardant `ecart` mètres entre eux."""
        pris, cases = [], {}
        for i in np.argsort(-note):
            if len(pris) >= nombre or note[i] <= 0:
                break
            c = tuple((p[i] // ecart).astype(int))
            if all(np.hypot(*(p[i] - p[j])) >= ecart for a in (-1, 0, 1) for b in (-1, 0, 1) for j in cases.get((c[0] + a, c[1] + b), ())):
                cases.setdefault(c, []).append(i)
                pris.append(i)
        return p[pris], note[pris]

    sortie, compte = [], {}

    def pose(modele, x, z, enfoui, lacet=None, ech=(0.85, 1.2), teinte=0.0):
        compte[modele] = compte.get(modele, 0) + 1
        sortie.append({"nom": f"vegetation/{modele}_{compte[modele]}", "modele": modele,
                       "position": [round(float(x), 2), round(sol(x, z) - enfoui, 3), round(float(z), 2)],
                       "lacet": round(float(g.uniform(0, 360) if lacet is None else lacet), 1), "echelle": round(float(g.uniform(*ech)), 3)})
        if teinte:      # `Model3d.tint` : clarté, puis du vert-bleu au vert-jaune
            c, k = 1 - teinte * g.random(), g.uniform(-0.6, 0.6) * teinte
            sortie[-1]["teinte"] = [round(float(c * v), 3) for v in (min(1, 0.95 + k), 1, min(1, 0.95 - k))]

    massif, detail, essence = nuage(38), nuage(12), nuage(70)
    p = np.array([ox, oz]) + 12 + g.random((220000, 2)) * (larg - 24)
    p = p[libre_ici(p, 9.6, 2.2)]
    haut, pt = sol(p[:, 0], p[:, 1]), pente(p)
    p, haut, pt = (v[(pt < 45) & (haut > -3) & (haut < 118)] for v in (p, haut, pt))
    d_route = axe.query(p)[0]
    # Le long de la route, vue dégagée sur 24 m, sauf sur les talus.
    ok = (d_route > 24) | (pt > 12)
    p, haut, pt, d_route = p[ok], haut[ok], pt[ok], d_route[ok]
    d_parc = np.hypot(np.maximum(np.abs(p[:, 0]) - 30, 0), p[:, 1]) - 45
    d_zone = np.min([np.hypot(p[:, 0] - x, p[:, 1] - z) for x, z in ZONES], axis=0) - 30
    d_piste = np.hypot(np.maximum(np.abs(p[:, 0]) - 240, 0), np.maximum(np.abs(p[:, 1] - 200) - 40, 0)) + 20
    d = np.min([d_route, d_parc, d_zone, d_piste], axis=0)
    if port is not None:
        d = np.minimum(d, port.query(p)[0] + 8)
        d = np.minimum(d, np.hypot(np.maximum(np.abs(p[:, 0] - PORT[0]) - 85, 0), np.maximum(np.abs(p[:, 1] - PORT[1]) - 60, 0)) + 8)
    # Couvert : cœur des massifs près de 1, lisière vers 0. Les flancs en ont plus que le plat,
    # les alpages d'altitude de moins en moins.
    plat = np.clip((14 - pt) / 14, 0, 1)
    alpage = np.clip((haut - 62) / 55, 0, 1)
    couvert = 0.82 * massif(p) + 0.18 * detail(p) - 0.44 - 0.10 * plat + 0.14 * np.clip((d - 40) / 60, 0, 1) - 0.62 * alpage

    # Arbres proches, un par un.
    pres = d < 58
    # Massifs resserrés : moins de surface, mais des arbres qui se touchent.
    note = couvert[pres] - 0.09 + 0.05 * g.standard_normal(pres.sum())
    arbres, _ = seme(p[pres], np.where(note > 0, 0.3 + 0.7 * g.random(len(note)) + 1.2 * np.minimum(note, 0.1), 0), 760, 2.9)
    i = cKDTree(p).query(arbres)[1]
    for (x, z), c, e, y, pe in zip(arbres, couvert[i], essence(arbres), haut[i], pt[i]):
        t = g.random()
        if y > 58 or pe > 34 and t < 0.5:            # crêtes et éboulis : pins à crochets
            m = "pin_drapeau" if t < 0.22 else "pin_crochets" if t < 0.72 else "epicea_jeune" if t < 0.9 else "arbre_mort"
        elif c < 0.15:                               # lisière étagée
            m = ("pousses" if t < 0.24 else "epicea_jeune" if t < 0.48 else "epicea_lisiere" if t < 0.66 else
                 ("bouleau" if e < 0.6 else "meleze_jeune") if t < 0.84 else "sorbier" if t < 0.94 else "epicea_isole")
        elif e > 0.74:                               # mélézin
            m = "meleze" if t < 0.6 else "meleze_jeune" if t < 0.78 else "epicea_adulte_2" if t < 0.92 else "bouleau"
        else:                                        # cœur du massif
            m = ("epicea_adulte" if t < 0.28 else "epicea_adulte_2" if t < 0.58 else "epicea_perche" if t < 0.80 else
                 "epicea_vieux" if t < 0.89 else "epicea_jeune" if t < 0.96 else "arbre_mort")
        pose(m, x, z, 0.12, ech=(0.82, 1.18), teinte=0.0 if m == "arbre_mort" else 0.22)

    # Quelques isolés, loin des massifs.
    note = np.where(pres & (couvert < -0.12) & (d > 26) & (pt < 25), g.random(len(p)), 0)
    for x, z in seme(p, note, 16, 45)[0]:
        t = g.random()
        pose("epicea_isole" if t < 0.6 else "bouleau" if t < 0.75 else "pin_crochets", x, z, 0.12, ech=(0.9, 1.15), teinte=0.18)

    # Flancs et lointains : seulement ce qu'on aperçoit de la route et des zones.
    yeux = [routes[0].xz[k] for k in range(0, len(routes[0].xz), 90)] + [(0, 0), (56, 0), PORT[:2], (-160, 40)] + ZONES + [(x, 200) for x in (-190, 0, 190)]
    loin = d > 62
    f, dl = p[loin], d[loin]
    note = couvert[loin] + 0.06 + 0.05 * g.standard_normal(len(f))
    f, dl = f[note > 0], dl[note > 0]
    vu = np.zeros(len(f), bool)
    cime = sol(f[:, 0], f[:, 1]) + 13
    t = np.linspace(0.02, 0.97, 60)[:, None]
    for e in np.array(yeux, float):
        y0 = sol(e[0], e[1]) + 3
        lx, lz = e[0] + (f[:, 0] - e[0]) * t, e[1] + (f[:, 1] - e[1]) * t
        vu |= (sol(lx, lz) < y0 + (cime - y0) * t).all(0)
    f, dl = f[vu], dl[vu]
    pris, lointain = seme(f, 0.01 + g.random(len(f)), 1450, 7.6)[0], cKDTree(f)
    for (x, z), e in zip(pris, essence(pris)):
        fond = dl[lointain.query([x, z])[1]] > 125
        m = ("bouquet_meleze" if e > 0.76 and g.random() < 0.75 and not fond else
             ("bouquet_fond_" if fond else "bouquet_epicea_") + str(g.integers(1, 3)))
        # Au pied le plus bas du bouquet : aucun arbre ne flotte.
        bas = min(sol(x + a, z + b) for a, b in ((3.5, 0), (-3.5, 0), (0, 3.5), (0, -3.5)))
        pose(m, x, z, 0.1 + max(0, (sol(x, z) - bas) * 0.35), ech=(0.72, 1.12), teinte=0.25)

    # Sous-bois et lisières : buissons, fougères, souches, troncs, à l'abri des arbres.
    abri = cKDTree(arbres)
    q = p[d < 46]
    dq = abri.query(q)[0]
    sous, _ = seme(q, np.where((dq > 1.0) & (dq < 5), g.random(len(q)), 0), 400, 1.8)
    pq = pente(sous)
    for k, (x, z) in enumerate(sous):
        ombre = abri.query([x, z])[0] < 3.2
        t = g.random()
        if pq[k] < 14 and t < 0.10:
            pose("tronc_couche" if t < 0.04 else "souche", x, z, 0.06, ech=(0.9, 1.15))
        elif ombre and t < 0.50:
            pose("fougere", x, z, 0.04)
        elif t < 0.68:
            pose("pousses", x, z, 0.05, ech=(0.6, 1.1), teinte=0.15)
        else:
            pose("buisson_1" if t < 0.86 else "buisson_2", x, z, 0.07)

    # Herbes et fleurs : par plaques le long de la route et autour du parking, 500 au plus.
    plaque, route, touffes = nuage(9), routes[0], []
    s = g.random(9000) * route.longueur
    cote = np.where(g.random(9000) < 0.5, -1, 1)
    e = 5.4 + 3.4 * g.random(9000) ** 1.6
    pts = [route.a(a, b * c) for a, b, c in zip(s, e, cote)]
    h = np.array([[q.centre[0], q.centre[2]] for q in pts])
    ang = np.array([math.degrees(math.atan2(-q.direction[2], q.direction[0])) for q in pts])
    ok = libre_ici(h, 5.3, 0.3) & (pente(h) < 40)
    h, ang = h[ok], ang[ok]
    dh = axe.query(h)[0]
    note = plaque(h) - 0.45 + 0.1 * g.standard_normal(len(h))
    pris, _ = seme(h, note, 390, 1.1)
    arbre_h = cKDTree(h)
    for x, z in pris:
        i = arbre_h.query([x, z])[1]
        t = g.random()
        # Une bande de 3 m ne se pose que là où le sol la suit : la pose n'a pas d'inclinaison.
        u = np.array([math.cos(math.radians(ang[i])), -math.sin(math.radians(ang[i]))]) * 1.4
        if dh[i] < 6.5 and max(abs(sol(x + k * u[0], z + k * u[1]) - sol(x, z)) for k in (-1, 1)) < 0.09:
            pose("herbe_bord", x, z, 0.03, lacet=ang[i], ech=(0.9, 1.1))
        else:
            pose("herbe_haute_1" if t < 0.36 else "herbe_haute_2" if t < 0.68 else "fleurs_2" if t < 0.88 else "fleurs_1", x, z, 0.03)
    # Pourtour du parking : juste derrière le bord de l'enrobé (90 × 60 m).
    b = np.c_[g.uniform(-56, 56, 4000), g.uniform(-40, 40, 4000)]
    b = b[((np.abs(b[:, 0]) > 50.2) | (np.abs(b[:, 1]) > 34.2)) & libre_ici(b, 7, 0.3)]
    for x, z in seme(b, plaque(b) - 0.3, 110, 1.2)[0]:
        t = g.random()
        pose("herbe_haute_1" if t < 0.4 else "herbe_haute_2" if t < 0.75 else "fleurs_2" if t < 0.92 else "fleurs_1", x, z, 0.03)
    return sortie, compte


if __name__ == "__main__":
    liste, compte = poses()
    (DECORS / "poses").mkdir(exist_ok=True)
    (DECORS / "poses/vegetation.json").write_text("[\n" + ",\n".join("  " + json.dumps(e, ensure_ascii=False) for e in liste) + "\n]\n", encoding="utf8")
    print(len(liste), "poses :", compte)
