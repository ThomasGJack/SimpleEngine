"""Pièces de base des bâtiments et du mobilier : boîtes biseautées, murs percés, tours, câbles."""

import numpy as np

from outils import Glb, Matiere
from textures import interieur, matiere
from vegetation import tube

BLANC = Matiere("bois_blanc", teinte=(.72, .70, .64), rugosite=.55)
FER = Matiere("fer_noir", teinte=(.022, .023, .026), rugosite=.48, metal=.6)
CUIVRE = Matiere("zinc", teinte=(.33, .35, .37), rugosite=.42, metal=1.)
VITRE = Matiere("vitre", teinte=(.02, .025, .03), rugosite=.03)
VITRE.opacite = .22
TOILE = Matiere("toile", teinte=(.62, .55, .42), rugosite=.95, deux_faces=True)
TOILE_R = Matiere("toile_rouge", teinte=(.36, .035, .03), rugosite=.95, deux_faces=True)
AMPOULE = Matiere("ampoule", teinte=(1, .8, .5), rugosite=.4, lumiere=(30., 17., 7.))
LANTERNE = Matiere("verre_lanterne", teinte=(1, .8, .5), rugosite=.4, lumiere=(14., 7.8, 3.2))
OR = Matiere("dore", teinte=(.9, .62, .25), rugosite=.3, metal=1.)


