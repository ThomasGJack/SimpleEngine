"""Ouvrages de la route du col : tunnel, pont de pierre, buse, passerelle de bois.

Le tunnel et le pont sont construits sur le vrai tracé (`outils/col.py`) et ne vont qu'à leur
place. `python decors/modeles/ouvrages.py` écrit les poses et le creusement du torrent, puis
vérifie que rien ne bâille contre le terrain ; `… vue <nom>` rend un aperçu en situation.
"""
import functools
import importlib.util
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
import col  # noqa: E402
from commun import *  # noqa: E402,F403
from commun import _coque, _coins, _enveloppe  # noqa: E402

BORD = 5.2  # bordure des trottoirs, à droite comme à gauche de l'axe
PAROI = 5.95  # nu intérieur du tunnel
NAISSANCE, CLE = 2.6, 7.0  # naissance de la voûte et clé, au-dessus de la route
TUNNEL = (545.0, 605.0)
PONT = (462.0, 492.0)


# --- Le repère de la route ---
@functools.cache
def route():
    """`modeles/route.py`, lu à part pour ne pas déclarer ses modèles ici : c'est lui qui fixe la
    hauteur et le centre de la chaussée ; tunnel et pont s'y accrochent."""
    avant = dict(MODELES)
    MODELES.clear()
    d = importlib.util.spec_from_file_location("route_lecture", pathlib.Path(__file__).with_name("route.py"))
    mod = importlib.util.module_from_spec(d)
    d.loader.exec_module(mod)
    MODELES.clear()
    MODELES.update(avant)
    return mod


def profil(s):
    """Hauteur de la chaussée sur l'axe."""
    return float(route().voie().haut(s))


def axe(s):
    """Point de l'axe et vecteur vers la droite, en (x, z)."""
    v = route().voie()
    d = v.dir(s)
    return v.xz(s, 0.0), np.array([-d[1], d[0]])


class Trace:
    """Repère d'un ouvrage : +Y suit la route au point `s0`, X à droite, Z = 0 sur l'axe.
    `t(s, e, h)` : point à `s` m du départ, `e` m à droite de l'axe, `h` m au-dessus."""

    def __init__(self, s0):
        c, d = axe(s0)
        self.lacet = round(math.degrees(math.atan2(-d[1], d[0])), 2)
        self.origine = [round(float(c[0]), 3), round(profil(s0), 3), round(float(c[1]), 3)]
        a = math.radians(self.lacet)
        self.av, self.dr = np.array([-math.sin(a), -math.cos(a)]), np.array([math.cos(a), -math.sin(a)])
        self.cache = {}

    def _axe(self, s):
        k = round(s, 3)
        if k not in self.cache:
            self.cache[k] = *axe(k), profil(k)
        return self.cache[k]

    def __call__(self, s, e, h):
        c, d, y = self._axe(s)
        q = c + d * e - np.array([self.origine[0], self.origine[2]])
        return Vector((float(q @ self.dr), float(q @ self.av), y + h - self.origine[1]))

    def sol(self, s, e):
        """Hauteur du terrain au-dessus de l'axe lissé."""
        c, d, y = self._axe(s)
        return float(route().sol(*(c + d * e))) - y


class Choc:
    """Collision en triangles, plus simple que l'image, faite des mêmes profils."""

    def __init__(self):
        self.s, self.f = [], []

    def nappe(self, rangs):
        base, n = len(self.s), len(rangs[0])
        self.s += [Vector(p) for r in rangs for p in r]
        for i in range(len(rangs) - 1):
            for j in range(n - 1):
                a, b = base + i * n + j, base + (i + 1) * n + j
                self.f += [(a, a + 1, b + 1), (a, b + 1, b)]

    def tapis(self, m, rangs, mat):
        """Nappe de terrain : la même en image et en collision, triangle pour triangle."""
        base = len(self.f)
        depart = len(self.s)
        self.nappe([[p for p, _ in r] for r in rangs])
        m.maille([p for r in rangs for p, _ in r], [tuple(i - depart for i in f) for f in self.f[base:]], mat,
                 uvs=[uv for r in rangs for _, uv in r])

    def bloc(self, coins):
        s, f = _coque(coins)
        base = len(self.s)
        self.s += s
        self.f += [tuple(base + i for i in t) for t in f]

    def pose(self, m):
        m.choc_maille = (self.s, self.f)


def bloc(m, coins, mat, biseau=0.012):
    """Pierre à huit coins quelconques, arêtes abattues ; la texture est décalée au hasard pour
    que deux pierres voisines n'aient pas le même dessin."""
    from commun import _bm_coque
    bm = _bm_coque(coins)
    bmesh.ops.dissolve_limit(bm, angle_limit=0.01, verts=bm.verts, edges=bm.edges)
    if biseau:
        bmesh.ops.bevel(bm, geom=list(bm.edges), offset=biseau, segments=1, affect="EDGES", profile=0.5)
    o = m._bm(bm, (0, 0, 0), (0, 0, 0), mat, "boite")
    du, dv = m.hasard.random(), m.hasard.random()
    for b in o.data.uv_layers.active.data:
        b.uv = (b.uv[0] + du, b.uv[1] + dv)
    return o


def hexa(p, a, b):
    """Coins d'un bloc entre (x, y, z) mini `a` et maxi `b`, placés par la fonction `p`."""
    return [p(x, y, z) for x in (a[0], b[0]) for y in (a[1], b[1]) for z in (a[2], b[2])]


def pas(a, b, long):
    """Nombres de `a` à `b`, espacés d'environ `long`."""
    return np.linspace(a, b, max(1, round(abs(b - a) / long)) + 1)


def voute(n=22, dilate=0.0):
    """Profil intérieur du tunnel, de la naissance droite à la gauche : (e, h)."""
    pts = []
    for a in np.linspace(0, math.pi, n + 1):
        c, s = math.cos(a), math.sin(a)
        pts.append(((PAROI + dilate) * math.copysign(abs(c) ** (2 / 2.25), c),
                    NAISSANCE + (CLE - NAISSANCE + dilate) * abs(s) ** (2 / 2.25)))
    return pts


def longueurs(pts):
    """Abscisse curviligne d'une ligne brisée."""
    return np.r_[0, np.cumsum([math.dist(a, b) for a, b in zip(pts, pts[1:])])]


# Du bord de l'enrobé à la paroi : accotement bétonné qui recouvre le gravier, bordure, trottoir.
TROTTOIR = [(3.86, -0.20), (3.86, -0.035), (BORD - 0.10, 0.13), (BORD, 0.13), (BORD, 0.31), (BORD + 0.03, 0.34),
            (BORD + 0.32, 0.37), (PAROI, 0.44)]


def trottoirs(m, choc, mat, points, texture=True):
    """Trottoirs de service. `points(cote)` : liste de (fonction (e, h) -> point, u)."""
    long = longueurs(TROTTOIR)
    for cote in (1, -1):
        rangs = [[(p(cote * e, h), (u, v)) for (e, h), v in zip(TROTTOIR, long)][::cote] for p, u in points]
        m.nappe(rangs, mat)
        choc.nappe([[q for q, _ in (r[::-1] if cote < 0 else r)] for r in rangs])


