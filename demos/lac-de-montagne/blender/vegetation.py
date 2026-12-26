"""Arbres, buissons, fleurs, touffes, roseaux et rochers. `python3 vegetation.py`."""

import numpy as np

from outils import Glb, bruit, fbm, lisse
from textures import decoupe, matiere


def tube(points, rayons, faces=10, metres=.9, tour=None):
    """Tube le long d'une ligne ; texture enroulée un nombre entier de fois."""
    p = np.asarray(points, float)
    d = np.gradient(p, axis=0)
    d /= np.maximum(np.linalg.norm(d, axis=1, keepdims=True), 1e-9)
    ref = np.eye(3)[[0, 2, 1]][np.argmin(np.abs(d[:, [0, 2, 1]]).max(0))]
    a = np.cross(d, ref)
    a /= np.linalg.norm(a, axis=1, keepdims=True)
    b = np.cross(d, a)
    t = np.linspace(0, 2 * np.pi, faces + 1)
    r = np.asarray(rayons, float)[:, None, None]
    n = np.cos(t)[None, :, None] * a[:, None] + np.sin(t)[None, :, None] * b[:, None]
    v = p[:, None] + r * n
    long = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
    tours = tour or max(1, round(2 * np.pi * rayons[0] / metres))
    uv = np.stack(np.broadcast_arrays(t[None] / (2 * np.pi) * tours, long[:, None] / metres), -1)
    k = faces + 1
    i = np.arange(len(p) - 1)[:, None] * k + np.arange(faces)[None]
    q = np.stack([np.stack([i, i + 1, i + k], -1), np.stack([i + 1, i + k + 1, i + k], -1)], 2).reshape(-1, 3)
    # Sens : normale vers l'extérieur.
    v0, v1, v2 = (v.reshape(-1, 3)[q[0][j]] for j in range(3))
    if np.dot(np.cross(v1 - v0, v2 - v0), n.reshape(-1, 3)[q[0][0]]) < 0:
        q = q[:, ::-1]
    return v.reshape(-1, 3), q, uv.reshape(-1, 2), n.reshape(-1, 3)


def carte(base, dos, cote, normale, long, large, segments=3, tombe=0., pli=.25):
    """Feuillage plat, plié en V le long de sa tige : `dos` va de la base à la pointe."""
    s = np.linspace(0, 1, segments + 1)
    axe = base + dos * (s * long)[:, None] + np.array([0, -1, 0]) * (tombe * long * s**2)[:, None]
    v, uv, n = [], [], []
    for u, e in ((0, -1), (.5, 0), (1, 1)):
        v.append(axe + cote * (e * large / 2) - normale * (abs(e) * pli * large / 2))
        uv.append(np.stack([np.full_like(s, u), 1 - s], 1))
        m = normale + cote * e * pli
        n.append(np.broadcast_to(m / np.linalg.norm(m), (len(s), 3)))
    k = segments + 1
    t = []
    for c in range(2):
        for i in range(segments):
            a, b = c * k + i, (c + 1) * k + i
            t += [(a, b, a + 1), (b, b + 1, a + 1)]
    return np.concatenate(v), np.array(t), np.concatenate(uv), np.concatenate(n)


def norme(v):
    return v / max(np.linalg.norm(v), 1e-9)


