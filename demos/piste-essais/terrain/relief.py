"""Forme de la piste : anneau, voies d'essai et hauteur de chaque obstacle, en mètres.

X à droite, Z vers le bas du plan ; la voiture part vers −Z. Les cotes suivent les règles
françaises pour la ville (dos-d'âne : 4 m de long et 10 cm de haut ; coussin : 6,5 cm).
"""

import numpy as np
from shapely import Point, Polygon, box
from shapely.ops import unary_union

RAYON, DROITE, LARGE = 130., 150., 10.          # axe de l'anneau, demi-ligne droite, largeur
DEVERS, TALUS = np.radians(24.), 9.             # virage relevé au nord
DEDANS, DEHORS = RAYON - LARGE / 2, RAYON + LARGE / 2
SUD, NORD = 100., -85.                          # bords des plateformes, extrémités des voies
VOIES = {                                       # nom : centre en X, demi-largeur
    "ville": (-90., 3.5), "alternees": (-70., 3.5), "paves": (-50., 3.5),
    "sauts": (-28., 4.5), "pente": (-4., 4.), "gue": (16., 3.8), "terre": (29., 4.2)}
CERCLE = (75., 8., 38.)                         # cercle de dérapage : centre X, Z, rayon


def lisse(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def stade(r, pas=96):
    """Contour de l'anneau à la distance `r` de son axe intérieur."""
    a = np.linspace(0, np.pi, pas + 1)
    haut = np.stack([r * np.cos(a), -DROITE - r * np.sin(a)], 1)
    return Polygon(np.concatenate([haut, -haut]))


def devers(a):
    """Inclinaison du virage nord à l'angle `a` (0 à π), progressive sur soixante mètres."""
    return DEVERS * lisse(0, .46, a) * lisse(0, .46, np.pi - a)


def arc(a0, a1, x):
    """Profil d'une bosse ronde entre a0 et a1, de 0 à 1."""
    t = np.clip((x - a0) / (a1 - a0), 0, 1)
    return 4 * t * (1 - t)


def plateau(x, a, b, rampe):
    """1 entre a et b, avec des rampes droites de chaque côté."""
    return np.clip(np.minimum(x - a, b - x) / rampe + 1, 0, 1)


# Chaque zone : (voie, z du début, z de la fin, pas en X, pas en Z, matière, hauteur(u, z)).
# u : distance à l'axe de la voie ; z décroît quand on avance.

def ville(u, z):
    h = .10 * arc(76, 80, z)                                   # dos-d'âne
    h = np.maximum(h, .12 * plateau(z, 52, 60, 1.4))           # plateau
    for z0, voies in ((38, (-1.6, 1.6)), (22, (-1.6, 1.6))):    # coussins berlinois
        for c in voies:
            h = np.maximum(h, .065 * plateau(z, z0 - 1.2, z0 + 1.2, .45) * plateau(u, c - .65, c + .65, .28))
    for z0 in (4, 2, 0):                                       # ralentisseurs en caoutchouc
        h = np.maximum(h, .05 * arc(z0 - .22, z0 + .22, z))
    h = np.maximum(h, .10 * arc(-22, -18, z))
    return np.maximum(h, .12 * plateau(z, -46, -40, 1.0))


def alternees(u, z):
    h = np.zeros(np.broadcast(u, z).shape)
    for k in range(16):
        haut = .09 + .005 * k
        cote = -1 if k % 2 else 1
        forme = arc(82 - 5 * k - 1.5, 82 - 5 * k + 1.5, z) ** 1.0
        h = np.maximum(h, haut * forme * np.clip(cote * u / .35, 0, 1) * np.clip((3.5 - cote * u) / .3, 0, 1))
    # Bosses de travers, deux roues opposées à la fois.
    for k in range(6):
        h = np.maximum(h, .14 * arc(-1.1, 1.1, z - (-12 - 9 * k) - (u if k % 2 else -u) * .8))
    return h


PAVE = (.20, .15)                                              # un pavé : largeur, longueur


def pave(u, z):
    """Rang et place d'un pavé, distance à son bord (0 à 1) et hauteur propre."""
    rang = np.floor(z / PAVE[1])
    x = u / PAVE[0] + .5 * (rang % 2)
    col = np.floor(x)
    fx, fz = x - col, z / PAVE[1] - rang
    bord = np.minimum(np.minimum(fx, 1 - fx) * PAVE[0], np.minimum(fz, 1 - fz) * PAVE[1])
    # Le même tirage tous les 4 m en long et 4 m en travers : la texture se répète juste.
    n = np.sin((col % 20) * 12.9898 + (rang % 28) * 78.233) * 43758.5453
    return bord, n - np.floor(n)


def paves(u, z):
    bord, tirage = pave(u, z)
    return (tirage - .5) * .030 + .004 - .016 * (1 - lisse(.004, .03, bord)) + .02 * np.sin(z * .9) * np.sin(u * 1.1 + 1)


def tole(u, z):
    """Tôle ondulée des pistes : une vague tous les 70 cm."""
    return .028 * (1 - np.cos(2 * np.pi * z / .70)) * plateau(z, 7, 39, 1)


TROUS = [(-2.2, -9, .45, .07), (1.2, -12, .4, .06), (-.7, -15.5, .5, .09), (2.1, -18, .45, .08), (-1.9, -21, .35, .05),
         (.8, -24, .55, .10), (-1.4, -28, .5, .08), (1.9, -30.5, .4, .06), (.2, -34, .5, .09), (-2.1, -37, .45, .07)]


def trous(u, z):
    h = np.zeros(np.broadcast(u, z).shape)
    for x, zz, r, p in TROUS:
        d = np.hypot(u - x, (z - zz) * .8) / r
        h = np.minimum(h, -p * (1 - lisse(.45, 1., d)))
    return h


def sauts(u, z):
    petit = .65 * np.clip((66 - z) / 8, 0, 1) ** 1.35 * (z >= 58) + .65 * np.clip((z - 57.2) / .8, 0, 1) * (z < 58)
    # Table : trop court, on retombe sur le plateau, puis une descente douce reçoit la voiture.
    grand = 1.15 * np.clip((20 - z) / 11, 0, 1) ** 1.3 * (z >= 9) + (.95 + .20 * np.clip((z - 8.4) / .6, 0, 1)) * np.clip((z + 24) / 18, 0, 1) * (z < 9)
    return np.maximum(petit, grand)


def _pente():
    z = np.arange(-80, 100, .25)[::-1]
    p = np.where((z < 74) & (z >= 54), .30, 0) - np.where((z < 46) & (z >= 16), .20, 0)
    noyau = np.ones(17) / 17                                   # raccords ronds de 4 m
    h = np.cumsum(np.convolve(np.convolve(p, noyau, "same"), noyau, "same")) * .25
    return z[::-1], h[::-1]


_Z, _H = _pente()


def pente(u, z):
    return np.interp(z, _Z, _H) + 0 * u


def gue(u, z):
    return -.42 * lisse(66, 56, z) * lisse(24, 34, z) + 0 * u


def _bruit(u, z, taille, graine):
    """Bosses douces au hasard, de 0 à 1, sur une grille de `taille` mètres."""
    x, y = u / taille + 40, z / taille + 80
    i, j = np.floor(x), np.floor(y)
    a, b = lisse(0, 1, x - i), lisse(0, 1, y - j)

    def tirage(p, q):
        n = np.sin(p * 127.1 + q * 311.7 + graine * 74.7) * 43758.5453
        return n - np.floor(n)

    return (tirage(i, j) * (1 - a) + tirage(i + 1, j) * a) * (1 - b) + (tirage(i, j + 1) * (1 - a) + tirage(i + 1, j + 1) * a) * b


ORNIERE = .78                                                  # demi-voie de la voiture
BOUE, FLAQUE = (58., 14.), -.150                               # le bourbier (z) et le niveau de son eau


def ornieres(u, z):
    """Part d'ornière (0 à 1) : deux sillons qui serpentent, creusés par les passages."""
    axe = .18 * np.sin(z * .11) + .10 * np.sin(z * .29 + 1)
    return np.maximum(*(np.exp(-((u - axe - s * ORNIERE) / .24) ** 2) for s in (-1, 1)))


def terre(u, z):
    """Chemin de terre : ornières sèches, bourbier, vagues de terre, puis nids-de-poule."""
    boue = lisse(BOUE[0] + 5, BOUE[0] - 3, z) * lisse(BOUE[1] - 5, BOUE[1] + 3, z)
    sillon = ornieres(u, z)
    h = .030 * (_bruit(u, z, 1.6, 1) - .5) + .014 * (_bruit(u, z, .55, 2) - .5)
    # L'eau ne reste que par endroits : des creux inégaux, dans les sillons et entre eux.
    fond = lisse(.48, .74, .75 * _bruit(u, z, 2.7, 6) + .25 * _bruit(u, z, .7, 8))
    mare = lisse(.60, .86, .8 * _bruit(u, z, 3.6, 7) + .2 * _bruit(u, z, .6, 9))
    h = h - (.035 + boue * (.022 + .085 * fond)) * sillon - boue * (.066 + .075 * mare)
    h = h + boue * (.050 * (_bruit(u, z, .42, 11) - .5) + .026 * (_bruit(u, z, .21, 12) - .5))
    # La boue chassée fait un bourrelet de chaque côté des sillons.
    h = h + .050 * boue * np.exp(-((np.abs(u) - ORNIERE - .52) / .20) ** 2) * (.5 + _bruit(u, z, .8, 4))
    h = h + .17 * (.5 - .5 * np.cos(2 * np.pi * (z + 34) / 6.0)) * plateau(z, -28, 2, 3)
    for k in range(9):
        x, zz = 2.2 * np.sin(k * 2.4), -42 - 3.6 * k
        h = h - (.05 + .012 * (k % 4)) * (1 - lisse(.35, 1., np.hypot(u - x, (z - zz) * .85) / .75))
    bord = lisse(4.2, 3.3, np.abs(u + .35 * (_bruit(0 * u, z, 3, 5) - .5)))
    return h * bord * lisse(96, 90, z) * lisse(-81, -76, z)


EAU = -.10                                                     # niveau du gué

ZONES = [
    ("ville", 82, -48, .25, .10, "enrobe", ville),
    ("alternees", 86, -62, .35, .25, "beton", alternees),
    ("paves", 90, 46, .10, .075, "paves", paves),
    ("paves", 40, 6, 7., .07, "beton", tole),
    ("paves", -6, -40, .10, .10, "enrobe", trous),
    ("sauts", 68, -24, 9., .25, "beton", sauts),
    ("pente", 80, 8, 8., .5, "beton", pente),
    ("gue", 68, 22, 7.6, .5, "gravier", gue),
    ("terre", 96, 58, .20, .22, "terre", terre),
    ("terre", 58, 14, .09, .10, "boue", terre),
    ("terre", 14, -81, .20, .22, "terre", terre),
]
GRAVIER = ("gue", 6, -70)                                      # voie en gravier, après le gué


def rectangle(voie, z1, z0):
    x, demi = VOIES[voie]
    return box(x - demi, z0, x + demi, z1)


def goudron():
    """Tout l'enrobé à plat, moins les zones en relief."""
    anneau = stade(DEHORS).difference(stade(DEDANS))
    anneau = anneau.difference(box(-DEHORS - 1, -DROITE - DEHORS - 1, DEHORS + 1, -DROITE))
    voies = [box(x - d, NORD, x + d, SUD) for x, d in VOIES.values()]
    x, z, r = CERCLE
    plein = unary_union([
        anneau, *voies, Point(x, z).buffer(r, 64), box(x - 5, SUD - 60, x + 5, SUD), box(x - 5, NORD, x + 5, -20),
        box(-DEDANS - 1, SUD, DEDANS + 1, DROITE), box(-DEDANS - 1, NORD - 32, DEDANS + 1, NORD)])
    trou = unary_union([rectangle(v, a, b) for v, a, b, *_ in ZONES] + [rectangle(*GRAVIER)])
    return plein.difference(trou)
