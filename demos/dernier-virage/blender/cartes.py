"""Cartes des voitures, calculées avec numpy : grains, tissages, pneu, plaque et écran de bord."""

import math

import bpy
import numpy as np


def image(name, pixels, color=False):
    """Image Blender à partir d'un tableau (lignes du haut vers le bas), incluse dans le fichier."""
    h, w = pixels.shape[:2]
    im = bpy.data.images.new(name, w, h, alpha=False, is_data=not color)
    rgba = np.ones((h, w, 4), np.float32)
    rgba[..., :3] = np.clip(pixels[::-1], 0, 1)
    im.pixels.foreach_set(rgba.ravel())
    im.file_format = "PNG"
    im.pack()
    return im


def flou(a, n):
    for _ in range(n):
        a = (a * 2 + np.roll(a, 1, 0) + np.roll(a, -1, 0) + np.roll(a, 1, 1) + np.roll(a, -1, 1)) / 6
    return a


def relief(height, k):
    """Carte de normales (OpenGL, +Y vers le haut) d'une hauteur en pixels."""
    gx = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) * .5 * k
    gy = (np.roll(height, 1, 0) - np.roll(height, -1, 0)) * .5 * k
    n = np.dstack([-gx, -gy, np.ones_like(height)])
    return n / np.linalg.norm(n, axis=2, keepdims=True) * .5 + .5


def bruit(size, n, seed):
    a = flou(np.random.default_rng(seed).random((size, size)), n)
    return (a - a.min()) / (a.max() - a.min())


def cellules(size, count, seed):
    """Distance au bord des cellules (Voronoï répétable) : le grain d'un cuir."""
    rng = np.random.default_rng(seed)
    side = int(math.sqrt(count))
    gx, gy = np.meshgrid(np.arange(side), np.arange(side))
    p = (np.stack([gx, gy], -1).reshape(-1, 2) + rng.random((side * side, 2)) * .9) / side
    y, x = np.mgrid[0:size, 0:size] / size
    a = np.full((size, size), 9.0)
    b = a.copy()
    for px, py in p:
        d = np.hypot((x - px + .5) % 1 - .5, (y - py + .5) % 1 - .5)
        b = np.where(d < a, a, np.minimum(b, d))
        a = np.minimum(a, d)
    return (b - a) * side


def cuir():
    c = np.clip(cellules(256, 484, 4) * 2.2, 0, 1)
    return relief(flou(c, 2) + bruit(256, 1, 5) * .15, 1.5)


def grain():
    c = np.clip(cellules(256, 900, 9) * 1.8, 0, 1)
    return relief(flou(c, 1), .9)


def tissu():
    """Armure toile, un fil sur deux au-dessus."""
    s = 256
    y, x = np.mgrid[0:s, 0:s] / s * 16
    warp = np.abs(np.sin(np.pi * x)) * (.6 + .4 * np.cos(np.pi * (y + np.floor(x))))
    weft = np.abs(np.sin(np.pi * y)) * (.6 - .4 * np.cos(np.pi * (x + np.floor(y))))
    return relief(np.maximum(warp, weft) * 3 + bruit(s, 1, 3) * .5, 1.1)


def velours():
    return relief(bruit(256, 1, 21) * 3.5, 1.0)


def paillettes():
    return relief(bruit(256, 1, 13), 1.0)


def carbone():
    """Sergé 2 × 2 : couleur et relief."""
    s, n = 256, 8
    y, x = np.mgrid[0:s, 0:s] / s * n
    over = (np.floor(x) + np.floor(y)) % 4 < 2
    across = np.where(over, y % 1, x % 1)
    fibre = .5 + .5 * np.sin(np.where(over, y, x) * 2 * np.pi * 6)
    bump = np.sin(np.pi * across)
    shade = ((np.where(over, .030, .012) * (.65 + .5 * bump) + .004 * fibre) * .6)[..., None]
    return shade ** (1 / 2.2) * np.array([1, 1.01, 1.04]), relief(bump * 6 + fibre * .6, .55)


