"""Matières de la forêt et des abords du port : rameaux et roseaux découpés (quatrième carte =
opacité), écorces, galets.

Chaque atlas de rameaux est dessiné : axe, ramilles, aiguilles ou feuilles, un trait à la fois,
puis réduit. Les trous gardent la couleur du feuillage voisin : ni liseré clair au bord, ni
couleur fausse quand le moteur moyenne la carte pour les lointains.

Rangement commun (u vers la droite, v vers le bout du rameau), repris par `vegetation.py` :
- 0 à 0,4 et 0,4 à 0,8 : deux rameaux vus de dessus, inscrits dans un cerf-volant dont la
  largeur vaut 25 % à la base, 100 % à v = 0,4 et 0 au bout (`PROFIL`) ;
- 0,8 à 1 : ramilles pendantes ; v suit la branche, u descend.
"""
import numpy as np
from PIL import Image, ImageDraw

from matieres import bruit, cellules, flou, lisse, matiere, melange

LARGE = 3  # finesse du dessin avant réduction


def profil(v):
    """Demi-largeur du rameau, de 0 à 1, à la hauteur v."""
    return np.where(v < 0.4, 0.25 + 0.75 * v / 0.4, np.maximum(0, (1 - v) / 0.6))


class Dessin:
    """Traits de couleur sur fond transparent, en coordonnées de carreau (0 à 1, v vers le haut)."""

    def __init__(self, n, r):
        self.n, self.g, self.r = n, n * LARGE, r
        self.coul = Image.new("RGB", (self.g, self.g))
        self.alpha = Image.new("L", (self.g, self.g))
        self.haut = Image.new("L", (self.g, self.g))
        self.c, self.a, self.h = (ImageDraw.Draw(i) for i in (self.coul, self.alpha, self.haut))

    def px(self, p):
        return (p[0] * self.g, (1 - p[1]) * self.g)

    def trait(self, p, q, large, coul, haut=0.5):
        """`large` : en part du carreau."""
        pts, w = [self.px(p), self.px(q)], max(1, round(large * self.g))
        self.c.line(pts, fill=tuple(int(255 * min(max(x, 0), 1)) for x in coul), width=w)
        self.a.line(pts, fill=255, width=w)
        self.h.line(pts, fill=int(255 * min(max(haut, 0), 1)), width=w)

    def feuille(self, pts, coul, haut=0.5):
        pts = [self.px(p) for p in pts]
        self.c.polygon(pts, fill=tuple(int(255 * min(max(x, 0), 1)) for x in coul))
        self.a.polygon(pts, fill=255)
        self.h.polygon(pts, fill=int(255 * min(max(haut, 0), 1)))

    def fini(self, rugosite=0.95, relief=0.004, fond=None):
        n, k = self.n, LARGE
        reduit = lambda im: np.asarray(im, float).reshape(n, k, n, k, -1).mean((1, 3)) / 255
        a = reduit(self.alpha)[..., 0]
        c = reduit(self.coul) / np.maximum(a, 1e-3)[..., None]
        h = reduit(self.haut)[..., 0]
        # Trous : couleur des voisins, de plus en plus large.
        plein, pose = c * a[..., None], a.copy()
        for s in (1.5, 4, 12, 60):
            fa = flou(a, s)
            fc = np.dstack([flou(c[..., i] * a, s) for i in range(3)])
            manque = np.clip(1 - pose, 0, 1)
            part = manque * np.clip(fa * 6, 0, 1)
            plein += fc / np.maximum(fa, 1e-4)[..., None] * part[..., None]
            pose += part
        c = np.clip(plein / np.maximum(pose, 1e-3)[..., None], 0, 1)
        # Fond sous le seuil de découpe (0,4) : invisible de près, il empêche les petites images des
        # lointains de passer sous le seuil (arbres qui se vident de loin). Trop haut, il remplit
        # les jours des dessins aérés (feuillus, roseaux) dès 10 m. Sans valeur donnée : la plus
        # petite image, moyenne de tout le carreau, passe juste le seuil.
        if fond is None:
            t = 0.8 * float(np.clip(a * 1.25, 0, 1).mean())
            fond = (0.4 - t) / (1 - t)
        return c, h * relief, rugosite + 0 * a, fond + (1 - fond) * np.clip(a * 1.25, 0, 1)


def _sens(a):
    """Direction à `a` radians de l'axe du rameau (+ = à droite)."""
    return np.array([np.sin(a), np.cos(a)])


