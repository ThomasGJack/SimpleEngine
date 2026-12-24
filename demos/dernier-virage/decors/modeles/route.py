"""La route du col : chaussée en tronçons, accès, glissières, murets, caniveau.

Tout est calculé une fois sur le tracé réel (`outils/col.py`), puis découpé : deux tronçons voisins
partagent donc exactement leurs sommets, leurs normales et leur texture.
    python modeles/route.py            écrit poses/route.json et contrôle la route contre le sol
    python modeles/route.py terrain    donne les hauteurs du terrain à corriger ([[x, z, y], …])
"""
import functools
import json
import pathlib
import sys

if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
from commun import *
import col
from scipy.ndimage import gaussian_filter1d
from scipy.optimize import linprog
from scipy.sparse import diags, vstack

DEMI = 3.75          # demi-chaussée
BOMBE = 0.025        # l'axe est 2,5 cm plus haut que les bords
GARDE = 0.035        # hauteur minimale au-dessus du sol réel
PAS = 0.5            # pas du profil
MODULES = 110        # marquage d'axe : un trait et un vide, 13,05 m
TRONCONS = 22        # de 5 modules, 65 m
DEPART = 60.0        # l'arche, en (20, -60)
PLAQUE = 4.0         # carreau d'enrobé
LIBRES = [(455, 500), (520, 630)]   # pont et tunnel : ni glissière ni muret


# --- Terrain ---
def fondu(d):
    """0 au bord de la grande route, 1 à 18 m de son axe."""
    w = np.clip((d - 5) / 13, 0, 1)
    return w * w * (3 - 2 * w)


@functools.cache
def hauteurs():
    """Hauteurs du terrain, corrigées là où l'accès 2 a laissé une butte de 5 m EN TRAVERS de la
    route (s = 625 à 655), et liste des points corrigés."""
    h, res, (ox, oz) = col._h.copy(), col._t["resolution"], col._t["origin"]
    faits = []
    r0, r2 = col.Route(), col.Route(2)
    s0 = np.arange(619, 660.1, 0.25)
    xz0 = np.array([r0._xz(s) for s in s0])
    y0 = np.interp(s0, [619, 660], [float(r0.a(s).centre[1]) for s in (619, 660)])
    s2 = np.arange(0, 64, 0.25)
    xz2 = np.array([r2._xz(s) for s in s2])
    d = np.linalg.norm(xz0 - xz2[0], axis=1).argmin()
    y2 = np.interp(s2, [12, 63], [y0[d], float(r2.a(63).centre[1])])
    for j in range(h.shape[0]):
        for i in range(h.shape[1]):
            p = np.array([ox + i * res, oz + j * res])
            if not (55 < p[0] < 145 and -290 < p[1] < -195):
                continue
            a, b = np.linalg.norm(xz0 - p, axis=1), np.linalg.norm(xz2 - p, axis=1)
            ka, kb = a.argmin(), b.argmin()
            bas, haut = -1e9, 1e9
            # À plat sur la route, puis talus à 40° au plus.
            w = fondu(a[ka])    # l'embouchure de l'accès est dans le plan de la grande route
            for dist, k, y, l, bout in ((a[ka], ka, y0[ka], 5.8, len(s0)),
                                        (b[kb], kb, y0[ka] * (1 - w) + y2[kb] * w, 4.2 + 3 * max(1 - s2[kb] / 14, 0), len(s2))):
                if k in (0, bout - 1):
                    continue
                m = max(dist - l, 0) * 0.85
                if bas == haut:   # sur la grande route, c'est elle qui commande
                    continue
                bas, haut = max(bas, min(y - m, haut)), min(haut, max(y + m, bas))
            v = min(max(h[j, i], bas), haut)
            if abs(v - h[j, i]) > 0.02:
                h[j, i] = v
                faits.append([float(p[0]), float(p[1]), round(float(v), 3)])
    return h, faits


def sol(x, z):
    """Hauteur du sol sur les triangles mêmes du terrain affiché (diagonale de `mesh.rs`)."""
    h = hauteurs()[0]
    i = (np.asarray(x, float) - col._t["origin"][0]) / col._t["resolution"]
    j = (np.asarray(z, float) - col._t["origin"][1]) / col._t["resolution"]
    a, b = i.astype(int), j.astype(int)
    u, v = i - a, j - b
    bas = h[b, a] + (h[b, a + 1] - h[b, a]) * u + (h[b + 1, a] - h[b, a]) * v
    haut = h[b + 1, a + 1] + (h[b + 1, a] - h[b + 1, a + 1]) * (1 - u) + (h[b, a + 1] - h[b + 1, a + 1]) * (1 - v)
    return np.where(u + v <= 1, bas, haut)


# --- Tracé et profil ---
def profil(plancher, boucle, courbure):
    """La ligne la plus basse qui reste au-dessus du sol sans dépasser cette courbure (1/m) :
    programme linéaire. C'est elle qui supprime les cahots de la grille de 2 m."""
    n = len(plancher)
    d2 = diags([1.0, -2.0, 1.0], [0, 1, 2], shape=(n - 2, n), format="lil") if not boucle else None
    if boucle:
        d2 = (diags([1.0, -2.0, 1.0], [-1, 0, 1], shape=(n, n)) + diags([1.0, 1.0], [n - 1, 1 - n], shape=(n, n))).tocsr()
    lim = np.full(d2.shape[0], courbure * PAS**2)
    r = linprog(np.ones(n), A_ub=vstack([d2, -d2]).tocsr(), b_ub=np.r_[lim, lim], bounds=list(zip(plancher, [None] * n)), method="highs")
    if r.status:
        raise SystemExit(f"profil impossible : {r.message}")
    return gaussian_filter1d(r.x, 3, mode="wrap" if boucle else "nearest")