class Lieu:
    """Assemble des pièces dans un repère local, puis les tourne et les pose."""

    def __init__(self, glb, place=(0, 0, 0), angle=0.):
        self.g, self.p = glb, np.asarray(place, float)
        c, s = np.cos(angle), np.sin(angle)
        self.r = np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])

    def pose(self, m, v, t, uv, n=None, c=None):
        self.g.ajouter(m, np.asarray(v) @ self.r.T + self.p, t, uv, None if n is None else np.asarray(n) @ self.r.T, c)

    def faces(self, m, quads, c=None):
        """Quadrilatères plats (a, b, c, d) dans le sens direct vus de l'extérieur ; texture en mètres."""
        q = np.asarray(quads, float)
        n = np.cross(q[:, 1] - q[:, 0], q[:, 2] - q[:, 0])
        n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
        metres = getattr(m, "metres", 1.)
        uv = plaque(q.reshape(-1, 3), np.repeat(n, 4, 0)) / metres
        i = np.arange(len(q))[:, None] * 4
        t = (i + np.array([0, 1, 2, 0, 2, 3])).reshape(-1, 3)
        col = None if c is None else np.broadcast_to(np.asarray(c, float), (len(q) * 4, 3))
        self.pose(m, q.reshape(-1, 3), t, uv, np.repeat(n, 4, 0), col)

    def boite(self, m, a, b, biseau=.012, fil=None, c=None):
        """Boîte de `a` à `b`. `fil` : axe du fil du bois (0, 1, 2), sinon pose à plat."""
        a, b = np.minimum(a, b).astype(float), np.maximum(a, b).astype(float)
        e = min(biseau, *(np.min(b - a) * .3,))
        quads, normes = [], []
        for ax in range(3):
            u, w = (ax + 1) % 3, (ax + 2) % 3
            for cote in (0, 1):
                co = np.zeros((4, 3))
                co[:, ax] = (a, b)[cote][ax]
                for k, (i, j) in enumerate(((0, 0), (1, 0), (1, 1), (0, 1))):
                    co[k, u] = (a[u] + e, b[u] - e)[i]
                    co[k, w] = (a[w] + e, b[w] - e)[j]
                nn = np.zeros(3)
                nn[ax] = 1 if cote else -1
                quads.append(co if cote else co[::-1])
                normes.append(nn)
        # Arêtes biseautées.
        for ax in range(3):
            u, w = (ax + 1) % 3, (ax + 2) % 3
            for su in (0, 1):
                for sw in (0, 1):
                    def pt(end, surU):
                        p = np.zeros(3)
                        p[ax] = (a[ax] + e, b[ax] - e)[end]
                        p[u] = (a, b)[su][u] - (0 if surU else (2 * su - 1) * e)
                        p[w] = (a, b)[sw][w] - ((2 * sw - 1) * e if surU else 0)
                        return p
                    q = np.array([pt(0, True), pt(1, True), pt(1, False), pt(0, False)])
                    nn = np.zeros(3)
                    nn[u], nn[w] = 2 * su - 1, 2 * sw - 1
                    nn /= 2**.5
                    if np.dot(np.cross(q[1] - q[0], q[2] - q[0]), nn) < 0:
                        q = q[::-1]
                    quads.append(q)
                    normes.append(nn)
        q, n = np.array(quads), np.repeat(np.array(normes), 4, 0)
        v = q.reshape(-1, 3)
        metres = getattr(m, "metres", 1.)
        if fil is None:
            uv = plaque(v + self.p * .37, n) / metres
        else:
            autres = [k for k in range(3) if k != fil]
            # Le fil court le long de l'axe choisi ; `peint` et `planches` ont un fil vertical (V).
            uv = np.stack([v[:, autres[0]] + v[:, autres[1]] + self.p.sum() * .7 + a.sum() * 1.3, v[:, fil] + a.sum()], 1) / metres
            if m.nom.startswith("bardage"):
                uv = uv[:, ::-1]
        i = np.arange(len(q))[:, None] * 4
        t = (i + np.array([0, 1, 2, 0, 2, 3])).reshape(-1, 3)
        self.pose(m, v, t, uv, n, None if c is None else np.broadcast_to(np.asarray(c, float), (len(v), 3)))

    def tube(self, m, points, rayon, faces=8):
        r = np.broadcast_to(np.asarray(rayon, float), (len(points),))
        self.pose(m, *_ordre(tube(points, r, faces, getattr(m, "metres", 1.))))

    def tour(self, m, profil, faces=16, centre=(0, 0, 0)):
        """Objet tourné : profil (rayon, hauteur) du bas vers le haut."""
        p = np.asarray(profil, float)
        t = np.linspace(0, 2 * np.pi, faces + 1)
        v = np.stack([p[:, :1] * np.cos(t), np.broadcast_to(p[:, 1:], (len(p), len(t))), p[:, :1] * np.sin(t)], -1)
        d = np.gradient(p, axis=0)
        n = np.stack([d[:, 1:] * np.cos(t), np.broadcast_to(-d[:, :1], (len(p), len(t))), d[:, 1:] * np.sin(t)], -1)
        n /= np.maximum(np.linalg.norm(n, axis=-1, keepdims=True), 1e-9)
        k = len(t)
        i = np.arange(len(p) - 1)[:, None] * k + np.arange(faces)
        tr = np.stack([np.stack([i, i + k, i + 1], -1), np.stack([i + 1, i + k, i + k + 1], -1)], 2).reshape(-1, 3)
        uv = np.stack(np.broadcast_arrays(t * p[:, :1].max(), p[:, 1:]), -1) / getattr(m, "metres", 1.)
        self.pose(m, v.reshape(-1, 3) + np.asarray(centre), tr, uv.reshape(-1, 2), n.reshape(-1, 3))

    def bulle(self, m, centre, rayon, faces=8):
        a = np.linspace(-np.pi / 2, np.pi / 2, faces // 2 + 1)
        self.tour(m, np.stack([np.cos(a) * rayon, np.sin(a) * rayon], 1), faces, centre)

    def mur(self, m, largeur, haut, trous=(), pignon=None, z=0., x0=None, y0=0., c=None):
        """Mur dans le plan XY, tourné vers +Z, percé de `trous` (x0, y0, x1, y1).
        `pignon` : fonction x → hauteur, pour un haut en pente."""
        x0 = -largeur / 2 if x0 is None else x0
        xs = {x0, x0 + largeur}
        ys = {y0, y0 + haut}
        for t in trous:
            xs |= {t[0], t[2]}
            ys |= {t[1], t[3]}
        if pignon:
            xs.add(0.)
            sommet = pignon(0.)
            ys |= {pignon(x0), sommet} if sommet > y0 + haut else set()
        xs, ys = sorted(xs), sorted(ys)
        quads = []
        for xa, xb in zip(xs[:-1], xs[1:]):
            for ya, yb in zip(ys[:-1], ys[1:]):
                xm, ym = (xa + xb) / 2, (ya + yb) / 2
                if any(t[0] < xm < t[2] and t[1] < ym < t[3] for t in trous):
                    continue
                ha, hb = yb, yb
                if pignon:
                    pa, pb = pignon(xa), pignon(xb)
                    if max(pa, pb) <= ya + 1e-6:
                        continue
                    ha, hb = min(yb, max(pa, ya)), min(yb, max(pb, ya))
                    # La pente coupe la case : on la recoupe là où elle croise le haut ou le bas.
                    for lim in (ya, yb):
                        if (pa - lim) * (pb - lim) < -1e-9:
                            xc = xa + (xb - xa) * (lim - pa) / (pb - pa)
                            for u, w in ((xa, xc), (xc, xb)):
                                hu, hw = np.clip(pignon(u), ya, yb), np.clip(pignon(w), ya, yb)
                                if max(hu, hw) > ya + 1e-6:
                                    quads.append([(u, ya, z), (w, ya, z), (w, hw, z), (u, hu, z)])
                            break
                    else:
                        quads.append([(xa, ya, z), (xb, ya, z), (xb, hb, z), (xa, ha, z)])
                    continue
                quads.append([(xa, ya, z), (xb, ya, z), (xb, hb, z), (xa, ha, z)])
        self.faces(m, quads, c)

    def sous(self, place, angle=0.):
        """Repère posé dans celui-ci."""
        l = Lieu(self.g)
        c, s = np.cos(angle), np.sin(angle)
        l.r = self.r @ np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])
        l.p = self.r @ np.asarray(place, float) + self.p
        return l


def _ordre(x):
    v, t, uv, n = x
    return v, t, uv, n


def plaque(v, n):
    a = np.abs(n)
    haut = a[:, 1] >= .8
    cote = ~haut & (a[:, 0] > a[:, 2])
    uv = np.stack([v[:, 0], v[:, 2]], 1)
    uv[~haut] = np.stack([v[:, 0], -v[:, 1]], 1)[~haut]
    uv[cote] = np.stack([v[:, 2], -v[:, 1]], 1)[cote]
    return uv
