"""Roche de montagne : rochers, éboulis, falaises et aiguille, plus leur pose sur la carte.

Un rocher est un champ de distance : un volume taillé par des plans, puis débité en blocs par des
lits et deux familles de fractures (chaque bloc avance ou recule d'un cran), usé et bruité. On en
tire un maillage, réduit au budget, avec des UV dépliées d'un seul tenant : les coutures restent
rares et le moteur peut simplifier le modèle de loin.

`python decors/modeles/rochers.py` écrit `decors/poses/rochers.json` ;
`python decors/modeles/rochers.py scene image.png` montre la composition au bord de la route.
"""

import json
import math
import pathlib
import sys

if __name__ == "__main__":
    sys.path[:0] = [str(pathlib.Path(__file__).resolve().parents[1] / "outils")]

from commun import DECORS, FICHES, TAU, _bm_coque, apercu, modele  # noqa: E402

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Euler, Matrix, Vector  # noqa: E402
from scipy import sparse  # noqa: E402
from scipy.ndimage import gaussian_filter, map_coordinates  # noqa: E402
from scipy.sparse.linalg import splu  # noqa: E402


VIVE = 58  # angle au-delà duquel une arête reste coupante
SOUS_TERRE = -0.32


# --- Champ de distance (négatif dans la roche) ---
def unitaire(v):
    v = np.asarray(v, float)
    return v / np.linalg.norm(v)


def bruit3(p, g, taille, octaves=1):
    """Bruit lissé de −1 à 1 environ ; `taille` : distance entre deux bosses."""
    total, force = 0.0, 1.0
    for _ in range(octaves):
        t = g.random((16, 16, 16)) * 2 - 1
        total = total + force * map_coordinates(t, (p / taille + g.random(3) * 16).T, order=1, mode="grid-wrap")
        taille, force = taille / 2.1, force * 0.5
    return total


def polyedre(p, plans, arrondi=0.0):
    """Volume taillé par des plans (normale, distance) ; `arrondi` use les arêtes (m)."""
    d = np.stack([p @ unitaire(n) - k for n, k in plans])
    if arrondi:
        return arrondi * np.log(np.exp(np.clip(d / arrondi, -60, 60)).sum(0))
    return d.max(0)


def blocs(p, g, axes, tailles, cran, fente=0.0, trait=0.05, pas=0.1):
    """Recul de chaque bloc découpé par les lits (`axes[0]`) et les fractures (les autres axes).
    `cran` : recul maximal ; `fente` : creux laissé au bord des blocs sur `trait` m."""
    coord, lignes = [], []
    for k, (a, t) in enumerate(zip(axes, tailles)):
        c = p @ unitaire(a) + bruit3(p, g, t * 4) * t * 0.22
        if k:  # Les fractures ne traversent pas tous les lits au même endroit.
            j = np.searchsorted(lignes[0], coord[0])
            c = c + (g.random(len(lignes[0]) + 1) * t)[j]
        nb = int((c.max() - c.min()) / t * 1.6) + 4
        coord.append(c)
        lignes.append(c.min() - t + np.cumsum(t * g.uniform(0.35, 1.65, nb)))
    table = g.random([len(x) + 1 for x in lignes]) ** 1.4
    ids, poids, bord = [], [], 0.0
    for c, x in zip(coord, lignes):
        i = np.searchsorted(x, c)
        bas, haut = c - x[np.maximum(i - 1, 0)], x[np.minimum(i, len(x) - 1)] - c
        pres = np.where(bas < haut, -1, 1)
        d = np.minimum(np.abs(bas), np.abs(haut))
        ids.append((i, np.clip(i + pres, 0, len(x))))
        poids.append(0.5 * np.clip(1 - d / (0.9 * pas), 0, 1))  # passage d'un bloc à l'autre
        bord = np.maximum(bord, np.exp(-((d / trait) ** 2)) * g.uniform(0.5, 1))
    recul = 0.0
    for k in range(2 ** len(ids)):
        w, idx = 1.0, []
        for a in range(len(ids)):
            b = k >> a & 1
            w = w * (poids[a] if b else 1 - poids[a])
            idx.append(ids[a][b])
        recul = recul + w * table[tuple(idx)]
    if fente:
        bord = bord * np.clip(0.5 + 1.2 * bruit3(p, g, tailles[0] * 2.5), 0, 1)
    return recul * cran + bord * fente


def maille_du_champ(champ, bas, haut, pas, flou=0.0):
    """Surface du champ (« surface nets ») : sommets et quadrilatères, plus gros morceau seul. `flou`
    (en pas) efface les éclats trop minces."""
    bas, haut = np.array(bas, float), np.array(haut, float)
    n = np.ceil((haut - bas) / pas).astype(int) + 1
    ijk = np.stack(np.meshgrid(*[np.arange(k) for k in n], indexing="ij"), -1)
    f = champ((bas + ijk * pas).reshape(-1, 3)).reshape(n)
    if flou:
        f = gaussian_filter(f, flou)
    f[0], f[-1], f[:, 0], f[:, -1], f[:, :, 0], f[:, :, -1] = (1e-3 + abs(x) for x in (f[0], f[-1], f[:, 0], f[:, -1], f[:, :, 0], f[:, :, -1]))
    dans = f < 0
    m = n - 1
    somme, compte = np.zeros((*m, 3)), np.zeros(m)
    unite = np.eye(3, dtype=int)
    aretes = []
    for a in range(3):
        b, c = (a + 1) % 3, (a + 2) % 3
        fin = [slice(None)] * 3
        fin[a] = slice(0, n[a] - 1)
        dec = [slice(None)] * 3
        dec[a] = slice(1, None)
        coupe = np.argwhere(dans[tuple(fin)] != dans[tuple(dec)])
        f0, f1 = f[tuple(coupe.T)], f[tuple((coupe + unite[a]).T)]
        pt = coupe + (f0 / (f0 - f1))[:, None] * unite[a]
        quatre = []
        for db, dc in ((0, 0), (1, 0), (1, 1), (0, 1)):
            cel = coupe - db * unite[b] - dc * unite[c]
            ok = ((cel >= 0) & (cel < m)).all(1)
            np.add.at(somme, tuple(cel[ok].T), pt[ok])
            np.add.at(compte, tuple(cel[ok].T), 1)
            quatre.append(np.where(ok, np.ravel_multi_index(np.clip(cel, 0, m - 1).T, m), -1))
        q = np.stack(quatre, 1)
        q = np.where(dans[tuple(coupe.T)][:, None], q, q[:, ::-1])
        aretes.append(q[(q >= 0).all(1)])
    plein = compte.ravel() > 0
    num = np.cumsum(plein) - 1
    s = bas + pas * somme.reshape(-1, 3)[plein] / compte.ravel()[plein][:, None]
    q = num[np.concatenate(aretes)]
    lien = sparse.coo_matrix((np.ones(len(q) * 3), (np.repeat(q[:, 0], 3), q[:, 1:].ravel())), shape=(len(s), len(s)))
    _, morceau = sparse.csgraph.connected_components(lien, directed=False)
    gros = morceau[q[:, 0]] == np.bincount(morceau).argmax()
    return s, q[gros]