class Voie:
    """Une route : centre lissé, direction, hauteur de l'axe, à tout s (tableaux admis)."""

    def __init__(self, k):
        r = col.Route(k)
        self.r, self.boucle, self.long = r, r.boucle, r.longueur
        n = round(r.longueur / PAS)
        self.pas = r.longueur / n
        s = np.arange(n + (0 if r.boucle else 1)) * self.pas
        c = np.array([r._xz(v) for v in s])
        if r.boucle:
            # Le tracé fait un angle de 24° au point 0 : arrondi, sans quitter la bande plate.
            fin, large = (gaussian_filter1d(c, q / self.pas, axis=0, mode="wrap") for q in (3, 7))
            loin = np.minimum(s, r.longueur - s)
            w = np.clip((45 - loin) / 25, 0, 1)[:, None]
            c = fin * (1 - w) + large * w
        self.s, self.c = s, c
        self.demi = {0: DEMI, 1: 3.25}.get(k, 2.3)
        g = np.gradient(np.r_[c[-3:], c, c[:3]] if r.boucle else c, axis=0)
        g = g[3:-3] if r.boucle else g
        self.d = g / np.linalg.norm(g, axis=1, keepdims=True)
        t = np.unwrap(np.arctan2(self.d[:, 1], self.d[:, 0]))
        cb = np.gradient(np.r_[t[-3:] - TAU * round((t[-1] - t[0]) / TAU), t, t[:3] + TAU * round((t[-1] - t[0]) / TAU)] if r.boucle else t) / self.pas
        self.courb = gaussian_filter1d(cb[3:-3] if r.boucle else cb, 4, mode="wrap" if r.boucle else "nearest")
        plancher = np.full(len(s), -1e9)
        for e in np.arange(-self.demi - 0.1, self.demi + 0.11, 0.2):
            p = self.xz(s, e)
            plancher = np.maximum(plancher, sol(p[:, 0], p[:, 1]) + GARDE + BOMBE * (e / self.demi) ** 2)
        self.y = profil(plancher, r.boucle, 0.008 if k == 0 else 0.03)
        # Le lissage final peut mordre d'un millimètre ou deux : on relève d'autant.
        self.y += max(0, (plancher - self.y).max())

    def _i(self, t, s):
        s = np.asarray(s, float)
        if self.boucle:
            q = (s % self.long) / self.pas
            a = q.astype(int) % len(t)
            f = q - np.floor(q)
            b = (a + 1) % len(t)
        else:
            q = np.clip(s / self.pas, 0, len(t) - 1.001)
            a = q.astype(int)
            f, b = q - a, a + 1
        f = f[..., None] if t.ndim > 1 else f
        return t[a] * (1 - f) + t[b] * f

    def dir(self, s):
        d = self._i(self.d, s)
        return d / np.linalg.norm(d, axis=-1, keepdims=True)

    def xz(self, s, e):
        d = self.dir(s)
        return self._i(self.c, s) + np.stack([-d[..., 1], d[..., 0]], -1) * np.asarray(e, float)[..., None]

    def haut(self, s, e=0.0):
        return self._i(self.y, s) - BOMBE * np.minimum(np.abs(np.asarray(e, float)) / self.demi, 1.0) ** 2

    def rayon(self, s):
        return 1 / np.maximum(np.abs(self._i(self.courb, s)), 1e-4)

    def pres(self, p):
        """(distance, s, côté) du point le plus proche de l'axe."""
        q = self.c - p
        k = np.linalg.norm(q, axis=1).argmin()
        s = self.s[k] + float(np.dot(p - self.c[k], self.d[k]))
        v = p - self._i(self.c, s)
        d = self.dir(s)
        return float(np.linalg.norm(v)), float(s), float(np.sign(-v[0] * d[1] + v[1] * d[0]))


@functools.cache
def voie(k=0):
    return Voie(k)


def onde(s, graine, amplitude, periode=9.0):
    """Écart irrégulier mais répétable le long de la boucle."""
    g, long = np.random.default_rng(graine), voie().long
    return amplitude * sum(np.sin(TAU * np.asarray(s) / long * round(long / (periode * f)) + g.uniform(0, TAU)) for f in (1, 0.41, 0.23)) / 1.7


def blender(p):
    return np.stack([p[..., 0], -p[..., 2], p[..., 1]], -1)


# --- Rubans ---
def ruban(m, pts, uvs, mats, nor_route, nor_bas, garde, origine, matieres_, teintes):
    """Un seul maillage à plusieurs matières, toutes au même niveau (aucun marquage superposé,
    donc aucun scintillement). `mats[i][j]` : indice de matière, 2 = gravier. `garde` : (rangs,
    colonnes) de la collision, qui passe par les mêmes points. `teintes` : couleur des sommets.
    Un rang sur deux décale son image d'un carreau entier : invisible, mais la simplification au
    loin garde ainsi les sommets de l'enrobé, donc leurs couleurs."""
    n, l = pts.shape[:2]
    sommets = blender(pts) - origine
    faces = [(i * l + j, i * l + j + 1, (i + 1) * l + j + 1, (i + 1) * l + j) for i in range(n - 1) for j in range(l - 1)]
    me = bpy.data.meshes.new("route")
    me.from_pydata([tuple(map(float, p)) for p in sommets.reshape(-1, 3)], [], faces)
    o = m.ajoute(me, matieres_[0], uv=None)
    for x in matieres_[1:]:
        me.materials.append(x.mat)
    couche = me.uv_layers.new(name="UVMap")
    a, b = blender(nor_route).reshape(-1, 3), blender(nor_bas).reshape(-1, 3)
    u = uvs.reshape(-1, 2)
    normales = [None] * len(me.loops)
    tons, couleurs = np.asarray(teintes).reshape(-1, 3), np.ones((len(me.loops), 3))
    for f, k in zip(me.polygons, np.asarray(mats).ravel()):
        f.material_index = CASE[k]
        rang = f.index // (l - 1) % 2
        for q in f.loop_indices:
            v = me.loops[q].vertex_index
            couche.data[q].uv = u[v] / matieres_[CASE[k]].metres + (rang, 0)
            normales[q] = tuple(b[v] if k == GRAVIER else a[v])
            if k == PEINTURE:
                couleurs[q] = np.array([0.86, 0.84, 0.78]) * (0.62 + 0.38 * tons[v] / 0.75)
            elif k != GRAVIER:
                couleurs[q] = tons[v] * FONCE[k]
    teinte_coins(o, couleurs)
    me.shade_smooth()
    me.normals_split_custom_set(normales)
    ri, cj = garde
    choc = bpy.data.meshes.new("choc_route")
    w = len(cj)
    choc.from_pydata([tuple(map(float, sommets[i, j])) for i in ri for j in cj], [],
                     [(i * w + j, i * w + j + 1, (i + 1) * w + j + 1, (i + 1) * w + j) for i in range(len(ri) - 1) for j in range(w - 1)])
    m.choc_triangles(bpy.data.objects.new("choc_route", choc))
    return o


def matieres_route(m):
    """Enrobé, gravier, peinture. L'enrobé sombre (reprises, bitume, gomme) est le même, foncé par
    la couleur de ses sommets : un appel de dessin de moins."""
    return [m.matiere("goudron_route"), m.matiere("gravier", teinte=(0.82, 0.78, 0.72), taille=256), m.matiere("peinture_usee")]


ENROBE, SOMBRE, GRAVIER, PEINTURE = range(4)
CASE = (0, 0, 1, 2)                      # matière de chaque genre de bande
FONCE = (1.0, 0.66, 1.0, 1.0)            # et ce que sa couleur devient