# --- Tunnel ---
def troncon(m, k):
    """Tronçon de 20 m : quatre anneaux de 5 m."""
    s0, s1 = TUNNEL[0] + 20 * k, TUNNEL[0] + 20 * (k + 1)
    t, choc = Trace((s0 + s1) / 2), Choc()
    coffre, paroi = m.matiere("beton_coffre"), m.matiere("paroi_tunnel")
    acier, lampe = m.matiere("galvanise"), m.matiere("plastique", emission=(1.0, 0.93, 0.80), taille=64)
    noir = m.matiere("caoutchouc", taille=64)
    haut = voute()
    lh = longueurs(haut)
    niche = (s0 + 6.7, s0 + 8.3, 0.95, 2.35) if k == 1 else None
    for a in range(4):
        d = s0 + 5 * a
        # Joint creux entre anneaux : 4 cm de profondeur, 6 cm de large.
        sts = [(d, 0.04), (d + 0.03, 0.0), *((d + x, 0.0) for x in (1.25, 2.5, 3.75)), (d + 4.97, 0.0), (d + 5, 0.04)]
        dec = m.hasard.random() * 5
        m.nappe([[(t(s, e, h), (s - d, u + dec)) for (e, h), u in zip(voute(dilate=x) if x else haut, lh)]
                 for s, x in sts], coffre)
        for cote in (1, -1):
            for h0, h1 in ((0.40, 0.95), (0.95, 2.35), (2.35, NAISSANCE)):
                for (sa, xa), (sb, xb) in zip(sts, sts[1:]):
                    morceaux = [(sa, sb)]
                    if niche and cote == -1 and h0 == niche[2]:
                        morceaux = [(x, y) for x, y in ((sa, min(sb, niche[0])), (max(sa, niche[1]), sb)) if y - x > 1e-3]
                    for x, y in morceaux:
                        r = [[(t(s, cote * (PAROI + q), h), (s + 0.8 * k, h - 0.42)) for h in (h0, h1)][::cote]
                             for s, q in ((x, xa if x == sa else 0), (y, xb if y == sb else 0))]
                        m.nappe(r, paroi)
    trottoirs(m, choc, coffre, [(lambda e, h, s=s: t(s, e, h), s - s0) for s in pas(s0, s1, 2.5)])
    sts = pas(s0, s1, 2.5)
    gauche = [(-PAROI, NAISSANCE), (-PAROI, 0.40)]
    if niche:
        niche_secours(m, t, choc, paroi, acier, lampe, niche)
        a, b, h0, h1 = niche
        choc.nappe([[t(s, e, h) for e, h in [(PAROI, 0.40), *haut]] for s in sts])
        for x, y in ((s0, a), (b, s1)):
            choc.nappe([[t(s, e, h) for e, h in gauche] for s in pas(x, y, 2.5)])
        for x, y in ((NAISSANCE, h1), (h0, 0.40)):
            choc.nappe([[t(s, -PAROI, h) for h in (x, y)] for s in (a, b)])
    else:
        choc.nappe([[t(s, e, h) for e, h in [(PAROI, 0.40), *haut, gauche[1]]] for s in sts])
    # Lisse en acier à la naissance : cache le joint entre paroi peinte et voûte.
    for cote in (1, -1):
        x = cote * PAROI
        prof = [(x, 2.56), (x - cote * 0.035, 2.57), (x - cote * 0.035, 2.63), (x, 2.64)][::cote]
        m.nappe([[(t(s, e, h), (s, h)) for e, h in prof] for s in sts], acier, lisse=False)
    cables(m, t, s0, s1, acier, noir)
    # Luminaires en ligne à la clé, un tous les 2,5 m ; une vraie lampe tous les 10 m.
    for i in range(8):
        s = s0 + 1.25 + 2.5 * i
        p, av = t(s, 0, CLE - 0.30), t(s + 0.5, 0, 0) - t(s - 0.5, 0, 0)
        lacet, tangage = -math.degrees(math.atan2(av.x, av.y)), math.degrees(math.asin(av.z / av.length))
        r = (tangage, 0, lacet)
        m.boite(p, (0.26, 1.62, 0.09), acier, 0.012, rot=r)
        m.boite(p - Vector((0, 0, 0.055)), (0.19, 1.52, 0.05), lampe, rot=r)
        for q in (-0.6, 0.6):
            m.boite(p + av.normalized() * q + Vector((0, 0, 0.155)), (0.04, 0.04, 0.25), acier, rot=r)
    for i in range(2):
        s = s0 + 5 + 10 * i
        m.lumiere(f"plafond_{i + 1}", t(s, 0, CLE - 0.42), kind="panel", lumens=9000, color=[1.0, 0.93, 0.80],
                  size=[0.3, 1.5], direction=[0, -1, 0], range=18, shadows=False)
    # Plots de guidage sur la bordure, tous les 5 m.
    for i in range(4):
        for cote in (1, -1):
            m.boite(t(s0 + 2.5 + 5 * i, cote * (BORD + 0.10), 0.30), (0.05, 0.11, 0.035), lampe)
    choc.pose(m)


def niche_secours(m, t, choc, paroi, acier, lampe, niche):
    """Renfoncement de 45 cm et armoire : téléphone d'appel et deux extincteurs."""
    a, b, h0, h1 = niche
    fond = PAROI + 0.45
    rouge = m.matiere("acier_peint", teinte=(0.62, 0.035, 0.02), taille=128)
    cotes = [((a, PAROI), (a, fond)), ((a, fond), (b, fond)), ((b, fond), (b, PAROI))]
    u = 0
    for (s, e), (s2, e2) in cotes:
        l = math.hypot(s2 - s, e2 - e)
        r = [[(t(x, -y, h), (v, h - 0.42)) for h in (h0, h1)] for x, y, v in ((s, e, u), (s2, e2, u + l))]
        m.nappe(r, paroi)
        choc.nappe([[q for q, _ in x] for x in r])
        u += l
    for h in (h0, h1):
        r = [[(t(s, -e, h), (s, e)) for e in (PAROI, fond)] for s in (a, b)]
        m.nappe(r, paroi)
        choc.nappe([[q for q, _ in x] for x in r])
    # Cadre en cornière autour de l'ouverture.
    p = lambda e, s, h: t(s, -e, h)
    x0, x1 = PAROI - 0.02, PAROI + 0.05
    for q0, q1 in (((x0, a - 0.05, h0 - 0.05), (x1, b + 0.05, h0)), ((x0, a - 0.05, h1), (x1, b + 0.05, h1 + 0.05)),
                   ((x0, a - 0.05, h0), (x1, a, h1)), ((x0, b, h0), (x1, b + 0.05, h1))):
        bloc(m, hexa(p, q0, q1), acier, 0)
    # Armoire rouge à deux portes, poignées, plaque d'appel.
    for i in range(2):
        d = a + 0.12 + 0.69 * i
        corps = hexa(p, (PAROI + 0.12, d, h0 + 0.02), (fond, d + 0.67, h1 - 0.25))
        bloc(m, corps, rouge, 0.012)
        choc.bloc(corps)
        bloc(m, hexa(p, (PAROI + 0.095, d + 0.06, h0 + 0.09), (PAROI + 0.125, d + 0.61, h1 - 0.32)), rouge, 0.008)
        bloc(m, hexa(p, (PAROI + 0.06, d + (0.52 if i == 0 else 0.10), 1.45), (PAROI + 0.10, d + (0.56 if i == 0 else 0.14), 1.62)), acier, 0.005)
    lettres(m, "SOS", 0.24, lampe, lambda x, y, z: t(a + 0.455 + x, z - PAROI - 0.095, 1.80 + y))
    m.point("secours", t((a + b) / 2, -BORD, 0.3))


