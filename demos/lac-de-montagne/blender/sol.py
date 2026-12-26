"""Le sol : deux dalles fines sous le trajet de la caméra, le tour du lac, les montagnes.
`python3 sol.py [pres|tour|montagnes]`."""

import subprocess
import sys

import numpy as np
from scipy.ndimage import gaussian_filter, map_coordinates

from outils import CACHE, Glb, Matiere, bruit, fbm, lisse, octets
from relief import CENTRE, COTE, PLUS_HAUT, au_quai, montagnes, rive, sentier, sol
from textures import FICHES, brute, hauteur_de

DALLES = {"sol_ouest": (-40., 0.), "sol_est": (-12., 0.)}    # coin (x, z), côté 28 m
COTE_DALLE = 28.
TOUR = (-256., -290., 512.)                                      # coin et côté du tour du lac


def echantillon(im, x, z, metres, angle=0.):
    """Lit une image qui se répète, tournée de `angle`, au plus fin."""
    c, s = np.cos(angle), np.sin(angle)
    n = im.shape[0]
    u, v = (x * c + z * s) / metres * n, (-x * s + z * c) / metres * n
    ui, vi = np.floor(u).astype(np.int32), np.floor(v).astype(np.int32)
    fu, fv = (u - ui).astype(np.float32), (v - vi).astype(np.float32)
    if im.ndim == 3:
        fu, fv = fu[..., None], fv[..., None]
    a, b = ui % n, vi % n
    a1, b1 = (a + 1) % n, (b + 1) % n
    return (im[b, a] * (1 - fu) + im[b, a1] * fu) * (1 - fv) + (im[b1, a] * (1 - fu) + im[b1, a1] * fu) * fv


def couche(nom, x, z, graine):
    """Une matière sans répétition visible : deux poses tournées, mêlées par taches."""
    metres = FICHES[nom][0]
    t = FICHES[nom][1]
    im, h = brute(nom, t).astype(np.float32) / 255, hauteur_de(nom, t).astype(np.float32)
    w = lisse(-.12, .12, bruit(x / 1.9, z / 1.9, graine) + .25 * bruit(x / .35, z / .35, graine + 1)).astype(np.float32)
    ha, hb = echantillon(h, x, z, metres, .4), echantillon(h, x + 7.3, z + 2.1, metres * 1.13, 2.2)
    w = lisse(.35, .65, w + .5 * (hb - ha)).astype(np.float32)
    c = echantillon(im, x, z, metres, .4) * (1 - w[..., None]) + echantillon(im, x + 7.3, z + 2.1, metres * 1.13, 2.2) * w[..., None]
    return c, ha * (1 - w) + hb * w


def poids(x, z):
    """Part de chaque sol : pré, sentier, galets, sous-bois."""
    d = rive(x, z)
    s = sentier(x, z)
    g = 1 - lisse(1.4, 3.6, d + .9 * bruit(x / 1.7, z / 1.7, 81))
    u, v = au_quai(x, z)
    village = lisse(-6, -3, u) * (1 - lisse(62, 65, u)) * lisse(0, 1.5, v) * (1 - lisse(46, 54, v))
    pre = np.clip(lisse(66, 40, np.hypot(x + 28, (z - 16) * 1.3)) + village, 0, 1)
    b = (1 - pre) * lisse(6, 12, d)
    return np.stack([np.ones_like(d), s * 1.4, g * 1.6, b * 1.3], -1).astype(np.float32), d


NOMS = ("pre", "sentier", "galets", "sousbois")
CREUX = np.array([.03, .02, .05, .035], np.float32)
RUGUEUX = np.array([.92, .9, .72, .92], np.float32)