# --- Grandes nuances : le grain se répète, elles non ---
def nuage(x, z, periode, graine=0):
    """Bruit doux du monde, de 0 à 1, sans répétition : la même valeur pour deux modèles voisins."""
    x, z = np.asarray(x, float) / periode + 31.7 * graine, np.asarray(z, float) / periode - 17.3 * graine
    i, j = np.floor(x), np.floor(z)
    u, v = x - i, z - j
    u, v = u * u * (3 - 2 * u), v * v * (3 - 2 * v)
    h = lambda a, b: np.modf(np.abs(np.sin(a * 127.1 + b * 311.7 + graine * 74.7) * 43758.5453))[0]
    return (h(i, j) * (1 - u) + h(i + 1, j) * u) * (1 - v) + (h(i, j + 1) * (1 - u) + h(i + 1, j + 1) * u) * v


def patine(x, z):
    """Vieillissement de l'enrobé : plaques pâles et sombres de 3 à 30 m."""
    return 0.58 + 0.34 * (nuage(x, z, 31, 1) - 0.5) + 0.36 * (nuage(x, z, 11, 2) - 0.5) + 0.24 * (nuage(x, z, 3.7, 3) - 0.5)


def bosse(x, centre, largeur):
    return np.exp(-((x - centre) / largeur) ** 2)


def teinte_route(x, z, e, demi, rayon=None):
    """Couleur (linéaire, 0-1) des sommets : bandes de roulement polies, axe gras, rives sales."""
    a = np.abs(e)
    t = patine(x, z)
    roule = sum(bosse(a, c, 0.34) for c in (1.16, 2.64)) if demi > 3.5 else bosse(a, 0.55 * demi, 0.45)
    t = t + 0.13 * roule - 0.10 * bosse(a, 1.9 if demi > 3.5 else 0, 0.35)
    if rayon is not None:     # la gomme assombrit les virages serrés
        t = t - roule * 0.30 * np.clip((95 - rayon) / 50, 0, 1)
    sale = np.clip((a - demi + 0.75) / 0.75, 0, 1) * (0.5 + 0.7 * nuage(x, z, 5, 4))
    t = np.clip(t, 0.28, 1)[..., None]
    k = np.clip(sale, 0, 1)[..., None]
    return t * (1 - k) + np.minimum(t * 1.0, 0.8) * np.array([1.0, 0.86, 0.68]) * k


def teinte_coins(o, couleurs):
    """Couleur par coin de face : un bord net (reprise) là où deux faces voisines diffèrent."""
    c = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "CORNER")
    c.data.foreach_set("color", np.c_[np.clip(couleurs, 0, 1), np.ones(len(couleurs))].astype(np.float32).ravel())
    o.data.color_attributes.active_color = c


# Bords des bandes, de gauche à droite. Les traces de pneus sont à 0,75 m du milieu de chaque voie.
VOIE_D = [0.06, 0.42, 0.45, 1.05, 1.27, 2.53, 2.75, 3.32, 3.47]
COLONNES = [-9, -8, -DEMI] + [-x for x in reversed(VOIE_D)] + VOIE_D + [DEMI, 8, 9]
C_AXE = COLONNES.index(-0.06)


def bas_cote(v, s, cote):
    """Accotement : (écart, hauteur) des deux points au-delà de l'enrobé. Le dernier plonge 15 cm
    sous le sol ; le talus s'élargit quand la route est plus haute que le terrain."""
    bord = v.demi + onde(s, 5 + cote, 0.05, 7)
    yb = v.haut(s, v.demi)
    p = v.xz(s, cote * (bord + 1.3))
    vide = np.maximum(yb - sol(p[..., 0], p[..., 1]), 0)
    ext = bord + np.clip(1.9 * (vide + 0.12), 1.25, 2.6) + onde(s, 15 + cote, 0.08, 5)
    p = v.xz(s, cote * ext)
    bas = np.minimum(sol(p[..., 0], p[..., 1]) - 0.15, yb - 0.12)
    mil = bord + 0.42 * (ext - bord)
    return bord, mil, yb + 0.30 * (bas - yb), ext, bas


@functools.cache
def reprises():
    """Rectangles d'enrobé refait : (s début, s fin, première bande, dernière bande)."""
    g, sortie = random.Random(4), []
    for k in range(2, MODULES):
        if g.random() < 0.3:
            a, b = g.choice([(2, 8), (12, 18), (2, 5), (15, 19), (13, 16), (4, 8)])
            i = g.randrange(3, 6)
            sortie.append((k, i, i + g.choice([1, 1, 2]), a, b))
    return sortie


def rangs_troncon(n):
    """Abscisses des rangs, décalage de chaque colonne (fissures) et numéro de rang du marquage."""
    v = voie()
    pas = v.long / MODULES
    par = MODULES // TRONCONS
    g = random.Random(100 + n)
    fentes = {(g.randrange(par), g.randrange(3, 6)) for _ in range(2)}
    rangs = []   # (s, module, case, fissure ?)
    for k in range(par):
        for c, x in enumerate((0, 1.5, 3, 5, 7, 9, 11)):
            s = (n * par + k) * pas + x * pas / 13
            rangs.append((s, n * par + k, c, False))
            if (k, c) in fentes:
                rangs += [(s + 0.80, n * par + k, c, True), (s + 0.84, n * par + k, c, False)]
    rangs.append(((n + 1) * par * pas, (n + 1) * par, 0, False))
    return rangs, g