def _ramille(d, p, a, long, aig, pas, tons, fin, epais, courbe=0.0, serre=0.8, bois=None):
    """Ramille courbe garnie d'aiguilles. `tons` : (sombre, clair) ; `aig` : longueur d'aiguille ;
    `serre` : angle des aiguilles. Renvoie les points de l'axe."""
    r, n = d.r, max(3, int(long / pas))
    pts = [np.array(p)]
    for i in range(n):
        pts.append(pts[-1] + _sens(a + courbe * i / n) * long / n)
    if bois:
        for i in range(n):
            d.trait(pts[i], pts[i + 1], epais * (1.2 - 0.8 * i / n), bois, 0.35)
    ordre = [(i, c) for i in range(n + 1) for c in (-1, 1)]
    for i, c in ordre:
        t = i / n
        b = a + courbe * t + c * serre * r.uniform(0.75, 1.2) * (1 - 0.45 * t)
        l = aig * r.uniform(0.75, 1.15) * (1 - 0.35 * t)
        k = np.clip(0.25 + 0.65 * t + r.uniform(-0.25, 0.25), 0, 1)
        coul = np.array(tons[0]) * (1 - k) + np.array(tons[1]) * k
        d.trait(pts[i], pts[i] + _sens(b) * l, fin, coul, 0.45 + 0.5 * k)
    return pts


def _conifere(n, r, tons, bois, aig=0.0155, fin=0.0032, nb=15, angle=0.88, trous=0.05, dense=0.9):
    d = Dessin(n, r)
    for x0 in (0.0, 0.4):
        demi = 0.194
        axe = lambda v: np.array([x0 + 0.2 + 0.008 * np.sin(6 * v + x0 * 9) * v, v])
        # Du bas vers le haut : les ramilles du bout passent par-dessus.
        for i in range(nb):
            for c in (-1, 1):
                v = 0.005 + 0.90 * ((i + 0.25 + 0.5 * (c > 0) + r.uniform(-0.2, 0.2)) / nb)
                if v < 0 or r.random() < trous:
                    continue
                a = angle * (1 - 0.45 * v) * r.uniform(0.88, 1.12)
                # Longueur qui touche le bord du cerf-volant.
                long = 0.02
                while long < 0.6:
                    q = v + long * np.cos(a * 0.8)
                    if q > 0.985 or long * np.sin(a * 0.8) > profil(np.array(q)) * demi:
                        break
                    long += 0.004
                long *= r.uniform(0.62, 1.0)
                p = axe(v)
                clair = (tons[0], np.array(tons[1]) * r.uniform(0.82, 1.12))
                sous = _ramille(d, p, c * a, long, aig, 0.0052 / dense, clair, fin, 0.0035, -c * a * 0.35, bois=bois)
                # Ramilles secondaires, surtout vers l'avant.
                m = max(2, int(long / 0.026 * dense))
                for j in range(1, m):
                    t = j / m
                    q = sous[int(t * (len(sous) - 1))]
                    for s in (-1, 1):
                        l = long * (1 - t) ** 0.8 * r.uniform(0.18, 0.40)
                        b = c * a * (1 - 0.35 * t) + s * r.uniform(0.6, 0.85)
                        bout = q + _sens(b) * l
                        if bout[1] < 0.004 or abs(bout[0] - x0 - 0.2) > profil(np.clip(bout[1], 0, 1)) * demi:
                            l *= 0.45
                        _ramille(d, q, b, l, aig * 0.92, 0.0052 / dense, clair, fin, 0.002, bois=bois)
        pts = [axe(v) for v in np.linspace(0, 0.9, 24)]
        for i in range(23):
            d.trait(pts[i], pts[i + 1], 0.011 * (1 - 0.8 * i / 23), np.array(bois) * 0.9, 0.7)
        _ramille(d, axe(0.86), 0, 0.12, aig, 0.004, tons, fin, 0.003, bois=bois)
    # Ramilles pendantes : elles partent du bord gauche (u = 0,8) et descendent vers la droite.
    for i in range(int(58 * dense)):
        v = 0.02 + 0.95 * (i + r.uniform(0, 1)) / (58 * dense)
        l = 0.19 * (1 - 0.72 * v) * r.uniform(0.55, 1.0)
        som = (np.array(tons[0]) * 0.8, np.array(tons[1]) * r.uniform(0.6, 0.85))
        _ramille(d, (0.802, v), np.pi / 2 - r.uniform(-0.15, 0.35), l, aig * 0.9, 0.0052 / dense, som, fin, 0.002, bois=bois)
    return d.fini()