# --- Dépliage : garde les longueurs (« as rigid as possible »), sans couture ou avec une seule ---
def deplie(s, t, uv, tours=12):
    e = s[t]
    a, b = e[:, 1] - e[:, 0], e[:, 2] - e[:, 0]
    la = np.maximum(np.linalg.norm(a, axis=1), 1e-6)
    x = (a * b).sum(1) / la
    y = np.sqrt(np.maximum((b * b).sum(1) - x * x, 1e-10))
    plat = np.stack([np.zeros((len(t), 2)), np.c_[la, 0 * la], np.c_[x, y]], 1)
    ii, jj, w, d = [], [], [], []
    for k in range(3):
        i, j, o = k, (k + 1) % 3, (k + 2) % 3
        u, v = plat[:, i] - plat[:, o], plat[:, j] - plat[:, o]
        cot = (u * v).sum(1) / np.maximum(np.abs(u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0]), 1e-9)
        ii.append(t[:, i]), jj.append(t[:, j]), d.append(plat[:, i] - plat[:, j])
        w.append(np.clip(cot, 0.05, 20))
    ii, jj, w, d = np.concatenate(ii), np.concatenate(jj), np.concatenate(w), np.concatenate(d)
    n, tri = len(s), np.tile(np.arange(len(t)), 3)
    lap = sparse.coo_matrix((np.r_[w, w, -w, -w], (np.r_[ii, jj, ii, jj], np.r_[ii, jj, jj, ii])), shape=(n, n)).tocsc()
    solveur = splu(lap + sparse.identity(n, format="csc") * 1e-7)
    dc = d @ [1, 1j]
    for _ in range(tours):
        z = (uv[ii] - uv[jj]) @ [1, 1j]
        # Chaque triangle tourne, ou se retourne s'il est sous un surplomb : le motif s'y replie en
        # miroir au lieu de s'écraser.
        droit, miroir = np.zeros(len(t), complex), np.zeros(len(t), complex)
        np.add.at(droit, tri, w * z * np.conj(dc))
        np.add.at(miroir, tri, w * z * dc)
        plie = np.abs(miroir) > np.abs(droit)
        r = np.where(plie, miroir, droit)
        r = r / np.maximum(np.abs(r), 1e-12)
        but = r[tri] * np.where(plie[tri], np.conj(dc), dc) * w
        but = np.stack([but.real, but.imag], 1)
        m = np.zeros((n, 2))
        np.add.at(m, ii, but)
        np.add.at(m, jj, -but)
        uv = solveur.solve(m)
    z = uv[t]
    j = np.linalg.solve(np.stack([plat[:, 1] - plat[:, 0], plat[:, 2] - plat[:, 0]], 1), np.stack([z[:, 1] - z[:, 0], z[:, 2] - z[:, 0]], 1))
    etirement = np.percentile(np.linalg.svd(j, compute_uv=False), (2, 50, 98))
    return uv, etirement


def reduit(me, triangles):
    """Contraction d'arêtes de Blender jusqu'à `triangles`."""
    me.calc_loop_triangles()
    o = bpy.data.objects.new("reduit", me)
    bpy.context.scene.collection.objects.link(o)
    d = o.modifiers.new("d", "DECIMATE")
    d.ratio, d.use_collapse_triangulate = min(1, triangles / len(me.loop_triangles)), True
    r = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    return r


def pierre(m, champ, bas, haut, pas, triangles, mat, mousse=None, coupe=(), falaise=False, place=None,
           seuil=0.75, haut_mousse=0.0, flou=0.0):
    """Maille le champ, retire ce qui est sous terre (`coupe` : plans (point, normale) dont on ôte
    l'avant), réduit, déplie et habille. `mousse` couvre les dessus dont la normale dépasse `seuil`.
    `place` : déplacement final des sommets."""
    s, q = maille_du_champ(champ, bas, haut, pas, flou)
    me = bpy.data.meshes.new("roche")
    me.from_pydata(s.tolist(), [], q.tolist())
    # On réduit d'abord un peu trop haut, la coupe franche enlève ensuite le pied et le dos.
    bm = bmesh.new()
    bm.from_mesh(me)
    for point, normale in coupe:
        bmesh.ops.bisect_plane(bm, geom=[*bm.verts, *bm.edges, *bm.faces], plane_co=point, plane_no=normale, clear_outer=True)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(me)
    bm.free()
    me = reduit(me, triangles)
    if place is not None:
        me.transform(place)
    bm = bmesh.new()
    bm.from_mesh(me)
    bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 3])
    bmesh.ops.dissolve_degenerate(bm, edges=bm.edges, dist=0.002)
    bmesh.ops.triangulate(bm, faces=[f for f in bm.faces if len(f.verts) > 3])
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    bm.to_mesh(me)
    me.validate()
    bm.clear()
    bm.from_mesh(me)
    if not falaise:
        fend(bm)
    bm.verts.index_update()
    s = np.array([v.co for v in bm.verts])
    t = np.array([[v.index for v in f.verts] for f in bm.faces])
    bm.free()
    centre = (s.min(0) + s.max(0)) / 2
    if falaise:
        uv = np.c_[s[:, 0], s[:, 2] + s[:, 1].max() - s[:, 1]]
    else:
        d = s - [centre[0], centre[1], s[:, 2].min()]
        ray = np.hypot(d[:, 0], d[:, 1]) + 1e-6
        angle = np.arctan2(ray, d[:, 2]) * np.linalg.norm(d, axis=1).mean()
        # Le pied regarde le bas de l'image : les lits restent horizontaux vus de l'avant.
        uv = -d[:, :2] / ray[:, None] * angle[:, None]
    uv, etirement = deplie(s, t, uv)
    m.etirement = max(getattr(m, "etirement", 0), etirement[2], 1 / etirement[0])
    couche = me.uv_layers.new(name="UVMap")
    couche.data.foreach_set("uv", (uv[t] / mat.metres).ravel())
    me = habits(me, m.options["lisser"])
    o = m.ajoute(me, mat, uv=None)
    if mousse:
        me.materials.append(mousse.mat)
        g = np.random.default_rng(5)
        tri = np.array([p.vertices for p in me.polygons])
        c = np.array([p.center for p in me.polygons])
        n = np.array([p.normal.z for p in me.polygons]) + 0.12 * bruit3(c, g, 1.2, 2)
        # Vote des voisins : la limite de la mousse est une ligne simple, pas un damier.
        for _ in range(3):
            v = np.bincount(tri.ravel(), np.repeat(n, 3), len(s)) / np.maximum(np.bincount(tri.ravel(), minlength=len(s)), 1)
            n = v[tri].mean(1)
        me.polygons.foreach_set("material_index", ((n > seuil) & (c[:, 2] > haut_mousse)).astype(np.int32))
    return o