def cables(m, t, s0, s1, acier, noir):
    """Chemin de câbles à droite, sur consoles, et conduit vers les luminaires."""
    e0, h0 = PAROI - 0.09, 3.02
    prof = [(e0, h0 + 0.09), (e0, h0), (e0 - 0.30, h0), (e0 - 0.30, h0 + 0.09)]
    lp = longueurs(prof)
    sts = pas(s0, s1, 2.5)
    m.nappe([[(t(s, e, h), (s, v)) for (e, h), v in zip(prof, lp)] for s in sts], acier, lisse=False)
    for e, r in ((0.06, 0.032), (0.14, 0.026), (0.21, 0.036)):
        m.tube([t(s, e0 - e, h0 + r + 0.004) for s in sts], r, noir, cotes=6, bouts=False)
    for s in np.arange(s0 + 1.25, s1, 2.5):
        p = lambda x, y, z, s=s: t(s + y, x, z)
        bloc(m, hexa(p, (e0 - 0.32, -0.02, h0 - 0.045), (PAROI, 0.02, h0 - 0.002)), acier, 0)
        bloc(m, hexa(p, (PAROI - 0.06, -0.03, h0 - 0.16), (PAROI + 0.01, 0.03, h0 + 0.14)), acier, 0)
    arc = [(e, h) for e, h in voute(dilate=-0.03) if e >= -0.01 and h > h0 + 0.1]
    for s in (s0 + 5, s0 + 15):
        m.tube([t(s, e, h) for e, h in arc], 0.016, acier, cotes=5, bouts=False)
        m.boite(t(s, arc[0][0] - 0.03, arc[0][1]), (0.10, 0.18, 0.18), acier, 0.008)


for _k in range(3):
    modele(f"tunnel_{_k + 1}", f"Tunnel du col, tronçon {_k + 1} sur 3 : voûte de béton, trottoirs, éclairage")(
        lambda m, k=_k: troncon(m, k))


def remblai(t, s, e):
    """Dessus du tunnel : terre rapportée, un peu bosselée."""
    p = t(s, e, 0)
    q = Vector((s * 0.21, e * 0.27, 0.0))
    from mathutils import noise
    return 8.35 + 0.002 * e * e + 0.22 * noise.noise(q) + 0.10 * noise.noise(q * 3.1) * min(1, abs(p.x) + 1)


@modele("tunnel_couverture", "Dessus du tunnel : terre engazonnée et rochers, raccordés au terrain", tolerance=0.08)
def tunnel_couverture(m):
    a, b = TUNNEL[0] - 0.75, TUNNEL[1] + 0.75
    t, choc = Trace(sum(TUNNEL) / 2), Choc()
    herbe, roche = m.matiere("sol_prairie"), m.matiere("roche", taille=512)
    es = np.r_[np.arange(-21, -13, 1.0), np.arange(-13, 11, 2.0), np.arange(11, 17.5, 1.0)]
    rangs = []
    for s in pas(a, b, 2.0):
        rang = []
        for e in es:
            h, sol = remblai(t, s, e), t.sol(s, e)
            # Au-delà du raccord, la nappe plonge sous le terrain.
            if sol > h:
                h = max(h - 0.8, min(h, sol - 0.5))
            rang.append((t(s, e, h), (s, e)))
        rangs.append(rang)
    choc.tapis(m, rangs, herbe)
    r = m.hasard
    for _ in range(16):
        s, e = r.uniform(a + 2, b - 2), r.choice((r.uniform(-14.5, -9), r.uniform(8, 12)))
        if t.sol(s, e) > remblai(t, s, e) + 0.2:
            continue
        o = rocher(m, t(s, e, remblai(t, s, e) + 0.05), r.uniform(0.35, 1.0), roche)
        choc.bloc([v.co.copy() for v in o.data.vertices])
    choc.pose(m)


def rocher(m, centre, rayon, mat):
    """Bloc anguleux : enveloppe de points au hasard, posé enfoncé d'un tiers."""
    r = m.hasard
    pts = []
    for _ in range(18):
        v = Vector((r.gauss(0, 1), r.gauss(0, 1), r.gauss(0, 1))).normalized()
        pts.append(centre + Vector((v.x * rayon * 1.25, v.y * rayon, v.z * rayon * 0.75)) * r.uniform(0.85, 1.05))
    return bloc(m, pts, mat, 0)