def troncon(m, n):
    v = voie()
    rangs, g = rangs_troncon(n)
    s = np.array([r[0] for r in rangs])
    lig, cols = len(s), len(COLONNES)
    fente = np.array([rangs[i][3] or (i > 0 and rangs[i - 1][3]) for i in range(lig)], bool)
    ss = np.repeat(s[:, None], cols, 1)
    e = np.repeat(np.array(COLONNES, float)[None], lig, 0)
    zig = np.array([g.uniform(-0.28, 0.28) for _ in range(cols)])
    ss[fente] += zig
    if n == int(DEPART / (v.long / TRONCONS)):  # rangs de l'ancienne ligne d'arrivée ; le damier est dans `goudron.py`
        k = int(np.argmin(np.abs(s - DEPART)))
        ss[k], ss[k + 1] = DEPART - 0.25, DEPART + 0.25
    # Les bandes de roulement et le joint central serpentent un peu ; fissures, gomme et bitume
    # sont peints par-dessus (`goudron.py`).
    for j, graine, a in ((C_AXE - 6, 31, .16), (C_AXE - 4, 32, .16), (C_AXE + 4, 33, .16), (C_AXE + 6, 34, .16), (C_AXE - 2, 35, .09), (C_AXE + 2, 36, .1)):
        e[:, j:j + 2] += onde(s, graine, a, 23)[:, None]
    y = v.haut(ss, e)
    for cote, (jb, jm, je) in ((-1, (2, 1, 0)), (1, (cols - 3, cols - 2, cols - 1))):
        for j in (jb, jm, je):
            bord, mil, ym, ext, ye = bas_cote(v, ss[:, j], cote)
            if j == jb:
                e[:, j], y[:, j] = cote * bord, v.haut(ss[:, j], v.demi)
            elif j == jm:
                e[:, j], y[:, j] = cote * mil, ym
            else:
                e[:, j], y[:, j] = cote * ext, ye
    p = v.xz(ss, e)
    pts = np.stack([p[..., 0], y, p[..., 1]], -1)
    # Une fissure s'arrête au bord : dessous, l'accotement reste droit, comme sa collision.
    for i in np.flatnonzero(fente):
        a = i - (1 if not fente[i - 1] else 2)
        w = (s[i] - s[a]) / (s[a + 3] - s[a])
        for j in (0, 1, 2, cols - 3, cols - 2, cols - 1):
            pts[i, j] = pts[a, j] * (1 - w) + pts[a + 3, j] * w
            ss[i, j] = s[i]
    # Bandes de matière.
    rs = v.rayon(s)
    mats = np.zeros((lig - 1, cols - 1), int)
    mats[:, :2] = mats[:, -2:] = GRAVIER
    mats[:, 3] = mats[:, cols - 5] = PEINTURE   # rives
    for i in range(lig - 1):
        _, module, case, _ = rangs[i]
        for k, a, b, c0, c1 in reprises():
            if k == module and a <= case < b:
                for j in range(c0, c1):
                    if mats[i, j] == ENROBE:
                        mats[i, j] = SOMBRE
        if case < 2 or rs[i] < 110:
            mats[i, C_AXE] = PEINTURE
        # Rive interrompue devant les accès.
        for a in ACCES:
            if abs(s[i] - a["s"]) < a["demi"] + 2.2:
                mats[i, 3 if a["cote"] < 0 else cols - 5] = ENROBE
    # Normales de la surface, par différences : identiques des deux côtés d'un raccord.
    h = 0.6
    pa, pb = v.xz(ss + h, e), v.xz(ss - h, e)
    ds = np.stack([pa[..., 0] - pb[..., 0], v.haut(ss + h) - v.haut(ss - h), pa[..., 1] - pb[..., 1]], -1)
    d = v.dir(ss)
    pente = np.where(np.abs(e) <= v.demi + 0.2, -2 * BOMBE * e / v.demi**2, 0)
    nr = normale(ds, np.stack([-d[..., 1], pente, d[..., 0]], -1))
    pb_ = np.zeros_like(e)
    for a, b in ((0, 2), (cols - 3, cols - 1)):
        pb_[:, a:b + 1] = ((y[:, b] - y[:, a]) / (e[:, b] - e[:, a]))[:, None]
    nb = normale(ds, np.stack([-d[..., 1], pb_, d[..., 0]], -1))
    nb[:, [2, cols - 3]] = nr[:, [2, cols - 3]]   # bord partagé : une seule normale
    ech = round(v.long / PLAQUE) * PLAQUE / v.long
    base = np.floor(s[0] * ech / PLAQUE) * PLAQUE
    uvs = np.stack([e, ss * ech - base], -1)
    garde = [i for i in range(lig) if not fente[i]], [0, 1, 2, 5, 8, C_AXE, C_AXE + 1, cols - 9, cols - 6, cols - 3, cols - 2, cols - 1]
    ruban(m, pts, uvs, mats, nr, nb, garde, origine(n), matieres_route(m), teinte_route(p[..., 0], p[..., 1], e, v.demi, rs[:, None]))


def normale(long, droite):
    n = np.cross(droite, long)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    return n * np.sign(n[..., 1:2])


def origine(n):
    """Milieu du tronçon, au niveau de la route, en repère Blender, au millimètre."""
    v = voie()
    s = (n + 0.5) * v.long / TRONCONS
    p = v.xz(s, 0.0)
    return np.round([p[0], -p[1], float(v.haut(s))], 3)


# --- Accès : ils se terminent sur le bord de la grande route, 6 mm au-dessus ---
HAUT_PARKING = 0.03


def _acces(k, au_bout):
    r, g = col.Route(k), voie()
    p = r._xz(r.longueur if au_bout else 0.0)
    q = r._xz(r.longueur - 9 if au_bout else 9.0)
    _, _, cote = g.pres(q)
    # Milieu de l'embouchure : là où l'accès croise le bord de la chaussée.
    t = min(np.arange(0, 12, 0.1), key=lambda t: abs(g.pres(r._xz(r.longueur - t if au_bout else t))[0] - DEMI))
    s = g.pres(r._xz(r.longueur - t if au_bout else t))[1]
    d, dm = r._xz(r.longueur - t - 1 if au_bout else t + 1) - r._xz(r.longueur - t if au_bout else t), g.dir(s)
    biais = abs(float(d[0] * dm[1] - d[1] * dm[0]) / np.linalg.norm(d))
    return {"k": k, "bout": au_bout, "s": s, "cote": cote, "demi": ({1: 3.25}.get(k, 2.3) + 0.8) / max(biais, 0.35), "t": t}


ACCES = [_acces(1, True), _acces(2, False), _acces(3, False)]