@matiere("rameau_epicea", 1.0, taille=512)
def _rameau_epicea(n, r):
    return _conifere(n, r, ((0.22, 0.30, 0.115), (0.46, 0.56, 0.225)), (0.34, 0.25, 0.15))


@matiere("rameau_meleze", 1.0, taille=512)
def _rameau_meleze(n, r):
    """Mélèze : rosettes tendres et claires, ramilles visibles entre elles."""
    return _conifere(n, r, ((0.42, 0.50, 0.14), (0.72, 0.79, 0.33)), (0.42, 0.32, 0.22), aig=0.015, fin=0.0034,
                     nb=13, angle=1.0, trous=0.10, dense=0.75)


@matiere("rameau_pin", 1.0, taille=512)
def _rameau_pin(n, r):
    """Pin à crochets : longues aiguilles en pinceaux, au bout de rameaux courts et nus."""
    d = Dessin(n, r)
    tons = ((0.25, 0.34, 0.14), (0.54, 0.65, 0.28))
    bois = (0.38, 0.28, 0.21)

    def pinceau(p, a, l, borne=None):
        for k in range(62):
            t = r.uniform(0, 1)
            b = a + r.uniform(-1.15, 1.15) * (1.1 - 0.5 * t)
            q = np.array(p) + _sens(a) * l * 0.75 * t
            k = np.clip(0.2 + 0.7 * t + r.uniform(-0.3, 0.3), 0, 1)
            c = np.array(tons[0]) * (1 - k) + np.array(tons[1]) * k
            d.trait(q, q + _sens(b) * l * r.uniform(0.55, 0.85), 0.0036, c, 0.4 + 0.5 * k)

    for x0 in (0.0, 0.4):
        for i in range(13):
            for c in (-1, 1):
                v = 0.05 + 0.80 * (i + 0.5 * (c > 0) + r.uniform(-0.2, 0.2)) / 13
                a = 0.95 * (1 - 0.4 * v) * r.uniform(0.85, 1.15)
                w = float(profil(np.array(min(v + 0.08, 1)))) * 0.194
                p = np.array([x0 + 0.2, max(v, 0.01)])
                for t in (0.40, 0.95):
                    q = p + _sens(c * a) * max(w * t - 0.03, 0.01) / np.sin(a)
                    if t > 0.9:
                        d.trait(p, q, 0.006, bois, 0.4)
                    pinceau(q, c * a * 0.7, 0.062 * (1 - 0.35 * v))
        d.trait((x0 + 0.2, 0), (x0 + 0.2, 0.88), 0.011, bois, 0.6)
        for v in (0.72, 0.80, 0.88):
            pinceau((x0 + 0.2, v), 0, 0.062)
    for i in range(34):
        v = 0.03 + 0.93 * (i + r.uniform(0, 1)) / 34
        pinceau((0.805 + r.uniform(0, 0.09) * (1 - 0.6 * v), v), np.pi / 2 + r.uniform(-0.5, 0.5), 0.05)
    return d.fini()


def _feuillu(n, r, tons, bois, forme, nb=400):
    """Rameaux d'un feuillu : même cadre, garni de feuilles posées par `forme(d, point, angle, ton)`."""
    d = Dessin(n, r)
    ton = lambda t: np.array(tons[0]) * (1 - t) + np.array(tons[1]) * t
    for x0 in (0.0, 0.4):
        c0 = x0 + 0.2
        for i in range(12):
            for c in (-1, 1):
                v = 0.02 + 0.82 * (i + 0.5 * (c > 0)) / 12
                a = 0.9 * r.uniform(0.8, 1.15)
                w = float(profil(np.array(min(v + 0.1, 1)))) * 0.18 * r.uniform(0.85, 1)
                d.trait((c0, v), np.array((c0, v)) + _sens(c * a) * w / np.sin(a), 0.004, bois, 0.3)
        d.trait((c0, 0), (c0, 0.92), 0.008, bois, 0.4)
        pts = []
        while len(pts) < nb:
            v, x = r.uniform(0.0, 0.97), r.uniform(-1, 1)
            touffe = np.sin(v * 31 + 5 * c0) + np.sin(x * 7 + v * 17 + 9 * c0) + r.normal(0, 0.5)
            if abs(x) < profil(np.array(v)) and touffe > -0.75:       # par touffes, avec des jours
                pts.append((c0 + x * 0.182, v, x))
        for k, (u, v, x) in enumerate(sorted(pts, key=lambda p: r.random())):
            t = k / len(pts)       # les dernières posées sont dessus : plus claires
            forme(d, np.array((u, v)), x * 1.1 + r.uniform(-0.9, 0.9), ton(np.clip(0.15 + 0.7 * t + r.uniform(-0.15, 0.2), 0, 1)))
    for k in range(int(nb * 0.6)):
        v = r.uniform(0.01, 0.97)
        u = 0.81 + r.uniform(0, 1) ** 1.3 * 0.165 * (1 - 0.55 * v)
        forme(d, np.array((u, v)), np.pi / 2 + r.uniform(-0.7, 0.7), ton(r.uniform(0, 0.6)))
    return d.fini(rugosite=0.9, relief=0.006, fond=0.12)