def epicea(nom, haut, graine, verticilles=26, par=7, sous=True):
    r = np.random.default_rng(graine)
    g = Glb()
    feuille = decoupe("b_epicea", 1024, cadre=(390, 40, 1680, 2010))
    y = np.linspace(-.3, haut, 14)
    ligne = np.stack([.12 * np.sin(y / 3 + graine), y, .1 * np.cos(y / 4 + graine)], 1)
    pied = .021 * haut
    g.ajouter(matiere("ecorce"), *_sans(tube(ligne, pied * (1 - .97 * np.clip(y / haut, 0, 1)) * (1 + .5 * np.exp(-np.clip(y, 0, 9) * 2.2)), 12)))
    base = .1 * haut
    # Cœur sombre : la masse des petits rameaux que les cartes ne montrent pas une à une.
    t = np.linspace(0, 2 * np.pi, 10)
    for f0, f1 in ((0, .3), (.22, .55), (.47, .78), (.7, .97)):
        y0, y1 = base + haut * .9 * f0, base + haut * .9 * f1
        r0 = .21 * haut * (1 - f0)**.78 * .5 * r.uniform(.8, 1.1, 10)
        r0[-1] = r0[0]
        axe = [np.interp(y1, y, ligne[:, k]) for k in (0, 2)]
        bas = np.stack([axe[0] + np.cos(t) * r0, y0 + r.uniform(-.2, .2, 10), axe[1] + np.sin(t) * r0], 1)
        cime = np.tile([axe[0], y1, axe[1]], (10, 1))
        nn = np.stack([np.cos(t), np.full(10, .3), np.sin(t)], 1)
        g.ajouter(feuille, np.concatenate([bas, cime]), [q for k in range(9) for q in ((k, k + 10, k + 1), (k + 1, k + 10, k + 11))],
                  np.concatenate([np.stack([np.linspace(.3, .7, 10), np.full(10, .85)], 1), np.stack([np.linspace(.42, .58, 10), np.full(10, .45)], 1)]),
                  np.concatenate([nn, nn]) / np.linalg.norm(nn[0]), np.full((20, 3), .34))
    for i in range(verticilles):
        f = i / (verticilles - 1)
        h = base + (haut * .985 - base) * f**.88
        long = (.21 * haut) * (1 - f)**.78 + .25
        n = max(4, round(par * (1 - .35 * f)))
        tour = r.random() * 6.28
        for k in range(n):
            a = tour + k / n * 6.283 + r.normal(0, .16)
            l = long * r.uniform(.72, 1.1)
            monte = -.32 + 1.05 * f + r.normal(0, .07)
            dehors = np.array([np.cos(a), 0, np.sin(a)])
            dos = norme(dehors + np.array([0, monte, 0]))
            cote = norme(np.cross(dos, [0, 1, 0]))
            haut_n = np.cross(cote, dos)
            o = np.array([np.interp(h, y, ligne[:, 0]), h + r.normal(0, .06), np.interp(h, y, ligne[:, 2])])
            ombre = .55 + .45 * f
            v, t, uv, nn = carte(o, dos, cote, haut_n, l, l * .74, 3, .16 * (1 - f), .22)
            loin = np.clip(np.linalg.norm((v - o)[:, [0, 2]], axis=1) / long, 0, 1)
            c = np.repeat((.45 + .55 * loin)[:, None], 3, 1) * (.8 + .2 * ombre) * r.uniform(.85, 1.1)
            nn = nn * .55 + norme(dehors + [0, .5, 0]) * .45
            g.ajouter(feuille, v, t, uv, nn / np.linalg.norm(nn, axis=1, keepdims=True), np.clip(c, 0, 1))
            if sous and l > 1.0:
                # Rameaux qui pendent de chaque côté de la grande branche.
                for e in (-1, 1):
                    q = o + dos * l * r.uniform(.3, .5)
                    d2 = norme(dos * .7 + cote * e * .75 + np.array([0, -.35, 0]))
                    c2 = norme(np.cross(d2, [0, 1, 0]))
                    v, t, uv, nn = carte(q, d2, c2, np.cross(c2, d2), l * .55, l * .42, 2, .2, .2)
                    nn = nn * .55 + norme(dehors + [0, .3, 0]) * .45
                    c = np.full((len(v), 3), .68 * r.uniform(.85, 1.1))
                    g.ajouter(feuille, v, t, uv, nn / np.linalg.norm(nn, axis=1, keepdims=True), c)
    for a in (0, 2.1, 4.2):
        d = norme(np.array([np.cos(a) * .12, 1, np.sin(a) * .12]))
        c = norme(np.cross(d, [np.sin(a), 0, np.cos(a)]))
        v, t, uv, nn = carte(np.array([ligne[-1][0], haut * .93, ligne[-1][2]]), d, c, np.cross(c, d), haut * .1, haut * .03, 1)
        nn = nn * .3 + np.array([0, .7, 0])
        g.ajouter(feuille, v, t, uv, nn / np.linalg.norm(nn, axis=1, keepdims=True))
    g.ecrire(nom)


def _sans(x):
    v, t, uv, n = x
    return v, t, uv, n