def tete(m, face, sens):
    """Tête de tunnel. Repère de travail p(x, d, h) : x à droite de l'axe, d vers l'extérieur."""
    t, choc = Trace(face), Choc()
    p = lambda x, d, h: Vector((x, sens * d, h))  # façade plane et d'aplomb
    q = lambda x, d, h: t(face + sens * d, x, h)  # ce qui suit la route
    moellon, pierre = m.matiere("moellons"), m.matiere("pierre_taille")
    herbe = m.matiere("sol_prairie", taille=512)
    # Parement du mur, percé par la voûte.
    x0, x1, haut = -17.5, 16.5, 8.75
    dedans = [(PAROI, -0.6), (PAROI, NAISSANCE), *voute()[1:-1], (-PAROI, NAISSANCE), (-PAROI, -0.6)]
    xs = [*pas(x0, -PAROI, 1.5)[:-1], *[e for e, _ in dedans[1:-1]][::-1], *pas(PAROI, x1, 1.5)[1:]]
    arc = {round(e, 6): h for e, h in dedans[1:-1]}
    def colonnes(d):
        r = []
        for x in xs:
            bas = arc.get(round(x, 6), -0.8)
            if abs(abs(x) - PAROI) < 1e-6:  # le jambage : colonne pleine, puis colonne au-dessus
                rang = [[(p(x, d, h), (x, h)) for h in (-0.8, haut)], [(p(x, d, h), (x, h)) for h in (NAISSANCE, haut)]]
                r += rang if x < 0 else rang[::-1]
            else:
                r.append([(p(x, d, h), (x, h)) for h in (bas, haut)])
        return r
    m.nappe(colonnes(0)[::-sens], moellon)
    choc.nappe([[q for q, _ in r] for r in colonnes(0)])
    # Intrados de la tête, en pierre, au nu du tunnel.
    ld = longueurs(dedans)
    sof = [[(q(e, d, h), (d, v)) for (e, h), v in zip(dedans, ld)] for d in (-1.1, -0.55, 0.0)]
    m.nappe(sof[::sens], pierre)
    choc.nappe([[q for q, _ in r] for r in (sof[0], sof[-1])])
    trottoirs(m, choc, m.matiere("beton", taille=256),
              [(lambda e, h, d=d, z=z: q(e, d, h - z), d) for d, z in ((-1.1, 0), (0, 0), (1.2, 0), (2.6, 0.5))][::sens])
    # Jambages en harpe, puis voussoirs et clé.
    for cote in (1, -1):
        for i in range(5):
            l = 0.78 if i % 2 == 0 else 0.55
            a, b = -0.08 + 0.536 * i, -0.08 + 0.536 * (i + 1) - 0.008
            bloc(m, [p(cote * x, d, h) for x in (PAROI - 0.02, PAROI + l) for d in (-0.4, 0.09) for h in (a, b)], pierre)
    n = 27
    fins = voute(n * 4, -0.02)
    for i in range(n):
        cle = i == n // 2
        l = 0.98 if cle else (0.74 if i % 2 == 0 else 0.60)
        coins = []
        for j in (4 * i, 4 * i + 4):
            (xa, ya), (xb, yb) = fins[max(j - 1, 0)], fins[min(j + 1, 4 * n)]
            nx, ny = -(yb - ya), xb - xa  # normale à la voûte
            l0 = -math.hypot(nx, ny)
            x, y = fins[j]
            x += (0.004 if j == 4 * i else -0.004) * (xb - xa) / -l0
            coins += [p(x + nx / l0 * k, d, y + ny / l0 * k) for k in (0, l) for d in (-0.4, 0.19 if cle else 0.09)]
        bloc(m, coins, pierre)
    # Contreforts à glacis.
    for cote in (1, -1):
        bloc(m, [p(cote * x, d, h) for x in (7.75, 8.95) for d, h in ((-0.1, 0), (0.42, 0), (0.42, 7.0), (-0.1, 7.0))], moellon, 0.02)
        glacis = [p(cote * x, d, h) for x in (7.68, 9.02) for d, h in ((-0.1, 7.0), (0.50, 7.0), (0.50, 7.14), (-0.1, 7.75))]
        bloc(m, glacis, pierre)
        choc.bloc(glacis)
        choc.bloc(hexa(p, (7.75, -0.1, 0), (8.95, 0.42, 7.0)) if cote > 0 else hexa(p, (-8.95, -0.1, 0), (-7.75, 0.42, 7.0)))
    couronnement(m, p, choc, moellon, pierre, x0, x1, sens)
    for cote in (1, -1):
        aile(m, t, q, choc, moellon, pierre, herbe, cote, face, sens)
    choc.pose(m)


def couronnement(m, p, choc, moellon, pierre, x0, x1, sens):
    """Corniche sur modillons, garde-corps de moellons et fronton daté."""
    prof = [(0.0, 8.22), (0.06, 8.22), (0.06, 8.34), (0.22, 8.46), (0.30, 8.48), (0.30, 8.66), (0.26, 8.70), (-0.55, 8.76)]
    lp = longueurs(prof)
    xs = pas(x0, x1, 2.0)
    m.nappe([[(p(x, d, h), (x, v)) for (d, h), v in zip(prof, lp)] for x in (xs if sens < 0 else xs[::-1])], pierre)
    for x in np.arange(-13.5, 13.0, 0.9):
        if abs(x) > 0.5:
            bloc(m, hexa(p, (x - 0.13, -0.02, 8.02), (x + 0.13, 0.17, 8.36)), pierre, 0)
    av, ar, h0, h1 = 0.05, -0.45, 8.70, 9.38
    f = 2.6  # demi-largeur du fronton
    for a, b in ((x0, -f), (f, x1)):
        xs = pas(a, b, 3.0)
        for d, k in ((av, -sens), (ar, sens)):
            m.nappe([[(p(x, d, h), (x, h)) for h in (h0, h1)] for x in xs][::k], moellon)
        choc.bloc(hexa(p, (a, ar, h0), (b, av, h1)))
        choc.bloc(hexa(p, (a, ar - 0.06, h1), (b, av + 0.07, h1 + 0.16)))
        bout = x0 if a == x0 else x1
        m.nappe([[(p(bout, d, h), (d, h)) for h in (h0, h1)] for d in (av, ar)], moellon)
        for u, v in zip(pas(a, b, 1.1), pas(a, b, 1.1)[1:]):
            bloc(m, hexa(p, (u + 0.003, ar - 0.06, h1), (v - 0.003, av + 0.07, h1 + 0.16)), pierre)
    bloc(m, hexa(p, (-f, ar - 0.03, h0 - 0.02), (f, av + 0.06, 9.98)), pierre, 0.015)
    toit = [p(x, d, h) for d in (ar - 0.12, av + 0.16) for x, h in ((-f - 0.12, 9.98), (f + 0.12, 9.98), (f + 0.12, 10.08), (0, 10.42), (-f - 0.12, 10.08))]
    bloc(m, toit, pierre, 0.015)
    choc.bloc(toit)
    choc.bloc(hexa(p, (-f, ar - 0.03, h0), (f, av + 0.06, 9.98)))
    choc.nappe([[p(x, d, h) for d, h in ((0.0, 8.22), (0.22, 8.44), (0.30, 8.68), (-0.55, 8.76))] for x in (x0, x1)])
    grave = m.matiere("acier_peint", teinte=(0.055, 0.052, 0.048), taille=128)
    for texte, h, corps in (("TUNNEL DU COL", 9.42, 0.44), ("1931", 8.90, 0.34)):
        lettres(m, texte, corps, grave, lambda x, y, z, h=h: p(-sens * x, av + 0.06 + z, h + y))


def lettres(m, texte, corps, mat, place):
    """Lettres de métal peint, centrées, posées par `place(x, y, relief)`."""
    c = bpy.data.curves.new("texte", "FONT")
    c.body, c.size, c.align_x, c.extrude, c.resolution_u, c.space_character = texte, corps, "CENTER", 0.012, 2, 1.15
    o = bpy.data.objects.new("texte", c)
    bpy.context.scene.collection.objects.link(o)
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    for v in me.vertices:
        v.co = place(v.co.x, v.co.y, v.co.z + 0.008)
    me.update()
    m.ajoute(me, mat, lisse=False)