@matiere("rameau_bouleau", 1.0, taille=512)
def _rameau_bouleau(n, r):
    def feuille(d, p, a, c):
        l = r.uniform(0.026, 0.038)
        s, t = _sens(a), _sens(a + np.pi / 2)
        d.feuille([p, p + s * l * 0.35 + t * l * 0.38, p + s * l, p + s * l * 0.35 - t * l * 0.38], c, r.uniform(0.4, 0.9))
        d.trait(p, p + s * l * 0.9, 0.0014, c * 1.2, 0.5)
    return _feuillu(n, r, ((0.31, 0.42, 0.10), (0.63, 0.73, 0.24)), (0.34, 0.27, 0.21), feuille, 330)


@matiere("rameau_sorbier", 1.0, taille=512)
def _rameau_sorbier(n, r):
    """Sorbier : feuilles composées et quelques grappes orangées."""
    def feuille(d, p, a, c):
        if r.random() < 0.035:
            for _ in range(16):
                q = p + r.normal(0, 0.010, 2)
                d.feuille([q + 0.0052 * _sens(k * 1.0472) for k in range(6)], np.array((0.80, 0.27, 0.07)) * r.uniform(0.7, 1.15), 0.9)
            return
        s, l = _sens(a), r.uniform(0.045, 0.062)
        for k in range(6):
            q = p + s * l * k / 5
            for e in (-1, 1):
                b, m = a + e * 1.05, 0.021 * (1 - 0.06 * k)
                f, g = _sens(b), _sens(b + np.pi / 2)
                d.feuille([q, q + f * m * 0.5 + g * m * 0.24, q + f * m, q + f * m * 0.5 - g * m * 0.24], c * r.uniform(0.88, 1.12), 0.4 + 0.08 * k)
    return _feuillu(n, r, ((0.27, 0.38, 0.12), (0.52, 0.64, 0.22)), (0.34, 0.30, 0.26), feuille, 170)


@matiere("ecorce_bouleau", 1.0, taille=256)
def _ecorce_bouleau(n, r):
    """Écorce blanche à lenticelles couchées, crevasses noires ; v = hauteur du tronc."""
    grain, large = bruit(n, r, 8, None, 0.4), bruit(n, r, 1, 6, 1.0)
    trait = bruit(n, r, 6, 70, 0.35, (0.35, 3.0))
    crev = bruit(n, r, 2, 16, 0.8)
    c = melange((0.80, 0.77, 0.71), (0.62, 0.56, 0.49), 0.6 * large + 0.35 * grain)
    noir = np.maximum(lisse(0.66, 0.74, trait) * 0.8, lisse(0.70, 0.78, crev))
    c = melange(c, (0.13, 0.115, 0.105), noir)
    return c, 0.004 - noir * 0.004 + grain * 0.0008, 0.75 + 0.15 * noir


@matiere("ecorce_foret", 1.0, taille=256)
def _ecorce_foret(n, r):
    """Écorce d'épicéa ou de pin : écailles grises soulevées sur fond brun roux, un peu de lichen."""
    d, i = cellules(n, r, 330)
    y, x = np.mgrid[0:n, 0:n]
    # Écailles deux fois plus hautes que larges : le pavage est relu étiré.
    yy, xx = (y + (bruit(n, r, 3, 20) * n * 0.05).astype(int)) % n, (2 * x) % n
    d, i = d[yy, xx], i[yy, xx]
    bord = lisse(0.03, 0.40, d[..., 1] - d[..., 0])
    fin, large = bruit(n, r, 20, None, 0.4), bruit(n, r, 1, 7, 1.0)
    c = melange((0.22, 0.155, 0.115), melange((0.44, 0.365, 0.30), (0.56, 0.50, 0.435), r.random(330)[i]), bord * (0.65 + 0.5 * (fin - 0.3)))
    c = melange(c, (0.47, 0.50, 0.40), 0.55 * lisse(0.62, 0.80, 0.6 * large + 0.4 * fin))
    return c, bord * 0.014 + fin * 0.004, 0.92 + 0 * bord