def feuillu(nom, haut, graine, ecorce="ecorce_bouleau", feuille="b_bouleau", large=.3, cartes=1.):
    """Arbre à feuilles : charpente récursive, bouquets de feuilles au bout des rameaux."""
    r = np.random.default_rng(graine)
    g = Glb()
    m = decoupe(feuille, 1024, cadre=(90, 120, 1980, 1990))
    centre = np.array([0, haut * .62, 0])
    bouts = []

    def pousser(p, d, long, ray, niveau):
        n = 6 if niveau == 0 else 4
        pts, dd = [p], d
        for _ in range(n):
            dd = norme(dd + r.normal(0, .09 + .05 * niveau, 3) + np.array([0, .05 - .05 * niveau, 0]))
            pts.append(pts[-1] + dd * long / n)
        pts = np.array(pts)
        s = np.linspace(0, 1, n + 1)
        rr = ray * (1 - (.72 if niveau == 0 else .8) * s)
        if niveau == 0:
            rr = rr * (1 + .55 * np.exp(-s * 14))
        if ray > .009:
            g.ajouter(matiere(ecorce), *tube(pts, rr, [10, 6, 4, 3][niveau], .8))
        if niveau >= 2:
            for q, k in ((pts[-1], 1.), (pts[2], .8)):
                bouts.append((q, dd, k))
        if niveau == 3:
            return
        enfants = [9, 5, 3][niveau]
        for k in range(enfants):
            u = r.uniform(.3, 1.) if niveau == 0 else r.uniform(.25, 1)
            q = np.array([np.interp(u, s, pts[:, j]) for j in range(3)])
            a = k * 2.4 + r.random()
            lat = np.array([np.cos(a), 0, np.sin(a)])
            e = norme(dd * (.75 if niveau == 0 else .6) + lat * .8 + np.array([0, .15, 0]))
            pousser(q, e, long * [.44, .52, .5][niveau] * r.uniform(.75, 1.15) * (1.2 - .45 * u if niveau == 0 else 1), np.interp(u, s, rr) * .55, niveau + 1)

    pousser(np.array([0, -.25, 0]), np.array([.04, 1, .02]), haut * .86, haut * .0125 + .02, 0)
    r.shuffle(bouts)
    for q, d, k in bouts[:int(len(bouts) * cartes)]:
        d = norme(d + r.normal(0, .5, 3) + np.array([0, -.25, 0]))
        c = norme(np.cross(d, r.normal(0, 1, 3)))
        nn = np.cross(c, d)
        l = haut * large * .36 * k * r.uniform(.75, 1.2)
        v, t, uv, nx = carte(q - d * l * .12, d, c, nn, l, l, 2, .15, .18)
        dehors = v - centre
        dehors /= np.maximum(np.linalg.norm(dehors, axis=1, keepdims=True), 1e-6)
        nx = nx * .4 + dehors * .6
        prof = np.clip(np.linalg.norm(q - centre) / (haut * .36), .35, 1)
        c3 = np.array([1, 1, r.uniform(.8, 1)]) * (.55 + .45 * prof) * r.uniform(.85, 1.1)
        g.ajouter(m, v, t, uv, nx / np.linalg.norm(nx, axis=1, keepdims=True), np.broadcast_to(np.clip(c3, 0, 1), (len(v), 3)))
    g.ecrire(nom)


def plante(nom, image, cadre, haut, large, plans=3, graine=0, groupe=1, rayon=0., teinte=(1, 1, 1), px=512):
    """Touffe : cartes croisées, un peu penchées ; `groupe` pieds dans un rayon."""
    r = np.random.default_rng(graine)
    g = Glb()
    m = decoupe(image, px, cadre=cadre)
    for _ in range(groupe):
        p = np.array([*(r.normal(0, rayon, 2) if rayon else (0, 0)), 0])[[0, 2, 1]]
        t0, s = r.random() * 6.28, r.uniform(.7, 1.15)
        for k in range(plans):
            a = t0 + k * np.pi / plans + r.normal(0, .15)
            c = np.array([np.cos(a), 0, np.sin(a)])
            d = norme(np.array([0, 1, 0]) + np.cross(c, [0, 1, 0]) * r.normal(0, .13))
            v, t, uv, n = carte(p - [0, .02, 0], d, c, np.cross(c, d), haut * s, large * s, 2, 0, .15)
            n = n * .35 + np.array([0, .65, 0])
            y = np.clip(v[:, 1:2] / haut, 0, 1)
            g.ajouter(m, v, t, uv, n / np.linalg.norm(n, axis=1, keepdims=True), np.array(teinte) * (.55 + .45 * y))
    g.ecrire(nom)