def peindre(x, z, force=1.):
    """Couleur, hauteur fine (m) et rugosité de chaque point."""
    p, d = poids(x, z)
    cs, hs = zip(*(couche(n, x, z, 90 + 5 * i) for i, n in enumerate(NOMS)))
    h = np.stack(hs, -1)
    # Le plus haut l'emporte : les cailloux percent la terre au lieu de fondre.
    q = p + h * .55 * (p > .02)
    q[..., 0] -= np.max(p[..., 1:], -1) * 1.15
    m = q.max(-1, keepdims=True) - .16
    w = np.maximum(q - m, 0)
    w /= w.sum(-1, keepdims=True)
    c = sum(w[..., i:i + 1] * cs[i] for i in range(4))
    hh = (w * h * CREUX).sum(-1)
    r = (w * RUGUEUX).sum(-1)
    grand = .5 + .5 * np.clip(bruit(x / 6.5, z / 6.5, 85) + .5 * bruit(x / 2.1, z / 2.1, 86), -1, 1)
    c = c * (.82 + .3 * grand[..., None])
    mouille = 1 - lisse(.0, .55, d + .15 * bruit(x / .6, z / .6, 87))
    c = c * (1 - .5 * mouille[..., None])
    r = r * (1 - .72 * mouille)
    return c, hh, r


