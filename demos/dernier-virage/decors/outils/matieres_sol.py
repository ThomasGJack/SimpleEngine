"""Matières du sol naturel : prairie rase, terre piétinée, gravier de bord, flore découpée.

Les trois sols se superposent. Terre et gravier portent une opacité « par grain » de 0,5 à 1 : avec
une découpe à 0,5, l'alpha des sommets règle la part couverte, et la couche finit en mottes ou en
cailloux isolés au lieu d'un dégradé. Pour couvrir la part `c`, donner l'alpha `1 / (2 - c)`.
"""
import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import distance_transform_edt

from matieres import bruit, cellules, flou, lisse, matiere, melange


def _rang(x):
    """Valeurs étalées régulièrement de 0,5 à 1 : la part gardée suit alors l'alpha demandé."""
    ordre = np.argsort(x, axis=None)
    r = np.empty(x.size)
    r[ordre] = np.linspace(0, 1, x.size)
    return 0.5 + 0.5 * r.reshape(x.shape)


@matiere("sol_prairie", 3.0, taille=1024)
def _sol_prairie(n, r):
    """Herbe rase vue de dessus : brins couchés de 3 à 9 cm, brins secs, trèfle, terre au fond."""
    g = 2 * n
    large = bruit(n, r, 2, 14, 1.0)
    fond = melange((0.27, 0.25, 0.14), (0.36, 0.36, 0.20), bruit(n, r, 10, None, 0.5))
    im = Image.fromarray(np.uint8(fond * 255)).resize((g, g))
    ht = Image.new("L", (g, g), 0)
    d, dh = ImageDraw.Draw(im), ImageDraw.Draw(ht)
    total, m = 52000, g / 3.0
    p = r.random((total, 2)) * g
    # Les brins d'une même touffe penchent ensemble.
    champ = np.kron(r.random((32, 32)), np.ones((g // 32, g // 32))) * 6.28
    for k in range(total):
        x, y = p[k]
        t = k / total                                  # les derniers sont au-dessus
        a = champ[int(y) % g, int(x) % g] + r.normal(0, 0.8)
        lg = r.uniform(0.025, 0.075) * m
        dens = large[int(y / 2) % n, int(x / 2) % n]
        if r.random() > 0.35 + dens:
            continue
        u = r.random()
        if u < 0.09:
            c = np.array([0.62, 0.57, 0.36])           # brin sec
        elif u < 0.16:
            c = np.array([0.50, 0.56, 0.28])
        else:
            c = np.array([0.31, 0.44, 0.18]) * r.uniform(0.75, 1.22) + r.uniform(0, 0.05, 3)
        c = c * (0.52 + 0.58 * t)
        q = [(x, y), (x + np.cos(a) * lg * 0.55, y + np.sin(a) * lg * 0.55),
             (x + np.cos(a + 0.35) * lg, y + np.sin(a + 0.35) * lg)]
        e = r.choice([2, 3, 3, 4])
        coul, haut = tuple(int(v) for v in np.clip(c * 255, 0, 255)), int(60 + 190 * t)
        for dx in ((0, g) if x < 160 else (0, -g) if x > g - 160 else (0,)):
            for dy in ((0, g) if y < 160 else (0, -g) if y > g - 160 else (0,)):
                z = [(a_ + dx, b_ + dy) for a_, b_ in q]
                d.line(z, fill=coul, width=e, joint="curve")
                dh.line(z, fill=haut, width=e)
    for _ in range(420):                               # feuilles de trèfle, par plaques
        x, y = r.random(2) * g
        if large[int(y / 2) % n, int(x / 2) % n] < 0.52:
            continue
        v, a0 = r.uniform(0.8, 1.15), r.random() * 6.28
        for f in range(3):
            a = a0 + f * 2.094
            cx, cy, ra = x + np.cos(a) * 6, y + np.sin(a) * 6, 5.5
            d.ellipse((cx - ra, cy - ra, cx + ra, cy + ra), fill=tuple(int(q * v) for q in (74, 118, 56)))
            dh.ellipse((cx - ra, cy - ra, cx + ra, cy + ra), fill=235)
    c = np.asarray(im.resize((n, n), Image.LANCZOS)) / 255.0
    h = np.asarray(ht.resize((n, n), Image.LANCZOS)) / 255.0
    creux = np.clip((flou(h, 6) - h) * 1.2, 0, 0.45)
    return c * (1 - creux)[..., None], h * 0.010 + large * 0.006, 0.90 + 0.08 * (1 - h)


def _cailloux(n, r, nombre, rayon, metres):
    """Cailloux polygonaux posés en désordre : (hauteur 0 à 1, numéro, masque)."""
    d, i = cellules(n, r, nombre)
    taille = 0.45 + 0.55 * r.random(nombre) ** 1.6
    bord = (d[..., 1] - d[..., 0]) / 2
    creux = lisse(0.0, rayon, bord - 0.5 * (1 - taille[i]) * 0.45)
    return creux, i, creux > 0.02


@matiere("sol_terre", 3.0, taille=1024)
def _sol_terre(n, r):
    """Terre tassée de sentier : mottes, petits cailloux affleurants, brindilles et paille."""
    a, b, f = bruit(n, r, 1, 14, 1.1), bruit(n, r, 8, 90, 0.8), bruit(n, r, 60, None, 0.2)
    c = melange((0.36, 0.285, 0.20), (0.56, 0.47, 0.35), np.clip(0.55 * a + 0.35 * b + 0.25 * f - 0.05, 0, 1))
    h = a * 0.010 + b * 0.008 + f * 0.0015
    q, i, m = _cailloux(n, r, 5200, 0.28, 3.0)
    garde = (r.random(5200) < 0.20)[i] & m
    ton = r.random(5200)[i]
    pierre = melange((0.44, 0.41, 0.36), (0.68, 0.65, 0.59), ton) * (0.72 + 0.28 * q)[..., None]
    k = garde * lisse(0.05, 0.3, q)
    c = melange(c, pierre, k)
    h = h + k * q * 0.010
    im = Image.new("L", (n, n), 0)
    d = ImageDraw.Draw(im)
    for _ in range(420):
        x, y, t = r.random() * n, r.random() * n, r.random() * 6.28
        lg = r.uniform(6, 22)
        d.line((x, y, x + np.cos(t) * lg, y + np.sin(t) * lg), fill=int(r.uniform(90, 220)), width=1)
    paille = np.asarray(im) / 255.0
    c = melange(c, (0.62, 0.54, 0.37), paille * 0.8)
    # Les bords partent par mottes : gros bruit, grain fin et cailloux qui restent les derniers.
    return c, h, 0.95 - 0.06 * k, _rang(0.9 * bruit(n, r, 5, 60, 0.7) + 0.35 * f + 0.55 * k)


@matiere("sol_gravier", 2.0, taille=1024)
def _sol_gravier(n, r):
    """Gravier concassé de 1 à 5 cm sur du sable ; l'opacité est par caillou."""
    sable = bruit(n, r, 40, None, 0.2)
    c = melange((0.36, 0.33, 0.28), (0.52, 0.48, 0.42), sable)
    h, opac = sable * 0.002, 0.42 * _rang(bruit(n, r, 6, 90, 0.6)) / 1.0
    opac = 0.5 + (opac - 0.21) * 0.6                   # le sable part avant les cailloux
    for nombre, part, haut in ((9000, 0.75, 0.007), (2600, 0.62, 0.013), (700, 0.34, 0.022)):
        q, i, m = _cailloux(n, r, nombre, 0.34, 2.0)
        ici = ((r.random(nombre) < part)[i] & m) * lisse(0.0, 0.16, q)
        t, s = r.random(nombre)[i], r.random(nombre)[i]
        p = melange((0.38, 0.365, 0.34), (0.61, 0.59, 0.55), t)
        p = melange(p, np.array([0.60, 0.49, 0.38]) * (0.7 + 0.5 * t)[..., None], (s > 0.82) * 0.7)
        p *= (0.62 + 0.38 * q)[..., None] * (0.9 + 0.2 * bruit(n, r, 30, None, 0.3))[..., None]
        c, h = melange(c, p, ici), h * (1 - ici) + ici * (0.003 + haut * q ** 0.7)
        rang = 0.58 + 0.42 * r.random(nombre)[i]
        opac = np.where(ici > 0.4, rang, opac)
    return c, h, 0.93 - 0.06 * h / h.max(), np.clip(opac, 0.5, 1)


# --- Flore : planche de 4 x 4 vignettes, chacune une petite touffe vue de côté ---
VIGNETTES = ("touffe", "touffe_large", "gazon", "seche", "epis", "trefle", "chardon", "achillee",
             "marguerite", "pissenlit", "gentiane", "campanule", "silene", "arnica", "plantain", "bugle")


class _Vignette:
    def __init__(self, r, cote, grand=4):
        self.r, self.n, self.g = r, cote, grand
        self.im = Image.new("RGBA", (cote * grand, cote * grand), (0, 0, 0, 0))
        self.d = ImageDraw.Draw(self.im)

    def pt(self, x, y):
        """x de -1 à 1, y de 0 (sol) à 1."""
        t = self.n * self.g
        return (t * (0.5 + 0.49 * x), t * (1 - 0.985 * y))

    def lame(self, x, penche, h, larg, bas, haut, courbe=1.8):
        """Brin courbé en pointe, clair au bout."""
        k = 9
        q = [(x + penche * (i / k) ** courbe, h * np.sin(min(1.0, i / k) * 1.35) / np.sin(1.35)) for i in range(k + 1)]
        for i in range(k):
            l0, l1 = larg * (1 - (i / k) ** 2.2), larg * (1 - ((i + 1) / k) ** 2.2)
            c = np.array(bas) * (1 - i / (k - 1)) + np.array(haut) * i / (k - 1)
            (x0, y0), (x1, y1) = q[i], q[i + 1]
            self.d.polygon([self.pt(x0 - l0, y0), self.pt(x0 + l0, y0), self.pt(x1 + l1, y1), self.pt(x1 - l1, y1)], fill=_c(c))
        return q[-1]

    def disque(self, x, y, rx, ry, c):
        self.d.ellipse((*self.pt(x - rx, y + ry), *self.pt(x + rx, y - ry)), fill=_c(c))

    def petale(self, x, y, a, lg, larg, c):
        u, v = np.array([np.cos(a), np.sin(a)]), np.array([-np.sin(a), np.cos(a)])
        p = np.array([x, y])
        self.d.polygon([self.pt(*q) for q in (p, p + u * lg * 0.55 + v * larg, p + u * lg * 0.95 + v * larg * 0.55,
                                              p + u * lg * 0.95 - v * larg * 0.55, p + u * lg * 0.55 - v * larg)], fill=_c(c))

    def herbe(self, nb, haut, larg=0.022, ecart=0.55, vert=(0.30, 0.42, 0.17), clair=(0.50, 0.60, 0.28)):
        for _ in range(nb):
            x, t = self.r.normal(0, ecart * 0.45), self.r.uniform(0.75, 1.15)
            x = np.clip(x, -0.6, 0.6)
            v = np.array(vert) * t
            self.lame(x, np.clip(self.r.normal(x * 0.5, 0.22), -0.85 - x, 0.85 - x), haut * self.r.uniform(0.45, 1.0), larg * self.r.uniform(0.7, 1.3),
                      v * 0.55, np.array(clair) * t)

    def fin(self):
        a = np.asarray(self.im.resize((self.n, self.n), Image.LANCZOS)).astype(float) / 255
        a[:2], a[:, :2], a[:, -2:] = 0, 0, 0
        return a


def _c(c):
    return (*(int(v) for v in np.clip(np.asarray(c) * 255, 0, 255)), 255)


def _tiges(v, nb, h0, h1, ecart=0.6, c=(0.32, 0.42, 0.20)):
    """Tiges fines ; renvoie leurs bouts, du plus loin au plus près."""
    b = []
    for i in range(nb):
        x = (i + 0.5) / nb * 2 * ecart - ecart + v.r.uniform(-0.08, 0.08)
        b.append(v.lame(x * 0.6, x * 0.5 + v.r.uniform(-0.1, 0.1), v.r.uniform(h0, h1), 0.012, np.array(c) * 0.7, c, 1.3))
    v.r.shuffle(b)
    return b


def _dessine(nom, r, cote):
    v = _Vignette(r, cote)
    if nom == "touffe":
        v.herbe(46, 0.95)
    elif nom == "touffe_large":
        v.herbe(60, 0.80, 0.026, 0.8, (0.27, 0.40, 0.16), (0.44, 0.57, 0.25))
    elif nom == "gazon":
        v.herbe(85, 0.55, 0.018, 1.0, (0.31, 0.44, 0.18), (0.48, 0.59, 0.27))
    elif nom == "seche":
        v.herbe(34, 0.80, 0.018, 0.7, (0.50, 0.46, 0.26), (0.72, 0.65, 0.42))
        v.herbe(16, 0.60, 0.022, 0.6)
    elif nom == "epis":
        v.herbe(26, 0.55, 0.018, 0.6, (0.34, 0.42, 0.19), (0.55, 0.58, 0.32))
        for x, y in _tiges(v, 11, 0.62, 0.90, 0.75, (0.60, 0.56, 0.34)):
            for k in range(9):
                t = k / 8
                v.petale(x + 0.02 * t, y - 0.06 + 0.13 * t, 1.57 + (0.5 if k % 2 else -0.5), 0.055, 0.010, np.array([0.68, 0.58, 0.38]) * r.uniform(0.8, 1.15))
    elif nom in ("trefle", "silene"):
        if nom == "trefle":
            for _ in range(60):
                x, y = r.uniform(-0.8, 0.8), r.uniform(0.05, 0.42)
                v.lame(x * 0.8, x * 0.2, y, 0.008, (0.2, 0.28, 0.12), (0.3, 0.4, 0.18))
                c = np.array([0.27, 0.42, 0.20]) * r.uniform(0.7, 1.25)
                for a in (0.3, 1.57, 2.84):
                    v.petale(x, y, a, 0.085, 0.035, c)
        else:
            v.herbe(30, 0.45, 0.024, 0.8, (0.28, 0.38, 0.18), (0.40, 0.50, 0.25))
        for x, y in _tiges(v, 9, 0.40, 0.75, 0.75):
            c = np.array([0.80, 0.50, 0.62]) if nom == "trefle" else np.array([0.84, 0.38, 0.58])
            c = c * r.uniform(0.85, 1.1)
            if nom == "trefle":
                for k in range(16):
                    v.petale(x, y, r.uniform(-0.3, 3.4), 0.060, 0.012, c * r.uniform(0.75, 1.2))
            else:
                for a in np.arange(5) * 1.257 + r.random():
                    v.petale(x, y, a, 0.062, 0.022, c * r.uniform(0.9, 1.1))
                v.disque(x, y, 0.014, 0.014, (0.92, 0.82, 0.85))
    elif nom == "chardon":
        for s in np.linspace(-1, 1, 11):
            for k in range(11):
                t = k / 10
                px, py = s * 0.62 * t, 0.06 + 0.26 * np.sin(t * 2.6)
                v.petale(px, py, 0.9 + r.uniform(-0.4, 0.4), 0.15 * (1.15 - t), 0.026, np.array([0.33, 0.42, 0.28]) * r.uniform(0.8, 1.2))
                v.petale(px, py, 2.3 + r.uniform(-0.4, 0.4), 0.15 * (1.15 - t), 0.026, np.array([0.28, 0.37, 0.24]) * r.uniform(0.8, 1.2))
        for x, y in _tiges(v, 5, 0.60, 0.86, 0.6, (0.38, 0.45, 0.30)):
            for k in range(1, 5):
                v.petale(x * k / 5, y * k / 5, 0.5 if k % 2 else 2.6, 0.17, 0.022, (0.34, 0.43, 0.29))
            for a in np.linspace(0.55, 2.59, 17):
                v.petale(x, y, a, 0.105 * r.uniform(0.8, 1.15), 0.005, np.array([0.58, 0.33, 0.55]) * r.uniform(0.75, 1.2))
            v.disque(x, y - 0.018, 0.040, 0.050, (0.30, 0.36, 0.23))
            for a in np.linspace(2.9, 6.5, 9):
                v.petale(x, y - 0.018, a, 0.062, 0.006, (0.36, 0.43, 0.29))
    elif nom == "achillee":
        v.herbe(34, 0.42, 0.014, 0.8, (0.28, 0.38, 0.20), (0.42, 0.50, 0.28))
        for x, y in _tiges(v, 6, 0.55, 0.88, 0.7, (0.38, 0.44, 0.27)):
            for k in range(34):
                a, d = r.uniform(-1, 1), r.uniform(0, 1)
                v.disque(x + a * 0.115, y + 0.02 * d + 0.022 * (1 - a * a), 0.016, 0.012, np.array([0.90, 0.89, 0.82]) * r.uniform(0.78, 1.05))
    elif nom in ("marguerite", "arnica"):
        blanc = nom == "marguerite"
        v.herbe(34, 0.48, 0.018, 0.8)
        for x, y in _tiges(v, 7, 0.50, 0.88, 0.75):
            plat = r.uniform(0.45, 0.95)
            for a in np.arange(15) * 0.419 + r.random():
                px, py = np.cos(a), np.sin(a) * plat
                lg, dv = 0.088, np.array([-np.sin(a), np.cos(a) * plat]) * 0.014
                c = np.array([0.93, 0.93, 0.90] if blanc else [0.95, 0.66, 0.10]) * r.uniform(0.86, 1.05)
                v.d.polygon([v.pt(x, y), v.pt(x + px * lg + dv[0], y + py * lg + dv[1]), v.pt(x + px * lg - dv[0], y + py * lg - dv[1])], fill=_c(c))
            v.disque(x, y, 0.030, 0.030 * plat, (0.90, 0.68, 0.12) if blanc else (0.72, 0.42, 0.07))
    elif nom == "pissenlit":
        for _ in range(26):
            x = r.normal(0, 0.2)
            v.lame(x, r.uniform(-0.6, 0.6), r.uniform(0.12, 0.36), 0.040, (0.20, 0.31, 0.12), np.array([0.36, 0.50, 0.20]) * r.uniform(0.8, 1.2), 1.3)
        for k, (x, y) in enumerate(_tiges(v, 7, 0.38, 0.80, 0.7, (0.50, 0.50, 0.30))):
            if k < 5:
                for j in range(34):
                    v.petale(x, y, r.uniform(-0.25, 3.4), r.uniform(0.05, 0.085), 0.009, np.array([0.96, 0.78, 0.10]) * r.uniform(0.82, 1.05))
            else:
                v.disque(x, y + 0.02, 0.078, 0.078, (0.74, 0.74, 0.70))
                for a in r.uniform(0, 6.28, 50):
                    v.petale(x, y + 0.02, a, r.uniform(0.05, 0.088), 0.006, np.array([0.9, 0.9, 0.86]) * r.uniform(0.8, 1.05))
                v.disque(x, y + 0.02, 0.015, 0.015, (0.45, 0.40, 0.28))
    elif nom == "gentiane":
        v.herbe(40, 0.34, 0.034, 0.75, (0.22, 0.36, 0.15), (0.36, 0.50, 0.22))
        for x, y in _tiges(v, 8, 0.28, 0.55, 0.75):
            c = np.array([0.13, 0.20, 0.66]) * r.uniform(0.85, 1.2)
            v.d.polygon([v.pt(x - 0.018, y - 0.13), v.pt(x + 0.018, y - 0.13), v.pt(x + 0.055, y + 0.02), v.pt(x - 0.055, y + 0.02)], fill=_c(c * 0.8))
            for a in np.linspace(0.1, 3.04, 5):
                v.petale(x, y, a, 0.095, 0.030, c * r.uniform(0.95, 1.25))
            v.disque(x, y + 0.012, 0.022, 0.012, (0.09, 0.12, 0.42))
    elif nom == "campanule":
        v.herbe(28, 0.42, 0.016, 0.7)
        for x, y in _tiges(v, 6, 0.60, 0.92, 0.7):
            for k in range(4):
                t = 1 - 0.13 * k
                a, b = x * t + (0.06 if k % 2 else -0.06), y * t - 0.03
                c = np.array([0.48, 0.42, 0.80]) * r.uniform(0.8, 1.15)
                v.d.polygon([v.pt(a - 0.016, b + 0.04), v.pt(a + 0.016, b + 0.04), v.pt(a + 0.040, b - 0.035), v.pt(a + 0.020, b - 0.020),
                             v.pt(a, b - 0.038), v.pt(a - 0.020, b - 0.020), v.pt(a - 0.040, b - 0.035)], fill=_c(c))
    elif nom == "plantain":
        for _ in range(30):
            x = r.normal(0, 0.18)
            v.lame(x, r.uniform(-0.7, 0.7), r.uniform(0.12, 0.42), 0.055, (0.20, 0.30, 0.13), np.array([0.36, 0.48, 0.22]) * r.uniform(0.8, 1.2), 1.2)
        for x, y in _tiges(v, 6, 0.45, 0.8, 0.6, (0.45, 0.46, 0.28)):
            v.disque(x, y, 0.018, 0.06, (0.42, 0.34, 0.22))
    elif nom == "bugle":
        v.herbe(28, 0.35, 0.030, 0.8, (0.22, 0.33, 0.16), (0.36, 0.46, 0.24))
        for x, y in _tiges(v, 8, 0.40, 0.72, 0.75):
            for k in range(7):
                t = k / 6
                for a in (0.2, 2.94):
                    v.petale(x * (0.6 + 0.4 * t), y * (0.55 + 0.45 * t), a, 0.055 * (1.2 - 0.6 * t), 0.018, np.array([0.40, 0.36, 0.74]) * r.uniform(0.75, 1.2))
    return v.fin()


@matiere("sol_flore", 1.0, taille=1024)
def _sol_flore(n, r):
    cote = n // 4
    c = np.zeros((n, n, 4))
    for k, nom in enumerate(VIGNETTES):
        i, j = divmod(k, 4)
        c[i * cote:(i + 1) * cote, j * cote:(j + 1) * cote] = _dessine(nom, r, cote)
    a = c[..., 3]
    # Couleur prolongée dans le vide : pas de liseré sombre quand l'image est réduite.
    _, (iy, ix) = distance_transform_edt(a < 0.6, return_indices=True)
    rvb = c[..., :3][iy, ix]
    # Un peu gonflée : les brins fins survivent à la réduction au loin.
    a = np.clip(np.maximum(a, flou(a, 1.0) * 1.15), 0, 1)
    return rvb, np.zeros((n, n)), np.full((n, n), 0.85), a
