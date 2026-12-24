"""Abords du port : route d'accès, bordures, rives de galets et roseaux.

La zone du port (166 × 116 m autour de (-380, 260), quai et digues compris) arrive avec ses propres
modèles : rien d'ici n'y entre. La route reprend l'enrobé, la patine et l'assemblage de `route.py` ;
elle est calculée une fois sur l'axe de `poses/port_route.json` et sur le terrain du jeu, puis
découpée : deux tronçons voisins partagent leurs sommets.
    python modeles/port.py      écrit poses/port.json et contrôle la route contre le sol
"""
import functools
import json
import math
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
from commun import *  # noqa: E402,F403

CENTRE, EMPRISE = (-380.0, 260.0), (83.0, 58.0)      # la zone : centre et demi-côtés
FIN = 201.4             # la route s'arrête sur cette ligne z, un seuil de pierre la borde
DEMI = 3.1              # demi-chaussée
BOUCHE = 2.6            # évasement sur la route du col, de chaque côté
RACCORD, ARRIVEE = 14.0, 22.0
TRONCONS = 6
# Colonnes, en mètres depuis l'axe : gravier, rive peinte, bandes de roulement, axe.
E = [2.95, 2.83, 2.25, 1.15, 0.05]
COLONNES = np.array([-DEMI - 1.3, -DEMI - 0.5, -DEMI] + [-x for x in E] + E[::-1] + [DEMI, DEMI + 0.5, DEMI + 1.3])


def _route():
    """Chargé à l'appel : `fabriquer.py` compterait sinon ces modèles dans la famille du port."""
    avant = dict(MODELES)
    import route
    MODELES.clear()
    MODELES.update(avant)
    return route


def _mobilier():
    avant = dict(MODELES)
    import mobilier
    MODELES.clear()
    MODELES.update(avant)
    return mobilier


@functools.cache
def _terrain():
    avant = dict(MODELES)
    import vegetation
    MODELES.clear()
    MODELES.update(avant)
    return vegetation.Sol()


def sol(x, z):
    """Hauteur du terrain du jeu, sur les triangles mêmes que le moteur affiche."""
    t = _terrain()
    i, j = (np.asarray(x, float) - t.o[0]) / t.pas, (np.asarray(z, float) - t.o[1]) / t.pas
    a, b = i.astype(int), j.astype(int)
    u, v, h = i - a, j - b, t.h
    bas = h[b, a] + (h[b, a + 1] - h[b, a]) * u + (h[b + 1, a] - h[b, a]) * v
    haut = h[b + 1, a + 1] + (h[b + 1, a] - h[b + 1, a + 1]) * (1 - u) + (h[b, a + 1] - h[b + 1, a + 1]) * (1 - v)
    return np.where(u + v <= 1, bas, haut)


@functools.cache
def chemin():
    """L'axe, tous les 50 cm, avec les outils de `route.Voie`."""
    from scipy.ndimage import gaussian_filter1d
    r = _route()
    p = np.array(json.loads((DECORS / "poses/port_route.json").read_text(encoding="utf8"))["points"])[:, :2]
    # Fin : tout droit jusqu'à la ligne du seuil, au lieu de tourner dans la zone.
    k = int(np.argmax(p[:, 1] > 190.5))
    d = (p[k] - p[k - 3]) / np.linalg.norm(p[k] - p[k - 3])
    p = np.r_[p[:k], [p[k] + d * 2 * i for i in range(22)]]
    a = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
    v = r.Voie.__new__(r.Voie)
    v.boucle, v.demi, v.long = False, DEMI, float(a[-1])
    n = round(v.long / r.PAS)
    v.pas, v.s = v.long / n, np.linspace(0, v.long, n + 1)
    v.c = np.stack([gaussian_filter1d(np.interp(v.s, a, p[:, i]), 6, mode="nearest") for i in (0, 1)], 1)
    v.c[:12] = np.stack([np.interp(v.s[:12], a, p[:, i]) for i in (0, 1)], 1)
    g = np.gradient(v.c, axis=0)
    v.d = g / np.linalg.norm(g, axis=1, keepdims=True)
    v.courb = gaussian_filter1d(np.gradient(np.unwrap(np.arctan2(v.d[:, 1], v.d[:, 0]))) / v.pas, 4, mode="nearest")
    plancher = np.full(len(v.s), -1e9)
    for e in np.arange(-DEMI - 0.1, DEMI + 0.11, 0.2):
        q = v.xz(v.s, e)
        plancher = np.maximum(plancher, sol(q[:, 0], q[:, 1]) + r.GARDE + r.BOMBE * (e / DEMI) ** 2)
    v.y = r.profil(plancher, False, 0.02)
    v.y += max(0, (plancher - v.y).max())
    return v