def fougere(nom, graine):
    r = np.random.default_rng(graine)
    g = Glb()
    m = decoupe("fougere", 1024, cadre=(280, 60, 1770, 1960))
    for k in range(11):
        a = k * 2.4 + r.normal(0, .2)
        d = norme(np.array([np.cos(a), r.uniform(.7, 1.5), np.sin(a)]))
        c = norme(np.cross(d, [0, 1, 0]))
        l = r.uniform(.6, .95)
        v, t, uv, n = carte(np.zeros(3), d, c, np.cross(c, d), l, l * .62, 5, .55, .15)
        g.ajouter(m, v, t, uv, n, np.full((len(v), 3), r.uniform(.75, 1)))
    g.ecrire(nom)


def icosphere(n):
    f = (1 + 5**.5) / 2
    v = np.array([(-1, f, 0), (1, f, 0), (-1, -f, 0), (1, -f, 0), (0, -1, f), (0, 1, f), (0, -1, -f), (0, 1, -f), (f, 0, -1), (f, 0, 1), (-f, 0, -1), (-f, 0, 1)], float)
    t = np.array([(0, 11, 5), (0, 5, 1), (0, 1, 7), (0, 7, 10), (0, 10, 11), (1, 5, 9), (5, 11, 4), (11, 10, 2), (10, 7, 6), (7, 1, 8), (3, 9, 4), (3, 4, 2), (3, 2, 6), (3, 6, 8), (3, 8, 9), (4, 9, 5), (2, 4, 11), (6, 2, 10), (8, 6, 7), (9, 8, 1)])
    v /= np.linalg.norm(v, axis=1, keepdims=True)
    for _ in range(n):
        e = np.sort(np.concatenate([t[:, [0, 1]], t[:, [1, 2]], t[:, [2, 0]]]), 1)
        u, inv = np.unique(e, axis=0, return_inverse=True)
        m = v[u].sum(1)
        m /= np.linalg.norm(m, axis=1, keepdims=True)
        a, b, c = (inv.ravel().reshape(3, -1) + len(v))
        v = np.concatenate([v, m])
        t = np.concatenate([np.stack(x, 1) for x in ((t[:, 0], a, c), (t[:, 1], b, a), (t[:, 2], c, b), (a, b, c))])
    return v, t


def bruit3(p, f, g):
    return (bruit(p[:, 0] * f + 3.1, p[:, 1] * f + p[:, 2] * f * .7, g) + bruit(p[:, 1] * f, p[:, 2] * f - p[:, 0] * f * .6, g + 1)
            + bruit(p[:, 2] * f + 9, p[:, 0] * f + p[:, 1] * f * .5, g + 2)) / 2


def rocher(nom, taille, graine, finesse=5, mousse=.5):
    """Bloc taillé par des plans de cassure, puis usé ; texture posée selon la face (boîte)."""
    r = np.random.default_rng(graine)
    v, t = icosphere(finesse)
    ray = np.full(len(v), 1.35)
    for _ in range(17):
        n = norme(r.normal(0, 1, 3) * [1, .8, 1])
        d = r.uniform(.72, 1.05)
        c = v @ n
        ray = np.minimum(ray, np.where(c > .05, d / np.maximum(c, .05), 9))
    p = v * ray[:, None]
    p *= 1 + .10 * bruit3(p, 1.6, graine)[:, None] + .05 * bruit3(p, 4., graine + 5)[:, None] + .022 * bruit3(p, 10., graine + 9)[:, None] + .01 * bruit3(p, 22, graine + 14)[:, None]
    p = p * np.asarray(taille) / 2
    p[:, 1] += taille[1] * .28
    g = Glb()
    m = matiere("granit")
    from outils import normales
    n = normales(p, t)
    fn = np.cross(p[t[:, 1]] - p[t[:, 0]], p[t[:, 2]] - p[t[:, 0]])
    axe = np.abs(fn).argmax(1)
    vert = np.array([.42, .5, .26])
    creux = lisse(-.6, .5, bruit3(p, 3 / taille[0] * 1.5, graine + 30)) * .35 + .65
    mo = lisse(.45, .85, n[:, 1] + .35 * bruit3(p, 2.2, graine + 40)) * mousse
    c = (np.ones(3) * creux[:, None]) * (1 - mo[:, None]) + vert * mo[:, None]
    sol = lisse(.35, -.05, p[:, 1])[:, None]
    c = c * (1 - .45 * sol)
    for k in range(3):
        s = t[axe == k]
        if not len(s):
            continue
        u, inv = np.unique(s, return_inverse=True)
        q = p[u]
        uv = np.stack([q[:, (k + 1) % 3 if k != 1 else 0], -q[:, 1] if k != 1 else q[:, 2]], 1) / m.metres
        if k == 0:
            uv[:, 0] = q[:, 2] / m.metres
        if k == 2:
            uv[:, 0] = q[:, 0] / m.metres
        g.ajouter(m, q, inv.reshape(-1, 3), uv, n[u], np.clip(c[u], 0, 1))
    g.ecrire(nom)