def normale(h, pas):
    gy, gx = np.gradient(h, pas)
    n = np.stack([-gx, -gy, np.ones_like(h)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return octets(n * .5 + .5)


def maillage(x0, z0, cote, n, fonction, trou=None, jupe=0.):
    a = np.linspace(0, 1, n + 1)
    U, V = np.meshgrid(a, a)
    X, Z = x0 + U * cote, z0 + V * cote
    Y = fonction(X, Z)
    e = cote / n * .5
    nx, nz = fonction(X - e, Z) - fonction(X + e, Z), fonction(X, Z - e) - fonction(X, Z + e)
    N = np.stack([nx, np.full_like(nx, 2 * e), nz], -1)
    N /= np.linalg.norm(N, axis=-1, keepdims=True)
    if jupe:
        for s in (np.s_[0], np.s_[-1], np.s_[:, 0], np.s_[:, -1]):
            Y[s] -= jupe
    k = n + 1
    i = (np.arange(n)[:, None] * k + np.arange(n)).ravel()
    if trou is not None:
        cx, cz = (X[:-1, :-1] + cote / n / 2).ravel(), (Z[:-1, :-1] + cote / n / 2).ravel()
        i = i[~trou(cx, cz)]
    t = np.stack([np.stack([i, i + k, i + 1], -1), np.stack([i + 1, i + k, i + k + 1], -1)], 1).reshape(-1, 3)
    v = np.stack([X, Y, Z], -1).reshape(-1, 3)
    uv = np.stack([U, V], -1).reshape(-1, 2)
    N = N.reshape(-1, 3)
    if trou is not None:
        garde, inv = np.unique(t, return_inverse=True)
        v, uv, N, t = v[garde], uv[garde], N[garde], inv.reshape(-1, 3)
    return v, t, uv, N


def dalle(nom, n=4096):
    x0, z0 = DALLES[nom]
    pas = COTE_DALLE / n
    a = (np.arange(n) + .5) * pas
    c, h, r = np.empty((n, n, 3), np.uint8), np.empty((n, n), np.float32), np.empty((n, n), np.float32)
    for j in range(0, n, 512):
        X, Z = np.meshgrid(x0 + a, z0 + a[j:j + 512])
        q, h[j:j + 512], r[j:j + 512] = peindre(X, Z)
        c[j:j + 512] = octets(q)
    flou = gaussian_filter(h, 1.2)
    occ = np.clip(1 - 26 * np.clip(gaussian_filter(h, 10) - flou, 0, 1), .3, 1)
    orm = octets(np.stack([occ, r, np.zeros_like(r)], -1))[::2, ::2].copy()
    m = Matiere(nom, c, normale(flou, pas), orm, qualite=84)
    g = Glb()
    def forme(x, z):
        return sol(x, z)
    g.ajouter(m, *maillage(x0, z0, COTE_DALLE, 220, forme, jupe=.12))
    g.ecrire(nom)


def dans_dalles(x, z):
    ok = np.zeros(np.shape(x), bool)
    for x0, z0 in DALLES.values():
        ok |= (x > x0) & (x < x0 + COTE_DALLE) & (z > z0) & (z < z0 + COTE_DALLE)
    return ok


def tour(n=4096):
    x0, z0, cote = TOUR
    pas = cote / n
    a = (np.arange(n) + .5) * pas
    c, h, r = np.empty((n, n, 3), np.uint8), np.empty((n, n), np.float32), np.empty((n, n), np.float32)
    moyennes = np.array([brute(k, FICHES[k][1]).reshape(-1, 3).mean(0) / 255 for k in NOMS], np.float32)
    for j in range(0, n, 1024):
        X, Z = np.meshgrid(x0 + a, z0 + a[j:j + 1024])
        p, d = poids(X, Z)
        p[..., 0] = np.maximum(1 - p[..., 1:].max(-1), 0)
        p = np.clip(p, 0, 1)
        p /= p.sum(-1, keepdims=True)
        g = fbm(X / 9, Z / 9, 6, 88)
        q = (p @ moyennes) * (1 + .5 * g[..., None])
        mouille = 1 - lisse(0, .6, d)
        c[j:j + 1024] = octets(q * (1 - .45 * mouille[..., None]))
        h[j:j + 1024] = .10 * g
        r[j:j + 1024] = (p @ RUGUEUX) * (1 - .6 * mouille)
    orm = octets(np.stack([np.ones_like(r), r, np.zeros_like(r)], -1))[::4, ::4].copy()
    m = Matiere("tour_du_lac", c, normale(h, pas)[::2, ::2].copy(), orm, extras={"se_ground": .9}, qualite=84)
    g = Glb()
    g.ajouter(m, *maillage(x0, z0, cote, 512, sol, dans_dalles))
    g.ecrire("tour_du_lac")


def lointain(n=4096):
    m, _ = montagnes()
    x0, z0 = CENTRE[0] - COTE / 2, CENTRE[1] - COTE / 2
    pas = COTE / n
    a = (np.arange(n) + .5) * pas
    # Hauteur affinée à la taille de l'image.
    k = m.shape[0]
    i = (np.arange(n) + .5) / n * (k - 1)
    I, J = np.meshgrid(i, i, indexing="ij")
    H = np.empty((n, n), np.float32)
    for j in range(0, n, 1024):
        H[j:j + 1024] = map_coordinates(m, [I[j:j + 1024], J[j:j + 1024]], order=1) * PLUS_HAUT
    del I, J
    H = gaussian_filter(H, 1.2)
    X, Z = np.meshgrid((x0 + a).astype(np.float32), (z0 + a).astype(np.float32))
    gz, gx = np.gradient(H, pas)
    pente = np.hypot(gx, gz)
    b1 = fbm(X / 240, Z / 240, 6, 91).astype(np.float32)
    b2 = fbm(X / 26, Z / 26, 4, 92).astype(np.float32)
    roche = brute("falaise", 1024).astype(np.float32) / 255
    rh = hauteur_de("falaise", 1024).astype(np.float32)
    # La falaise est plaquée face à la pente : une pose pour les versants nord et sud, une pour les
    # versants est et ouest. Une seule pose étirait la roche en longs poils sur les autres.
    e = lisse(.35, .65, gx ** 2 / np.maximum(gx ** 2 + gz ** 2, 1e-6)).astype(np.float32)
    c1, h1 = 0, 0
    # Grandes parois d'abord ; le même motif en petit ne fait que les fissurer.
    for metres, part in ((640., .72), (190., .28)):
        for pose, poids_pose in ((X, 1 - e), (Z + 90, e)):
            c1 = c1 + echantillon(roche, pose, H * 1.1, metres) * (poids_pose * part)[..., None]
            h1 = h1 + echantillon(rh, pose, H * 1.1, metres) * (poids_pose * part)
    del e
    c2 = echantillon(roche, X, Z, 170., .7)
    h2 = echantillon(rh, X, Z, 170., .7)
    w = lisse(.6, 1.1, pente).astype(np.float32)
    rc, rr = c2 * (1 - w[..., None]) + c1 * w[..., None], h2 * (1 - w) + h1 * w
    del c1, c2, h1, h2
    # Forêt : cimes rondes et sombres, clairières ; alpage au-dessus ; éboulis ; neige.
    cimes = np.clip(bruit(X / 7.5, Z / 7.5, 93) + .7 * bruit(X / 4.1, Z / 4.1, 94), -1, 1).astype(np.float32)
    foret = (lisse(520, 330, H + 190 * b1) * lisse(1.25, .85, pente + .3 * b2) * lisse(-.42, -.28, b1 + .2 * b2)).astype(np.float32)
    alpage = (lisse(.95, .6, pente + .4 * b2) * lisse(820, 560, H + 200 * b1)).astype(np.float32)
    np.save(CACHE / "foret.npy", octets(foret[::4, ::4]))
    neige = (lisse(780, 1080, H + 230 * b1 + 60 * b2) * lisse(1.25, .8, pente + .35 * b2 + .25 * rr)).astype(np.float32)
    # Le motif de la pierre s'efface à cette distance ; ses strates et ses coulées restent.
    moyenne = rc.mean((0, 1))
    strates = np.sin((H + 40 * b1 + 9 * b2) / 13.) * np.float32(.05) + b2 * np.float32(.12)
    c = (moyenne + (rc - moyenne) * np.float32(.55)) * (.86 + .3 * b1 + strates)[..., None]
    herbe = np.array([.30, .33, .15], np.float32) * (1 + .35 * b2[..., None] + .25 * b1[..., None])
    c = c * (1 - alpage[..., None]) + herbe * alpage[..., None]
    vert = np.array([.105, .15, .075], np.float32) * (1 + .55 * cimes[..., None] + .3 * b1[..., None])
    c = c * (1 - foret[..., None]) + vert * foret[..., None]
    c = c * (1 - neige[..., None]) + np.array([.90, .92, .95], np.float32) * neige[..., None]
    fin = rr * 7 * (1 - foret) * (1 - .8 * alpage) * (1 - .75 * neige) + cimes * 3.4 * foret + b2 * 1.5
    r = np.float32(.92) - .25 * neige
    occ = 1 - .45 * foret * (cimes < 0) * np.abs(cimes)
    # La carte de relief porte aussi la pente que le maillage, plus large, ne montre pas.
    grossier = gaussian_filter(H, 2.2)
    nor = normale(H - grossier + fin, pas)
    mat = Matiere("montagnes", octets(c), nor, octets(np.stack([occ, r, np.zeros_like(r)], -1))[::4, ::4].copy(), qualite=84)
    g = Glb()
    lim = TOUR
    dedans = lambda x, z: (x > lim[0]) & (x < lim[0] + lim[2]) & (z > lim[1]) & (z < lim[1] + lim[2])

    def forme(x, z):
        i = (np.stack([z - CENTRE[1], x - CENTRE[0]]) / COTE + .5) * n - .5
        y = map_coordinates(grossier, i.reshape(2, -1), order=1, mode="nearest").reshape(x.shape)
        # Sous le tour du lac et à son bord : la même forme, un peu plus bas.
        bord = lisse(60, 0, np.maximum(np.maximum(lim[0] - x, x - lim[0] - lim[2]), np.maximum(lim[1] - z, z - lim[1] - lim[2])))
        return (y + 14) * (1 - bord) + (sol(x, z, False) - .5) * bord

    g.ajouter(mat, *maillage(x0, z0, COTE, 800, forme, lambda x, z: dedans(x - 14, z - 14) & dedans(x + 14, z + 14)))
    g.ecrire("montagnes")


PARTS = {"sol_ouest": lambda: dalle("sol_ouest"), "sol_est": lambda: dalle("sol_est"), "tour": tour, "montagnes": lointain}

if __name__ == "__main__":
    if sys.argv[1:]:
        PARTS[sys.argv[1]]()
    else:
        for groupe in (("sol_ouest", "tour"), ("sol_est",), ("montagnes",)):
            ps = [subprocess.Popen([sys.executable, __file__, k]) for k in groupe]
            assert not any(p.wait() for p in ps)