def acces(m, a):
    v, g = voie(a["k"]), voie()
    L = v.long
    vers_s = (lambda t: L - t) if a["bout"] else (lambda t: t)     # t : distance depuis la grande route
    sens = -1 if a["bout"] else 1
    rel = np.array([-2, -1.4, -1, -0.62, -0.28, 0.28, 0.62, 1, 1.4, 2])
    cols, raccord, evase = len(rel), 13.0, 2.2
    tt = np.r_[np.linspace(0, .28, 5), .325, np.linspace(.4, 1, 7), 1 + np.arange(1, round((L - raccord) / 2) + 1) / round((L - raccord) / 2)]
    lig = len(tt)
    e, t, dist = np.zeros((lig, cols)), np.zeros((lig, cols)), np.zeros((lig, cols))
    for j, x in enumerate(rel):
        # Départ de la colonne : la distance voulue à l'axe de la grande route.
        ouvert = v.demi + evase
        ecart = np.sign(x) * (ouvert * min(abs(x), 1) + max(abs(x) - 1, 0) * 1.3)
        voulu = 3.52 if abs(x) <= 1 else 3.9
        cand = np.arange(-2, raccord - 1.5, 0.02)
        s = vers_s(cand)
        q = v.xz(np.clip(s, 0, L), ecart) + v.dir(np.clip(s, 0, L)) * (s - np.clip(s, 0, L))[:, None]
        dd = np.array([g.pres(w)[0] * (1 if g.pres(w)[2] == a["cote"] else -1) for w in q])
        t0 = cand[np.argmax(dd >= voulu)]
        for i, f in enumerate(tt):
            if f <= 1:
                t[i, j] = t0 + (raccord - t0) * f
                demi = v.demi + evase * (1 - f) ** 2.5
            else:
                t[i, j], demi = raccord + (L - raccord) * (f - 1), v.demi
            irr = onde(t[i, j] + 200 * a["k"], 60 + j, 0.05, 6) if abs(x) == 1 else 0
            e[i, j] = np.sign(x) * (demi * min(abs(x), 1) + max(abs(x) - 1, 0) * 1.3 + irr)
    s = vers_s(t)
    dehors = s - np.clip(s, 0, L)
    p = v.xz(np.clip(s, 0, L), e) + v.dir(np.clip(s, 0, L)) * dehors[..., None]
    y = np.zeros_like(e)
    for i in range(lig):
        for j in range(cols):
            d, sm, _ = g.pres(p[i, j])
            dist[i, j] = d
            propre = float(v.haut(np.clip(s[i, j], 0, L), min(abs(e[i, j]), v.demi)))
            chez = float(g.haut(sm, min(d, DEMI))) + 0.006
            w = fondu(d)
            y[i, j] = chez * (1 - w) + propre * w
            if abs(rel[j]) <= 1 and d > DEMI + 0.1:
                y[i, j] = max(y[i, j], float(sol(*p[i, j])) + GARDE)
    # Entre les sommets aussi, la chaussée reste au-dessus du sol ; relevée puis relissée.
    g_ = np.linspace(0, 1, 7)
    dans = slice(2, cols - 2)
    fixe = dist < DEMI + 0.5
    for tour in range(12):
        manque = np.zeros_like(y)
        for i in range(lig - 2):
            for j in range(2, cols - 3):
                if fixe[i, j] or fixe[i, j + 1]:
                    continue
                w = np.array([[(1 - a_) * (1 - b_), (1 - a_) * b_, a_ * (1 - b_), a_ * b_] for a_ in g_ for b_ in g_])
                q = w @ np.array([p[i, j], p[i, j + 1], p[i + 1, j], p[i + 1, j + 1]])
                h = w @ np.array([y[i, j], y[i, j + 1], y[i + 1, j], y[i + 1, j + 1]])
                x = float((sol(q[:, 0], q[:, 1]) + GARDE - h).max())
                for a_, b_ in ((i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)):
                    manque[a_, b_] = max(manque[a_, b_], x)
        y = y + np.where(fixe, 0, manque)
        if tour < 8:
            doux = gaussian_filter1d(y[:, dans], 1.0, axis=0, mode="nearest")
            y[4:-1, dans] = np.where(fixe[4:-1, dans], y[4:-1, dans], doux[4:-1])
    for j, (r, k) in {0: (2, 1.0), 1: (2, 0.3), cols - 2: (cols - 3, 0.3), cols - 1: (cols - 3, 1.0)}.items():
        pied = sol(p[..., 0], p[..., 1])[:, 0 if j < 2 else cols - 1] - 0.15
        y[:, j] = y[:, r] + k * (np.minimum(pied, y[:, r] - 0.12) - y[:, r])
    if a["k"] == 1:
        # L'accès arrive à fleur de la dalle du parking (bord à z = -30), puis passe dessous.
        z = p[..., 1]
        w = np.clip((z + 41) / 9, 0, 1)
        w = w * w * (3 - 2 * w)
        y[:, dans] = (y * (1 - w) + (HAUT_PARKING + 0.004) * w - np.clip((z + 29.7) / 1.5, 0, 1) * 0.12)[:, dans]
        for j, r in {0: 2, 1: 2, cols - 2: cols - 3, cols - 1: cols - 3}.items():
            y[:, j] = np.minimum(y[:, j], y[:, r] - 0.03)
    # Au bout libre, l'enrobé descend sous le sol sur le dernier rang.
    y[-1] = np.minimum(y[-1], sol(p[-1, :, 0], p[-1, :, 1]) - 0.06)
    # Lèvre fermée côté grande route.
    y0 = y[0].copy()
    p = np.concatenate([p[:1] - (p[1:2] - p[:1]) / np.linalg.norm(p[1:2] - p[:1], axis=-1, keepdims=True) * 0.05, p])
    y, e, t = np.r_[[y0 - 0.02], y], np.r_[e[:1], e], np.r_[t[:1] - 0.05, t]
    lig += 1
    pts = np.stack([p[..., 0], y, p[..., 1]], -1)
    mats = np.zeros((lig - 1, cols - 1), int)
    mats[:, :2] = mats[:, -2:] = GRAVIER
    # Ligne d'arrêt sur la moitié droite de celui qui arrive ; une reprise plus loin.
    for j in ((2, 3) if sens > 0 else (5, 6)):
        mats[5, j] = PEINTURE
    mats[lig - 12:lig - 10, 5:7] = SOMBRE
    di, dj = np.gradient(pts, axis=0), np.gradient(pts, axis=1)
    nr = normale(di, dj)
    db = dj.copy()
    db[:, :3] = (pts[:, 2] - pts[:, 0])[:, None]
    db[:, -3:] = (pts[:, -1] - pts[:, -3])[:, None]
    nb = normale(di, db)
    nb[:, [2, cols - 3]] = nr[:, [2, cols - 3]]
    uvs = np.stack([e, t * sens], -1)
    tons = teinte_route(p[..., 0], p[..., 1], e, v.demi)
    if sens < 0:
        pts, uvs, mats, nr, nb, tons = pts[::-1], uvs[::-1], mats[::-1], nr[::-1], nb[::-1], tons[::-1]
    ruban(m, pts, uvs, mats, nr, nb, (range(lig), range(cols)), origine_acces(a["k"]), matieres_route(m), tons)


def origine_acces(k):
    v = voie(k)
    p = v.xz(v.long / 2, 0.0)
    return np.round([p[0], -p[1], float(v.haut(v.long / 2))], 3)


for _n in range(TRONCONS):
    modele(f"route_{_n + 1:02d}", f"Route du col, tronçon {_n + 1} sur {TRONCONS}, 65 m", lisser=180)(functools.partial(lambda n, m: troncon(m, n), _n))
for _a, _nom in zip(ACCES, ("parking", "nature", "eau")):
    modele(f"route_acces_{_nom}", f"Petit accès de la route du col vers la zone {_nom}", lisser=180)(functools.partial(lambda a, m: acces(m, a), _a))


# --- Glissières métalliques ---
# Profil en W vu de la route : (recul, hauteur) ; 31 cm de haut, 8 cm de creux.
PROFIL_W = [(.081, 0), (.020, .030), (0, .050), (0, .085), (.020, .105), (.081, .140), (.081, .171),
            (.020, .206), (0, .226), (0, .261), (.020, .281), (.081, .311)]
