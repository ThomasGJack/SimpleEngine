"""Hauteur du sol, chemin et rive : une seule fonction, lue par tous les autres scripts.

Repère du moteur : X à l'est, Y en haut, Z au sud, mètres. Le lac est à Y = 0.
"""

import numpy as np

from outils import CACHE, bruit, fbm, lisse

LAC = (-8., -62., 78., 58.)          # centre X, Z et demi-axes
TERRASSE = .62                        # hauteur du pré, plat pour l'herbe du moteur
PONTON = (6.5, .0)                    # départ sur la rive, part vers le nord
# Sentier : traverse le pré d'ouest en est jusqu'au quai, avec une branche vers le ponton.
SENTIER = np.array([(-70, 16), (-42, 12.2), (-28, 11.2), (-14, 11.2), (-4, 10.4), (3, 7.8), (7.5, 4.4), (11, 2.2)], float)
# Quai : repère (u le long de l'eau, v vers les maisons), v = 0 au bord.
QUAI = (12., -1.)
E1 = np.array([.947, -.322])
E2 = np.array([.322, .947])
Y_QUAI = .95
BRANCHE = np.array([(4.0, 7.2), (5.9, 4.5), (6.5, 1.5), (6.5, -.5)], float)


def au_quai(x, z):
    dx, dz = x - QUAI[0], z - QUAI[1]
    return dx * E1[0] + dz * E1[1], dx * E2[0] + dz * E2[1]


def du_quai(u, v):
    return QUAI[0] + u * E1[0] + v * E2[0], QUAI[1] + u * E1[1] + v * E2[1]


def y_village(v):
    """Hauteur des sols du village : plat au bord, puis la rue du haut monte."""
    return Y_QUAI + .11 * np.clip(v - 17, 0, 60)


def rive(x, z):
    """Distance signée à la rive (m), négative dans l'eau."""
    cx, cz, a, b = LAC
    dx, dz = (x - cx) / a, (z - cz) / b
    r = np.sqrt(dx * dx + dz * dz) + 1e-9
    d = (r - 1) * np.sqrt((a * dx / r) ** 2 + (b * dz / r) ** 2)
    return d + 5.5 * bruit(x / 27, z / 27, 5) + 1.6 * bruit(x / 8, z / 8, 6) + .35 * bruit(x / 2.2, z / 2.2, 7)


def distance(x, z, ligne):
    best = np.full(np.shape(x), 1e9)
    for (ax, az), (bx, bz) in zip(ligne[:-1], ligne[1:]):
        t = np.clip(((x - ax) * (bx - ax) + (z - az) * (bz - az)) / ((bx - ax) ** 2 + (bz - az) ** 2), 0, 1)
        best = np.minimum(best, np.hypot(x - ax - t * (bx - ax), z - az - t * (bz - az)))
    return best


def sentier(x, z):
    """Part du sentier (0 à 1)."""
    bord = .22 * bruit(x / 1.3, z / 1.3, 31) + .1 * bruit(x / .4, z / .4, 32)
    a = distance(x, z, SENTIER) + bord
    b = distance(x, z, BRANCHE) + bord
    return np.maximum(1 - lisse(.5, 1.0, a), 1 - lisse(.4, .85, b))