def aile(m, t, p, choc, moellon, pierre, herbe, cote, face, sens):
    """Mur en aile de 9 m, évasé, dont la crête descend jusqu'au talus réel, et son remblai."""
    long, ep = 9.0, 0.5
    sol = lambda x, d: t.sol(face + sens * d, x)
    x = lambda d: cote * (7.0 + 0.24 * d)
    fin = sol(x(long) + cote * 0.9, long) + 0.12
    crete = lambda d: 3.7 + (fin - 3.7) * d / long
    q = lambda e, d, h: p(x(d) + cote * e, d, h)
    ds = pas(0.0, long, 1.5)
    k = -1 if cote * sens > 0 else 1
    m.nappe([[(q(0, d, h), (d, h)) for h in (-0.8, crete(d))] for d in ds][::-k], moellon)
    m.nappe([[(q(ep, d, h), (d, h)) for h in (crete(d) - 0.9, crete(d))] for d in ds][::k], moellon)
    for a, b in zip(pas(0, long, 1.0), pas(0, long, 1.0)[1:]):
        bloc(m, [q(e, d, crete(d) + h) for e in (-0.06, ep + 0.06) for d in (a + 0.004, b - 0.004) for h in (0, 0.14)], pierre)
    choc.nappe([[q(e, d, h) for e, h in ((0, -0.8), (0, crete(d)), (-0.06, crete(d) + 0.14), (ep + 0.06, crete(d) + 0.14), (ep, crete(d) - 0.9))] for d in ds])
    de = hexa(q, (-0.12, long - 0.05, -0.8), (ep + 0.12, long + 0.65, fin + 0.32))
    bloc(m, de, pierre, 0.02)
    choc.bloc(de)
    # Remblai : du mur au talus, il passe sous le terrain dès qu'il le rencontre.
    rangs = []
    for d in (*pas(-0.05, long + 0.6, 1.2), long + 1.4):
        rang = []
        for e in (ep - 0.05, 0.9, 1.4, 2.0, 2.7, 3.5, 4.5, 5.5):
            h, s = crete(min(d, long)) - 0.10 + 0.30 * (e - ep), sol(x(d) + cote * e, d)
            if d > long + 1:  # le bout s'enterre
                h = min(h, s - 0.25)
            rang.append((q(e, d, h if s < h else max(h - 0.8, min(h, s - 0.35))), (d, e)))
        rangs.append(rang)
    choc.tapis(m, rangs[::k], herbe)


@modele("tunnel_tete_a", "Tête basse du tunnel : moellons, voussoirs, corniche, murs en aile")
def tunnel_tete_a(m):
    tete(m, TUNNEL[0] - 1.1, -1)


@modele("tunnel_tete_b", "Tête haute du tunnel : moellons, voussoirs, corniche, murs en aile")
def tunnel_tete_b(m):
    tete(m, TUNNEL[1] + 1.1, 1)


# --- Pont ---
MILIEU = sum(PONT) / 2
PILE = 1.6
# (centre, demi-ouverture, flèche) ; la clé passe 1 m sous la chaussée.
ARCHES = [(469.0, 2.6, 2.4), (477.0, 3.8, 3.4), (485.0, 2.6, 2.9)]
FOND = -7.2  # pied des maçonneries, sous le lit
NU, INT = 5.72, 5.30  # nu des tympans, nu intérieur des parapets


@modele("pont_col", "Pont de pierre à trois arches de la route du col, trottoirs et parapets")
def pont_col(m):
    t, choc = Trace(MILIEU), Choc()
    moellon, pierre = m.matiere("moellons"), m.matiere("pierre_taille")
    enrobe, blanc = m.matiere("enrobe", taille=256), m.matiere("marquage", taille=64)
    a, b = PONT
    z0 = lambda s: profil(s) - t.origine[1]
    pz = lambda s, e, z: t(s, e, z - z0(s))  # altitude vraie, pour ce qui est de niveau
    nap = lambda rangs, mat, **k: (m.nappe(rangs, mat, **k), choc.nappe([[q for q, _ in x] for x in rangs]))

    # Tympans : une nappe par morceau, du pied (ou de l'arche) à la corniche.
    morceaux, naissances, bout = [], [], a
    for c, l, f in ARCHES:
        zn = z0(c) - 1.0 - f
        angles = np.linspace(math.pi, 0, 25)
        arc = [(c + l * math.cos(x), zn + f * math.sin(x)) for x in angles]
        naissances.append((c, l, f, zn, arc))
        morceaux += [[(s, FOND) for s in pas(bout, c - l, 1.5)], arc]
        bout = c + l
    morceaux.append([(s, FOND) for s in pas(bout, b, 1.5)])
    for cote in (1, -1):
        for x in morceaux:
            nap([[(pz(s, cote * NU, z), (s, z)) for z in (bas, z0(s) - 0.20)] for s, bas in x][::cote], moellon)
    # Intrados et parois des piles.
    for c, l, f, zn, arc in naissances:
        lig = [(c - l, FOND), *arc, (c + l, FOND)]
        lo = longueurs(lig)
        nap([[(pz(s, e, z), (e, u)) for (s, z), u in zip(lig, lo)] for e in (NU, 0, -NU)], moellon)
        n = 21 if l > 3 else 15
        for cote in (1, -1):
            for i in range(n):
                cle = i == n // 2
                ep = 0.66 if cle else (0.56 if i % 2 == 0 else 0.46)
                coins = []
                for x, d in ((math.pi * i / n, 0.004), (math.pi * (i + 1) / n, -0.004)):
                    s, z = c - l * math.cos(x), zn + f * math.sin(x)
                    ns, nz = -f * math.cos(x), l * math.sin(x)  # normale à l'ellipse
                    q = math.hypot(ns, nz)
                    s, z = s + d * nz / q, z - d * ns / q
                    coins += [pz(s + ns / q * k, cote * e, z + nz / q * k) for k in (-0.02, ep) for e in (NU - 0.35, NU + (0.13 if cle else 0.07))]
                bloc(m, coins, pierre)
    # Avant-becs et arrière-becs, coiffés d'un chaperon, et gargouilles au-dessus.
    for c in (ARCHES[0][0] + ARCHES[0][1] + PILE / 2, ARCHES[1][0] + ARCHES[1][1] + PILE / 2):
        haut = z0(c) - 2.35
        for cote in (1, -1):
            plan = [(c - PILE / 2 - 0.06, NU - 0.2), (c - PILE / 2 - 0.06, NU + 0.25), (c, NU + 1.35), (c + PILE / 2 + 0.06, NU + 0.25), (c + PILE / 2 + 0.06, NU - 0.2)]
            corps = [pz(s, cote * e, z) for s, e in plan for z in (FOND, haut)]
            bloc(m, corps, moellon, 0.03)
            choc.bloc(corps)
            large = [(c + (s - c) * 1.08, e + (0.07 if e > NU else 0)) for s, e in plan]
            chapeau = [pz(s, cote * e, haut + d) for s, e in large for d in (0, 0.16)] + [pz(c + d, cote * (NU + 0.02), haut + 1.0) for d in (-0.35, 0.35)]
            bloc(m, chapeau, pierre, 0.015)
            choc.bloc(chapeau)
            bloc(m, [t(c + s, cote * e, h) for s in (-0.13, 0.13) for e, h in ((NU - 0.1, -0.62), (NU - 0.1, -0.42), (NU + 0.62, -0.60), (NU + 0.62, -0.48))], pierre)
            for d in (-0.10, 0.10):
                bloc(m, [t(c + d + s, cote * e, h) for s in (-0.035, 0.035) for e, h in ((NU - 0.1, -0.44), (NU - 0.1, -0.33), (NU + 0.62, -0.50), (NU + 0.62, -0.39))], pierre, 0.008)
    # Corniche, parapets, trottoirs : profils continus, puis pierres posées une à une.
    sts = pas(a, b, 1.5)
    corniche = [(NU, -0.42), (NU + 0.05, -0.40), (NU + 0.20, -0.24), (NU + 0.24, -0.23), (NU + 0.24, -0.09), (NU + 0.02, -0.05)]
    for cote in (1, -1):
        def long_de(prof, mat, garde=None, rangs=sts):
            lp = longueurs(prof)
            m.nappe([[(t(s, cote * e, h), (s, v)) for (e, h), v in zip(prof, lp)] for s in sts][::cote], mat)
            choc.nappe([[t(s, cote * e, h) for e, h in garde or prof] for s in rangs])
        long_de(corniche, pierre)
        long_de([(NU + 0.02, -0.06), (NU + 0.02, 0.88)], moellon, [(NU + 0.02, -0.06), (NU + 0.02, 0.88), (NU + 0.09, 0.88), (NU + 0.09, 0.99), ((INT + NU) / 2, 1.05), (INT - 0.07, 0.99),
                 (INT - 0.07, 0.88), (INT, 0.88), (INT, 0.08)], pas(a + 0.65, b - 0.65, 1.5))
        long_de([(INT, 0.88), (INT, 0.05)], moellon, [(INT, 0.12), (4.10, 0.09), (4.05, 0.07), (4.05, -0.20)])
        long_de([(INT, 0.12), (4.33, 0.095)], pierre, [(INT, 0.12), (INT, 0.05)])
        rs = pas(a + 0.65, b - 0.65, 1.0)
        for u, v in zip(rs, rs[1:]):
            bloc(m, [t(s, cote * e, h) for s in (u + 0.004, v - 0.004) for e, h in ((INT - 0.07, 0.88), (NU + 0.09, 0.88), (INT - 0.07, 0.99), (NU + 0.09, 0.99), ((INT + NU) / 2, 1.05))], pierre)
        for u, v in zip(sts, sts[1:]):
            bloc(m, [t(s, cote * e, h) for s in (u + 0.003, v - 0.003) for e, h in ((4.05, -0.20), (4.34, -0.20), (4.34, 0.10), (4.07, 0.09), (4.05, 0.07))], pierre)
        # Dés aux quatre angles.
        for s in (a + 0.33, b - 0.33):
            for q, h0, h1, g in ((0.36, -0.9, 1.12, 0.02), (0.43, 1.12, 1.24, 0.015)):
                de = [t(s + x, cote * ((INT + NU) / 2 + y), h) for x in (-q, q) for y in (-q, q) for h in (h0, h1)]
                if h0 > 1:
                    de += [t(s, cote * (INT + NU) / 2, 1.40)]
                bloc(m, de, pierre, g)
                choc.bloc(de)
    # Murs de tête, au bout du remblai.
    for s in (a, b):
        r = [[(t(s, e, h), (e, h)) for h in (-3.0, -0.10)] for e in (NU, -NU)]
        nap(r if s == a else r[::-1], moellon)
    # Chaussée du tablier, 2 à 3 cm sous celle des tronçons `route_*` qui passent dessus : elle
    # bouche le vide sous leurs accotements, et sert seule si l'on pose le pont sans eux.
    larg = [-4.06, -3.47, -3.32, 3.32, 3.47, 4.06]
    y = lambda e: -0.025 * (e / 3.75) ** 2 - 0.03
    for i, (e0, e1) in enumerate(zip(larg, larg[1:])):
        cols_ = pas(e0, e1, 1.7)
        m.nappe([[(t(s, e, y(e)), (e, s)) for e in cols_] for s in sts], blanc if i in (1, 3) else enrobe)
    choc.nappe([[t(s, e, y(e)) for e in (-4.06, -2, 0, 2, 4.06)] for s in sts])
    m.point("lit", pz(477, 0, -5.4))
    choc.pose(m)