def remplir(target, verts, faces, color, box, scale=1.0):
    """Peint des triangles 2D (repère centré, y vers le haut) dans une image ; bords adoucis.

    `box` = (largeur, hauteur) de l'image en unités du dessin.
    """
    h, w = target.shape[:2]
    over = 3
    p = np.array([(v[0], v[1]) for v in verts], float) * scale
    p = np.stack([(p[:, 0] / box[0] + .5) * w, (.5 - p[:, 1] / box[1]) * h], 1)
    lo = np.maximum(np.floor(p.min(0)).astype(int) - 1, 0)
    hi = np.minimum(np.ceil(p.max(0)).astype(int) + 1, (w, h))
    if (hi <= lo).any():
        return
    sw, sh = hi - lo
    mask = np.zeros((sh * over, sw * over), bool)
    q = (p - lo) * over
    for f in faces:
        for i in range(1, len(f) - 1):
            a, b, c = q[f[0]], q[f[i]], q[f[i + 1]]
            t0 = np.maximum(np.floor(np.minimum(np.minimum(a, b), c)).astype(int), 0)
            t1 = np.minimum(np.ceil(np.maximum(np.maximum(a, b), c)).astype(int) + 1, (sw * over, sh * over))
            if (t1 <= t0).any():
                continue
            yy, xx = np.mgrid[t0[1]:t1[1], t0[0]:t1[0]] + .5
            e = [(v[0] - u[0]) * (yy - u[1]) - (v[1] - u[1]) * (xx - u[0]) for u, v in ((a, b), (b, c), (c, a))]
            hit = (e[0] >= 0) & (e[1] >= 0) & (e[2] >= 0) | (e[0] <= 0) & (e[1] <= 0) & (e[2] <= 0)
            mask[t0[1]:t1[1], t0[0]:t1[0]] |= hit
    cover = mask.reshape(sh, over, sw, over).mean((1, 3))
    zone = target[lo[1]:hi[1], lo[0]:hi[0]]
    if target.ndim == 3:
        zone[:] = zone * (1 - cover[..., None]) + np.array(color) * cover[..., None]
    else:
        zone[:] = zone * (1 - cover) + color * cover


def pneu(texte, motif):
    """Relief d'un huitième de tour : u autour, v du talon intérieur au talon extérieur.

    La bande de roulement occupe v de 0,30 à 0,70 ; le reste, ce sont les flancs.
    """
    h, w = 512, 512
    y, x = np.mgrid[0:h, 0:w]
    v, u = 1 - (y + .5) / h, (x + .5) / w
    m = np.abs(v - .5) / .2  # 0 au milieu, 1 à l'épaule
    height = np.ones((h, w))
    if motif == "sport":  # pavés en flèche
        phase = (u * 4 + m * .55) % 1
        cut = (np.abs(phase - .5) < .045) & (m > .16)
        fine = (np.abs((u * 8 + m * .55 + .25) % 1 - .5) < .03) & (m > .62)
    elif motif == "large":  # gros pavés décalés
        phase = (u * 4 + np.where(v > .5, .5, 0) + m * .15) % 1
        cut = (np.abs(phase - .5) < .06) & (m > .12)
        fine = (np.abs((u * 12) % 1 - .5) < .05) & (m > .45) & (m < .75)
    else:  # route : lamelles fines
        phase = (u * 6 + np.where(v > .5, .3, 0) + m * .3) % 1
        cut = (np.abs(phase - .5) < .035) & (m > .2)
        fine = np.abs((u * 24 + m * .4) % 1 - .5) < .07
    height[(cut | fine) & (m < 1.12)] = 0
    # Flanc : filets et stries, puis le texte.
    side = m > 1.2
    height[side] = .35
    for r in (1.32, 2.28, 2.42):
        height[np.abs(m - r) < .02] = .75
    rib = (m > 1.24) & (m < 1.3) | (m > 2.3) & (m < 2.4)
    height[rib & (np.sin(u * np.pi * 2 * 40) > 0)] = .6
    verts, faces = texte
    for sign in (1, -1):
        band = np.zeros((h, w))
        pts = [(p[0] * sign, p[1] * sign) for p in verts]
        remplir(band, pts, faces, 1.0, (1, 1))
        shift = int(round(-sign * 1.82 * .2 * h))
        height = np.maximum(height, np.roll(band, shift, 0) * .95)
    return relief(flou(height, 1), 3.2)


def bois():
    """Placage sombre à pores ouverts : couleur et relief."""
    s = 256
    y, x = np.mgrid[0:s, 0:s] / s
    wave = bruit(s, 40, 31)
    rings = .5 + .5 * np.sin((y * 9 + wave * 2.2) * 2 * np.pi)
    pores = np.random.default_rng(8).random((s, s))
    for _ in range(12):
        pores = (pores + np.roll(pores, 1, 1) + np.roll(pores, -1, 1)) / 3
    pores = (pores - pores.min()) / (pores.max() - pores.min())
    tone = (.35 + .4 * rings + .35 * pores)[..., None]
    return np.array([.36, .235, .15]) * tone + .02, relief(pores * 3, .6)


def alu():
    """Aluminium brossé : stries le long de u."""
    a = np.random.default_rng(17).random((256, 256))
    for _ in range(30):
        a = (a + np.roll(a, 1, 1) + np.roll(a, -1, 1)) / 3
    a = (a - a.min()) / (a.max() - a.min())
    return relief(a * 2.5, .5)


# --- Dessins propres à chaque voiture ---
PLAQUES = {"orvane": "ORV-412-DV", "molosse": "MOL-860-DV", "lisiere": "LIS-207-DV"}


def _trace(target, points, wide, color, box):
    """Ligne brisée épaisse, joints ronds."""
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        d = math.hypot(x1 - x0, y1 - y0) or 1
        nx, ny = -(y1 - y0) / d * wide / 2, (x1 - x0) / d * wide / 2
        remplir(target, [(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)], [(0, 1, 2, 3)], color, box)
    for x, y in points:
        _disque(target, x, y, wide / 2, color, box)