def fend(bm):
    """Ouvre une couture, du sommet au pied, à l'arrière du rocher (−Y)."""
    import heapq
    bord = {v for v in bm.verts if v.is_boundary}
    if not bord:
        return
    depart = max(bm.verts, key=lambda v: v.co.z)
    cout, avant, tas, k = {depart: 0.0}, {}, [(0.0, 0, depart)], 0
    while tas:
        c, _, v = heapq.heappop(tas)
        if v in bord:
            break
        for e in v.link_edges:
            w = e.other_vert(v)
            n = c + e.calc_length() * (1 + 3 * max(0.0, 0.5 + v.normal.y))
            if n < cout.get(w, 1e9):
                cout[w], avant[w], k = n, (v, e), k + 1
                heapq.heappush(tas, (n, k, w))
    aretes = []
    while v in avant:
        v, e = avant[v]
        aretes.append(e)
    # Le tiers du haut reste d'un seul tenant : le dessus n'a pas de couture.
    bmesh.ops.split_edges(bm, edges=aretes[:max(1, len(aretes) * 3 // 4)])


def habits(me, angle):
    """Normales pesées par l'aire : les grands pans restent plats et les arêtes s'usent. Seules les
    arêtes de plus de `angle` degrés sont coupées, pour laisser le moteur simplifier le reste."""
    me.shade_smooth()
    me.set_sharp_from_angle(angle=math.radians(angle))
    o = bpy.data.objects.new("habits", me)
    bpy.context.scene.collection.objects.link(o)
    d = o.modifiers.new("n", "WEIGHTED_NORMAL")
    d.keep_sharp, d.weight = True, 60
    r = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    return r


def axes_de(g, incline=8, tourne=0.0):
    """Lits presque plats et deux familles de fractures presque droites."""
    a = math.radians(g.uniform(-1, 1) * incline)
    b = tourne + g.uniform(-0.25, 0.25)
    return [(math.sin(a), 0.3 * math.sin(a), 1), (math.cos(b), math.sin(b), g.uniform(-.15, .15)),
            (-math.sin(b + 0.25), math.cos(b + 0.25), g.uniform(-.2, .2))]




def rocher(m, graine, plans, demi, haut, pas, triangles, usure=0.03, cran=0.1, lits=0.35, tourne=0.0, incline=8,
           entaille=None, moussu=False, garder=0.45, flou=0.0):
    """Rocher de demi-emprise `demi` (x, y) et de hauteur `haut`."""
    g0 = np.random.default_rng(graine)
    axes = axes_de(g0, incline, tourne)
    t = min(demi)

    def champ(p):
        g = np.random.default_rng(graine)
        q = p + 0.05 * t * np.stack([bruit3(p, g, t * 1.1, 2) for _ in range(3)], 1)
        d = polyedre(q, plans, usure)
        if entaille:
            d = np.maximum(d, -entaille(q))
        d = d + blocs(p, g, axes, (lits, lits * 2.2, lits * 1.9), cran, cran * 0.35, pas * 1.8, pas)
        d = d + blocs(p, g, axes, (lits * 0.28, lits * 1.1, lits * 0.9), cran * 0.3, 0, 0.05, pas)
        return d + 0.018 * t * bruit3(p, g, t * 0.35, 3)
    roche = m.matiere("roche_moussue" if moussu else "roche", taille=512, echelle=0.6)
    o = pierre(m, champ, (-demi[0] - .1, -demi[1] - .1, SOUS_TERRE - 0.25), (demi[0] + .1, demi[1] + .1, haut + .1), pas,
               triangles, roche, coupe=[((0, 0, SOUS_TERRE), (0, 0, -1))], flou=flou)
    m.choc_triangles(o, garder=garder)
    return o


def taille_brute(g, demi, haut, nombre, penche=0.25):
    """Plans d'un bloc : `nombre` faces de côté, un dessus incliné et des arêtes abattues."""
    plans = [((0, 0, -1), 1.0), ((g.uniform(-.2, .2), g.uniform(-.2, .2), 1), haut * 0.93)]
    for k in range(nombre):
        a = TAU * (k + g.uniform(-0.28, 0.28)) / nombre
        n = (math.cos(a), math.sin(a), g.uniform(-0.05, 2 * penche))
        r = 1 / math.hypot(math.cos(a) / demi[0], math.sin(a) / demi[1])
        plans.append((n, r * g.uniform(0.86, 1.0) + n[2] * haut * 0.25))
        if g.random() < 0.6:
            n = (math.cos(a + .3), math.sin(a + .3), g.uniform(0.8, 1.6))
            plans.append((n, (r * 0.72 + n[2] * haut * g.uniform(0.78, 0.92)) / math.hypot(1, n[2])))
    return plans


# --- Rochers ---
@modele("rocher_1", "Dalle de calcaire couchée, 3,2 m", lisser=VIVE)
def rocher_1(m):
    g = np.random.default_rng(11)
    rocher(m, 11, [((0, 0, -1), 1), ((0.24, 0.10, 1), 0.72), ((1, 0.2, 0.1), 1.5), ((-1, 0.35, 0.25), 1.45), ((0.15, 1, 0.15), 0.95),
                   ((-0.3, -1, -0.1), 1.0), ((0.8, -1, 0.3), 1.35), ((-0.7, 1, 0.5), 1.25)],
           (1.75, 1.3), 1.15, 0.045, 1900, usure=0.025, cran=0.09, lits=0.22, incline=14, tourne=g.uniform(0, 1))


@modele("rocher_2", "Bloc éboulé, 1,8 m de haut", lisser=VIVE)
def rocher_2(m):
    rocher(m, 23, taille_brute(np.random.default_rng(22), (1.25, 1.05), 1.8, 5, 0.12), (1.45, 1.3), 1.9, 0.045, 2400,
           usure=0.03, cran=0.16, lits=0.5, tourne=0.4, incline=12)


@modele("rocher_3", "Lame pointue et penchée, 3,3 m de haut", lisser=VIVE)
def rocher_3(m):
    plans = [((0, 0, -1), 1), ((1, 0.12, 0.10), 1.02), ((-1, 0.25, 0.42), 1.02), ((0.1, 1, 0.20), 0.78), ((-0.15, -1, 0.16), 0.72),
             ((0.9, -0.8, 0.30), 1.12), ((-0.75, 0.25, 1), 2.35), ((0.5, 0.9, 0.75), 1.75), ((-0.8, -0.9, 0.35), 0.98)]
    rocher(m, 34, plans, (1.5, 1.2), 3.6, 0.055, 2600, usure=0.02, cran=0.10, lits=0.8, tourne=0.15, incline=22)


@modele("rocher_4", "Bloc fendu en deux, 2,6 m", lisser=VIVE)
def rocher_4(m):
    n, a = unitaire((1, 0.35, -0.16)), unitaire((1, 0.35, 0.06))

    def fissure(q):
        # Un coin ouvert vers le haut : la moitié droite a glissé.
        return np.maximum(q @ n - 0.14, -(q @ a) + 0.02 - 0.10 * bruit3(q, np.random.default_rng(4), 0.6))
    rocher(m, 45, taille_brute(np.random.default_rng(47), (1.45, 1.15), 2.0, 6, 0.10), (1.65, 1.35), 2.15, 0.045, 3000,
           usure=0.03, cran=0.12, lits=0.45, tourne=0.34, entaille=fissure, flou=1.2)


@modele("rocher_5", "Bloc aux arêtes usées, couvert de mousse, 1 m", lisser=VIVE)
def rocher_5(m):
    rocher(m, 56, taille_brute(np.random.default_rng(61), (0.80, 0.62), 0.78, 6, 0.3), (0.95, 0.8), 0.95, 0.028, 1300,
           usure=0.07, cran=0.07, lits=0.28, tourne=0.6, incline=15, moussu=True)


# --- Éboulis ---
def caillou(m, g, mat, centre, demi, triangles=0, pente=0.0):
    """Bloc anguleux posé sur une `pente` qui monte vers −Y : taillé comme un rocher, ou simple éclat si `triangles` vaut 0."""
    couche = Matrix.Rotation(-math.atan(pente), 4, "X")
    if not triangles:
        pts = g.uniform(-1, 1, (15, 3))
        pts = pts / np.abs(pts).max(1)[:, None] * g.uniform(0.7, 1, (15, 1)) * demi * [1, g.uniform(0.55, 0.9), g.uniform(0.4, 0.7)]
        bm = _bm_coque([Vector(p) for p in pts])
        bm.verts.index_update()
        s, f = [v.co.copy() for v in bm.verts], [[v.index for v in x.verts] for x in bm.faces]
        bm.free()
        place = Matrix.Translation(centre) @ couche @ Euler((g.uniform(-.3, .3), g.uniform(-.3, .3), g.uniform(0, TAU))).to_matrix().to_4x4()
        return m.maille([place @ p for p in s], f, mat)
    graine = int(g.integers(1 << 30))
    plans = taille_brute(g, (demi, demi * g.uniform(0.6, 0.85)), demi * g.uniform(0.6, 1.05), int(g.integers(4, 6)), 0.25)
    haut, plans[0] = plans[1][1] + demi * 0.35, ((0, 0, -1), 1.0 * demi)

    def champ(p):
        h = np.random.default_rng(graine)
        q = p + 0.05 * demi * np.stack([bruit3(p, h, demi) for _ in range(3)], 1)
        d = polyedre(q, plans, 0.02 * demi) + 0.025 * demi * bruit3(p, h, demi * 0.4, 2)
        return d + blocs(p, h, axes_de(h, 25), (demi * 0.5, demi, demi), 0.12 * demi, 0, 0.05, demi / 11)
    place = Matrix.Translation(centre) @ couche @ Euler((g.uniform(-.3, .3), g.uniform(-.3, .3), g.uniform(0, TAU))).to_matrix().to_4x4()
    return pierre(m, champ, (-1.3 * demi, -1.3 * demi, -1.1 * demi), (1.3 * demi, 1.3 * demi, haut), demi / 11, triangles, mat,
                  coupe=[((0, 0, -0.85 * demi), (0, 0, -1))], place=place)


# Emprise (x, y), pente du terrain qui les porte et bosse de chaque éboulis.
EBOULIS = {"eboulis_1": ((3.4, 2.7), 0.55, 0.55), "eboulis_2": ((4.0, 2.2), 0.30, 0.45)}


def eboulis(m, graine, blocs_):
    """Éboulis pour un pied de talus (le haut vers −Y) : nappe de pierraille inclinée et blocs,
    les plus gros en bas."""
    demi, pente, haut = EBOULIS[m.nom]
    g = np.random.default_rng(graine)
    roche, gravier = m.matiere("roche", taille=512, echelle=0.6), m.matiere("pierraille")
    phase = g.uniform(0, TAU, 4)

    def rayon(a):
        return 1 + 0.10 * np.sin(2 * a + phase[0]) + 0.07 * np.sin(3 * a + phase[1]) + 0.05 * np.sin(7 * a + phase[2])

    def nappe(x, y):
        """Hauteur de la nappe : le talus, plus une bosse."""
        a, d = np.arctan2(y / demi[1], x / demi[0]), np.hypot(x / demi[0], y / demi[1])
        d = d / rayon(a)
        p = np.stack([np.ravel(x), np.ravel(y), 0 * np.ravel(x)], 1).astype(float)
        bosse = bruit3(p, np.random.default_rng(graine), 1.1, 3).reshape(np.shape(x))
        bombe = np.sqrt(np.clip(1 - d, 0, 1)) - 1.2 * np.clip(d - 1, 0, 1)
        return pente * (demi[1] - np.asarray(y)) + haut * bombe + 0.10 * bosse * np.clip(1.2 - d, 0, 1) - 0.05

    rangs = []
    for i in range(13):  # le dernier rang est une jupe enterrée
        d = min((i / 11) ** 0.9 * 1.10, 1.15)
        a = np.linspace(0, TAU, 31)
        x, y = d * rayon(a) * np.cos(a) * demi[0], d * rayon(a) * np.sin(a) * demi[1]
        z = nappe(x, y) - (1.1 if i == 12 else 0)
        rangs.append([(Vector((float(x[k]), float(y[k]), float(z[k]))), (float(x[k]), float(y[k]))) for k in range(31)])
    tas = m.nappe(list(reversed(rangs)), gravier)
    bm = bmesh.new()
    bm.from_mesh(tas.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.001)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if sum(f.normal.z for f in bm.faces) < 0:
        bmesh.ops.reverse_faces(bm, faces=bm.faces)
    bm.to_mesh(tas.data)
    bm.free()
    poses, objets = [], [tas]
    for k in range(blocs_):
        r = float(np.interp(k / blocs_, (0, .06, .2, .5, 1), (0.80, 0.50, 0.28, 0.17, 0.09))) * g.uniform(0.85, 1.15)
        for _ in range(60):
            a, d = g.uniform(0, TAU), math.sqrt(g.random()) * 0.97
            x, y = d * float(rayon(a)) * math.cos(a) * demi[0], d * float(rayon(a)) * math.sin(a) * demi[1]
            # Les gros blocs roulent jusqu'au pied.
            if (r < 0.4 or y > 0.1 * demi[1]) and all(math.hypot(x - u, y - v) > 0.85 * (r + w) for u, v, w in poses):
                break
        poses.append((x, y, r))
        z = float(nappe(np.array([x]), np.array([y]))[0])
        tri = int(np.interp(r, (0.3, 0.8), (110, 340))) if r > 0.3 else 0
        objets.append(caillou(m, g, roche, (x, y, z + (-0.12 if tri else 0.05) * r), r, tri, pente))
    # Les cailloux de moins de 20 cm ne comptent pas : on roule et on marche dessus.
    gros = [o for o, p in zip(objets[1:], poses) if p[2] > 0.22]
    for o, p in zip(objets[1:], poses):
        if p[2] <= 0.22:
            o["traversable"] = True
    m.choc_triangles([tas, *gros], garder=0.62)


@modele("eboulis_1", "Éboulis de 7 m pour une pente de 30° (haut vers l'arrière)", lisser=32)
def eboulis_1(m):
    eboulis(m, 71, 78)


@modele("eboulis_2", "Coulée d'éboulis de 8 m pour une pente de 17°", lisser=32)
def eboulis_2(m):
    eboulis(m, 83, 84)


@modele("pierres", "Poignée de cailloux au bord de la route, on roule dessus", lisser=32)
def pierres(m):
    g = np.random.default_rng(9)
    roche = m.matiere("roche", taille=256, echelle=0.25, traversable=True)
    for k in range(34):
        r = float(np.interp(k / 34, (0, .15, .5, 1), (0.10, 0.06, 0.035, 0.018))) * g.uniform(0.85, 1.1)
        a, d = g.uniform(0, TAU), abs(g.normal(0, 0.30))
        caillou(m, g, roche, (math.cos(a) * d * 1.5, math.sin(a) * d, 0.12 * r), r)


# --- Falaises ---
def falaise(m, graine, long, haut, epais, triangles, eperons, lits=1.5, cran=0.9, recul=0.20, garder=0.42):
    """Module de falaise : face avant +Y, pied à y = 0 environ, dos ouvert à y = −épaisseur."""
    pas, dem = 0.11, long / 2
    axes = axes_de(np.random.default_rng(graine), 7, 0.35)

    def crete(x):
        """Hauteur du haut de la paroi : baisse aux deux bouts, avec des crans d'éperon en éperon."""
        t = np.clip(np.abs(x) / dem, 0, 1.3)
        h = haut * (1 - 0.62 * t ** 2.6)
        return h + 0.4 * np.sin(x * 0.7 + graine) + 0.2 * np.sin(x * 2.3 + 2 * graine)

    def champ(p):
        g = np.random.default_rng(graine)
        x, y, z = p.T
        q = p + 0.20 * np.stack([bruit3(p, g, 3.0, 2) for _ in range(3)], 1)
        # Éperons et dièdres : pans verticaux inclinés, en saillie les uns sur les autres.
        face = np.full(len(p), 9.0)
        for cx, av, demi_l, angle in eperons:
            n1, n2 = unitaire((math.sin(angle), math.cos(angle), recul)), unitaire((math.sin(angle + 1.15), math.cos(angle + 1.15), 0.12))
            n3 = unitaire((math.sin(angle - 1.0), math.cos(angle - 1.0), 0.15))
            c = np.array([cx, av, 0])
            face = np.minimum(face, np.stack([(q - c) @ n1, (q - c) @ n2 - demi_l, (q - c) @ n3 - demi_l]).max(0))
        # Le pied s'élargit : dans une pente, la paroi rejoint l'herbe au lieu d'y pendre.
        face = face - 0.85 * np.maximum(0.6 - z, 0)
        t = np.clip(np.abs(x) / dem, 0, 1.3)
        fond = (y + 0.95 + 1.8 * t ** 4 + recul * z) / 1.02
        face = np.minimum(face, fond - 0.85 * np.maximum(0.6 - z, 0) + 0.5 * bruit3(p, g, 2.6, 2))
        bouts = np.abs(x) - dem + 0.6 + 0.8 * bruit3(p, g, 2.2, 2)
        c = crete(x)
        # Derrière la crête, la roche redescend et disparaît dans le talus.
        dessus = (z - c + 0.55 * np.maximum(-y - 2.3, 0) ** 1.25 + 0.25 * bruit3(p, g, 1.6, 3)) * 0.9
        k = 0.22
        d = k * np.log(np.exp(np.clip(face / k, -50, 50)) + np.exp(np.clip(dessus / k, -50, 50)) + np.exp(np.clip(bouts / k, -50, 50)))
        # Près du haut et du pied, la roche est usée : les crans s'effacent.
        vif = np.clip((c - z) / 2.2, 0.12, 1) * np.clip((z + 1.2) / 2.4, 0.3, 1)
        d = d + vif * blocs(p, g, axes, (lits, lits * 1.5, lits * 1.3), cran, 0.25, 0.17, pas)
        d = d + vif * blocs(p, g, axes, (lits * 0.3, lits * 0.8, lits * 0.7), cran * 0.28, 0.08, 0.13, pas)
        return d + 0.05 * bruit3(p, g, 0.8, 3)

    roche, verte = m.matiere("roche", taille=512), m.matiere("roche_moussue", taille=512)
    o = pierre(m, champ, (-dem - .8, -epais - .6, -2.6), (dem + .8, 4.2, haut + 1.4), pas, triangles, roche, verte,
               [((0, 0, -2.0), (0, 0, -1)), ((0, -epais, 0), (0, -1, 0))], falaise=True, flou=0.6, seuil=0.72, haut_mousse=1.0)
    m.choc_triangles(o, garder=garder)
    return o


EPERONS = {
    1: [(-5.8, -0.5, 1.9, -0.25), (-1.6, 0.3, 1.8, 0.18), (3.0, -0.4, 1.7, -0.12), (6.6, -0.9, 1.6, 0.35)],
    2: [(-3.9, 0.1, 2.3, 0.22), (1.6, -0.5, 1.9, -0.3), (4.9, -0.7, 1.4, 0.2)],
    3: [(-7.4, -0.8, 1.9, 0.1), (-3.0, 0.5, 2.2, -0.2), (2.2, -0.5, 2.1, 0.28), (6.6, 0.1, 2.1, -0.1)],
}


@modele("falaise_1", "Paroi de 18 m, 9 m de haut : trois éperons et des vires", lisser=VIVE)
def falaise_1(m):
    falaise(m, 101, 18, 9, 5.6, 11000, EPERONS[1], lits=1.4, garder=0.5)


@modele("falaise_2", "Paroi de 14 m, 7,5 m de haut, massive", lisser=VIVE)
def falaise_2(m):
    falaise(m, 202, 14, 7.5, 5.2, 9000, EPERONS[2], lits=1.9, cran=1.0)


@modele("falaise_3", "Grande paroi litée de 20 m, 13 m de haut", lisser=VIVE)
def falaise_3(m):
    falaise(m, 303, 20, 12.5, 6.6, 14000, EPERONS[3], lits=1.1, cran=0.8, recul=0.16)


@modele("aiguille", "Piton de 18 m, repère sur les crêtes", lisser=VIVE)
def aiguille(m):
    axes = axes_de(np.random.default_rng(77), 6, 0.5)

    def tour(q, cx, cy, r, h, a0, g):
        plans = [((0, 0, -1), 3), ((0.5, 0.3, 1), h * 0.86)]
        for k in range(5):
            a = a0 + TAU * (k + g.uniform(-.2, .2)) / 5
            plans.append(((math.cos(a), math.sin(a), g.uniform(0.12, 0.2)), r * g.uniform(0.85, 1.05)))
        return polyedre(q - np.array([cx, cy, 0]), plans, 0.12)

    def champ(p):
        g = np.random.default_rng(77)
        q = p + 0.2 * np.stack([bruit3(p, g, 3.5, 2) for _ in range(3)], 1)
        d = tour(q, 0, 0, 3.7, 25, 0.3, g)
        d = np.minimum(d, tour(q, 2.1, 0.7, 2.2, 15, 1.1, g))
        d = np.minimum(d, tour(q, -1.9, -0.9, 2.1, 9.5, 0.0, g))
        d = d + blocs(p, g, axes, (2.6, 2.2, 2.0), 0.50, 0.15, 0.25, 0.15)
        d = d + blocs(p, g, axes, (0.8, 1.2, 1.1), 0.24, 0.06, 0.2, 0.15)
        return d + 0.06 * bruit3(p, g, 0.9, 3)
    roche = m.matiere("roche", taille=512, echelle=1.5)
    o = pierre(m, champ, (-5.6, -4.8, -2.4), (5.6, 4.8, 21), 0.15, 9000, roche, coupe=[((0, 0, -1.9), (0, 0, -1))], flou=1.3)
    m.choc_triangles(o, garder=0.3)


# --- Pose sur la carte (repère moteur) ---
ZONES = [(130, 50), (230, 50), (330, 50), (-110, 50), (-210, 50), (-310, 50), (60, -170), (-60, -230)]


class Carte:
    """Écrit les poses et vérifie chaque modèle contre le terrain, avec les points de sa collision."""

    def __init__(self):
        import col
        from scipy.spatial import cKDTree
        self.col, self.route, self.poses = col, col.Route(), []
        self.axe = cKDTree(self.route.xz)
        self.acces = cKDTree(np.concatenate([col.Route(k).xz for k in (1, 2, 3)]))
        self.pts = {}

    def points(self, modele, x, y, z, lacet, echelle=1.0):
        if modele not in self.pts:
            c = json.loads((FICHES / f"{modele}.json").read_text(encoding="utf8"))["collider"]
            self.pts[modele] = np.array(c["shape"]["mesh"]["vertices"])
        a = math.radians(lacet)
        q = self.pts[modele] * echelle
        return np.c_[q[:, 0] * math.cos(a) + q[:, 2] * math.sin(a) + x, q[:, 1] + y, -q[:, 0] * math.sin(a) + q[:, 2] * math.cos(a) + z]

    def libre(self, p, axe, marge=0.0):
        """`p` : points (n, 3) visibles. Hors route, accès, zones, parking et piste."""
        xz = p[:, [0, 2]]
        if self.axe.query(xz)[0].min() < axe or self.acces.query(xz)[0].min() < axe:
            return False
        if any(np.hypot(*(xz - z).T).min() < 48 + marge for z in ZONES) or np.hypot(*xz.T).min() < 75 + marge:
            return False
        return not ((np.abs(xz[:, 0]) < 240 + marge) & (xz[:, 1] > 160 - marge) & (xz[:, 1] < 240 + marge)).any()

    def pose(self, famille, modele, x, y, z, lacet, echelle=1.0):
        n = 1 + sum(p["nom"].startswith(f"decors/{famille}_") for p in self.poses)
        self.poses.append({"nom": f"decors/{famille}_{n}", "modele": modele, "position": [round(float(v), 3) for v in (x, y, z)],
                           "lacet": round(float(lacet) % 360, 1), "echelle": round(float(echelle), 2)})

    def enterre(self, modele, x, z, lacet, echelle, bas, dos=None, pente=None):
        """Hauteur de pose : bord du bas (plus bas que `bas`, ou que `bas` sous le plan `pente`) sous
        le terrain, et bord du dos aussi."""
        q = self.points(modele, x, 0, z, lacet, echelle)
        loc, sol = self.pts[modele], self.col.sol(q[:, 0], q[:, 2])
        choix = loc[:, 1] < (bas if pente is None else pente[0] * (pente[1] + loc[:, 2]) + bas)
        if dos is not None:
            choix |= loc[:, 2] > dos
        y = (sol - q[:, 1])[choix].min() - 0.12
        q[:, 1] += y
        return y, q, q[:, 1] - sol


def pose_falaises(c, g):
    """Le long des talus, là où la paroi se dégage le mieux."""
    posees = []
    for debut, fin in ((650, 700), (1000, 1046), (1108, 1312), (1318, 1392)):
        for cote in (-1, 1):
            s = debut
            while s < fin:
                essais = []
                for modele, long, dos in (("falaise_1", 16, 5.5), ("falaise_2", 12.5, 5.1), ("falaise_3", 18, 6.5)):
                    for e in np.arange(8.5, 24, 0.5):
                        p = c.route.a(s + long / 2, cote * e)
                        d = p.droite * -cote  # vers la route
                        lacet = math.degrees(math.atan2(-d[0], -d[2])) + g.uniform(-5, 5)
                        y, q, hors = c.enterre(modele, p.centre[0], p.centre[2], lacet, 1.0, -1.85, dos)
                        vu = q[hors > 0]
                        if len(vu) < 50 or not c.libre(vu, 7.2):
                            continue
                        # Hauteur de paroi dégagée, un peu moins bonne si elle est loin de la route.
                        note = np.percentile(hors, 95) + 0.35 * g.random() - 0.10 * (e - 8.5)
                        # On alterne les modules pour ne pas reconnaître deux fois la même paroi.
                        note -= 2.5 * (modele in posees[-1:]) + 0.8 * (modele in posees[-2:-1])
                        essais.append((note, np.percentile(hors, 95), modele, p.centre, y, lacet, long, e, d))
                best = max(essais, key=lambda t: t[0], default=None)
                if best is None or best[1] < 3.4:
                    s += 4
                    continue
                _, h, modele, pos, y, lacet, long, e, d = best
                c.pose("falaise", modele, pos[0], y, pos[2], lacet)
                posees.append(modele)
                print(f"  {modele} s={s + long / 2:.0f} m, côté {'droit' if cote > 0 else 'gauche'}, pied à {e:.1f} m, dégagée de {h:.1f} m")
                s += long * 0.86
                if g.random() < 0.3:
                    s += g.uniform(5, 12)


def pose_eboulis(c, g):
    """Au pied des parois : assez dégagés pour se voir."""
    parois = [p for p in c.poses if "falaise" in p["nom"]]
    for k, p in enumerate(parois):
        a = math.radians(p["lacet"])
        avant, cote = np.array([-math.sin(a), -math.cos(a)]), np.array([math.cos(a), -math.sin(a)])
        essais = []
        for _ in range(90):
            modele = f"eboulis_{g.integers(1, 3)}"
            x, z = np.array(p["position"])[[0, 2]] + avant * g.uniform(0.5, 5) + cote * g.uniform(-10, 10)
            (_, large), pente, _ = EBOULIS[modele]
            y, q, hors = c.enterre(modele, x, z, p["lacet"], 1.0, -0.08, pente=(pente, large))
            if (hors > 0).sum() > 20 and c.libre(q[hors > 0], 6.6):
                essais.append(((hors > 0.05).mean(), modele, x, y, z))
        pris = [e["position"] for e in c.poses if "eboulis" in e["nom"]]
        for part, modele, x, y, z in sorted(essais, reverse=True):
            if part > 0.25 and all(math.hypot(x - u[0], z - u[2]) > 7 for u in pris):
                c.pose("eboulis", modele, x, y, z, p["lacet"])
                break


def pose_rochers(c, g, nombre=95):
    """Pentes et prairies, par grappes : un gros, puis des plus petits à côté."""
    pris, essais = [], 0
    parois = [p["position"] for p in c.poses if "falaise" in p["nom"]]
    while len(pris) < nombre and essais < 20000:
        essais += 1
        if pris and g.random() < 0.5:
            u = pris[g.integers(len(pris))]
            x, z = u[0] + g.normal(0, 4), u[1] + g.normal(0, 4)
        elif g.random() < 0.3:
            u = parois[g.integers(len(parois))]
            x, z = u[0] + g.normal(0, 9), u[2] + g.normal(0, 9)
        elif g.random() < 0.75:
            p = c.route.a(g.uniform(0, c.route.longueur), g.choice((-1, 1)) * (9 + g.exponential(16))).centre
            x, z = p[0], p[2]
        else:
            x, z = g.uniform(-420, 420), g.uniform(-420, 330)
        ecart, i = c.axe.query((x, z))
        if ecart < 45 and 445 < i * c.route.pas < 645:  # pont et tunnel
            continue
        modele = f"rocher_{g.choice((1, 2, 3, 4, 5), p=(.23, .2, .1, .12, .35))}"
        echelle, lacet = float(g.uniform(0.6, 1.25)), g.uniform(0, 360)
        if any(math.hypot(x - u, z - v) < 1.6 for u, v in pris):
            continue
        y, q, hors = c.enterre(modele, x, z, lacet, echelle, -0.25)
        vu = q[hors > 0]
        # Ni sous terre, ni posé sur une paroi : la hauteur dégagée doit rester celle du rocher.
        if len(vu) < 0.55 * len(q) or not c.libre(vu, 8.3, 1.0):
            continue
        if any(math.hypot(x - u[0], z - u[2]) < 7 and y > u[1] + 2 for u in parois):
            continue
        pris.append((x, z))
        c.pose("rocher", modele, x, y, z, lacet, echelle)


def pose_pierres(c, g, nombre=26):
    for _ in range(nombre):
        s, cote = g.choice((g.uniform(640, 720), g.uniform(990, 1400))), g.choice((-1, 1))
        p = c.route.a(s, cote * g.uniform(5.9, 6.9)).centre
        c.pose("pierres", "pierres", p[0], p[1] - 0.01, p[2], g.uniform(0, 360), g.uniform(0.8, 1.3))


def pose_aiguilles(c, nombre=3):
    """Points hauts du nord d'où l'on voit l'aiguille depuis le parking."""
    oeil, trouve = np.array([0, 1.7, 15.0]), []
    X, Z = np.meshgrid(np.arange(-330, 331, 6.0), np.arange(-430, -120, 6.0))
    for x, z in zip(X.ravel(), Z.ravel()):
        y, d = float(c.col.sol(x, z)), math.hypot(x, z - oeil[2])
        cercle = c.col.sol(x + 7 * np.cos(np.arange(8)), z + 7 * np.sin(np.arange(8)))
        if y < 20 or np.ptp(cercle) > 9 or not c.libre(np.array([[x, y, z]]), 16, 10):
            continue
        t = np.arange(0.02, 0.985, 0.004)
        masque = ((c.col.sol(x * t, oeil[2] + (z - oeil[2]) * t) - oeil[1]) / t).max() + oeil[1]
        vu = y + 18 - max(masque, y)
        trouve.append((vu / d + 0.0008 * y, x, z, vu, d))
    pris = []
    for _, x, z, vu, d in sorted(trouve, reverse=True):
        a = math.degrees(math.atan2(x, -z + oeil[2]))
        if all(abs(a - b) > 20 and math.hypot(x - u, z - v) > 110 for b, u, v in pris) and len(pris) < nombre:
            ech = (1.3, 1.0, 1.15)[len(pris)]
            y, _, _ = c.enterre("aiguille", x, z, 40 + 130 * len(pris), ech, -1.75)
            c.pose("aiguille", "aiguille", x, y, z, 40 + 130 * len(pris), ech)
            print(f"  aiguille en ({x:.0f}, {z:.0f}), sol {c.col.sol(x, z):.0f} m, à {d:.0f} m du parking, visible sur {vu:.0f} m")
            pris.append((a, x, z))


def verifie(c):
    """Rien ne flotte, rien sur la route : contrôle final, pose par pose."""
    for p in c.poses:
        if p["modele"] == "pierres":
            continue
        q = c.points(p["modele"], *p["position"], p["lacet"], p["echelle"])
        hors = q[:, 1] - c.col.sol(q[:, 0], q[:, 2])
        bas = c.pts[p["modele"]][:, 1] <= c.pts[p["modele"]][:, 1].min() + 0.05
        p_axe = c.axe.query(q[hors > 0][:, [0, 2]])[0].min()
        if hors[bas].max() > -0.05 or p_axe < 6.5:
            raise SystemExit(f"{p['nom']} : bas à {hors[bas].max():.2f} m du sol, à {p_axe:.1f} m de l'axe")
        yield p["modele"], hors[bas].max(), p_axe


def scene(fichier, s=1165.0, vise=32.0, ecart=2.0, hauteur=1.25, cote=-7.0, soleil=200.0):
    """Composition au bord de la route, vue par un conducteur : terrain, chaussée et roches posées."""
    import col
    bpy.ops.wm.read_factory_settings(use_empty=True)
    route = col.Route()
    p, q = route.a(s, ecart).centre, route.a(s + vise, cote).centre

    def plan(nom, xs, ys, couleur, haut):
        X, Z = np.meshgrid(xs, ys)
        H = haut(X, Z)
        som = np.stack([X, -Z, H], -1).reshape(-1, 3)
        n, l = X.shape
        i = np.arange(n * l).reshape(n, l)
        f = np.stack([i[1:, :-1], i[1:, 1:], i[:-1, 1:], i[:-1, :-1]], -1).reshape(-1, 4)
        ajoute(nom, som, f, couleur)

    def ajoute(nom, som, f, couleur):
        me = bpy.data.meshes.new(nom)
        me.from_pydata(som.tolist(), [], f.tolist())
        mat = bpy.data.materials.new(nom)
        mat.use_nodes = True
        b = mat.node_tree.nodes["Principled BSDF"]
        b.inputs["Base Color"].default_value, b.inputs["Roughness"].default_value = (*couleur, 1), 0.95
        me.materials.append(mat)
        o = bpy.data.objects.new(nom, me)
        bpy.context.scene.collection.objects.link(o)
        return o
    plan("herbe", np.arange(p[0] - 160, p[0] + 160, 2.0), np.arange(p[2] - 160, p[2] + 160, 2.0), (0.10, 0.12, 0.045), col.sol)
    bords = np.array([[(*(a := route.a(k, e).centre)[[0]], -a[2], a[1] + 0.05) for e in (-5, 0, 5)] for k in np.arange(s - 60, s + 160, 2)])
    n = len(bords)
    i = np.arange(n * 3).reshape(n, 3)
    ajoute("route", bords.reshape(-1, 3), np.stack([i[:-1, :-1], i[:-1, 1:], i[1:, 1:], i[1:, :-1]], -1).reshape(-1, 4), (0.07, 0.07, 0.072))
    for pose in json.loads((DECORS / "poses/rochers.json").read_text(encoding="utf8")):
        x, y, z = pose["position"]
        if math.hypot(x - p[0], z - p[2]) > 130:
            continue
        avant = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=str(DECORS.parent / f"assets/models/decors/{pose['modele']}.glb"))
        for o in set(bpy.data.objects) - avant:
            o.rotation_mode = "XYZ"
            o.location, o.rotation_euler, o.scale = (x, -z, y), (0, 0, math.radians(pose["lacet"])), [pose["echelle"]] * 3

    class Vue:
        objets = [bpy.data.objects["route"]]
    apercu(Vue, fichier, azimut=soleil, vue=((p[0], -p[2], p[1] + hauteur), (q[0], -q[2], q[1] + 3.0)), taille=(1280, 720))


def poses():
    c = Carte()
    pose_falaises(c, np.random.default_rng(1))
    pose_eboulis(c, np.random.default_rng(2))
    pose_rochers(c, np.random.default_rng(3))
    pose_pierres(c, np.random.default_rng(4))
    pose_aiguilles(c)
    bilan = list(verifie(c))
    noms = [p["modele"] for p in c.poses]
    print(", ".join(f"{noms.count(n)} {n}" for n in sorted(set(noms))))
    print(f"bord du bas au plus haut : {max(b for _, b, _ in bilan):.2f} m sous le sol ; au plus près de l'axe : {min(a for *_, a in bilan):.1f} m")
    (DECORS / "poses").mkdir(exist_ok=True)
    (DECORS / "poses/rochers.json").write_text("[\n" + ",\n".join("  " + json.dumps(p) for p in c.poses) + "\n]\n", encoding="utf8")


if __name__ == "__main__":
    if sys.argv[1:2] == ["scene"]:
        scene(str(pathlib.Path(sys.argv[2]).resolve()), *map(float, sys.argv[3:]))
    else:
        poses()
