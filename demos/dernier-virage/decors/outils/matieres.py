"""Matières des décors : cartes répétables calculées (couleur, relief, occlusion/rugosité/métal).

Rien n'est téléchargé : chaque carte sort d'un bruit qui se raccorde sur ses bords, avec une
graine fixe. `cartes(nom, taille)` renvoie trois images uint8 (couleur sRGB, normale OpenGL,
ORM) et la taille réelle du carreau en mètres.
Ajouter une matière : une fonction `f(n, r)` décorée par `@matiere(...)`.
"""

import numpy as np
from scipy.ndimage import gaussian_filter, map_coordinates
from scipy.spatial import cKDTree

MATIERES = {}


def matiere(nom, metres, metal=0.0, taille=512):
    """`metres` : côté du carreau. `metal` : 0 ou 1. `taille` : pixels par défaut."""
    def deco(f):
        MATIERES[nom] = {"f": f, "metres": metres, "metal": metal, "taille": taille}
        return f
    return deco


# --- Bruits répétables, valeurs de 0 à 1 ---
def bruit(n, r, bas=2, haut=None, pente=1.0, etire=(1.0, 1.0)):
    """Bruit spectral : cycles par carreau de `bas` à `haut`, amplitude en 1/f^pente.
    `etire` (u, v) > 1 allonge les taches dans ce sens (fibres du bois, coulures)."""
    haut = haut or n / 3
    fy = np.fft.fftfreq(n, 1 / n)[:, None] * etire[1]
    fx = np.fft.rfftfreq(n, 1 / n)[None, :] * etire[0]
    f = np.hypot(fx, fy)
    gain = np.where((f >= bas) & (f <= haut), 1 / np.maximum(f, 1e-6) ** pente, 0)
    x = np.fft.irfft2(np.fft.rfft2(r.standard_normal((n, n))) * gain, s=(n, n))
    x = (x - x.mean()) / (x.std() + 1e-9)
    return np.clip(0.5 + x / 5, 0, 1)


def cellules(n, r, nombre, voisins=2):
    """Pavage de Voronoï : distances aux germes les plus proches (en cellules) et numéro."""
    germes = r.random((nombre, 2))
    y, x = np.mgrid[0:n, 0:n] / n
    d, i = cKDTree(germes, boxsize=1.0000001).query(np.c_[x.ravel(), y.ravel()], k=voisins)
    d = d.reshape(n, n, voisins) * np.sqrt(nombre)
    return d, i.reshape(n, n, voisins)[..., 0]