# --- Petits ouvrages ---
@modele("buse_beton", "Sortie de buse de 80 cm : tête en béton, murs évasés, radier", tolerance=0.11)  # l'angle entre le trou rond et les quatre murs de tête
def buse_beton(m):
    beton, noir = m.matiere("beton"), m.matiere("caoutchouc", taille=64)
    r, zc, l, h, ep = 0.40, 0.50, 1.15, 1.42, 0.20
    ang = np.linspace(math.pi, 0, 15)
    # Mur de tête percé : quatre nappes autour du tuyau, devant et derrière.
    for y, k in ((0.0, -1), (-ep, 1)):
        for haut in (True, False):
            bord = [(r * math.cos(a), zc + (1 if haut else -1) * r * math.sin(a)) for a in ang]
            m.nappe([[((x, y, z), (x, z)) for z in ((z0, h) if haut else (-0.3, z0))] for x, z0 in bord][::k], beton)
        for x0, x1 in ((-l, -r), (r, l)):
            m.nappe([[((x, y, z), (x, z)) for z in (-0.3, h)] for x in (x0, x1)][::k], beton)
    for s in (-1, 1):
        m.nappe([[((s * l, y, z), (y, z)) for z in (-0.3, h)] for y in (0, -ep)][::-s], beton)
    m.boite((0, -ep / 2, h + 0.05), (2 * l + 0.12, ep + 0.14, 0.12), beton, 0.015)
    # Tuyau : bout à collet, intérieur sombre au fond.
    def anneau(rayon, y):
        return [(rayon * math.cos(TAU * i / 28), y, zc + rayon * math.sin(TAU * i / 28)) for i in range(29)]
    prof = [(0.50, -0.02), (0.50, 0.10), (0.485, 0.115), (0.415, 0.115), (0.40, 0.10), (0.40, -1.6)]
    lp = longueurs(prof)
    m.nappe([[(p, (TAU * i / 28 * 0.45, v)) for i, p in enumerate(anneau(q, y))] for (q, y), v in zip(prof, lp)], beton)
    m.maille([(0, -1.55, zc), *anneau(0.42, -1.55)[:-1]], [(0, i, i % 28 + 1) for i in range(1, 29)], noir)
    # Barreaux de sécurité.
    acier = m.matiere("galvanise", taille=128)
    for x in (-0.24, -0.08, 0.08, 0.24):
        z = math.sqrt(0.46 ** 2 - x * x)
        m.cylindre((x, 0.13, zc), 0.011, 2 * z, acier, 6)
    for z in (-0.2, 0.2):
        m.cylindre((0, 0.145, zc + z), 0.011, 0.84, acier, 6, rot=(0, 90, 0))
    # Murs évasés à crête rampante et radier avec bêche.
    for s in (-1, 1):
        mur = [(s * (0.78 + 0.45 * y / 1.5 + e), y, z) for e in (0, 0.18) for y, z in ((0, -0.3), (0, 1.25), (1.5, -0.3), (1.5, 0.42))]
        bloc(m, mur, beton, 0.012)
        m.choc_convexe(mur)
    dalle = [(s * x, y, z) for s in (-1, 1) for x, y in ((0.80, 0), (1.25, 1.55)) for z in (-0.12, 0.055)]
    bloc(m, dalle, beton, 0.012)
    m.choc_convexe(dalle)
    for x0, x1, z0, z1 in ((-l, -r, 0, h), (r, l, 0, h), (-r, r, zc + r, h), (-r, r, 0, zc - r)):
        m.choc_boite(((x0 + x1) / 2, -ep / 2, (z0 + z1) / 2), (x1 - x0, ep, z1 - z0))
    m.choc_boite((0, -ep / 2, h + 0.05), (2 * l + 0.12, ep + 0.14, 0.12))
    m.choc_boite((0, 0.137, zc), (0.84, 0.03, 0.42))