BAS_LISSE, E_LISSE = 0.44, 4.45      # sommet à 75 cm ; face à 70 cm du bord de l'enrobé


def _w(q, o, recul=0.0, bouge=0.0):
    return [q + o * (a + recul) + Vector((0, 0, b + bouge)) for a, b in PROFIL_W]


def glissiere(m, rangs, entraxe, debut, fin):
    """`rangs(x)` → (pied au niveau de la chaussée, dehors, sens, sol au poteau) à x mètres du début ;
    `debut`, `fin` : longueur abaissée jusque sous terre à chaque bout (0 = la lisse continue)."""
    longueur = rangs.longueur
    acier = m.matiere("galvanise")
    reflet = m.matiere("plastique", teinte=(1.0, 0.55, 0.08), rugosite=0.25, taille=128)

    def etat(x):
        """Position de la lisse : un bout s'abaisse et s'écarte de la route."""
        q, o, t, sol_ = rangs(x)
        k = max(1 - x / debut if debut else 0, 1 - (longueur - x) / fin if fin else 0, 0)
        k = k * k * (3 - 2 * k)
        return q + o * 0.7 * k + Vector((0, 0, BAS_LISSE - k * 0.95)), o, t, sol_, k

    np_ = max(round(longueur / entraxe), 1)
    n = np_ * entraxe // 2       # un rang de la lisse à chaque poteau
    xs = [longueur * i / n for i in range(n + 1)]
    long_uv = np.r_[0, np.cumsum([0.0 + math.hypot(PROFIL_W[i + 1][0] - PROFIL_W[i][0], PROFIL_W[i + 1][1] - PROFIL_W[i][1]) for i in range(11)])]
    for dos in (False, True):   # tôle de 3 mm : une peau devant, une derrière
        nappe = []
        for x in xs:
            q, o, *_ = etat(x)
            r = [(p, (x, float(u))) for p, u in zip(_w(q, o, 0.003 if dos else 0), long_uv)]
            nappe.append(r[::-1] if dos else r)
        m.nappe(nappe, acier)
    for a, b in zip(xs, xs[1:]):
        c = []
        for x in (a, b):
            q, o, *_ = etat(x)
            c += [q + o * d + Vector((0, 0, z)) for d, z in ((.081, 0), (.004, .045), (.004, .266), (.081, .311))]
        m.choc_convexe(c)
    for i in range(np_ + (1 if fin or rangs.dernier else 0)):
        x = longueur * i / np_
        if (debut and i == 0) or (fin and i == np_):
            continue
        q, o, t, sol_, k = etat(x)
        lacet = math.degrees(math.atan2(o.y, o.x))
        haut = q.z + 0.28
        if haut < sol_ + 0.12:
            continue
        ici = lambda d, z: Vector((q.x + o.x * d, q.y + o.y * d, z))
        # Écarteur, puis poteau en C fiché à 50 cm.
        m.boite(ici(.135, q.z + .155), (.10, .14, .20), acier, 0.006, rot=(0, 0, lacet))
        e = 0.006
        c = [(0, -.05), (.10, -.05), (.10, -.02), (.10 - e, -.02), (.10 - e, -.05 + e), (e, -.05 + e), (e, .05 - e), (.10 - e, .05 - e), (.10 - e, .02), (.10, .02), (.10, .05), (0, .05)]
        pied = sol_ - 0.5
        m.extrude(c, haut - pied, acier, centre=ici(.186, pied), rot=(0, 0, lacet))
        m.choc_convexe([ici(d, z) + t * w for d in (.186, .286) for z in (sol_ - .1, haut) for w in (-.05, .05)])
        # Boulons : le gros au creux de l'onde, quatre au raccord des lisses.
        m.boite(ici(.074, q.z + .155), (.016, .032, .032), acier, rot=(0, 0, lacet))
        if i * entraxe % 4 < 0.1:
            # Recouvrement des lisses : une seconde peau de 32 cm, 4 mm devant.
            r = []
            for s in (-.16, .16):
                # Sur la corde entre deux rangs, comme la lisse elle-même.
                voisin = x + math.copysign(longueur / n, s)
                if 0 <= voisin <= longueur:
                    q2, o2 = etat(voisin)[:2]
                else:
                    q2, o2 = q + t * math.copysign(longueur / n, s), o
                k2 = abs(s) * n / longueur
                r.append([(a_ * (1 - k2) + b_ * k2, (s, float(u))) for a_, b_, u in zip(_w(q, o, -.004), _w(q2, o2, -.004), long_uv)])
            m.nappe(r, acier)
            for s in (-.1, .1):
                for z in (.068, .243):
                    m.boite(ici(-.007, q.z + z) + t * s, (.012, .026, .026), acier, rot=(0, 0, lacet))
        if i * entraxe % 8 < 0.1 and not k:
            # Catadioptre : petit trièdre dans le creux, visible des deux sens.
            m.extrude([(.0, -.004), (.075, -.045), (.075, .045), (.0, .004)], .055, reflet, centre=ici(.004, q.z + .182), rot=(0, 0, lacet))


class Rangs:
    """Glissière qui suit la route : de `s0` à `s1`, du côté donné ; repère du modèle à `origine`."""

    def __init__(self, s0, s1, cote, dernier):
        self.s0, self.cote, self.dernier = s0, cote, dernier
        self.longueur = s1 - s0
        s = (s0 + s1) / 2
        p = voie().xz(s, cote * E_LISSE)
        self.origine = np.round([p[0], -p[1], float(sol(*p))], 3)

    def __call__(self, x):
        v, s = voie(), self.s0 + x
        d = v.dir(s)
        o = np.array([-d[1], d[0]]) * self.cote
        p, poteau = v.xz(s, self.cote * E_LISSE), v.xz(s, self.cote * (E_LISSE + .24))
        base = Vector(self.origine)
        # La nappe est écrite de façon que sa face regarde la route, quel que soit le côté.
        return (Vector((p[0], -p[1], float(v.haut(s, DEMI)))) - base, Vector((o[0], -o[1], 0)), Vector((d[0], -d[1], 0)),
                float(sol(*poteau)) - base.z)


class Droite:
    def __init__(self, longueur, dernier=False):
        self.longueur, self.dernier = longueur, dernier

    def __call__(self, x):
        return Vector((0, x - self.longueur / 2, 0)), Vector((1, 0, 0)), Vector((0, 1, 0)), 0.0


# Côté droit, tous les trois : extérieur du virage de 57 m ; dévers de 4 à 16 m sur 190 m ;
# extérieur de l'épingle de 31 m au-dessus de la pente. (début, fin, morceaux, entraxe)
LIGNES = [(408, 452, 1, 4), (1022, 1214, 3, 4), (1300, 1328, 1, 2)]   # la dernière s'arrête à l'entrée de la route du port
GLISSIERES = []
for _a, _b, _k, _x in LIGNES:
    for _i in range(_k):
        _s = [_a + (_b - _a) * (_i + q) / _k for q in (0, 1)]
        GLISSIERES.append((*_s, _x, 8 if _i == 0 else 0, 8 if _i == _k - 1 else 0))