def lisse(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def melange(a, b, k):
    k = np.asarray(k)[..., None]
    return np.asarray(a) * (1 - k) + np.asarray(b) * k


def flou(x, s):
    return gaussian_filter(x, s, mode="wrap")


def grille(n):
    """(u, v) de 0 à 1 ; v monte vers le haut de l'image, comme les UV de Blender."""
    v, u = np.mgrid[0:n, 0:n] / n
    return u, 1 - v - 1 / n


# --- Matières. Chaque fonction renvoie couleur sRGB (0-1), hauteur (m), rugosité (0-1). ---
@matiere("enrobe", 4.0, taille=1024)
def _enrobe(n, r):
    """Enrobé de route : granulats de 6 à 10 mm, usure, quelques fissures colmatées."""
    d, i = cellules(n, r, 26000)
    grain = np.clip(1 - d[..., 0] * 1.25, 0, 1)
    teinte = r.random(26000)[i]
    large = bruit(n, r, 1, 8, 1.2)
    c = melange((0.17, 0.17, 0.175), (0.37, 0.36, 0.35), np.clip(grain * (0.35 + 0.75 * teinte), 0, 1))
    c = c * (0.86 + 0.28 * large)[..., None]
    return c, grain * 0.0025 + large * 0.002, 0.82 + 0.12 * teinte - 0.1 * grain * large


@matiere("gravier", 2.0)
def _gravier(n, r):
    d, i = cellules(n, r, 1700)
    bord = lisse(0.02, 0.45, d[..., 1] - d[..., 0])
    t, s = r.random(1700)[i], r.random(1700)[i[::-1]]
    c = melange((0.38, 0.35, 0.31), (0.62, 0.59, 0.54), t) * (0.45 + 0.55 * bord)[..., None]
    c *= (0.9 + 0.2 * bruit(n, r, 8))[..., None]
    return c, bord * (0.012 + 0.012 * s), 0.9 - 0.08 * s


@matiere("beton", 3.0)
def _beton(n, r):
    large, fin = bruit(n, r, 1, 12, 1.1), bruit(n, r, 30, None, 0.3)
    coul = bruit(n, r, 2, 60, 1.0, (4.0, 0.25))
    d, _ = cellules(n, r, 420)
    bulles = lisse(0.16, 0.08, d[..., 0]) * (bruit(n, r, 3, 20) > 0.55)
    c = np.stack([0.60 + 0 * large, 0.585 + 0 * large, 0.555 + 0 * large], -1)
    c *= (0.72 + 0.3 * large + 0.12 * fin + 0.16 * coul - 0.35 * bulles)[..., None]
    return c, large * 0.003 + fin * 0.0006 - bulles * 0.004, 0.86 + 0.1 * large - 0.05 * fin


@matiere("crepi", 2.0)
def _crepi(n, r):
    gros = bruit(n, r, 20, 90, 0.4)
    large = bruit(n, r, 1, 8, 1.2)
    c = np.array([0.86, 0.82, 0.73]) * (0.82 + 0.14 * large + 0.12 * gros)[..., None]
    return c, gros * 0.006, 0.92 + 0 * gros


def _planches(n, r, nb, joint, clair, fonce, usure):
    """Planches dont le fil suit u ; `nb` planches par carreau en v."""
    u, v = grille(n)
    k = np.minimum((v * nb).astype(int), nb - 1)
    dans = v * nb - k
    fil = bruit(n, r, 3, 220, 0.75, (9.0, 1.0))
    fibre = bruit(n, r, 50, None, 0.2, (14.0, 1.0))
    ton, dec = r.random(nb)[k], r.integers(0, n, nb)
    x = (np.arange(n)[None, :] + dec[k]) % n
    y = np.arange(n)[:, None] + 0 * x
    fil, fibre = fil[y, x], fibre[y, x]
    veine = 0.5 + 0.5 * np.sin(fil * 34 + ton * 9)
    c = melange(clair, fonce, np.clip(0.42 * veine + 0.35 * fibre + 0.4 * (ton - 0.35), 0, 1))
    gris = bruit(n, r, 1, 14, 1.0, (3, 1)) * usure
    c = melange(c, np.full(3, 0.5) * (0.75 + 0.5 * fibre)[..., None], np.clip(gris, 0, 1))
    # Bois massif (joint nul) : pas de trait sombre au raccord du carreau.
    creux = lisse(0, joint, np.minimum(dans, 1 - dans)) if joint > 1e-5 else np.ones_like(dans)
    c *= (0.25 + 0.75 * creux)[..., None]
    return c, creux * 0.006 + fibre * 0.0012 + veine * 0.0006, 0.74 + 0.16 * fibre + 0.08 * gris


@matiere("bardage", 1.2)
def _bardage(n, r):
    """Bardage de mélèze : 8 lames de 15 cm, fil le long de u."""
    return _planches(n, r, 8, 0.035, (0.62, 0.40, 0.22), (0.36, 0.20, 0.10), 0.25)


@matiere("bois_sombre", 1.2)
def _bois_sombre(n, r):
    return _planches(n, r, 6, 0.03, (0.34, 0.20, 0.115), (0.17, 0.095, 0.055), 0.12)


@matiere("bois_gris", 1.2)
def _bois_gris(n, r):
    """Bois de montagne grisé par le soleil et la neige."""
    return _planches(n, r, 7, 0.04, (0.56, 0.50, 0.42), (0.33, 0.29, 0.245), 0.7)


@matiere("poutre", 1.0)
def _poutre(n, r):
    """Bois massif sans joint (poteaux, chevrons), fil le long de u."""
    return _planches(n, r, 1, 1e-6, (0.52, 0.34, 0.19), (0.30, 0.175, 0.09), 0.25)


@matiere("ardoise", 1.6)
def _ardoise(n, r):
    """Toit d'ardoises : 8 rangs de 20 cm, pose décalée ; v monte vers le faîte."""
    u, v = grille(n)
    rang = np.minimum((v * 8).astype(int), 7)
    dv = v * 8 - rang
    x = u * 8 + 0.5 * (rang % 2)
    col = x.astype(int) % 8
    du = x - np.floor(x)
    ton = r.random((8, 8))[rang, col]
    fin = bruit(n, r, 12, None, 0.7)
    c = melange((0.20, 0.215, 0.235), (0.40, 0.41, 0.42), np.clip(0.55 * ton + 0.5 * fin, 0, 1))
    c = melange(c, (0.36, 0.38, 0.25), 0.35 * lisse(0.6, 0.75, bruit(n, r, 2, 30, 0.8)))
    bord = np.minimum(lisse(0, 0.03, np.minimum(du, 1 - du)), lisse(0, 0.05, dv))
    c *= (0.35 + 0.65 * bord)[..., None]
    return c, bord * ((1 - dv) * 0.012 + 0.002) + fin * 0.0015 + ton * 0.002, 0.62 + 0.2 * fin


@matiere("tole_ondulee", 1.2, metal=1.0)
def _tole_ondulee(n, r):
    """Tôle ondulée galvanisée : 16 ondes de 7,5 cm, qui montent selon v."""
    u, _ = grille(n)
    onde = 0.5 + 0.5 * np.cos(u * 32 * np.pi)
    large, coul = bruit(n, r, 1, 20), bruit(n, r, 2, 80, 0.9, (0.3, 5.0))
    c = np.array([0.70, 0.71, 0.72]) * (0.72 + 0.2 * large + 0.15 * coul)[..., None]
    return c, onde * 0.018, 0.38 + 0.25 * large + 0.12 * coul


@matiere("galvanise", 1.0, metal=1.0, taille=256)
def _galvanise(n, r):
    """Acier galvanisé des glissières : fleurage à peine visible."""
    d, i = cellules(n, r, 500)
    ton, large = r.random(500)[i], bruit(n, r, 1, 16)
    c = np.array([0.66, 0.67, 0.68]) * (0.78 + 0.1 * ton + 0.2 * large)[..., None]
    return c, large * 0.0004, 0.36 + 0.1 * ton + 0.2 * large


@matiere("rouille", 1.0, taille=256)
def _rouille(n, r):
    a, b = bruit(n, r, 2, 80, 0.8), bruit(n, r, 20, None, 0.4)
    c = melange((0.24, 0.115, 0.06), (0.52, 0.27, 0.125), np.clip(0.7 * a + 0.4 * b, 0, 1))
    return c, a * 0.0015 + b * 0.0008, 0.88 + 0.08 * b


@matiere("acier_peint", 1.0, taille=256)
def _acier_peint(n, r):
    """Peinture blanche satinée, à teinter par `teinte=`."""
    a, b = bruit(n, r, 1, 20), bruit(n, r, 30, None, 0.5)
    c = np.ones(3) * (0.88 + 0.08 * a + 0.05 * b)[..., None]
    return c, b * 0.0002, 0.36 + 0.14 * a


@matiere("plastique", 1.0, taille=128)
def _plastique(n, r):
    a = bruit(n, r, 2, 40)
    return np.ones(3) * (0.9 + 0.08 * a)[..., None], a * 0.0001, 0.45 + 0.15 * a


@matiere("caoutchouc", 1.0, taille=128)
def _caoutchouc(n, r):
    a = bruit(n, r, 4, None, 0.4)
    return np.ones(3) * (0.07 + 0.035 * a)[..., None], a * 0.0005, 0.86 + 0.08 * a


@matiere("moellons", 2.0)
def _moellons(n, r):
    """Mur de pierres hourdées : soubassements, murets, têtes de tunnel."""
    v0, u0 = np.mgrid[0:n, 0:n] / n
    rangs, cols = 9, 6
    g = np.array([[(j + 0.5 * (i % 2) + r.uniform(-0.22, 0.22)) / cols % 1,
                   (i + 0.5 + r.uniform(-0.16, 0.16)) / rangs] for i in range(rangs) for j in range(cols)])
    g[:, 1] %= 1
    # Distances étirées : des pierres plus larges que hautes.
    ech = np.array([1.0, rangs / cols * 1.05])
    pts = np.concatenate([(g + (a, b)) * ech for a in (-1, 0, 1) for b in (-1, 0, 1)])
    d, i = cKDTree(pts).query(np.c_[u0.ravel(), v0.ravel()] * ech, k=2)
    d, i = d.reshape(n, n, 2) * cols, (i[:, 0] % len(g)).reshape(n, n)
    joint = lisse(0.05, 0.17, d[..., 1] - d[..., 0] + 0.09 * (bruit(n, r, 8, 60) - 0.5))
    ton, tac = r.random(len(g))[i], bruit(n, r, 4, None, 0.8)
    pierre = melange((0.40, 0.385, 0.36), (0.64, 0.60, 0.53), np.clip(0.75 * ton + 0.5 * (tac - 0.3), 0, 1))
    c = melange(np.array([0.60, 0.57, 0.51]) * (0.7 + 0.3 * tac)[..., None], pierre, joint)
    return c, joint * (0.022 + 0.012 * ton) + tac * 0.007, 0.9 - 0.06 * tac


def _facettes(n, r, nombre, aplat=1.5):
    """Éclats de roche : chaque germe porte un petit plan incliné, on garde le plus haut.
    `aplat` > 1 couche les éclats selon u, comme les lits de la roche."""
    g, a, p = r.random((nombre, 2)), r.random(nombre), r.normal(0, 0.75, (nombre, 2))
    ech = np.array([1.0, aplat])
    y, x = np.mgrid[0:n, 0:n] / n
    q = np.c_[x.ravel(), y.ravel()]
    d, i = cKDTree(g * ech, boxsize=ech * 1.0000001).query(q * ech, k=14)
    e = ((q[:, None] - g[i] + 0.5) % 1 - 0.5) * ech
    h = (0.7 * a[i] + ((e * p[i]).sum(-1) - 0.75 * d) * np.sqrt(nombre / aplat)).max(1).reshape(n, n)
    return (h - h.min()) / (h.max() - h.min())


def _tordu(x, dx, dy):
    """Déplace les pixels de `dx`, `dy` (en carreaux) : casse les lignes trop droites."""
    n = len(x)
    y0, x0 = np.mgrid[0:n, 0:n].astype(float)
    return map_coordinates(x, [y0 + dy * n, x0 + dx * n], order=1, mode="grid-wrap")


def _calcaire(n, r):
    """Couleur, hauteur (0-1) et rugosité du calcaire gris : éclats, lits discrets, patine, lichens."""
    dx, dy = ((bruit(n, r, 2, 60, 1.6) - 0.5) * 0.10 for _ in range(2))
    lit = _tordu(bruit(n, r, 3, 60, 1.0, (4.0, 1.0)), dx, dy)
    gros, moyen, petit = (_tordu(_facettes(n, r, k), dx * f, dy * f) for k, f in ((70, 0.8), (700, 0.35), (6000, 0.12)))
    grain, large = bruit(n, r, 40, None, 0.5), bruit(n, r, 2, 7, 0.8)
    h = 0.32 * gros + 0.26 * moyen + 0.11 * petit + 0.17 * lit + 0.05 * grain
    k = n / 1024
    creux = np.clip((h - flou(h, 24 * k)) * 7, -1, 1) * 0.45 + np.clip((h - flou(h, 5 * k)) * 14, -1, 1) * 0.55
    # Le dessus des éclats prend un peu de jour : la roche garde du volume sans carte de relief.
    f = flou(h, 1.5 * k)
    jour = np.clip((np.roll(f, -1, 0) - np.roll(f, 1, 0)) * 22 / 1024 * n, -1, 1)
    c = melange((0.47, 0.46, 0.44), (0.60, 0.585, 0.55), np.clip(0.35 * lit + 0.6 * moyen + 0.35 * (bruit(n, r, 3, 200, 1.1) - 0.3), 0, 1))
    c = melange(c, (0.56, 0.50, 0.41), 0.35 * lisse(0.50, 0.85, bruit(n, r, 3, 200, 1.3)))
    c = melange(c, (0.35, 0.35, 0.34), 0.50 * lisse(0.50, 0.85, bruit(n, r, 3, 200, 1.2, (1.0, 1.6))))
    lichen = lisse(0.64, 0.74, bruit(n, r, 12, 300, 1.0)) * lisse(0.45, 0.7, bruit(n, r, 3, 12, 0.6))
    c = melange(c, (0.67, 0.67, 0.61), 0.6 * lichen)
    c = c * (0.98 + 0.34 * creux + 0.16 * jour + 0.08 * (large - 0.5) + 0.16 * (grain - 0.5))[..., None]
    return np.clip(c, 0.05, 0.95), h, 0.86 + 0.1 * grain


@matiere("roche", 4.0, taille=1024)
def _roche(n, r):
    """Calcaire gris de montagne ; lits horizontaux (selon u)."""
    c, h, rug = _calcaire(n, r)
    return c, h * 0.12, rug


@matiere("roche_moussue", 4.0, taille=1024)
def _roche_moussue(n, r):
    """La même roche, couverte de mousse et d'herbe rase : dessus des rochers et des falaises."""
    c, h, rug = _calcaire(n, np.random.default_rng([0, *b"roche"]))
    a, brin = bruit(n, r, 3, None, 1.25), bruit(n, r, 25, None, 0.5)
    k = lisse(0.33, 0.62, a + 0.5 * (h.mean() - h) + 0.12 * (brin - 0.5))
    m = melange((0.155, 0.16, 0.09), (0.36, 0.355, 0.21), np.clip(0.75 * brin + 0.7 * (bruit(n, r, 3, 60, 0.7) - 0.35), 0, 1))
    return melange(c * (1 - 0.25 * lisse(0.3, 0.45, a))[..., None], m, k), h * 0.12 + k * (0.02 + 0.02 * brin), rug + (1 - rug) * k


@matiere("pierraille", 2.0)
def _pierraille(n, r):
    """Éclats de calcaire anguleux des éboulis, de 3 à 15 cm, même teinte que `roche`."""
    c, h, _ = _calcaire(n, np.random.default_rng([0, *b"roche"]))
    haut, coul = np.zeros((n, n)), c * 0.60
    for nombre, pose in ((2600, 1.0), (700, 0.55), (160, 0.35)):  # les gros éclats par-dessus
        d, i = cellules(n, r, nombre)
        bord = d[..., 1] - d[..., 0]
        ici = r.random(nombre)[i] < pose
        pan = _facettes(n, r, nombre * 3, 1.2)
        corps = lisse(0.06, 0.16, bord) * ici
        ton = (0.90 + 0.42 * r.random(nombre)[i] + 0.55 * (pan - 0.5))[..., None]
        ombre = 1 - 0.5 * flou(corps, n / 180 * (900 / nombre) ** 0.5) * (1 - corps)
        coul = melange(coul * ombre[..., None], c * ton * (0.7 + 0.3 * lisse(0.06, 0.35, bord))[..., None], corps)
        haut = np.where(corps > 0, np.maximum(haut, corps * (0.25 + 0.3 * pan) * (1000 / nombre) ** 0.5), haut)
    return np.clip(coul, 0.03, 0.95), haut * 0.03, 0.92 + 0 * h


@matiere("terre", 2.0)
def _terre(n, r):
    a, b = bruit(n, r, 1, 40), bruit(n, r, 20, None, 0.5)
    c = melange((0.22, 0.155, 0.10), (0.42, 0.32, 0.215), np.clip(0.6 * a + 0.5 * b, 0, 1))
    return c, a * 0.012 + b * 0.006, 0.95 + 0 * a


@matiere("ecorce", 1.0)
def _ecorce(n, r):
    """Écorce d'épicéa : écailles allongées selon v (la hauteur du tronc)."""
    a, b = bruit(n, r, 4, 90, 0.7, (1.0, 3.5)), bruit(n, r, 25, None, 0.4)
    ecaille = lisse(0.36, 0.60, a)
    c = melange((0.15, 0.105, 0.08), (0.43, 0.335, 0.27), np.clip(0.8 * ecaille + 0.35 * (b - 0.4), 0, 1))
    return c, ecaille * 0.018 + b * 0.004, 0.94 + 0 * a


@matiere("feuillage", 0.5, taille=256)
def _feuillage(n, r):
    """Aiguilles : traits serrés selon v ; à teinter selon l'espèce."""
    a, b = bruit(n, r, 8, None, 0.35, (1.0, 7.0)), bruit(n, r, 1, 10)
    c = melange((0.075, 0.125, 0.055), (0.29, 0.38, 0.17), np.clip(0.95 * a + 0.35 * (b - 0.5), 0, 1))
    return c, a * 0.002, 0.8 + 0.1 * a


@matiere("verre", 1.0, taille=128)
def _verre(n, r):
    a = bruit(n, r, 1, 10)
    return np.ones(3) * (0.9 + 0.05 * a)[..., None], 0 * a, 0.05 + 0.05 * a


@matiere("carrelage", 1.2)
def _carrelage(n, r):
    """Sol de garage et de boutique : 4 × 4 carreaux de 30 cm."""
    u, v = grille(n)
    x, y = u * 4 % 1, v * 4 % 1
    bord = lisse(0.008, 0.028, np.minimum(np.minimum(x, 1 - x), np.minimum(y, 1 - y)))
    ton = r.random((4, 4))[(v * 4).astype(int) % 4, (u * 4).astype(int) % 4]
    sale = bruit(n, r, 1, 60)
    c = melange((0.33, 0.32, 0.30), np.array([0.72, 0.70, 0.66]) * (0.82 + 0.1 * ton + 0.12 * sale)[..., None], bord)
    return c, bord * 0.002, 0.8 - 0.42 * bord + 0.2 * sale


@matiere("bois_gris_massif", 1.2, taille=256)
def _bois_gris_massif(n, r):
    """Bois grisé sans joint, pour les planches modélisées une à une ; fil le long de u."""
    return _planches(n, r, 1, 1e-6, (0.56, 0.50, 0.42), (0.33, 0.29, 0.245), 0.6)


# Nuancier des panneaux et du petit mobilier : 16 teintes dans une seule image, donc une seule
# matière (un appel de dessin) pour tout un panneau. `mobilier.py` vise la case par les UV.
NUANCIER = {
    "blanc": (0.88, 0.88, 0.85), "noir": (0.06, 0.06, 0.065), "rouge": (0.70, 0.07, 0.06), "jaune": (0.94, 0.70, 0.07),
    "bleu": (0.06, 0.20, 0.52), "vert": (0.09, 0.30, 0.18), "orange": (0.92, 0.33, 0.06), "dos": (0.55, 0.56, 0.57),
    "brun": (0.30, 0.19, 0.12), "creme": (0.86, 0.80, 0.66), "gris": (0.25, 0.26, 0.27), "beton": (0.58, 0.57, 0.54),
    "feuille": (0.20, 0.34, 0.12), "terre": (0.20, 0.14, 0.10), "rose": (0.80, 0.25, 0.42), "pierre": (0.50, 0.48, 0.45),
}


@matiere("nuancier", 1.0, taille=128)
def _nuancier(n, r):
    u, v = grille(n)
    k = np.minimum(((1 - v - 1 / n) * 4).astype(int), 3) * 4 + np.minimum((u * 4).astype(int), 3)
    sale = bruit(n, r, 4, 40, 0.8)
    c = np.array(list(NUANCIER.values()))[k] * (0.9 + 0.2 * sale)[..., None]
    return c, 0 * u, 0.42 + 0.12 * sale


@matiere("epicea", 1.0, taille=256)
def _epicea(n, r):
    """Rameaux d'aiguilles en 4 colonnes, du cœur de l'arbre (sombre) à la pousse de l'année
    (claire). Le rameau monte selon v ; à déplier par colonne (`vegetation.py`)."""
    u, v = grille(n)
    col = np.minimum((u * 4).astype(int), 3)
    x = np.abs(u * 4 - col - 0.5) * 2
    tors = bruit(n, r, 2, 20, 0.6)
    # Aiguilles : bruit couché, relu le long de lignes qui montent de l'axe vers les bords.
    b = bruit(n, r, 14, 75, 0.15, (7.0, 1.0))
    y = (np.arange(n)[:, None] + (x * n * 0.13).astype(int)) % n
    aig = np.clip(b[y, np.arange(n)[None, :]] * 2.2 - 0.6, 0, 1)
    c = melange((0.155, 0.21, 0.12), (0.36, 0.45, 0.235), aig)
    c = melange(c, (0.31, 0.225, 0.13), 0.55 * lisse(0.10, 0.03, x) * (v < 0.6))
    c *= np.array([(0.78, 0.82, 0.80), (1.02, 1.05, 1.0), (1.26, 1.26, 1.14), (1.58, 1.50, 1.15)])[col]
    # Ramilles obliques séparées par des creux noirs : de près, une lame en paraît dix.
    creux = np.abs((v * 9 - x * 2.4 + 0.5 * tors) % 1 - 0.5) * 2
    c *= (1 - 0.72 * lisse(0.50, 0.88, creux) * lisse(0.08, 0.35, x))[..., None]
    c *= 1.38 * (0.70 + 0.42 * v)[..., None]  # clair exprès : à assombrir par `teinte`
    return c, aig * 0.002, 0.82 + 0.08 * aig


@matiere("flore", 1.0, taille=128)
def _flore(n, r):
    """Petites plantes en 8 colonnes, pied en bas : herbe sombre, herbe claire, paille, feuille,
    blanc, jaune (moitié basse) / orangé (moitié haute), bleu gentiane, rose rhododendron."""
    u, v = grille(n)
    col = np.minimum((u * 8).astype(int), 7)
    x = np.abs(u * 8 - col - 0.5) * 2
    fibre = bruit(n, r, 6, None, 0.3, (1.0, 6.0))
    tons = np.array([(0.24, 0.34, 0.12), (0.40, 0.49, 0.19), (0.64, 0.57, 0.34), (0.27, 0.39, 0.15),
                     (0.90, 0.90, 0.86), (0.90, 0.69, 0.12), (0.13, 0.17, 0.62), (0.80, 0.24, 0.42)])
    c = tons[col]
    c = np.where(((col == 5) & (v > 0.5))[..., None], (0.80, 0.24, 0.07), c)
    ombre = np.where(col < 4, 0.68 + 0.50 * v, 0.80 + 0.25 * v)
    c = c * (ombre * (0.84 + 0.32 * fibre))[..., None]
    c *= (1 + 0.16 * lisse(0.16, 0.04, x) * (col == 3))[..., None]
    return c, fibre * 0.0005, 0.72 + 0.12 * fibre


@matiere("bois_mort", 1.0, taille=256)
def _bois_mort(n, r):
    """Bois sans écorce, argenté par les hivers, fil le long de u."""
    return _planches(n, r, 1, 1e-6, (0.66, 0.63, 0.58), (0.38, 0.355, 0.325), 0.5)


@matiere("cernes", 0.6, taille=256)
def _cernes(n, r):
    """Bois de bout scié : cernes autour du centre du carreau, fentes de séchage, bord sombre."""
    u, v = grille(n)
    x, y = u - 0.5, v - 0.5
    d = np.hypot(x, y) * 2 + 0.05 * (bruit(n, r, 1, 8, 1.2) - 0.5)
    a = np.arctan2(y, x)
    onde = 0.5 + 0.5 * np.sin(d * 150 + 3 * bruit(n, r, 2, 12))
    fente = lisse(0.985, 0.998, np.cos(a * 5 + d + 1.2 * bruit(n, r, 1, 4))) * lisse(0.1, 0.4, d)
    c = melange((0.62, 0.50, 0.35), (0.42, 0.31, 0.20), 0.6 * onde + 0.4 * bruit(n, r, 3, 60, 0.6))
    c = melange(c, (0.36, 0.33, 0.29), 0.45 * bruit(n, r, 1, 10))
    c *= (1 - 0.6 * fente)[..., None]
    return c, onde * 0.0006 - fente * 0.004, 0.88 + 0 * d


# Teintes unies de `teintes`, rangées par 8. Une seule matière pour toutes les petites pièces peintes.
TEINTES = {
    "blanc": (0.88, 0.87, 0.84), "creme": (0.86, 0.80, 0.68), "gris_clair": (0.66, 0.67, 0.67),
    "gris": (0.44, 0.45, 0.46), "gris_fonce": (0.27, 0.28, 0.29), "anthracite": (0.155, 0.165, 0.175),
    "noir": (0.065, 0.065, 0.07), "zinc": (0.56, 0.58, 0.60),
    "rouge": (0.68, 0.09, 0.07), "rouge_sombre": (0.42, 0.09, 0.07), "orange": (0.87, 0.36, 0.06),
    "jaune": (0.90, 0.67, 0.10), "ocre": (0.62, 0.44, 0.20), "brun": (0.30, 0.19, 0.12),
    "vert": (0.12, 0.40, 0.20), "vert_sombre": (0.10, 0.235, 0.17),
    "bleu": (0.10, 0.28, 0.56), "bleu_sombre": (0.075, 0.15, 0.27), "bleu_clair": (0.46, 0.66, 0.80),
    "bleu_gris": (0.33, 0.41, 0.47), "laiton": (0.70, 0.55, 0.26), "acier": (0.60, 0.60, 0.60),
    "ecran": (0.045, 0.06, 0.08), "carton": (0.64, 0.48, 0.31),
}


@matiere("teintes", 1.0, taille=256)
def _teintes(n, r):
    """Planche de 8 × 8 teintes, à peine salies vers le bas de chaque case."""
    u, v = grille(n)
    i, j = np.minimum((u * 8).astype(int), 7), np.minimum((v * 8).astype(int), 7)
    toutes = np.array([*TEINTES.values()] + [(0.5, 0.5, 0.5)] * (64 - len(TEINTES)))
    bas, tache = lisse(0.75, 0.05, v * 8 - j), bruit(n, r, 8, 90, 0.6)
    c = toutes[j * 8 + i] * (1.03 - 0.16 * bas - 0.05 * (tache - 0.3))[..., None]
    return c, 0 * u, 0.42 + 0.16 * tache


@matiere("emballages", 1.0)
def _emballages(n, r):
    """Planche de 8 × 8 emballages inventés, sans marque : boîtes (6 rangs du bas), bouteilles (2 du haut)."""
    u, v = grille(n)
    c = np.zeros((n, n, 3))
    vifs = np.array([(0.80, 0.14, 0.10), (0.93, 0.62, 0.10), (0.13, 0.42, 0.24), (0.12, 0.30, 0.58), (0.90, 0.86, 0.76),
                     (0.45, 0.16, 0.30), (0.88, 0.42, 0.12), (0.30, 0.58, 0.68), (0.40, 0.25, 0.14), (0.20, 0.21, 0.24)])
    for j in range(8):
        for i in range(8):
            x, y = u * 8 - i, v * 8 - j
            dans = (x >= 0) & (x < 1) & (y >= 0) & (y < 1)
            a, b, d = vifs[r.permutation(10)[:3]]
            if j < 6:
                p = np.broadcast_to(a, (n, n, 3))
                h, l = r.uniform(0.35, 0.6), r.uniform(0.18, 0.34)
                p = melange(p, b, (y < h) & (y > h - l))
                forme = [np.hypot(x - 0.5, y - 0.68) < 0.17, np.abs(x - 0.5) + np.abs(y - 0.68) < 0.2,
                         (y > 0.52) & (y - 0.52 < 0.36 - 1.6 * np.abs(x - 0.5))][r.integers(3)]
                p = melange(p, d, forme)
                texte = (np.abs(y - h + l / 2) < 0.045) & (np.abs(x - 0.5) < r.uniform(0.2, 0.36))
                p = melange(p, (0.95, 0.94, 0.90) if b.mean() < 0.5 else (0.12, 0.12, 0.14), texte)
                p = melange(p, (0.93, 0.92, 0.88), (y > 0.05) & (y < 0.13) & (x > 0.1) & (x < 0.5))
            else:  # bouteille : liquide, étiquette au tiers, bouchon en haut
                liq = [(0.12, 0.07, 0.04), (0.80, 0.48, 0.10), (0.16, 0.34, 0.18), (0.66, 0.78, 0.84)][r.integers(4)]
                p = np.broadcast_to(np.array(liq), (n, n, 3))
                p = melange(p, a, (y > 0.26) & (y < 0.60))
                p = melange(p, b, (y > 0.36) & (y < 0.47))
                p = melange(p, d, y > 0.91)
            c = np.where(dans[..., None], p, c)
    return c, 0 * u, 0.42 + 0 * u


@matiere("enduit_use", 3.0)
def _enduit_use(n, r):
    """Enduit gris clair sur 3 m de haut : éclaboussures, salpêtre et ciment à nu au pied du mur."""
    u, v = grille(n)
    large, fin = bruit(n, r, 1, 14, 1.1), bruit(n, r, 30, None, 0.4)
    coul = bruit(n, r, 3, 80, 0.9, (0.25, 4.0))
    c = np.array([0.74, 0.72, 0.67]) * (0.80 + 0.2 * large + 0.10 * fin)[..., None]
    pied = np.clip(1 - v * 3 / 0.55, 0, 1)
    nu = lisse(0.50, 0.58, bruit(n, r, 2, 90, 1.0) * 0.75 + 0.42 * pied ** 0.8 - 0.05)
    nu = nu * (pied > 0)
    c = melange(c, np.array([0.47, 0.455, 0.43]) * (0.75 + 0.5 * fin)[..., None], nu)
    c *= (1 - 0.34 * pied ** 1.5 * (0.6 + 0.8 * large) - 0.14 * lisse(0.55, 0.8, coul))[..., None]
    return c, (1 - nu) * 0.006 + fin * 0.0012, 0.9 + 0.05 * large


@matiere("rondins", 0.8)
def _rondins(n, r):
    """Bouts de bûches : 4 × 4 cernes de 20 cm, le cœur au centre de chaque case."""
    u, v = grille(n)
    k = (v * 4).astype(int) % 4 * 4 + (u * 4).astype(int) % 4
    x, y = u * 4 % 1 - 0.5, v * 4 % 1 - 0.5
    x, y = x + (r.random(16)[k] - 0.5) * 0.08, y + (r.random(16)[k] - 0.5) * 0.08
    a, d = np.arctan2(y, x), np.hypot(x, y)
    onde, fin = bruit(n, r, 3, 14, 1.0), bruit(n, r, 40, None, 0.3)
    cerne = 0.5 + 0.5 * np.sin((d + 0.05 * onde) * (95 + 50 * r.random(16)[k]))
    fente = lisse(0.05, 0.0, np.abs(np.sin((a + r.random(16)[k] * 6 + 0.5 * onde) * 1.5)) * d) * lisse(0.40, 0.1, d)
    c = melange((0.74, 0.57, 0.37), (0.52, 0.36, 0.21), np.clip(0.6 * cerne + 0.45 * (fin - 0.3), 0, 1))
    c = melange(c, (0.55, 0.50, 0.44), 0.65 * r.random(16)[k])
    c *= (1 - 0.6 * fente - 0.12 * lisse(0.3, 0.5, d))[..., None]
    return c, cerne * 0.0006 + fin * 0.001 - fente * 0.004, 0.86 + 0.08 * fin


@matiere("menu_buvette", 1.0)
def _menu_buvette(n, r):
    """Menu à la craie de la buvette, un seul carreau : u, v de 0 à 1 (texte inventé)."""
    from PIL import Image, ImageDraw, ImageFont
    im = Image.new("L", (1024, 1024))
    d = ImageDraw.Draw(im)
    ecrit = lambda x, y, t, h, a="lm": d.text((x, y), t, font=ImageFont.load_default(h), fill=255, anchor=a, stroke_width=1)
    ecrit(512, 92, "LA BUVETTE DU COL", 84, "mm")
    d.line((120, 158, 904, 164), fill=255, width=6)
    for k, (quoi, prix) in enumerate((("Espresso", "1,50"), ("Chocolat chaud", "3,00"), ("Vin chaud", "3,50"), ("Limonade", "2,50"),
                                      ("Jus de pomme", "2,50"), ("Croque au fromage", "6,00"), ("Soupe du jour", "5,00"),
                                      ("Tarte aux myrtilles", "4,00"))):
        y = 236 + k * 82
        ecrit(80, y, quoi, 62)
        ecrit(944, y, prix, 62, "rm")
        x = 100 + d.textlength(quoi, font=ImageFont.load_default(62))
        while x < 780:
            d.ellipse((x, y + 16, x + 5, y + 21), fill=200)
            x += 24
    ecrit(512, 944, "Bonne route, roulez doucement !", 50, "mm")
    trait = np.asarray(im.resize((n, n), Image.LANCZOS)).astype(float) / 255
    trait *= 0.72 + 0.5 * bruit(n, r, 30, None, 0.2)
    c = melange((0.095, 0.105, 0.10), (0.21, 0.215, 0.205), bruit(n, r, 1, 40, 1.0, (0.6, 1.4)))
    return melange(c, (0.93, 0.92, 0.86), np.clip(trait, 0, 1)), 0 * trait, 0.85 + 0 * trait


@matiere("toile", 0.5, taille=256)
def _toile(n, r):
    """Toile de parasol ou d'auvent, à teinter : trame serrée et plis légers."""
    u, v = grille(n)
    trame = 0.5 + 0.25 * np.sin(u * 128 * np.pi) + 0.25 * np.sin(v * 128 * np.pi)
    large = bruit(n, r, 1, 10)
    return np.ones(3) * (0.78 + 0.1 * trame + 0.12 * large)[..., None], trame * 0.0003, 0.9 + 0 * u


@matiere("beton_coffre", 5.0, taille=1024)
def _beton_coffre(n, r):
    """Voûte de tunnel coulée par anneaux de 5 m : u le long du tunnel, v autour de la voûte.
    Lames de coffrage de 25 cm, trous de tirants, suie, et coulures près du joint (u = 0)."""
    u, v = grille(n)
    k = (v * 20).astype(int) % 20
    dans = v * 20 % 1
    ton, fin, large = r.random(20)[k], bruit(n, r, 40, None, 0.3), bruit(n, r, 1, 14, 1.1)
    fil = bruit(n, r, 3, 160, 0.7, (9.0, 1.0))
    ligne = lisse(0.05, 0.0, np.minimum(dans, 1 - dans))
    c = np.array([0.56, 0.55, 0.525]) * (0.74 + 0.10 * ton + 0.20 * large + 0.10 * fil + 0.08 * fin - 0.13 * ligne)[..., None]
    trou = lisse(0.022, 0.014, np.hypot((u * 4 % 1 - 0.5) * 1.25, (v * 4 % 1 - 0.5) * 1.25))
    c *= (1 - 0.6 * trou)[..., None]
    # Humidité : forte au joint de l'anneau, puis quelques traînées dans le corps.
    joint = np.minimum(u, 1 - u)
    tache = bruit(n, r, 1, 60, 1.1, (0.35, 3.5))
    mouille = lisse(0.45, 0.95, tache + 0.32 * np.exp(-joint / 0.05) - 0.06)
    c *= (1 - 0.42 * mouille)[..., None]
    sel = lisse(0.60, 0.72, bruit(n, r, 3, 60, 0.7, (0.6, 2.5))) * np.exp(-joint / 0.03)
    c = melange(c, (0.76, 0.75, 0.71), 0.65 * sel)
    return c, fil * 0.0012 + ligne * 0.003 + ton * 0.001 - trou * 0.02, 0.88 - 0.35 * mouille + 0.05 * fin


@matiere("paroi_tunnel", 2.4)
def _paroi_tunnel(n, r):
    """Bas de paroi peint en blanc cassé, 2,4 m de haut : v = 0 au trottoir, sale en bas."""
    u, v = grille(n)
    large, fin = bruit(n, r, 1, 16, 1.0), bruit(n, r, 30, None, 0.4)
    coul = bruit(n, r, 3, 90, 0.7, (0.35, 5.0))
    crasse = np.exp(-v / 0.16) * (0.65 + 0.6 * large) + 0.30 * lisse(0.5, 0.8, coul) * (0.4 + 0.6 * v)
    c = np.array([0.80, 0.79, 0.735]) * (0.86 + 0.14 * large + 0.04 * fin)[..., None]
    c = melange(c, (0.235, 0.215, 0.19), np.clip(0.85 * crasse, 0, 0.9))
    ecaille = lisse(0.80, 0.84, bruit(n, r, 5, 80, 0.8) + 0.16 * np.exp(-v / 0.12))
    c = melange(c, (0.47, 0.46, 0.44), 0.8 * ecaille)
    return c, large * 0.002 - ecaille * 0.0012, 0.5 + 0.35 * np.clip(crasse, 0, 1) + 0.1 * ecaille


@matiere("pierre_taille", 1.5)
def _pierre_taille(n, r):
    """Calcaire taillé des voussoirs, corniches et couronnements : layage fin, patine."""
    a, b = bruit(n, r, 1, 30, 1.0), bruit(n, r, 30, None, 0.35)
    lay = bruit(n, r, 20, 200, 0.4, (0.4, 3.0))
    c = melange((0.44, 0.42, 0.375), (0.70, 0.665, 0.59), np.clip(0.75 * a + 0.3 * b + 0.15 * lay - 0.05, 0, 1))
    c = melange(c, (0.30, 0.295, 0.27), 0.55 * lisse(0.48, 0.95, bruit(n, r, 2, 50, 1.1, (0.5, 2.5))))
    c = melange(c, (0.56, 0.55, 0.40), 0.4 * lisse(0.68, 0.78, bruit(n, r, 4, 60, 0.7)))
    return c, a * 0.003 + lay * 0.0016 + b * 0.001, 0.86 + 0.08 * b


@matiere("herbe_talus", 4.0)
def _herbe_talus(n, r):
    """Herbe rase de montagne, vue de loin, dans le ton du terrain du col."""
    a, b, d = bruit(n, r, 1, 20, 1.0), bruit(n, r, 30, None, 0.15), bruit(n, r, 6, 60, 0.6)
    c = melange((0.20, 0.30, 0.105), (0.40, 0.51, 0.215), np.clip(0.45 * a + 0.8 * (b - 0.25) + 0.2 * d, 0, 1))
    c = melange(c, (0.47, 0.43, 0.25), 0.35 * lisse(0.6, 0.8, d))
    return c, b * 0.02 + a * 0.02, 0.93 + 0 * a


@matiere("marquage", 2.0, taille=256)
def _marquage(n, r):
    """Peinture routière blanche usée : l'enrobé reparaît par petits éclats."""
    fin, large = bruit(n, r, 14, None, 0.35), bruit(n, r, 1, 10, 1.0)
    use = lisse(0.60, 0.74, 0.72 * fin + 0.42 * large)
    c = melange(np.array([0.80, 0.80, 0.77]) * (0.84 + 0.2 * large)[..., None], (0.33, 0.33, 0.325), 0.85 * use)
    return c, (1 - use) * 0.0015, 0.62 + 0.25 * use


@matiere("bois_clair", 1.0)
def _bois_clair(n, r):
    """Mélèze ou épicéa massif sans joint, couleur miel ; à assombrir par `teinte`. Fil le long de u."""
    return _planches(n, r, 1, 1e-6, (0.73, 0.57, 0.39), (0.53, 0.38, 0.245), 0.2)


def cartes(nom, taille=None, graine=0):
    if nom not in MATIERES:
        raise SystemExit(f"matière « {nom} » inconnue ; possibles : {', '.join(sorted(MATIERES))}")
    m = MATIERES[nom]
    n = taille or m["taille"]
    r = np.random.default_rng([graine, *nom.encode()])
    c, h, rug, *trou = m["f"](n, r)     # quatrième carte facultative : l'opacité
    pas = m["metres"] / n
    # Pente limitée : au-delà, la carte scintille de loin.
    gx = np.clip((np.roll(h, -1, 1) - np.roll(h, 1, 1)) / (2 * pas), -1.5, 1.5)
    gy = np.clip((np.roll(h, 1, 0) - np.roll(h, -1, 0)) / (2 * pas), -1.5, 1.5)
    nor = np.stack([-gx, -gy, np.ones_like(h)], -1)
    nor /= np.linalg.norm(nor, axis=-1, keepdims=True)
    creux = flou(h, n / 64) - h
    ao = np.clip(1 - 0.8 * np.clip(creux / (h.max() - h.min() + 1e-6), 0, 1), 0, 1)
    facteur = float(min(1.0, np.percentile(rug, 90)))
    orm = np.stack([ao, np.clip(rug / facteur, 0, 1), np.ones_like(h)], -1)
    # Un pas de 4/255 divise par deux le poids des PNG, sans effet visible.
    q = lambda x: np.uint8(np.clip(np.round(x * 63.75) * 4, 0, 255))
    if trou:
        c = np.dstack([c, trou[0]])
    return {"couleur": q(c), "normale": q(nor * 0.5 + 0.5), "orm": q(orm),
            "metres": m["metres"], "rugosite": facteur, "metal": m["metal"]}


# Matières propres à un sujet : `matieres_<sujet>.py`, même décorateur `@matiere`.
if __name__ != "__main__":
    import importlib
    import pathlib
    for _f in sorted(pathlib.Path(__file__).parent.glob("matieres_*.py")):
        importlib.import_module(_f.stem)


if __name__ == "__main__":  # planche de contrôle : python matieres.py planche.png [matière…]
    import sys
    from PIL import Image
    noms = sys.argv[2:] or sorted(MATIERES)
    w = 6
    planche = Image.new("RGB", (w * 260, -(-len(noms) // w) * 260))
    for k, nom in enumerate(noms):
        planche.paste(Image.fromarray(cartes(nom)["couleur"]).resize((256, 256)), (k % w * 260, k // w * 260))
        print(k, nom)
    planche.save(sys.argv[1])