# --- Abords du port ---
@matiere("galets", 2.0, taille=512)
def _galets(n, r):
    """Galets de 4 à 20 cm sur du sable ; l'opacité est par galet : au bord d'une plage, le sable
    s'efface d'abord et les galets restent, entiers."""
    sable = bruit(n, r, 30, None, 0.2)
    c, h = melange((0.42, 0.38, 0.31), (0.60, 0.55, 0.46), sable), sable * 0.002
    opac = 0.50 + 0.12 * bruit(n, r, 4, 60, 0.6)
    for nombre, part, haut in ((900, 0.8, 0.012), (260, 0.7, 0.024), (90, 0.45, 0.040)):
        d, i = cellules(n, r, nombre)
        q = lisse(0.0, 0.55, (d[..., 1] - d[..., 0]) - 0.10 - 0.25 * r.random(nombre)[i])
        ici = lisse(0.02, 0.2, q) * (r.random(nombre) < part)[i]
        t, s = r.random(nombre)[i], r.random(nombre)[i]
        p = melange((0.30, 0.31, 0.32), (0.70, 0.68, 0.63), t)
        p = melange(p, np.array([0.60, 0.46, 0.35]) * (0.7 + 0.5 * t)[..., None], (s > 0.80) * 0.7)
        p = p * (0.55 + 0.45 * q)[..., None] * (0.88 + 0.24 * bruit(n, r, 25, None, 0.4))[..., None]
        c, h = melange(c, p, ici), h * (1 - ici) + ici * (0.003 + haut * np.sqrt(q))
        opac = np.where(ici > 0.4, 0.62 + 0.38 * r.random(nombre)[i], opac)
    return c, h, 0.85 - 0.12 * h / h.max(), np.clip(opac, 0.45, 1)


@matiere("roseaux", 1.0, taille=512)
def _roseaux(n, r):
    """Roseaux vus de côté, u = largeur, v = hauteur : tiges fines, feuilles en lame, plumets."""
    d = Dessin(n, r)
    for k in range(24):
        t = k / 23                                   # du fond (sombre) au devant
        x, penche = 0.10 + 0.80 * ((k * 0.618) % 1) + r.normal(0, 0.02), r.normal(0, 0.07)
        h = (0.95 - 0.9 * abs(x - 0.5) ** 1.5) * r.uniform(0.62, 1.0)
        if r.random() < 0.8:
            vert = np.array(melange((0.36, 0.46, 0.17), (0.60, 0.68, 0.30), t * r.uniform(0.6, 1.1)))
        else:
            vert = np.array((0.74, 0.66, 0.42)) * r.uniform(0.8, 1.1)
        axe = lambda v: np.array((np.clip(x + penche * (v / h) ** 2, 0.03, 0.97), v))
        q = [axe(h * i / 8) for i in range(9)]
        for i in range(8):
            d.trait(q[i], q[i + 1], 0.0062 * (1 - 0.05 * i), vert * (0.72 + 0.035 * i), 0.4 + 0.3 * t)
        for _ in range(r.integers(3, 6)):            # feuilles
            v0, sens = r.uniform(0.08, 0.80) * h, r.choice((-1, 1))
            long, a = r.uniform(0.15, 0.27), r.uniform(0.18, 0.5)
            p = axe(v0)
            for i in range(7):
                s = p + long / 7 * np.array((sens * np.sin(a), np.cos(a)))
                s[0], s[1] = np.clip(s[0], 0.012, 0.988), min(max(s[1], 0.01), 0.99)
                d.trait(p, s, 0.0120 * (1 - i / 7) ** 0.7 + 0.002, vert * (0.82 + 0.05 * i), 0.5 + 0.3 * t)
                p, a = s, a + 0.2
        if r.random() < 0.4 and h > 0.62:            # plumet
            b = axe(h)
            for _ in range(26):
                v = r.uniform(0, 0.10)
                p = b + np.array((r.normal(0, 0.003) + 0.10 * penche, v - 0.05))
                s = p + np.array((r.normal(0.008, 0.008), r.uniform(0.006, 0.024)))
                d.trait(np.minimum(p, 0.99), np.minimum(s, 0.99), 0.0035, np.array((0.62, 0.50, 0.38)) * r.uniform(0.75, 1.25), 0.8)
    return d.fini(rugosite=0.95, relief=0.003, fond=0.12)