def hauteur(x, z, detail=True):
    d = rive(x, z)
    berge = np.where(d < 0, np.maximum(.16 * d, -7 + .02 * d), 0.)
    plage = TERRASSE * lisse(0., 5.5, d) + .02 * np.clip(d, 0, 2)
    # Au-delà du pré, le terrain monte vers la forêt, plus vite à l'est et au nord.
    loin = np.clip(np.hypot((x + 6) * .95, np.minimum(z + 62, 0) * .9 + np.maximum(z - 8, 0) * 1.25) - 38, 0, None)
    d2 = np.clip(d - 4, 0, None)
    monte = 70 * (1 - np.exp(-np.minimum(loin, d2) / 70))
    pente = .085 * monte + .00115 * monte**2
    collines = (6 * fbm(x / 90, z / 90, 4, 11) + 1.2 * fbm(x / 21, z / 21, 3, 12)) * lisse(4, 60, monte)
    h = berge + plage + pente + collines
    u, v = au_quai(x, z)
    dedans = lisse(-7, -1, u) * (1 - lisse(62, 72, u)) * (1 - lisse(42, 56, v))
    cible = y_village(v) - .12
    h = np.where(v > .3, h + (cible - h) * dedans, h)
    # Devant le mur du quai, le fond du lac est creusé ; l'eau vient toucher la pierre.
    devant = lisse(-3., -.2, u) * (1 - lisse(61, 65, u)) * lisse(-9, -3, v)
    h = np.where(v <= .3, h + (np.minimum(h, -1.9) - h) * devant, h)
    if detail:
        h = h - .05 * sentier(x, z) + .022 * bruit(x / 1.7, z / 1.7, 21) * lisse(.5, 4, d) \
            + .07 * bruit(x / 3, z / 3, 22) * lisse(.0, -3., d)
    return h


def montagnes(n=1024, cote=9600.):
    """Relief lointain creusé par les rivières (loi d'incision), en cache.

    Le lac et la vallée qui en sort restent au niveau 0 : toutes les rivières y descendent."""
    f = CACHE / f"montagnes_{n}.npy"
    if f.exists():
        return np.load(f), cote
    import fastscapelib as fs
    from scipy.ndimage import gaussian_filter, zoom
    m = n // 2
    x = (np.arange(m) / (m - 1) - .5) * cote
    X, Z = np.meshgrid(x, x)
    # Le fond de vallée serpente du lac vers le sud-ouest.
    cours = [(0, 0), (-500, 650), (-1500, 900), (-2400, 1900), (-3500, 2300), (-4900, 3600)]
    creux = np.minimum(np.hypot(X, Z) - 430, distance(X, Z, cours) - 190) + 170 * fbm(X / 600, Z / 600, 3, 46)
    etat = np.full((m, m), fs.NodeStatus.CORE.value, np.uint8)
    etat[creux < 0] = fs.NodeStatus.FIXED_VALUE.value
    etat[[0, -1]] = etat[:, [0, -1]] = fs.NodeStatus.FIXED_VALUE.value
    grid = fs.RasterGrid([m, m], [cote / (m - 1)] * 2, fs.NodeStatus.FIXED_VALUE)
    flow = fs.FlowGraph(grid, [fs.SingleFlowRouter(), fs.MSTSinkResolver(), fs.MultiFlowRouter(1.1)])
    flow.base_levels = list(np.flatnonzero(etat.ravel() == fs.NodeStatus.FIXED_VALUE.value))
    # Le soulèvement : des massifs séparés, plus hauts au nord.
    massifs = .55 + .9 * fbm(X / 1900 + 3.1, Z / 1900, 3, 41)
    nord = .7 + .45 * lisse(1500, -2500, Z)
    souleve = 1.15e-3 * np.clip(massifs, .12, 1.4) * nord * lisse(0, 520, creux)
    k = 2.0e-5 * (1 + .55 * fbm(X / 500, Z / 700, 4, 44))
    spl = fs.SPLEroder(flow, k, .45, 1., 1e-3)
    dif = fs.DiffusionADIEroder(grid, .03)
    h = np.random.default_rng(4).random((m, m)) * 8 + 40 * np.clip(fbm(X / 700, Z / 700, 5, 45) + .3, 0, 1)
    h[creux < 0] = 0
    dt = 1.5e4
    for i in range(150):
        s = h + souleve * dt
        s[creux < 0] = 0
        flow.update_routes(s)
        e1 = spl.erode(s, flow.accumulate(1.), dt)
        h = s - e1 - dif.erode(s - e1, dt)
        # Éboulement : aucune pente ne tient au-delà d'environ 48°.
        if i % 3 == 2:
            lim = 1.1 * cote / (m - 1)
            for ax in (0, 1):
                d = np.diff(h, axis=ax)
                trop = np.clip(np.abs(d) - lim, 0, None) * np.sign(d) * .35
                p = [(0, 0), (0, 0)]
                p[ax] = (0, 1)
                q = [(0, 0), (0, 0)]
                q[ax] = (1, 0)
                h = h + np.pad(trop, p) - np.pad(trop, q)
    h = zoom(gaussian_filter(h, .6), n / m, order=3, grid_mode=True, mode="nearest")
    # Seconde passe, deux fois plus fine : ravines et arêtes.
    grid = fs.RasterGrid([n, n], [cote / (n - 1)] * 2, fs.NodeStatus.FIXED_VALUE)
    flow = fs.FlowGraph(grid, [fs.SingleFlowRouter(), fs.MSTSinkResolver(), fs.MultiFlowRouter(1.1)])
    bas = zoom((creux < 0).astype(np.float32), n / m, order=1, grid_mode=True, mode="nearest") > .5
    flow.base_levels = list(np.flatnonzero(bas.ravel()))
    x = (np.arange(n) / (n - 1) - .5) * cote
    X, Z = np.meshgrid(x, x)
    spl = fs.SPLEroder(flow, 5.5e-5 * (1 + .7 * fbm(X / 260, Z / 260, 4, 49)), .42, 1., 1e-3)
    dif = fs.DiffusionADIEroder(grid, .004)
    h += 14 * fbm(X / 120, Z / 120, 5, 50) * lisse(5, 90, h)
    for _ in range(14):
        flow.update_routes(h)
        h = h - spl.erode(h, flow.accumulate(1.), 4e3)
        h = h - dif.erode(h, 4e3)
    # Bancs et arêtes de roche, d'autant plus marqués que la pente est forte.
    x = (np.arange(n) / (n - 1) - .5) * cote
    X, Z = np.meshgrid(x, x)
    gz, gx = np.gradient(h, cote / (n - 1))
    pente = lisse(.35, 1., np.hypot(gx, gz))
    crete = 1 - 2 * np.abs(fbm(X / 170 + .15 * h / 50, Z / 170, 5, 47, gain=.55))
    h = h + pente * (20 * (crete - .6) + 5 * np.sin(h / 14 + 3 * fbm(X / 300, Z / 300, 3, 48)))
    np.save(f, h.astype(np.float32))
    return h.astype(np.float32), cote