@functools.cache
def surface():
    """Toute la route d'un coup : points, écarts, abscisses, normales, matières, couleurs."""
    r, v = _route(), chemin()
    g, cols = r.voie(0), len(COLONNES)
    # Où commence et où finit chaque colonne : bord de la route du col, ligne du seuil.
    t = np.arange(0, v.long - 0.02, 0.02)
    cote = g.pres(v._i(v.c, 9.0))[2]
    debut, fin = np.zeros(cols), np.zeros(cols)
    for j, x in enumerate(COLONNES):
        large = x * (DEMI + BOUCHE) / DEMI if abs(x) <= DEMI else x + math.copysign(BOUCHE, x)
        q = v.xz(t[:600], np.full(600, large))
        dd = np.array([g.pres(w)[0] * (1 if g.pres(w)[2] == cote else -1) for w in q])
        debut[j] = t[np.argmax(dd >= (3.52 if abs(x) <= DEMI else 3.95))]
        fin[j] = t[np.argmax(v.xz(t, np.full(len(t), x))[:, 1] >= FIN)]
    axe = fin[cols // 2]
    s2 = min(fin.min() - 3, axe - ARRIVEE)
    # Rangs : évasement, module de 13 m (trait d'axe de 3 m), arrivée.
    f0 = np.r_[np.linspace(0, .30, 5), .34, np.linspace(.42, 1, 7)]
    n = round((s2 - RACCORD) / 13)
    mod = (s2 - RACCORD) / n
    milieu = np.array([RACCORD + (k + c / 13) * mod for k in range(n) for c in (0, 3, 5.5, 8, 10.5)][1:])
    f1 = np.linspace(0, 1, 9)
    ss = np.r_[debut + (RACCORD - debut) * f0[:, None], np.repeat(milieu[:, None], cols, 1), s2 + (fin - s2) * f1[:, None]]
    lig = len(ss)
    ouvre = np.zeros((lig, 1))
    ouvre[:len(f0), 0] = (1 - f0) ** 2.5
    a = np.abs(COLONNES)
    e = np.sign(COLONNES) * np.where(a <= DEMI, a * (1 + ouvre * BOUCHE / DEMI), a + ouvre * BOUCHE)
    for j, graine in ((2, 71), (cols - 3, 72)):      # rive irrégulière
        e[:, j] += np.sign(e[:, j]) * 0.05 * np.sin(ss[:, j] * 0.83 + graine) * np.sin(ss[:, j] * 0.31)
    p = v.xz(ss, e)
    y, dist = v.haut(ss, np.minimum(np.abs(e), DEMI)), np.full(e.shape, 99.0)
    for i in range(len(f0) + 3):                     # dans le plan de la route du col, 6 mm au-dessus
        for j in range(cols):
            d, sm, _ = g.pres(p[i, j])
            w, dist[i, j] = r.fondu(d), d
            y[i, j] = (float(g.haut(sm, min(d, r.DEMI))) + 0.006) * (1 - w) + y[i, j] * w
    # Entre les sommets aussi, la chaussée reste au-dessus du sol.
    fixe = dist < r.DEMI + 0.5
    k = np.linspace(0, 1, 6)
    w = np.array([[(1 - a_) * (1 - b_), (1 - a_) * b_, a_ * (1 - b_), a_ * b_] for a_ in k for b_ in k])
    for _ in range(10):
        manque = np.zeros_like(y)
        for i in range(lig - 1):
            for j in range(2, cols - 3):
                if fixe[i, j] or fixe[i, j + 1]:
                    continue
                c = [(i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)]
                q, h = w @ np.array([p[o] for o in c]), w @ np.array([y[o] for o in c])
                x = float((sol(q[:, 0], q[:, 1]) + r.GARDE - h).max())
                for o in c:
                    manque[o] = max(manque[o], x)
        y += np.where(fixe, 0, manque)
        if manque.max() < 1e-4:
            break
    # Accotements : le dernier point plonge 15 cm sous le sol, plus loin quand la route est haute.
    for jb, jm, je in ((2, 1, 0), (cols - 3, cols - 2, cols - 1)):
        vide = np.maximum(y[:, jb] - sol(p[:, je, 0], p[:, je, 1]), 0)
        ext = np.abs(e[:, jb]) + np.clip(1.9 * (vide + 0.12), 1.25, 2.6) + 0.10 * np.sin(ss[:, jb] * 0.57 + jb)
        e[:, je] = np.sign(COLONNES[je]) * ext
        e[:, jm] = e[:, jb] + 0.42 * (e[:, je] - e[:, jb])
        for j in (jm, je):
            p[:, j] = v.xz(ss[:, j], e[:, j])
        bas = np.minimum(sol(p[:, je, 0], p[:, je, 1]) - 0.15, y[:, jb] - 0.12)
        y[:, jm], y[:, je] = y[:, jb] + 0.30 * (bas - y[:, jb]), bas
    pts = np.stack([p[..., 0], y, p[..., 1]], -1)
    pts[-1, :, 2] = np.minimum(pts[-1, :, 2], FIN)
    mats = np.zeros((lig - 1, cols - 1), int)
    mats[:, :2] = mats[:, -2:] = r.GRAVIER
    mats[:, 3] = mats[:, cols - 5] = r.PEINTURE      # rives
    c_axe = cols // 2 - 1
    for i in range(lig - 1):
        q = i - len(f0) + 1
        if 0 <= q < len(milieu) and q % 5 == 0:
            mats[i, c_axe] = r.PEINTURE
    # Ligne d'arrêt, sur la moitié droite de celui qui remonte vers le col.
    mats[4, 4:c_axe] = r.PEINTURE
    for a_, b_, c0, c1 in ((40, 42, 8, 11), (77, 80, 4, 7), (111, 112, 8, 11), (150, 153, 4, 7)):     # reprises
        mats[a_:b_, c0:c1] = np.where(mats[a_:b_, c0:c1] == r.ENROBE, r.SOMBRE, mats[a_:b_, c0:c1])
    di, dj = np.gradient(pts, axis=0), np.gradient(pts, axis=1)
    nr = r.normale(di, dj)
    db = dj.copy()
    db[:, :3], db[:, -3:] = (pts[:, 2] - pts[:, 0])[:, None], (pts[:, -1] - pts[:, -3])[:, None]
    nb = r.normale(di, db)
    nb[:, [2, cols - 3]] = nr[:, [2, cols - 3]]
    tons = r.teinte_route(p[..., 0], p[..., 1], e, DEMI)
    coupes = [0] + [int(np.argmin(np.abs(ss[:, c_axe] - axe * k / TRONCONS))) for k in range(1, TRONCONS)] + [lig - 1]
    return {"pts": pts, "e": e, "s": ss, "mats": mats, "nr": nr, "nb": nb, "tons": tons, "coupes": coupes, "axe": axe}


def origine(n):
    f = surface()
    a, b = f["coupes"][n], f["coupes"][n + 1]
    q = f["pts"][(a + b) // 2, len(COLONNES) // 2]
    return np.round([q[0], -q[2], q[1]], 3)


def troncon(m, n):
    r, f = _route(), surface()
    a, b = f["coupes"][n], f["coupes"][n + 1] + 1
    base = math.floor(f["s"][a].min() / r.PLAQUE) * r.PLAQUE
    c = slice(a, b)
    r.ruban(m, f["pts"][c], np.stack([f["e"][c], f["s"][c] - base], -1), f["mats"][a:b - 1], f["nr"][c], f["nb"][c],
            (range(b - a), range(len(COLONNES))), origine(n), r.matieres_route(m), f["tons"][c])
    if n == TRONCONS - 1:
        seuil(m, f["pts"][-1], origine(n))


def seuil(m, bord, o):
    """Bande de pavés, de l'enrobé au sol de l'esplanade ; elle s'arrête 10 cm avant la zone."""
    pave = m.matiere("pierre_taille", teinte=(0.80, 0.76, 0.70), taille=256, traversable=True)
    b = bord[2:-2]
    rangs = []
    for dz, k in ((-0.02, 0.0), (0.08, 0.15), (0.50, 0.9), (0.52, 1.6)):
        rang = []
        for x, y, z in b:
            bas = float(sol(x, FIN + dz)) + 0.012
            h = (y + 0.004) * (1 - min(k, 1)) + bas * min(k, 1) - max(k - 1, 0) * 0.08
            rang.append(((x - o[0], -(FIN + dz) - o[1], h - o[2]), (x, dz)))
        rangs.append(rang[::-1])
    p = m.nappe(rangs, pave)
    if sum(f.normal.z for f in p.data.polygons) < 0:
        p.data.flip_normals()


for _n in range(TRONCONS):
    modele(f"port_route_{_n + 1}", f"Route du port, tronçon {_n + 1} sur {TRONCONS}", lisser=180)(functools.partial(lambda n, m: troncon(m, n), _n))


# --- Bois ---
def poteau(m, x, haut, rayon=0.075):
    b = _mobilier()
    b.rondin(m, (x, 0, haut / 2 - 0.25), rayon, haut + 0.5, b.bois_gris(m), 12, biseau=0.018)
    m.choc_cylindre((x, 0, haut / 2 - 0.25), rayon, haut + 0.5)


@modele("port_lisse", "Garde-corps de rondins, module de 4 m le long de X, deux poteaux ; un `port_poteau` finit la file")
def port_lisse(m):
    bois = _mobilier().bois_gris(m)
    for x in (-2, 0):
        poteau(m, x, 0.92)
    for z, ray in ((0.74, 0.060), (0.38, 0.050)):
        for s in (-1, 1):       # une perche par travée, un peu de guingois
            a, b = Vector((-1 + s - 1.0, -0.115, z)), Vector((-1 + s + 1.0, -0.115, z))
            d = m.hasard.uniform(-0.012, 0.012)
            o = m.tube([a + Vector((-0.0, 0, d)), a.lerp(b, 0.5) + Vector((0, 0.006, -0.012)), b + Vector((0, 0, -d))], ray * m.hasard.uniform(0.93, 1.05), bois, 9)
            o.location = (1, 0, 0)
            o.data.transform(Matrix.Translation((1, 0, 0)))
            o.location = (0, 0, 0)
        m.choc_poutre((-2, -0.115, z), (2, -0.115, z), ray * 1.7, ray * 1.7)


@modele("port_poteau", "Poteau seul, fin de garde-corps")
def port_poteau(m):
    poteau(m, 0, 0.92)


@modele("port_panneau", "Panneau de bois « Le port », deux faces, ancre peinte ; il se lit depuis +Y et -Y")
def port_panneau(m):
    b = _mobilier()
    bois, s = b.bois_gris(m), b.nuancier(m)
    for x in (-1.12, 1.12):
        b.rondin(m, (x, 0, 1.05), 0.085, 2.9, bois, 14, biseau=0.02)
        m.choc_cylindre((x, 0, 1.05), 0.085, 2.9)
    fond = m.matiere("acier_peint", teinte=(0.10, 0.27, 0.46), rugosite=0.7, taille=128)      # bois peint en bleu
    z = 1.33
    for k, h in enumerate((0.21, 0.23, 0.21)):
        b.planche(m, (m.hasard.uniform(-.006, .006), 0, z + h / 2), (2.05, 0.05, h - 0.008), fond, 0.007, rot=(0, m.hasard.uniform(-.25, .25), 0))
        z += h
    m.choc_boite((0, 0, 1.655), (2.05, 0.05, 0.65))
    b.planche(m, (0, 0, 1.17), (1.5, 0.045, 0.17), bois, 0.006)
    m.choc_boite((0, 0, 1.17), (1.5, 0.045, 0.17))
    for y, dos in ((0.029, False), (-0.029, True)):
        b.texte(m, "Le port", 0.30, 0.22, 1.655, y, "blanc", rebours=dos)
        b.texte(m, "Quai d'accueil", 0.085, 0, 1.17, y - math.copysign(0.0025, y), "blanc", rebours=dos)
        ancre(m, b, -0.70, 1.655, y, dos)
    for d in (-1, 1):           # petit toit de deux planches
        b.planche(m, (0, d * 0.125, 2.02), (2.55, 0.29, 0.028), bois, 0.005, rot=(-d * 24, 0, 0))
        m.choc_boite((0, d * 0.125, 2.02), (2.55, 0.29, 0.028), rot=(-d * 24, 0, 0))
    b.teint(m.boite((0, 0, 2.082), (2.57, 0.05, 0.02), s, 0.004), "gris")


def ancre(m, b, u, v, y, dos):
    """Ancre plate, 42 cm de haut."""
    def plat(chemin_, large):
        p = [Vector(q) for q in chemin_]
        g, d = [], []
        for i, q in enumerate(p):
            t = (p[min(i + 1, len(p) - 1)] - p[max(i - 1, 0)]).normalized()
            n = Vector((-t.y, t.x)) * large / 2
            g.append(q + n)
            d.append(q - n)
        quads = [[d[i], d[i + 1], g[i + 1], g[i]] for i in range(len(p) - 1)]
        for q in quads:
            pts = [((1 if dos else -1) * (u + c.x), y, v + c.y) for c in q]
            o = m.maille(pts, [(0, 1, 2, 3)], b.nuancier(m), lisse=False)
            if (o.data.polygons[0].normal.y > 0) == dos:
                o.data.flip_normals()
            b.teint(o, "blanc")
    plat([(0.040 * math.sin(a), 0.165 + 0.040 * math.cos(a)) for a in np.linspace(0, TAU, 13)], 0.020)
    plat([(0, 0.125), (0, -0.20)], 0.036)
    plat([(-0.085, 0.085), (0.085, 0.085)], 0.030)
    plat([(0.155 * math.sin(a), -0.045 - 0.150 * math.cos(a)) for a in np.linspace(-1.35, 1.35, 11)], 0.032)
    for s in (-1, 1):
        plat([(s * 0.112, -0.055), (s * 0.158, 0.012), (s * 0.186, -0.075)], 0.026)


# --- Rives ---
def plage(m, long, large, pierres):
    """Tache de galets : une nappe qui s'efface au bord, à moins de 3 cm du sol plat, et de vrais
    galets par-dessus."""
    galets, g = m.matiere("galets", traversable=True), m.hasard
    phases = [g.uniform(0, TAU) for _ in range(4)]
    bord = lambda a: 1 + 0.13 * math.sin(2 * a + phases[0]) + 0.10 * math.sin(3 * a + phases[1]) + 0.07 * math.sin(5 * a + phases[2])
    n, anneaux = 28, ((0.0, 0.028, 1), (0.40, 0.028, 1), (0.72, 0.024, 0.95), (0.90, 0.018, 0.62), (1.0, 0.012, 0.0))
    ici = lambda a, k: (long / 2 * k * bord(a) * math.cos(a), large / 2 * k * bord(a) * math.sin(a))
    rangs, alpha = [], {}
    for k, z, op in anneaux:
        rang = []
        for i in range(n + 1):
            x, y = ici(TAU * i / n, max(k, 0.001))
            rang.append(((x, y, z), (x, y)))
        rangs.append(rang)
        alpha[z, op] = op
    o = m.nappe(rangs, galets)
    if o.data.polygons[-1].normal.z < 0:
        o.data.flip_normals()
    ops = np.repeat([a[2] for a in anneaux], n + 1)
    c = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
    o.data.color_attributes.active_color = c
    for i, op in enumerate(ops):
        t = 0.80 + 0.20 * math.sin(i * 1.7) ** 2
        c.data[i].color = (t, t, t, float(op))
    roche = m.matiere("roche", taille=256, traversable=True)
    for _ in range(pierres):
        a, k, t = g.uniform(0, TAU), g.uniform(0.05, 1.05) ** 0.6, 0.05 + 0.17 * g.random() ** 2.4
        x, y = ici(a, k)
        bm = bmesh.new()
        bmesh.ops.create_icosphere(bm, subdivisions=1 if t < 0.15 else 2, radius=1)
        forme = Vector((t * g.uniform(0.9, 1.3), t * g.uniform(0.7, 1.0), t * g.uniform(0.42, 0.68)))
        q = [Vector((g.gauss(0, 1), g.gauss(0, 1), g.gauss(0, 1))).normalized() for _ in range(3)]
        for v in bm.verts:
            e = 1 + sum(0.09 * math.sin(3 * v.co.dot(w)) for w in q)
            v.co = Vector(v.co[i] * forme[i] * e for i in range(3))
        o = m._bm(bm, (x, y, forme.z * 0.45), (g.uniform(-9, 9), g.uniform(-9, 9), g.uniform(0, 360)), roche, "boite")
        clair, roux = g.uniform(0.55, 1.0), g.uniform(0, 0.16)
        m.teinter(o, lambda *_, c=(clair, clair * (1 - roux * 0.5), clair * (1 - roux)): c)


@modele("port_galets_1", "Tache de galets de 9 × 5 m, bords fondus", lisser=60)
def port_galets_1(m):
    plage(m, 9.0, 5.0, 60)


@modele("port_galets_2", "Tache de galets de 6 × 4 m, bords fondus", lisser=60)
def port_galets_2(m):
    plage(m, 6.0, 4.0, 42)


def roseliere(m, n, ray, haut):
    from vegetation import Lames
    f, g = Lames(1), m.hasard
    mat = m.matiere("roseaux", traversable=True, decoupe=0.4)
    for i in range(n):
        a, q = i * 2.4 + g.uniform(-.3, .3), ray * math.sqrt((i + 0.4) / n)
        c = Vector((q * math.cos(a), q * math.sin(a), -0.06))
        t = a + math.pi / 2 + g.uniform(-0.7, 0.7)
        l, h = Vector((math.cos(t), math.sin(t), 0)) * g.uniform(0.50, 0.66), haut * g.uniform(0.72, 1.08)
        penche = Vector((math.cos(a), math.sin(a), 0)) * g.uniform(0.02, 0.16) * h
        k = g.uniform(0.78, 1.0)
        pied, bout = (0.62 * k, 0.66 * k, 0.56 * k), (k, k * g.uniform(0.94, 1), k * 0.95)
        s = 1 if g.random() < 0.5 else -1
        pts, uv, cou = [], [], []
        for v, large in ((0, 0.80), (0.5, 1.0), (1.0, 0.92)):
            p = c + Vector((0, 0, h * v)) + penche * v * v
            pts += [p - l * large, p + l * large]
            uv += [(0.5 - s * 0.5 * large, v), (0.5 + s * 0.5 * large, v)]
            cou += [tuple(x + (y - x) * min(1, v * 1.6) for x, y in zip(pied, bout))] * 2
        f.poly(pts, [(0, 1, 3, 2), (2, 3, 5, 4)], uv, melange=0.7, couleurs=cou)
    f.pose(m, mat)


@modele("port_roseaux_1", "Roselière de 3 m, 2,2 m de haut")
def port_roseaux_1(m):
    roseliere(m, 20, 1.45, 2.2)


@modele("port_roseaux_2", "Touffe de roseaux, 1,7 m de haut")
def port_roseaux_2(m):
    roseliere(m, 7, 0.65, 1.7)


# --- Pose ---
def poses(graine=5):
    from scipy.spatial import cKDTree
    g = np.random.default_rng(graine)
    v, f, liste, compte = chemin(), surface(), [], {}
    ligne = cKDTree(v.c)
    cx, cz = CENTRE

    def pose(modele_, x, z, enfoui=0.0, lacet=0.0, ech=1.0, y=None, teinte=0.0):
        rx, rz = abs(x - cx), abs(z - cz)
        if rx < EMPRISE[0] and rz < EMPRISE[1]:
            raise SystemExit(f"{modele_} en ({x:.1f}, {z:.1f}) : sur l'emprise du port")
        if abs(z - 200) < 24 and abs(x) < 410 and modele_.startswith(("epicea", "bouleau", "sorbier", "meleze", "pin_", "pousses")):
            return      # dans l'axe de la piste de l'aérodrome
        compte[modele_] = compte.get(modele_, 0) + 1
        liste.append({"nom": f"port/{modele_}_{compte[modele_]}", "modele": modele_,
                      "position": [round(float(x), 3), round(float(sol(x, z)) - enfoui if y is None else float(y), 3), round(float(z), 3)],
                      "lacet": round(float(lacet) % 360, 2), "echelle": round(float(ech), 3)})
        if teinte:
            c, k = 1 - teinte * g.random(), g.uniform(-0.6, 0.6) * teinte
            liste[-1]["teinte"] = [round(float(c * w), 3) for w in (min(1, 0.95 + k), 1, min(1, 0.95 - k))]

    for n in range(TRONCONS):
        o = origine(n)
        pose(f"port_route_{n + 1}", o[0], -o[1], y=o[2])

    def file(points, dehors, dernier=True):
        """Garde-corps le long d'une ligne, un module par corde de 4 m ; perches côté route."""
        for a, b in zip(points, points[1:]):
            d, c = (b - a) / np.linalg.norm(b - a), (a + b) / 2
            # Repère du modèle : X le long de la file, les perches vers -Y, donc vers la route.
            u = d if np.dot([-d[1], d[0]], dehors(c)) < 0 else -d
            pose("port_lisse", *c, lacet=math.degrees(math.atan2(-u[1], u[0])),
                 y=min(float(sol(*q)) for q in (a, c, b)) - 0.02)
        for q in (points[0], points[-1]):
            pose("port_poteau", *q, enfoui=0.02)

    def suite(s0, nombre, e):
        s, sortie = s0, [v.xz(np.float64(s0), e)]
        for _ in range(nombre):
            t = np.arange(s, s + 7, 0.02)
            q = v.xz(t, np.full(len(t), e))
            k = int(np.argmax(np.linalg.norm(q - sortie[-1], axis=1) >= 4))
            s = t[k]
            sortie.append(q[k])
        return sortie

    # Extérieur des deux courbes, puis l'esplanade, juste au nord de la zone.
    for s0, nombre, e in VIRAGES:
        file(suite(s0, nombre, e), lambda c: c - v._i(v.c, v.pres(c)[1]))
    ouest, est = f["pts"][-1, :, 0].min(), f["pts"][-1, :, 0].max()
    for x0, sens in ((ouest - 3.0, -1), (est + 3.0, 1)):
        nb = int((x0 - (cx - 80)) // 4) if sens < 0 else int((cx + 80 - x0) // 4)
        file([np.array([x0 + sens * 4 * k, 201.55]) for k in range(nb + 1)], lambda c: np.array([0, -1.0]))

    # « Le port » : au départ, tourné vers la route du col, puis à l'arrivée.
    for s, e in ((17.0, 7.2), (f["axe"] - 24, 6.4)):
        q, d = v.xz(np.float64(s), e), v.dir(np.float64(s))
        pose("port_panneau", *q, enfoui=0.03, lacet=math.degrees(math.atan2(d[0], d[1])))

    plat = lambda x, z, r: np.ptp(sol(x + r * np.cos(np.arange(8) * TAU / 8), z + r * np.sin(np.arange(8) * TAU / 8)))
    hors = lambda x, z, r: ligne.query([x, z])[0] > DEMI + 2.2 + r and math.hypot(x - cx - 62, z - cz - 68) > 5.5 + r
    pris = []

    def place(x, z, ecart):
        """Libre de tout ce qui est déjà posé ici, de la route et de la zone."""
        if not hors(x, z, ecart / 2) or (abs(x - cx) < EMPRISE[0] + ecart / 2 and abs(z - cz) < EMPRISE[1] + ecart / 2):
            return False
        if any(math.hypot(x - a, z - b) < (ecart + c) / 2 for a, b, c in pris):
            return False
        pris.append((x, z, ecart))
        return True

    # Rives : au dos des digues, sur trois côtés, galets puis rochers, roseaux et jeunes arbres.
    def bord(t):
        """Point du pourtour à t mètres du coin nord-ouest : (x, z, dehors)."""
        for (x0, z0), (x1, z1), n in (((-86.4, -34), (-86.4, 69.6), (-1, 0)), ((-86.4, 69.6), (86.4, 69.6), (0, 1)), ((86.4, 69.6), (86.4, -34), (1, 0))):
            l = math.hypot(x1 - x0, z1 - z0)
            if t <= l:
                return np.array([cx + x0 + (x1 - x0) * t / l, cz + z0 + (z1 - z0) * t / l]), np.array(n, float)
            t -= l
    tour, t = 103.6 * 2 + 172.8, 2.0
    while t < tour - 2:
        q, n = bord(t)
        grand = g.random() < 0.6
        lacet = (90 if n[0] else 0) + g.uniform(-7, 7) + 180 * g.integers(0, 2)
        if plat(*q, 3.0) < 0.02 and hors(*q, 2.0):
            pose("port_galets_1" if grand else "port_galets_2", *q, lacet=lacet, ech=g.uniform(0.9, 1.08), y=float(sol(*q)) + 0.002)
        t += (6.2 if grand else 4.3) * g.uniform(0.85, 1.15) + (8 if g.random() < 0.08 else 0)
    # Rochers par paquets : un gros, un moyen, des petits.
    t = 6.0
    while t < tour - 6:
        q, n = bord(t)
        q = q + n * g.uniform(0.2, 3.0)
        lot = [(g.choice(["rocher_1", "rocher_4", "rocher_2"]), g.uniform(0.75, 1.15), 0.0)] if g.random() < 0.6 else []
        lot += [(g.choice(["rocher_5", "rocher_1", "rocher_2"]), g.uniform(0.35, 0.62), 2.0) for _ in range(g.integers(1, 4))]
        for m, ech, ray in lot:
            a = g.uniform(0, TAU)
            c = q + ray * np.array([math.cos(a), math.sin(a)])
            if place(*c, 2.6 * ech):
                pose(m, *c, enfoui=0.12 * ech, lacet=g.uniform(0, 360), ech=ech)
        t += g.uniform(9, 19)
    for k in range(400):        # roselières, en taches, surtout aux deux angles du sud
        t = g.choice([103.6, 276.4]) + g.normal(0, 16) if g.random() < 0.55 else g.uniform(0, tour)
        if compte.get("port_roseaux_1", 0) >= 26 or not 0 < t < tour:
            continue
        q, n = bord(t)
        q = q + n * g.uniform(-0.6, 3.6)
        if place(*q, 2.2):
            pose("port_roseaux_1", *q, lacet=g.uniform(0, 360), ech=g.uniform(0.8, 1.12), teinte=0.15)
            for _ in range(2):
                a = g.uniform(0, TAU)
                c = q + g.uniform(1.6, 2.4) * np.array([math.cos(a), math.sin(a)])
                if place(*c, 1.0):
                    pose("port_roseaux_2", *c, lacet=g.uniform(0, 360), ech=g.uniform(0.75, 1.1), teinte=0.15)
    # Fossé humide de la route, au plus bas du vallon.
    for s in np.arange(120, 300, 1.7):
        e = g.choice([-1, 1]) * g.uniform(6.6, 9.5)
        q = v.xz(np.float64(s), e)
        if math.sin(s / 7.0) + g.normal(0, 0.4) > 0.55 and place(*q, 1.2):
            pose("port_roseaux_1" if g.random() < 0.4 else "port_roseaux_2", *q, enfoui=0.05, lacet=g.uniform(0, 360), ech=g.uniform(0.7, 1.05), teinte=0.15)
    # Arbres de la rive et de l'arrivée ; au-delà, `vegetation.py` prend la suite.
    bois = (("bouleau", 0.30, 4.6), ("epicea_jeune", 0.20, 3.2), ("epicea_lisiere", 0.12, 4.4), ("epicea_adulte_2", 0.10, 4.2), ("sorbier", 0.10, 4.0), ("pousses", 0.18, 2.2))
    n = 0
    for _ in range(4000):
        x, z = g.uniform(-104, 104), g.uniform(-84, 92)
        cadre = max(abs(x) - 89.5, z - 74.5, -61.5 - z)
        if n >= 95 or cadre < 0 or cadre > 13 or math.sin(x / 9.0 + 1) + math.sin(z / 11.0) + math.sin((x - z) / 17.0) < 0.15:
            continue
        m, _, ecart = bois[g.choice(len(bois), p=[b[1] for b in bois])]
        if (m not in ("pousses", "sorbier") or cadre < 6) and place(cx + x, cz + z, ecart) and ligne.query([cx + x, cz + z])[0] > 9:
            pose(m, cx + x, cz + z, enfoui=0.12, lacet=g.uniform(0, 360), ech=g.uniform(0.82, 1.15), teinte=0.2)
            n += 1
    return liste, compte


VIRAGES = ((196, 11, -5.0),)


if __name__ == "__main__":
    liste, compte = poses()
    (DECORS / "poses/port.json").write_text("[\n" + ",\n".join("  " + json.dumps(p, ensure_ascii=False) for p in liste) + "\n]\n", encoding="utf8")
    f = surface()
    q = f["pts"][:, 2:-2]
    h = q[..., 1] - sol(q[..., 0], q[..., 2])
    print(len(liste), "poses :", compte)
    print(f"route de {f['axe']:.0f} m, {len(q)} rangs ; au-dessus du sol : {h.min():.3f} m au moins, {np.median(h):.3f} en médiane, {h.max():.2f} au plus")