def _glissiere(m, q):
    s0, s1, entraxe, a, b = q
    glissiere(m, Rangs(s0, s1, 1, False), entraxe, a, b)


for _i, _q in enumerate(GLISSIERES):
    modele(f"glissiere_{_i + 1:02d}", f"Glissière en W qui suit la route de s = {_q[0]:.0f} à {_q[1]:.0f} m, à droite")(functools.partial(lambda q, m: _glissiere(m, q), _q))


@modele("glissiere_droite_4m", "Module droit de 4 m, dans l'axe Y ; la route est du côté -X, poteau au début")
def glissiere_droite(m):
    glissiere(m, Droite(4), 4, 0, 0)


@modele("glissiere_bout", "Fin de glissière de 4 m : la lisse descend sous terre vers +Y ; la route est du côté -X")
def glissiere_bout(m):
    glissiere(m, Droite(4), 2, 0, 4)


# --- Pierre ---
def parement(m, larg, bas, haut, y, rangs, moyen, pierres, fruit=0.0, dos=False):
    """Pierres équarries posées par assises, joints croisés, en légère saillie irrégulière."""
    g, z = m.hasard, bas
    poids = [g.uniform(0.7, 1.35) for _ in range(rangs)]
    for k in range(rangs):
        h = (haut - bas) * poids[k] / sum(poids)
        x, cassures = -larg / 2, []
        while x < larg / 2 - 1e-6:
            l = moyen * g.uniform(0.6, 1.4) * (0.6 if not cassures and k % 2 else 1)
            if larg / 2 - x - l < moyen * 0.5:
                l = larg / 2 - x
            cassures.append(l)
            prof = 0.16
            sail = g.uniform(0, 0.022)
            s = -1 if dos else 1
            m.boite((x + l / 2, s * (y - fruit * (z + h / 2) - prof / 2 + sail), z + h / 2), (l - 0.014, prof, h - 0.014),
                    g.choice(pierres), g.uniform(0.012, 0.022), rot=(g.uniform(-1, 1) + math.degrees(math.atan(fruit)) * s, 0, g.uniform(-0.8, 0.8)))
            x += l
        z += h


def _pierres(m):
    return [m.matiere("roche", teinte=(1.0, 0.95, 0.86), taille=512), m.matiere("roche", teinte=(0.78, 0.71, 0.62), taille=512)]


@modele("muret_pierre", "Parapet de moellons de 4 m, 45 cm d'épaisseur, 80 cm de haut, couronné de dalles")
def muret_pierre(m):
    p, mortier = _pierres(m), m.matiere("beton", teinte=(0.72, 0.68, 0.6), taille=256)
    m.boite((0, 0, 0.2), (3.98, 0.40, 1.0), mortier)
    for dos in (False, True):
        parement(m, 4.0, -0.2, 0.70, 0.215, 4, 0.42, p, dos=dos)
    x = -2.0
    for k in range(6):   # couronnement
        l = 4 / 6
        m.boite((x + l / 2, 0, 0.755), (l - 0.01, 0.52 + m.hasard.uniform(-.015, .015), 0.10 + m.hasard.uniform(-.008, .008)), p[k % 2], 0.014, rot=(0, 0, m.hasard.uniform(-.6, .6)))
        x += l
    m.choc_boite((0, 0, 0.25), (4.0, 0.45, 0.91))
    m.choc_boite((0, 0, 0.755), (4.0, 0.52, 0.10))


# Tolérance : le remblai est irrégulier de 5 cm, sa croûte de collision est plane.
@modele("mur_soutenement", "Mur de soutènement de 6 m, 1,90 m hors de terre et 60 cm enterrés, fruit de 10 %, remblai derrière ; il fait face à +Y", tolerance=0.09)
def mur_soutenement(m):
    p, mortier = _pierres(m), m.matiere("beton", teinte=(0.72, 0.68, 0.6), taille=256)
    herbe = m.matiere("sol_prairie", teinte=(0.55, 0.52, 0.5), taille=512)
    contour = [(0.03, -0.6), (-0.16, 1.80), (-0.60, 1.80), (-0.60, -0.6)]
    m.maille([(x, y, z) for x in (-2.99, 2.99) for y, z in contour], [(0, 1, 2, 3), (7, 6, 5, 4), (0, 4, 5, 1), (1, 5, 6, 2), (2, 6, 7, 3)], mortier, lisse=False)
    parement(m, 6.0, -0.6, 1.80, 0.02, 7, 0.62, p, fruit=0.08)
    x = -3.0
    for k in range(8):
        m.boite((x + .375, -0.36, 1.855), (.74, 0.56 + m.hasard.uniform(-.015, .015), 0.11), p[k % 2], 0.014)
        x += .75
    for x in (-2, 0, 2):   # barbacanes
        m.cylindre((x, 0.03, 0.32), 0.04, 0.09, m.matiere("plastique", teinte=(.10, .10, .10), taille=128), 8, rot=(90, 0, 0))
    # Remblai jusqu'au talus, un peu plus large pour couvrir l'angle entre deux modules.
    prof = [(-0.55, 1.78), (-1.5, 1.95), (-2.6, 2.25), (-3.6, 2.0)]
    m.nappe([[((x, y, z + (m.hasard.uniform(-.05, .05) if 0 < i < 3 else 0)), (x, -y)) for x in np.linspace(-3.2, 3.2, 8)][::-1] for i, (y, z) in enumerate(prof)], herbe)
    for x in (-3.2, 3.2):   # flancs du remblai, enterrés dans le talus
        m.maille([(x, y, z + .05) for y, z in prof] + [(x, y, -0.6) for y, _ in reversed(prof)], [tuple(range(8))[::1 if x > 0 else -1]], herbe)
    m.choc_convexe([(x, y, z) for x in (-3, 3) for y, z in ((0.075, -0.6), (-0.11, 1.80), (-0.60, 1.80), (-0.60, -0.6))])
    m.choc_boite((0, -0.36, 1.855), (6, 0.56, 0.11))
    for x in (-3.2, 3.15):
        m.choc_convexe([(x + d, y, z) for d in (0, .05) for a, b in prof for y, z in ((a, b), (a, -0.6))])
    for a, b in zip(prof, prof[1:]):   # le remblai : une croûte, le vrai sol est dessous
        m.choc_convexe([(x, y, z - d) for x in (-3.2, 3.2) for y, z in (a, b) for d in (0, .05)])


# --- Pose ---