TOUT = {
    "epicea_1": lambda: epicea("epicea_1", 17, 1), "epicea_2": lambda: epicea("epicea_2", 13, 2, 22),
    "epicea_3": lambda: epicea("epicea_3", 21, 3, 30), "epicea_jeune": lambda: epicea("epicea_jeune", 4.2, 4, 13, 6),
    "epicea_loin": lambda: epicea("epicea_loin", 17, 5, 15, 5, sous=False),
    "bouleau_1": lambda: feuillu("bouleau_1", 11, 11), "bouleau_2": lambda: feuillu("bouleau_2", 8.5, 12),
    "buisson": lambda: feuillu("buisson", 2.1, 13, "ecorce", large=.62, cartes=.6),
    "tilleul": lambda: feuillu("tilleul", 9.5, 14, "ecorce", large=.36),
    "marguerites": lambda: plante("marguerites", "fleurs", (120, 40, 840, 1005), .52, .39, 3, 1, 3, .16),
    "lupins": lambda: plante("lupins", "fleurs", (1200, 40, 1900, 1005), .85, .6, 3, 2, 3, .22),
    "boutons_or": lambda: plante("boutons_or", "fleurs", (150, 1060, 850, 2045), .48, .35, 3, 3, 3, .18),
    "trefles": lambda: plante("trefles", "fleurs", (1150, 1060, 1850, 2045), .5, .36, 3, 4, 3, .15),
    "touffe_verte": lambda: plante("touffe_verte", "touffes", (40, 180, 990, 980), .42, .52, 3, 5, 4, .25),
    "touffe_graines": lambda: plante("touffe_graines", "touffes", (1080, 40, 1980, 980), .8, .76, 3, 6, 3, .25),
    "touffe_seche": lambda: plante("touffe_seche", "touffes", (60, 1120, 1000, 1990), .55, .6, 3, 7, 3, .22),
    "roseaux": lambda: plante("roseaux", "touffes", (1040, 1060, 1990, 1990), 1.35, 1.35, 3, 8, 5, .4),
    "fougere": lambda: fougere("fougere", 9),
    "rocher_1": lambda: rocher("rocher_1", (3.4, 2.4, 2.8), 21, 6), "rocher_2": lambda: rocher("rocher_2", (2.0, 1.3, 1.7), 22, 5),
    "rocher_3": lambda: rocher("rocher_3", (1.1, .7, .9), 23, 5, .3), "rocher_4": lambda: rocher("rocher_4", (.5, .32, .42), 24, 4, .1),
}

if __name__ == "__main__":
    import sys
    from concurrent.futures import ProcessPoolExecutor
    noms = sys.argv[1:] or list(TOUT)
    if len(noms) == 1:
        TOUT[noms[0]]()
    else:
        import subprocess
        from concurrent.futures import ThreadPoolExecutor
        with ThreadPoolExecutor(3) as e:
            for x in e.map(lambda n: subprocess.run([sys.executable, __file__, n], capture_output=True, text=True), noms):
                print(x.stdout.strip(), x.stderr[-600:])