@modele("ponceau_bois", "Passerelle piétonne en bois de 8 m, garde-corps des deux côtés", tolerance=0.18)  # un garde-corps à claire-voie arrête comme un panneau plein
def ponceau_bois(m):
    bois, poutre = m.matiere("bois_gris_massif"), m.matiere("bois_gris_massif", teinte=(0.66, 0.61, 0.56))
    acier, beton = m.matiere("galvanise", taille=128), m.matiere("beton", taille=256)
    long, larg, zt = 8.0, 1.5, 0.42  # dessus du platelage à 42 cm : une marche de pierre à chaque bout
    for x in (-0.52, 0.52):
        m.boite((x, 0, zt - 0.05 - 0.13), (0.16, long - 0.1, 0.26), poutre, 0.008, uv="y")
    for y in (-2.6, 0, 2.6):
        m.boite((0, y, zt - 0.19), (0.88, 0.10, 0.18), poutre, 0.006, uv="x")
    n = 53
    g = long / n
    for i in range(n):
        y = -long / 2 + g * (i + 0.5)
        o = m.boite((m.hasard.uniform(-0.008, 0.008), y, zt - 0.0225), (larg, g - 0.008, 0.045), bois, 0.004, uv="x")
        du, dv = m.hasard.random(), m.hasard.random()
        for b in o.data.uv_layers.active.data:
            b.uv = (b.uv[0] + du, b.uv[1] + dv)
    for s in (-1, 1):
        x = s * (larg / 2 + 0.05)
        ys = [-3.75 + 1.5 * k for k in range(6)]
        for y in ys:
            m.boite((x, y, zt + 0.39), (0.09, 0.09, 1.34), poutre, 0.006, uv="z")
            m.boite((s * (larg / 2 - 0.09), y, zt - 0.14), (0.42, 0.09, 0.09), poutre, 0.005, uv="x")
            for z in (zt - 0.14, zt + 0.02 - 0.24):
                m.cylindre((x + s * 0.05, y, z), 0.014, 0.02, acier, 6, rot=(0, 90, 0))
        m.boite((x, 0, zt + 1.085), (0.14, long - 0.2, 0.05), bois, 0.010, uv="y")
        for z in (0.32, 0.68):
            m.boite((x - s * 0.06, 0, zt + z), (0.035, long - 0.3, 0.11), bois, 0.005, uv="y")
        for a, b in zip(ys, ys[1:]):
            m.poutre((x + s * 0.005, a + 0.05, zt + 0.06), (x + s * 0.005, b - 0.05, zt + 0.99), 0.05, 0.05, bois, 0.004)
        m.choc_boite((x - s * 0.02, 0, zt + 0.55), (0.13, long - 0.3, 1.10))
    m.choc_boite((0, 0, zt - 0.10), (larg, long, 0.20))
    # Culées de béton et marches de pierre.
    for s in (-1, 1):
        m.boite((0, s * (long / 2 - 0.28), 0.0), (1.7, 0.55, 0.22), beton, 0.015)
        m.choc_boite((0, s * (long / 2 - 0.28), 0.0), (1.7, 0.55, 0.22))
        m.boite((0, s * (long / 2 + 0.19), 0.04), (1.6, 0.36, 0.42), beton, 0.02)
        m.choc_boite((0, s * (long / 2 + 0.19), 0.04), (1.6, 0.36, 0.42))


def creusement():
    """Appels `terrain_sculpt` : un ravin de 65 m, à −1,2 m d'altitude, en travers de la route."""
    def ligne(s, ecarts):
        c, d = axe(s)
        return [[round(float(c[0] + d[0] * e), 1), round(float(c[1] + d[1] * e), 1)] for e in ecarts]
    base = {"path": "terrains/col.seterrain", "kind": "flatten", "falloff": "smooth"}
    # Les bouts d'abord, pour que le lit remonte en pente douce vers la prairie et la montagne.
    return [{**base, "points": ligne(477, (-38, -34)), "radius": 11, "strength": 0.8, "target": 0.0},
            {**base, "points": ligne(477, (36, 32)), "radius": 11, "strength": 0.8, "target": 1.0},
            {**base, "points": ligne(473, range(-28, 26, 3)) + ligne(481, range(-28, 26, 3)), "radius": 9, "strength": 1.0, "target": -1.2}]


@functools.cache
def grille_creusee():
    """Le terrain après `creusement()`, calculé comme `crates/terrain/src/brush.rs`."""
    h, res, (ox, oz) = route().hauteurs()[0].copy(), col._t["resolution"], col._t["origin"]
    gx, gz = np.meshgrid(ox + np.arange(h.shape[1]) * res, oz + np.arange(h.shape[0]) * res)
    for a in creusement():
        for x, z in a["points"]:
            u = np.clip(1 - np.hypot(gx - x, gz - z) / a["radius"], 0, 1)
            h += (a["target"] - h) * a["strength"] * u * u * (3 - 2 * u)
    return h


def ravin(x, z):
    h, res, (ox, oz) = grille_creusee(), col._t["resolution"], col._t["origin"]
    i, j = (x - ox) / res, (z - oz) / res
    a, b = min(int(i), h.shape[1] - 2), min(int(j), h.shape[0] - 2)
    u, v = i - a, j - b
    if u + v <= 1:
        return float(h[b, a] + (h[b, a + 1] - h[b, a]) * u + (h[b + 1, a] - h[b, a]) * v)
    return float(h[b + 1, a + 1] + (h[b + 1, a] - h[b + 1, a + 1]) * (1 - u) + (h[b, a + 1] - h[b + 1, a + 1]) * (1 - v))


# --- Poses, creusement, contrôle et aperçus en situation ---
def poses():
    """Tronçons, têtes et couverture : la pose EST le repère de fabrication."""
    centres = {"tunnel_1": TUNNEL[0] + 10, "tunnel_2": TUNNEL[0] + 30, "tunnel_3": TUNNEL[0] + 50,
               "pont_col": sum(PONT) / 2, "tunnel_couverture": sum(TUNNEL) / 2, "tunnel_tete_a": TUNNEL[0] - 1.1, "tunnel_tete_b": TUNNEL[1] + 1.1}
    r = []
    for nom, s in centres.items():
        t = Trace(s)
        r.append({"nom": f"decors/{nom}", "modele": nom, "position": t.origine, "lacet": t.lacet, "echelle": 1})
    return r


