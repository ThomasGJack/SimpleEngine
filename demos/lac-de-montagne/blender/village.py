"""Le village au bord du lac : quai, maisons, église, terrasse, guirlandes, lampadaires, barques, ponton.
Écrit `village.glb` (repère du monde), `chalet_loin.glb` et `cache/lampes.json`. `python3 village.py`."""

import json

import numpy as np

from batir import AMPOULE, FER, TOILE, TOILE_R, Lieu
from maisons import LAMPES, MAISONS, eglise, lanterne, maison, poser_lampes
from outils import CACHE, Glb, bruit
from relief import E1, E2, PONTON, QUAI, Y_QUAI, du_quai, hauteur, y_village
from textures import decoupe, matiere

FACE = np.arctan2(-E2[0], -E2[1])            # façades tournées vers le lac
ALEA = np.random.default_rng(2024)


def lieu(g, u, v, angle=0., y=None):
    x, z = du_quai(u, v)
    return Lieu(g, (x, y_village(v) if y is None else y, z), FACE + angle)


def grille(l, m, u0, u1, v0, v1, pas, relief, c=None):
    """Sol en grille dans le repère du quai (u, v)."""
    us, vs = np.linspace(u0, u1, max(2, round((u1 - u0) / pas) + 1)), np.linspace(v0, v1, max(2, round((v1 - v0) / pas) + 1))
    U, V = np.meshgrid(us, vs)
    x, z = du_quai(U, V)
    y = y_village(V) + relief(U, V)
    e = .05
    dyu = (relief(U + e, V) - relief(U - e, V)) / (2 * e)
    dyv = (y_village(V + e) + relief(U, V + e) - y_village(V - e) - relief(U, V - e)) / (2 * e)
    n = np.stack([-dyu * E1[0] - dyv * E2[0], np.ones_like(x), -dyu * E1[1] - dyv * E2[1]], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    k = len(us)
    i = np.arange(len(vs) - 1)[:, None] * k + np.arange(k - 1)
    t = np.stack([np.stack([i, i + k, i + 1], -1), np.stack([i + 1, i + k, i + k + 1], -1)], 2).reshape(-1, 3)
    uv = np.stack([U, V], -1).reshape(-1, 2) / m.metres
    usure = .82 + .18 * np.clip(.6 + bruit(U / 3.1, V / 3.1, 71) + .5 * bruit(U / .9, V / .9, 72), 0, 1)
    l.g.ajouter(m, np.stack([x, y, z], -1).reshape(-1, 3), t, uv, n.reshape(-1, 3), np.repeat(usure.reshape(-1, 1), 3, 1))


def quai(g):
    m = Lieu(g)
    use = lambda u, v: .018 * bruit(u / 1.9, v / 1.9, 61) + .012 * bruit(u / .7, v / .7, 62) - .02 * np.exp(-((v - 12) / 9) ** 4) * 0
    grille(m, matiere("paves"), -4, 61.5, .5, 24.5, .5, use)
    # Mur du quai et couronnement en blocs.
    q = lieu(g, 0, 0, np.pi, 0.)             # +X local = u, +Z local = vers les maisons
    q.boite(matiere("pierre"), (-1.2, -3.2, .06), (61.5, Y_QUAI - .2, .9), .03)
    q.boite(matiere("pierre"), (-1.2, -3.2, .06), (-.6, Y_QUAI - .2, 5), .03)
    u = -1.25
    while u < 61.3:
        w = ALEA.uniform(.9, 1.5)
        dy, f = ALEA.uniform(-.012, .012), ALEA.uniform(.8, 1.05)
        q.boite(matiere("granit"), (u + .006, Y_QUAI - .24, ALEA.uniform(-.02, .01)), (u + w - .006, Y_QUAI + .055 + dy, .56), .022, c=(f, f, f))
        u += w
    # Marches qui descendent à l'eau.
    for i in range(7):
        q.boite(matiere("granit"), (17, Y_QUAI - .17 * (i + 1) - .2, -.32 * (i + 1)), (20.2, Y_QUAI - .17 * (i + 1), .1), .015)
    q.boite(matiere("pierre"), (16.6, -3, -2.4), (17, Y_QUAI + .05, .1), .03)
    # Caniveau et bordures devant les maisons.
    for a in np.arange(-3, 61, 1.02):
        f = ALEA.uniform(.75, 1.)
        q.boite(matiere("granit"), (a, Y_QUAI - .1, 6.55), (a + 1.0, Y_QUAI + .035, 6.85), .012, c=(f, f, f))


def lampadaire(g, u, v, bras=1):
    l = lieu(g, u, v)
    l.tour(FER, [(.17, 0), (.17, .1), (.12, .16), (.1, .5), (.115, .55), (.06, .66), (.045, 1.2), (.038, 3.1), (.055, 3.14), (.03, 3.2)], 14)
    lampes = []
    for s in ((-1, 1) if bras == 2 else (1,)):
        t = np.linspace(0, 1, 10)
        l.tube(FER, np.stack([s * .52 * np.sin(t * np.pi / 2), 3.05 + .42 * t - .14 * t**4, 0 * t], 1), .017, 7)
        a = np.linspace(0, 2.2 * np.pi, 20)
        l.tube(FER, np.stack([s * (.16 + .1 * np.cos(a) * (1 - a / 9)), 3.02 + .1 * np.sin(a) * (1 - a / 9), 0 * a], 1), .009, 5)
        lanterne(l, (s * .52, 2.88, 0), 1.15)
        lampes.append((s * .52, 3.05, 0, 1500, 14))
    poser_lampes(l, lampes)


def guirlande(g, a, b, fleche=.55, pas=.55, lampe=3):
    a, b = np.asarray(a, float), np.asarray(b, float)
    n = max(4, round(np.linalg.norm(b - a) / pas))
    t = np.linspace(0, 1, n + 1)
    p = a + (b - a) * t[:, None]
    p[:, 1] -= fleche * 4 * t * (1 - t)
    m = Lieu(g)
    m.tube(FER, p, .007, 4)
    for i, q in enumerate(p[1:-1]):
        m.tube(FER, [q, q - [0, .055, 0]], .012, 5)
        m.bulle(AMPOULE, q - [0, .09, 0], .038, 8)
        if i % lampe == lampe // 2:
            poser_lampes(m, [(*(q - [0, .16, 0]), 230, 5.5)])


def table(g, u, v, parasol=None):
    l = lieu(g, u, v, ALEA.uniform(0, 6))
    bois = matiere("planches")
    l.tour(bois, [(0, .72), (.38, .72), (.385, .735), (.38, .75), (0, .75)], 24)
    l.tour(FER, [(.24, 0), (.24, .02), (.05, .05), (.03, .1), (.03, .72)], 14)
    # Photophore et verres.
    l.tour(AMPOULE, [(.028, .79), (.02, .83), (.004, .86)], 8)
    for a in (.7, 2.6):
        x, z = .2 * np.cos(a), .2 * np.sin(a)
        l.tour(matiere("peint", (1.8, 1.8, 1.7)), [(.03, .75), (.036, .82), (.03, .82), (.026, .76)], 10, (x, 0, z))
    n = int(ALEA.integers(2, 5))
    for k in range(n):
        a = k * 2 * np.pi / n + ALEA.uniform(-.2, .2)
        d = ALEA.uniform(.62, .8)
        chaise(l.sous((np.sin(a) * d, 0, np.cos(a) * d), a + ALEA.uniform(-.3, .3)))
    if parasol:
        l.tube(FER, [(0, .7, 0), (0, 2.55, 0)], .02, 8)
        a = np.linspace(0, 2 * np.pi, 9)
        for i in range(8):
            p0, p1 = (np.cos(a[i]) * 1.35, 2.18, np.sin(a[i]) * 1.35), (np.cos(a[i + 1]) * 1.35, 2.18, np.sin(a[i + 1]) * 1.35)
            l.faces(parasol, [[(0, 2.62, 0), p1, p0, (0, 2.62, 0)]])
            b0, b1 = (p0[0], 2.02, p0[2]), (p1[0], 2.02, p1[2])
            l.faces(parasol, [[p0, p1, b1, b0]])


def chaise(l):
    bois = matiere("planches")
    for i in range(5):
        l.boite(bois, (-.2, .44, -.19 + i * .08), (.2, .46, -.12 + i * .08), .004, fil=0)
    for i in range(3):
        l.boite(bois, (-.2, .6 + i * .1, .21 + i * .012), (.2, .67 + i * .1, .225 + i * .012), .004, fil=0)
    for s in (-1, 1):
        l.tube(FER, [(s * .19, 0, -.2), (s * .19, .44, -.17), (s * .19, .45, .18), (s * .19, .9, .26)], .011, 5)
        l.tube(FER, [(s * .19, 0, .24), (s * .19, .44, .15)], .011, 5)


def banc(g, u, v, angle=0.):
    l = lieu(g, u, v, angle)
    b = matiere("bardage")
    for i in range(4):
        l.boite(b, (-.95, .43, -.2 + i * .115), (.95, .465, -.1 + i * .115), .008, fil=0)
    for i in range(3):
        l.boite(b, (-.95, .58 + i * .12, .27 + i * .03), (.95, .68 + i * .12, .3 + i * .03), .008, fil=0)
    for s in (-.75, .75):
        l.tube(FER, [(s, 0, -.2), (s, .42, -.14), (s, .42, .24), (s, .95, .36)], .022, 6)
        l.tube(FER, [(s, 0, .3), (s, .42, .2)], .022, 6)


def tonneau(g, u, v, fleurs=True, e=1.):
    l = lieu(g, u, v)
    h = .8 * e
    p = [(.3 * e, 0), (.36 * e, h * .3), (.375 * e, h * .5), (.36 * e, h * .7), (.3 * e, h), (.27 * e, h), (.27 * e, h - .06), (0, h - .06)]
    l.tour(matiere("bardage"), p, 18)
    for y, r in ((.12, .335), (.3, .364), (.7, .364), (.88, .335)):
        l.tour(FER, [(r * e + .004, y * h - .02), (r * e + .012, y * h - .018), (r * e + .012, y * h + .018), (r * e + .004, y * h + .02)], 18)
    if fleurs:
        bouquet(l, (0, h - .1, 0), .95 * e)


def bouquet(l, p, w):
    ger = decoupe("geranium", (1024, 440))
    for a in (0, np.pi / 3, 2 * np.pi / 3):
        c, s = np.cos(a) * w / 2, np.sin(a) * w / 2
        x, y, z = p
        v = np.array([(x - c, y - .05, z - s), (x + c, y - .05, z + s), (x + c, y + w * .5, z + s), (x - c, y + w * .5, z - s)])
        l.pose(ger, v, [(0, 1, 2), (0, 2, 3)], [(0, 1), (1, 1), (1, 0), (0, 0)], np.tile([0, 1., 0], (4, 1)))


def caisse(g, u, v, y=0., angle=0.):
    l = lieu(g, u, v, angle)
    l.p[1] += y
    b = matiere("bardage")
    for s in (-1, 1):
        for i in range(3):
            l.boite(b, (-.3, .02 + i * .12, s * .2 - .01), (.3, .12 + i * .12, s * .2 + .01), .004, fil=0)
            l.boite(b, (s * .3 - .01, .02 + i * .12, -.2), (s * .3 + .01, .12 + i * .12, .2), .004, fil=2)
    l.boite(b, (-.29, .02, -.19), (.29, .04, .19), .004, fil=0, c=(.6, .6, .6))
    for sx in (-1, 1):
        for sz in (-1, 1):
            l.boite(b, (sx * .28 - .02, 0, sz * .18 - .02), (sx * .28 + .02, .38, sz * .18 + .02), .004, fil=1)


def bollard(l, x, y, z):
    l.tour(FER, [(.15, 0), (.15, .04), (.1, .08), (.09, .3), (.16, .36), (.165, .42), (.12, .47), (0, .49)], 14, (x, y, z))


def barque(l, teinte, long=4.4, large=1.5):
    """Barque à clins : coque par sections, bancs, rames."""
    n, k = 24, 15
    s = np.linspace(-1, 1, n)
    a = np.linspace(-1, 1, k)
    w = large / 2 * np.where(s < 0, 1 - .28 * s**2, 1 - np.abs(s) ** 2.6)
    w = np.maximum(w, .015)
    bas = -.24 + .30 * np.clip(s, 0, 1) ** 3 + .06 * s**2
    haut = .30 + .22 * np.clip(s, 0, 1) ** 2 + .05 * s**2
    peint = matiere("peint", teinte)
    for ep, sens in ((0., 1), (.03, -1)):
        S, A = np.meshgrid(np.arange(n), a, indexing="ij")
        arc = np.abs(A) ** 1.0 * np.pi / 2
        x = (w[S] - ep) * np.sign(A) * np.sin(arc) ** .8
        y = haut[S] - (haut[S] - bas[S] - ep) * np.maximum(np.cos(arc), 0) ** .75
        z = -s[S] * long / 2
        v = np.stack([x, y, z], -1).reshape(-1, 3)
        i = np.arange(n - 1)[:, None] * k + np.arange(k - 1)
        t = np.stack([np.stack([i, i + 1, i + k], -1), np.stack([i + 1, i + k + 1, i + k], -1)], 2).reshape(-1, 3)
        c = v[t].mean(1)
        nn = np.cross(v[t[:, 1]] - v[t[:, 0]], v[t[:, 2]] - v[t[:, 0]])
        if np.sum(nn[:, 1]) * sens > 0:
            t = t[:, ::-1]
        uv = np.stack([(S * long / n).ravel(), (A * 1.1).ravel()], 1)[:, ::-1]
        l.pose(peint if sens > 0 else matiere("bardage"), v, t, uv)
    # Tableau arrière et liston.
    a2 = np.linspace(-1, 1, 13)
    arr = np.stack([w[0] * np.sign(a2) * np.sin(np.abs(a2) * np.pi / 2) ** .8, haut[0] - (haut[0] - bas[0]) * np.cos(np.abs(a2) * np.pi / 2) ** .75, np.full(13, long / 2)], 1)
    c = np.vstack([[0, haut[0], long / 2], arr])
    for dz, ordre in ((0, 1), (-.03, -1)):
        l.pose(matiere("bardage"), c + [0, 0, dz], np.array([(0, i, i + 1) for i in range(1, 13)])[:, ::ordre], c[:, :2])
    for q in (-1, 1):
        l.tube(matiere("bardage"), np.stack([q * w, haut, -s * long / 2], 1), .028, 6)
    b = matiere("bardage")
    for z, i in ((1.25, 5), (.1, 11), (-1.0, 17)):
        l.boite(b, (-w[i] + .02, .12, z - .13), (w[i] - .02, .155, z + .13), .008, fil=0)
    # Plancher, au-dessus de la ligne d'eau.
    for i in range(4, 20):
        e = w[i] * .82
        l.boite(b, (-e, .045, -s[i] * long / 2 - long / n * .47), (e, .065, -s[i] * long / 2 + long / n * .47), .005, fil=0, c=(.7, .7, .7))
    for q in (-1, 1):
        l.tube(b, [(q * .3, .2, 1.5), (q * .42, .24, -1.0)], .021, 6)
        l.boite(b, (q * .43 - .07, .22, -1.75), (q * .43 + .07, .24, -1.0), .006, fil=2)


def ponton(g):
    x, z = PONTON
    l = Lieu(g, (x, 0, z))
    b, p = matiere("bardage"), matiere("planches")
    y, w, lg = .62, 1.9, 17.
    for k, a in enumerate(np.arange(-1.6, lg, .155)):
        f = ALEA.uniform(.72, 1.05)
        dx, dy = ALEA.uniform(-.025, .025), ALEA.uniform(-.004, .004)
        l.boite(p, (-w / 2 + dx, y - .045 + dy, -a - .147), (w / 2 + dx, y + dy, -a), .006, fil=0, c=(f, f, f))
    # Plate-forme en T au bout.
    for a in np.arange(0, 3.0, .155):
        f = ALEA.uniform(.72, 1.05)
        l.boite(p, (-3.1, y - .045, -lg - a - .147), (3.1, y, -lg - a), .006, fil=0, c=(f, f, f))
    for s in (-1, 1):
        l.boite(b, (s * .75 - .07, y - .24, -lg - 2.9), (s * .75 + .07, y - .045, 1.5), .01, fil=2, c=(.7, .7, .7))
        for a in [*np.arange(1.2, lg, 3.1), lg + .3, lg + 2.7]:
            xx = 2.9 if a > lg else w / 2 + .04
            h = y + (.75 if a > lg else ALEA.uniform(.25, .75))
            l.tour(matiere("ecorce"), [(.095, -4), (.092, h - .02), (.08, h), (0, h + .01)], 12, (s * xx, 0, -a))
    # Lanternes sur pieux, cordages.
    lampes = []
    for s, a in ((1, 7.4), (-1, 13.6), (1, lg + 2.7), (-1, lg + 2.7)):
        xx = s * (2.9 if a > lg else w / 2 + .04)
        l.tour(matiere("bardage"), [(.05, y), (.045, 2.15)], 8, (xx, 0, -a))
        lanterne(l, (xx, 2.15, -a), .95)
        lampes.append((xx, 2.35, -a, 900, 11))
    poser_lampes(l, lampes)
    corde = matiere("planches")
    t = np.linspace(0, 1, 9)
    for (xa, ya, za), (xb, yb, zb) in (((-.99, .9, -4.3), (-1.9, .33, -5.6)), ((-.99, .9, -10.5), (-2.0, .33, -10.0)), ((.99, .85, -10.5), (2.2, .33, -11.9))):
        c = np.stack([xa + (xb - xa) * t, ya + (yb - ya) * t - .5 * t * (1 - t), za + (zb - za) * t], 1)
        l.tube(corde, c, .014, 6)
    barque(l.sous((-1.95, .02, -7.6), .08), (.55, 1.1, 1.3))
    barque(l.sous((-2.1, .02, -12.6), -.1), (2.4, .55, .45), 4.0, 1.4)
    barque(l.sous((2.15, .02, -13.8), .06), (1.7, 1.7, 1.6), 4.8, 1.6)
    # Banc au bout, seau, caisse.
    m = l.sous((-1.6, y, -lg - 1.5), np.pi / 2)
    for i in range(4):
        m.boite(b, (-.8, .42, -.2 + i * .11), (.8, .45, -.105 + i * .11), .008, fil=0)
    for s in (-.65, .65):
        m.boite(b, (s - .04, 0, -.18), (s + .04, .42, .2), .01, fil=1)


def village():
    g = Glb()
    quai(g)
    # Première rangée, sur le quai ; seconde rangée, plus haute, rue du haut.
    # (u du milieu de la façade, v de la façade, modèle, orientation)
    for u, v, nom, a in ((6, 7.2, "cafe", 0), (15.2, 7.4, "maison_1", .03), (24.4, 7.2, "maison_3", -.02), (33.9, 7.5, "maison_4", .02),
                         (43.4, 7.2, "maison_2", 0), (53, 7.4, "maison_6", -.03),
                         (1.5, 25, "maison_5", .05), (11, 25.5, "maison_2", -.03), (20.5, 25, "maison_6", .04),
                         (41.5, 25.5, "maison_1", -.05), (50.5, 25, "maison_3", .03), (59.5, 25.6, "maison_5", 0),
                         (5.5, 40, "maison_4", .1), (15.5, 41, "chalet", -.1), (46, 40.5, "maison_6", .08), (56, 41, "chalet", .1)):
        f = dict(MAISONS[nom])
        f["graine"] += int(u * 10)
        maison(nom, lieu(g, u, v, a), **f)
    eglise("eglise", lieu(g, 31, 27.5))
    ponton(g)
    for i, u in enumerate((1.2, 9.5, 21.8, 30, 38.3, 46.6, 55)):
        lampadaire(g, u, 1.0, 2 if i % 2 else 1)
    for u, v in ((-3.6, 6.2), (19.9, 21), (37, 21), (47.5, 21), (6.3, 21), (28.5, 21)):
        lampadaire(g, u, v)
    # Terrasse du café et ses guirlandes.
    rouge = [TOILE_R, None, TOILE, None, TOILE_R, None]
    for i, (u, v) in enumerate(((2.3, 3.2), (4.6, 4.7), (6.9, 3.1), (9.0, 4.8), (10.9, 3.2), (2.0, 5.3))):
        table(g, u, v, rouge[i])
    pt = lambda u, v, y: (*[du_quai(u, v)[0], y, du_quai(u, v)[1]],)
    for u in (-.8, 12.6):
        x, z = du_quai(u, 2.2)
        Lieu(g, (x, Y_QUAI, z)).tour(matiere("bardage"), [(.07, 0), (.055, 3.9), (0, 3.93)], 8)
    guirlande(g, pt(-.8, 2.2, 4.8), pt(12.6, 2.2, 4.8), .8)
    for u0, u1 in ((-.8, 2.5), (5.9, 2.5), (5.9, 9.5), (12.6, 9.5)):
        guirlande(g, pt(u0, 2.2, 4.8 if u0 != 5.9 else 4.02), pt(u1, 7.1, 5.0), .35)
    for a, b in (((13.6, 1.0), (15, 7.3)), ((22, 1.0), (24, 7.1)), ((30.2, 1.0), (33, 7.3)), ((38.3, 1.), (43, 7.1)), ((46.6, 1.), (52, 7.2))):
        guirlande(g, pt(*a, 4.1), pt(*b, 5.2), .5, .6, 4)
    for u, v, a in ((13.5, 1.6, np.pi), (26, 1.6, np.pi), (35, 1.6, np.pi), (43, 1.6, np.pi), (28.7, 6.3, 0), (38.6, 6.4, 0)):
        banc(g, u, v, a)
    for u, v in ((-.4, 6.4), (12.1, 6.5), (11.4, 6.6), (18.6, 6.4), (29.4, 6.5), (19.9, 6.7), (39.2, 6.6), (47.9, 6.5), (57.6, 6.5), (21.2, 23.6), (36.4, 23.5)):
        tonneau(g, u, v, True, ALEA.uniform(.85, 1.1))
    for u, v, y, a in ((20.6, 6.2, 0, .3), (20.5, 6.25, .4, .8), (21.3, 6.4, 0, -.2), (16.3, .9, 0, .5), (15.6, 1.1, 0, 1.2)):
        caisse(g, u, v, y, a)
    q = lieu(g, 0, 0, np.pi, 0.)
    for u in np.arange(4.5, 61, 6.2):
        bollard(q, u, Y_QUAI + .05, .3)
    for u, t, a in ((25, (.6, 1.3, .8), .05), (31.5, (2.2, 1.4, .5), -.04), (48, (.5, .9, 1.9), .03)):
        barque(q.sous((u, .02, -1.2), np.pi / 2 + a), t)
    g.ecrire("village")
    (CACHE / "lampes.json").write_text(json.dumps(LAMPES))
    print(len(LAMPES), "lampes")


def chalet_loin():
    from textures import interieur
    g = Glb()
    l = Lieu(g)
    l.boite(matiere("crepi"), (-4, -3, -8), (4, 2.8, 0), .02)
    l.boite(matiere("bardage"), (-4.05, 2.8, -8.05), (4.05, 5.4, .05), .02)
    a = matiere("ardoise")
    l.faces(a, [[(-4.9, 4.9, 1.2), (-4.9, 4.9, -9), (0, 7.6, -9), (0, 7.6, 1.2)][::-1], [(4.9, 4.9, -9), (4.9, 4.9, 1.2), (0, 7.6, 1.2), (0, 7.6, -9)][::-1]])
    l.faces(matiere("bardage"), [[(-4, 5.4, .05), (4, 5.4, .05), (0, 7.5, .05), (0, 7.5, .05)], [(4, 5.4, -8.05), (-4, 5.4, -8.05), (0, 7.5, -8.05), (0, 7.5, -8.05)]])
    m = interieur(1, 5.)
    for x, y in ((-2.4, 1), (2.4, 1), (-2.4, 3.6), (0, 3.6), (2.4, 3.6)):
        v = np.array([(x - .6, y, .08), (x + .6, y, .08), (x + .6, y + 1.2, .08), (x - .6, y + 1.2, .08)])
        l.pose(m, v, [(0, 1, 2), (0, 2, 3)], [(0, 1), (1, 1), (1, 0), (0, 0)], np.tile([0, 0, 1.], (4, 1)))
    g.ecrire("chalet_loin")


if __name__ == "__main__":
    village()
    chalet_loin()