def _disque(target, x, y, r, color, box, n=20):
    pts = [(x + r * math.cos(2 * math.pi * k / n), y + r * math.sin(2 * math.pi * k / n)) for k in range(n)]
    remplir(target, pts, [tuple(range(n))], color, box)


def _cadre(target, x0, y0, x1, y1, color, box):
    remplir(target, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)], [(0, 1, 2, 3)], color, box)


def _mot(target, texte, body, size, x, y, color, box, spacing=1.0):
    verts, faces = texte(body, size, 0, None, spacing, 3)
    remplir(target, [(p[0] + x, p[1] + y) for p in verts], faces, color, box)


def plaque(name, texte):
    """Plaque générique inventée : fond blanc cassé, liseré et caractères noirs."""
    box = (520, 110)
    a = np.ones((108, 512, 3)) * np.array([.86, .86, .83])
    ink = (.03, .03, .035)
    _cadre(a, -254, -49, 254, 49, ink, box)
    _cadre(a, -250, -45, 250, 45, (.86, .86, .83), box)
    _mot(a, texte, PLAQUES[name], 82, 0, 0, ink, box, 1.0)
    return a


def ecran(texte, accent):
    """Interface inventée : carte du col à gauche, conduite et musique à droite."""
    box = (512, 256)
    a = np.ones((256, 512, 3)) * np.array([.012, .016, .022])
    accent = np.clip(np.array(accent), 0, 1) ** (1 / 2.2)
    white, grey, dim = (.92, .95, .98), (.46, .50, .55), (.13, .16, .19)
    yy, xx = np.mgrid[0:256, 0:512]
    # Relief du fond de carte, par courbes de niveau.
    h = np.sin(xx / 47 + 1.3 * np.sin(yy / 39)) + np.cos(yy / 31 + .9 * np.sin(xx / 58))
    level = np.abs((h * 3.2) % 1 - .5)
    zone = (xx < 300) & (yy > 34)
    a[zone] = np.array([.030, .042, .050]) + (h[zone, None] + 2) * .008
    a[zone & (level < .045)] = (.075, .105, .115)
    route = [(-250, -112), (-205, -84), (-196, -40), (-222, -4), (-196, 26), (-146, 18), (-124, -18), (-84, -34), (-52, -4), (-66, 38), (-104, 60), (-98, 82), (-40, 86), (22, 62)]
    pts = []
    for i in range(len(route) - 1):
        p = [route[min(max(i + d, 0), len(route) - 1)] for d in (-1, 0, 1, 2)]
        for q in range(8):
            t = q / 8
            pts.append(tuple(.5 * (2 * p[1][k] + (p[2][k] - p[0][k]) * t + (2 * p[0][k] - 5 * p[1][k] + 4 * p[2][k] - p[3][k]) * t * t
                                   + (3 * p[1][k] - p[0][k] - 3 * p[2][k] + p[3][k]) * t**3) for k in (0, 1)))
    _trace(a, pts, 11, (.20, .24, .27), box)
    _trace(a, pts[:62], 6, accent, box)
    x, y = pts[61]
    _disque(a, x, y, 11, (.02, .03, .04), box)
    _disque(a, x, y, 8, white, box)
    _mot(a, texte, "COL 1,2 km", 17, -196, 70, white, box)
    # Barre du haut.
    _cadre(a, -256, 94, 256, 128, (.020, .026, .034), box)
    _mot(a, texte, "19:42", 21, -218, 111, white, box)
    _mot(a, texte, "12 °C", 17, 220, 111, grey, box)
    for k in range(4):
        _cadre(a, 150 + 8 * k, 104, 155 + 8 * k, 109 + 4 * k, white if k < 3 else dim, box)
    # Carte de droite : lecture en cours.
    _cadre(a, 56, -120, 248, 84, (.034, .042, .052), box)
    _cadre(a, 68, 6, 236, 72, tuple(accent * .32), box)
    for k in range(28):
        tall = 6 + 22 * abs(math.sin(k * 1.7) * math.cos(k * .63))
        _cadre(a, 75 + 5.6 * k, 39 - tall, 78 + 5.6 * k, 39 + tall, tuple(accent), box)
    _mot(a, texte, "Dernier virage", 19, 152, -14, white, box)
    _mot(a, texte, "Radio du col", 15, 152, -36, grey, box)
    _cadre(a, 72, -57, 232, -54, dim, box)
    _cadre(a, 72, -57, 160, -54, tuple(accent), box)
    remplir(a, [(143, -100), (143, -72), (166, -86)], [(0, 1, 2)], white, box)
    for s in (-1, 1):
        remplir(a, [(152 + s * 40, -97), (152 + s * 40, -75), (152 + s * 56, -86)], [(0, 1, 2)], grey, box)
        _cadre(a, 152 + s * 58 - 1.5, -97, 152 + s * 58 + 1.5, -75, grey, box)
    return a