def scene(ps, autour, rayon=70, terrain=None, pas_sol=1.0):
    """Monte les .glb livrés à leur pose, sur le terrain du jeu, avec une chaussée provisoire."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    ici = bpy.context.scene.collection.objects
    for q in ps:
        avant = set(ici)
        bpy.ops.import_scene.gltf(filepath=str(SORTIE / f"{q['modele']}.glb"))
        x, y, z = q["position"]
        pose = Matrix.Translation((x, -z, y)) @ Matrix.Rotation(math.radians(q["lacet"]), 4, "Z")
        for o in set(ici) - avant:
            o.matrix_world = pose @ o.matrix_world
        for l in json.loads((FICHES / f"{q['modele']}.json").read_text(encoding="utf8"))["lumieres"]:
            d = bpy.data.lights.new("l", "AREA")
            d.energy, d.shape, d.size, d.size_y = l["lumens"] / 25, "RECTANGLE", l["size"][0], l["size"][1]
            d.color = l["color"]
            o = bpy.data.objects.new("l", d)
            lx, ly, lz = l["position"]
            o.location = pose @ Vector((lx, -lz, ly))
            ici.link(o)
    m = Modele("scene", "", {})
    cx, cz = axe(autour)[0]
    h = terrain or route().sol
    g = np.arange(-rayon, rayon + 0.1, pas_sol * 2)
    # Mêmes sommets et mêmes triangles que le terrain du moteur : grille de 2 m.
    cx, cz = round(cx / 2) * 2, round(cz / 2) * 2
    s = [(cx + a, -(cz + b), float(h(cx + a, cz + b))) for b in g for a in g]
    n = len(g)
    f = [t for j in range(n - 1) for i in range(n - 1) for a in [j * n + i] for t in ((a, a + n, a + 1), (a + 1, a + n, a + n + 1))]
    sol = m.maille(s, f, m.matiere("sol_prairie"), uvs=[(p[0], p[1]) for p in s])
    sol.data.materials.append(m.matiere("roche").mat)
    for p in sol.data.polygons:
        p.material_index = int(p.normal.z < math.cos(math.radians(34)))
    return m


def monde(s, e, h):
    c, d = axe(s)
    c = c + d * e
    return (float(c[0]), -float(c[1]), profil(s) + h)


VUES = {  # nom : (œil, cible) en (s, e, h)
    "tunnel_approche_a": ((519, 1.8, 1.2), (546, 0, 3.6)), "tunnel_approche_b": ((628, -1.8, 0.6), (604, 0, 3.6)),
    "tunnel_dedans": ((549, 1.8, 1.2), (575, 0.5, 2.2)), "tunnel_dessus": ((530, 22, 32), (575, 0, 6)),
    "tunnel_niche": ((568.5, 1.5, 1.5), (573.5, -5.9, 1.7)), "tunnel_tete": ((640, -4, 4.5), (606, 0, 5)),
    "tunnel_aile": ((617, 1, 3.2), (606.5, -7.5, 4.6)),
    "pont_bas": ((478, -23, -3.6), (477, 0, -2.4)), "pont_dessus": ((452, -20, 7), (478, 0, -1.5)),
    "pont_conduite": ((455, 1.8, 1.2), (478, 0, 0.4)), "pont_amont": ((468, 20, -1.5), (478, 2, -2)),
}


def controle_terrain():
    """Le terrain n'entre pas dans le gabarit du tunnel, et la terre rapportée passe bien dessous
    de chaque côté ; sous le pont, il reste sous la chaussée et les arches restent ouvertes."""
    t = Trace(sum(TUNNEL) / 2)
    ss = np.arange(TUNNEL[0] - 1.1, TUNNEL[1] + 1.2, 0.5)
    marge = min(np.interp(e, *zip(*[q for q in TROTTOIR if q[0] != BORD or q[1] > 0.2])) - t.sol(s, c * e)
                for s in ss for e in np.arange(3.9, PAROI + 0.01, 0.1) for c in (1, -1) if e <= BORD - 0.1 or e >= BORD)
    print(f"tunnel : trottoirs au moins {marge * 100:.0f} cm au-dessus du terrain")
    for c, borne in ((1, 17), (-1, 21)):
        pire = min(max(t.sol(s, c * e) - remblai(t, s, c * e) for e in np.arange(6, borne - 1.0, 0.25)) for s in ss)
        print(f"  dessus, côté {'droit' if c > 0 else 'gauche'} : le terrain dépasse la terre rapportée d'au moins {pire:.2f} m")
    for nom, face, sens in (("a", TUNNEL[0] - 1.1, -1), ("b", TUNNEL[1] + 1.1, 1)):
        u = Trace(face)
        for x in (-17.5, 16.5):
            q = u.origine
            m = [q[0] + u.dr[0] * x, q[2] + u.dr[1] * x]
            print(f"  tête {nom}, bout x = {x} : terrain {float(route().sol(*m)) - q[1]:.2f} m, couronnement 9,54 m")
        for c in (1, -1):
            jeu = lambda d, e: u.sol(face + sens * d, c * (7.0 + 0.24 * d + e))
            fin = jeu(9.0, 0.9) + 0.12
            pire = min(max(jeu(d, e) - (3.7 + (fin - 3.7) * d / 9 - 0.10 + 0.30 * (e - 0.5)) for e in np.arange(0.5, 5.4, 0.1)) for d in np.arange(0, 9.1, 0.3))
            print(f"  tête {nom}, aile {'droite' if c > 0 else 'gauche'} : le talus dépasse le remblai d'au moins {pire:.2f} m")
    pire = max(ravin(*(axe(s)[0] + axe(s)[1] * e)) - profil(s) for s in np.arange(PONT[0], PONT[1], 0.5) for e in np.arange(-5.2, 5.3, 0.4))
    print(f"pont : terrain creusé au plus à {pire:.3f} m de la chaussée")
    for c, l, f in ARCHES:
        s = [ravin(*(axe(x)[0] + axe(x)[1] * e)) for x in np.linspace(c - l, c + l, 9) for e in (-5.7, 0, 5.7)]
        print(f"  arche en {c} : clé à {profil(c) - 1:.1f} m, sol de {min(s):.1f} à {max(s):.1f} m")


if __name__ == "__main__":
    from commun import apercu
    if sys.argv[1:2] == ["vue"]:
        for nom in sys.argv[2:]:
            oeil, cible = VUES[nom]
            milieu = (oeil[0] + cible[0]) / 2
            x, z = axe(milieu)[0]
            voisins = [q for q in json.loads((DECORS / "poses/route.json").read_text(encoding="utf8"))
                       if q["modele"].startswith("route_") and math.hypot(q["position"][0] - x, q["position"][2] - z) < 110]
            m = scene([q for q in poses() if q["modele"].startswith(nom[:4])] + voisins, milieu,
                      terrain=ravin if nom.startswith("pont") else None)
            apercu(m, DECORS / "apercus" / f"{nom}.png", azimut=100, taille=(640, 400), echantillons=8, avec_sol=False, vue=(monde(*oeil), monde(*cible)))
    else:
        (DECORS / "poses").mkdir(exist_ok=True)
        ligne = lambda x: json.dumps(x, ensure_ascii=False)
        (DECORS / "poses/ouvrages.json").write_text("[\n  " + ",\n  ".join(map(ligne, poses())) + "\n]\n", encoding="utf8")
        (DECORS / "poses/ouvrages_terrain.json").write_text(json.dumps(
            {"outil": "terrain_sculpt", "note": "À appliquer dans l'ordre, avant terrain_paint et terrain_bake, et APRÈS la fabrication de "
             "la route et du pont : leur profil est calculé sur le terrain non creusé.", "appels": creusement()},
            ensure_ascii=False, indent=1), encoding="utf8")
        controle_terrain()