COTE = 7700.                          # largeur du relief lointain une fois posé
CENTRE = (60., -40.)
PLUS_HAUT = 1.35


def sol(x, z, detail=True):
    """Hauteur finale : le bord du lac, puis les montagnes à partir de 200 m."""
    from scipy.ndimage import map_coordinates
    m, _ = montagnes()
    n = m.shape[0]
    x, z = np.asarray(x, float), np.asarray(z, float)
    i = (np.stack([z - CENTRE[1], x - CENTRE[0]]) / COTE + .5) * (n - 1)
    loin = map_coordinates(m, i.reshape(2, -1), order=1, mode="nearest").reshape(x.shape) * PLUS_HAUT
    w = lisse(150, 330, np.hypot(x - LAC[0], z - LAC[1]))
    return hauteur(x, z, detail) + (loin + 3) * w


if __name__ == "__main__":
    import time
    from PIL import Image
    t = time.time()
    h, cote = montagnes(1024)
    print(time.time() - t, h.min(), h.max(), np.percentile(h, [5, 50, 95]))
    p = cote / (h.shape[0] - 1)
    gy, gx = np.gradient(h, p)
    o = (1 + gx * .8 + gy * .5) / np.sqrt(1 + gx**2 + gy**2) / 1.4
    Image.fromarray(np.uint8(np.clip(o * 200, 0, 255))).save("cache/montagnes.png")
    print("pente max", np.degrees(np.arctan(np.percentile(np.hypot(gx, gy), [50, 90, 99]))))