@modele("parking", "Sol goudronné du parking, parvis de la station et du garage")
def parking(m):
    """90 × 60 m autour de (0, 0). Les peintures et l'usure sont dans `goudron.py`."""
    enrobe = m.matiere("goudron")
    pan = [(-45, -30, 45, 30), (45, -14, 57, 14), (-52, -1, -45, 11)]  # x0, y0, x1, y1 (Blender)
    z = HAUT_PARKING
    for x0, y0, x1, y1 in pan:
        # Dessus : une grille de 1 m, dont les sommets portent les nuances. Un rang sur deux décale
        # son image d'un carreau, pour que la simplification au loin garde ces sommets.
        xs, ys = np.linspace(x0, x1, round(x1 - x0) + 1), np.linspace(y0, y1, round(y1 - y0) + 1)
        for i, (a, b) in enumerate(zip(ys, ys[1:])):
            o = m.nappe([[((x, y, z), (x + enrobe.metres * (i % 2), y)) for x in xs] for y in (a, b)], enrobe)
            m.teinter(o, lambda x, y, _: tuple(map(float, teinte_parking(np.float64(x), np.float64(-y)))))
        # Flancs, fondus dans l'herbe : pas de marche pour une roue.
        gx, dx = 0.6 if x0 != -45 else 0, 0.6 if x1 != 45 else 0
        haut = [(x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z)]
        bas = [(x0 - gx, y0 - .6, z - .3), (x1 + dx, y0 - .6, z - .3), (x1 + dx, y1 + .6, z - .3), (x0 - gx, y1 + .6, z - .3)]
        o = m.maille(haut + bas, [(k, k + 4, (k + 1) % 4 + 4, (k + 1) % 4) for k in range(4)], enrobe, uv="z", lisse=False)
        m.teinter(o, lambda *_: (0.50, 0.44, 0.36))
        m.choc_boite(((x0 + x1) / 2, (y0 + y1) / 2, HAUT_PARKING - 0.15), (x1 - x0, y1 - y0, 0.3))


def teinte_parking(x, z):
    """Allées polies et pâles, places grasses, bords terreux (repère moteur)."""
    t = patine(x, z) + 0.02
    dalle = np.abs(x) <= 45
    allees = np.maximum.reduce([bosse(z, -22.5, 3.2), bosse(z, -7.0, 2.6), bosse(z, 5.5, 3.2)]) * np.clip((44 - np.abs(x)) / 8, 0, 1) * dalle
    entree = np.maximum(bosse(x, 0, 3.0) * np.clip((-z - 17) / 5, 0, 1), bosse(np.abs(x - 50.5), 3.2, 1.3) * np.clip((13 - np.abs(z)) / 4, 0, 1))
    t = t + 0.13 * np.maximum(allees, entree)
    k = np.round((x + 30) / 6)
    place = bosse(x, -30 + 6 * k, 1.0) * bosse(z, -15, 2.0) * (np.abs(x) < 33)
    t = t - 0.16 * place - 0.10 * bosse(np.abs(x - 50.5), 2.6, 1.0) * bosse(z, 0, 3.5)
    bx = np.where(np.abs(z + np.where(x < 0, 5, 0)) < np.where(x < 0, 6, 14), np.where(x < 0, x + 52, 57 - x), 45 - np.abs(x))
    bz = np.where(np.abs(x) <= 45, 30 - np.abs(z), np.where(x > 0, 14 - np.abs(z), 6 - np.abs(z + 5)))
    sale = np.clip(1 - np.minimum(bx, bz) / 2.2, 0, 1) * (0.35 + 0.75 * nuage(x, z, 4, 4))
    t, sale = np.clip(t, 0.28, 1)[..., None], np.clip(sale, 0, 1)[..., None]
    return t * (1 - sale * (1 - np.array([0.92, 0.79, 0.62])))


def poses():
    v, sortie = voie(), []

    def pose(nom, modele_, p, lacet=0.0):
        sortie.append({"nom": f"route/{nom}", "modele": modele_, "position": [round(float(x), 3) for x in p], "lacet": round(float(lacet), 2), "echelle": 1})

    mot = lambda o: (o[0], o[2], -o[1])
    for n in range(TRONCONS):
        pose(f"troncon_{n + 1:02d}", f"route_{n + 1:02d}", mot(origine(n)))
    for a, nom in zip(ACCES, ("parking", "nature", "eau")):
        pose(f"acces_{nom}", f"route_acces_{nom}", mot(origine_acces(a["k"])))
    for i, (s0, s1, *_) in enumerate(GLISSIERES):
        pose(f"glissiere_{i + 1:02d}", f"glissiere_{i + 1:02d}", mot(Rangs(s0, s1, 1, False).origine))

    def file(nom, modele_, s0, nombre, cote, e, long):
        """Modules droits bout à bout sur la courbe parallèle, face à la route."""
        s = s0
        for i in range(nombre):
            a = v.xz(s, cote * e)
            t = np.arange(s, s + 2 * long, 0.02)
            q = v.xz(t, np.full(len(t), cote * e))
            k = int(np.argmax(np.linalg.norm(q - a, axis=1) >= long))
            b, s = q[k], float(t[k])
            u = (b - a) / long
            f = np.array([u[1], -u[0]]) * cote       # vers la route
            bas = min(float(sol(*(a + (b - a) * w))) for w in (0, .25, .5, .75, 1))
            c = (a + b) / 2
            pose(f"{nom}_{i + 1:02d}", modele_, (c[0], bas, c[1]), math.degrees(math.atan2(-f[0], -f[1])))

    pose("parking", "parking", (0, 0, 0))
    file("muret", "muret_pierre", 802, 12, 1, 5.7, 4.0)
    file("mur_epingle", "mur_soutenement", 1262, 4, -1, 6.3, 6.0)
    file("mur_tranchee", "mur_soutenement", 634, 5, 1, 6.3, 6.0)
    return sortie


if __name__ == "__main__":
    if sys.argv[1:] == ["terrain"]:
        print(json.dumps(hauteurs()[1]))
        raise SystemExit
    fichier = DECORS / "poses/route.json"
    fichier.parent.mkdir(exist_ok=True)
    fichier.write_text("[\n" + ",\n".join(json.dumps(p, ensure_ascii=False) for p in poses()) + "\n]\n", encoding="utf8")
    v = voie()
    g = np.array([v.haut(v.s, e) - sol(*v.xz(v.s, e).T) for e in np.linspace(-DEMI, DEMI, 31)])
    print(f"{len(poses())} poses ; chaussée au-dessus du sol : {g.min():.3f} m au moins, {np.median(g):.3f} en médiane, "
          f"{g.max():.2f} au plus (s = {v.s[g.max(0).argmax()]:.0f}) ; {len(hauteurs()[1])} points de terrain à corriger")
