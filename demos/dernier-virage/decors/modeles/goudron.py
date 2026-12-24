"""Marques du goudron : fissures, reprises, bitume, huile, gomme, flaques, fonte et peintures.

Un seul modèle, une seule matière (`marques`, voir `outils/matieres_goudron.py`) pour le parking et
toute la route : un appel de dessin. Rien n'a de collision. Chaque marque épouse la surface qu'elle
couvre (la dalle est plane, la route est relue rang par rang) et flotte de 4 à 9 mm au-dessus ;
l'ordre des couches évite que deux marques se disputent la même profondeur.
"""
from commun import *
from matieres_goudron import BANDES, CASES, COTE, METRES

REPRISE, FENTE, FONTE, SABLE, PEINT, GOMME, HUILE, EAU = (0.004 + 0.0007 * k for k in range(8))
BLANC, JAUNE = (0.86, 0.84, 0.78), (0.92, 0.56, 0.09)
PX = COTE / METRES          # pixels par mètre à l'échelle 1


class Marques:
    """Accumule des morceaux de la planche, posés sur la dalle (x, z) ou sur la route (s, e)."""

    def __init__(self, route):
        self.R, self.v = route, route.voie()
        self.som, self.uv, self.teintes, self.faces = [], [], [], []
        s = sorted({round(q[0], 4) for n in range(route.TRONCONS) for q in route.rangs_troncon(n)[0] if not q[3]})
        self.rangs = np.array(s)
        self.g = random.Random(77)

    # --- Surfaces : tableau de points (a, b) vers le repère du moteur ---
    def dalle(self, q, haut):
        return np.c_[q[:, 0], np.full(len(q), self.R.HAUT_PARKING + haut), q[:, 1]]

    def route(self, q, haut):
        """Hauteur de la chaussée AFFICHÉE : droite entre deux rangs du maillage."""
        s, e, long = q[:, 0], q[:, 1], self.v.long
        t = s % long
        k = np.clip(np.searchsorted(self.rangs, t, side="right") - 1, 0, len(self.rangs) - 2)
        a, b = self.rangs[k], self.rangs[k + 1]
        w = (t - a) / (b - a)
        y = self.v.haut(a, e) * (1 - w) + self.v.haut(b, e) * w
        p = self.v.xz(t, e)
        return np.c_[p[:, 0], y + haut, p[:, 1]]

    # --- Morceaux ---
    def _ajoute(self, pts, uvs, teintes, faces):
        n = len(self.som)
        self.som += [(p[0], -p[2], p[1]) for p in pts]
        self.uv += [(u / PX, (COTE - v) / PX) for u, v in uvs]
        self.teintes += teintes
        for f in faces:     # vues de dessus
            a, b, c = (np.array(self.som[n + i][:2]) for i in f[:3])
            d = (b - a)[0] * (c - a)[1] - (b - a)[1] * (c - a)[0]
            self.faces.append(tuple(n + i for i in (f if d > 0 else f[::-1])))

    def case(self, nom, a, b, larg, long, angle, couche, surface=None, teinte=(1, 1, 1), force=1.0, coupe=0):
        """Une case centrée en (a, b), tournée de `angle` degrés. À 0, le haut de l'image regarde
        −b : le nord sur la dalle, la gauche sur la route. `coupe` : morceaux de 1,5 m au plus."""
        x, y, l, h = CASES[nom]
        x, y, l, h = x + 1.5, y + 1.5, l - 3, h - 3
        surface = surface or self.dalle
        n, k = (max(1, math.ceil(larg / 1.5)), max(1, math.ceil(long / 1.5))) if surface == self.route or coupe else (1, 1)
        c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
        q, uvs = [], []
        for j in range(k + 1):
            for i in range(n + 1):
                u, v = i / n, j / k
                dx, dy = (u - 0.5) * larg, (v - 0.5) * long
                q.append((a + dx * c - dy * s, b + dx * s + dy * c))
                uvs.append((x + u * l, y + v * h))
        f = [(j * (n + 1) + i, j * (n + 1) + i + 1, (j + 1) * (n + 1) + i + 1, (j + 1) * (n + 1) + i) for j in range(k) for i in range(n)]
        self._ajoute(surface(np.array(q), couche), uvs, [(*teinte, force)] * len(q), f)

    def bande(self, nom, chemin, larg, couche, surface=None, teinte=(1, 1, 1), force=1.0, debut=0.0, fin=0.0, dep=None, etire=1.0):
        """Bande répétée le long de points (a, b). `larg` : largeur du motif entier, marge comprise.
        `debut`, `fin` : longueurs d'apparition et de disparition, en mètres. `force` : nombre ou
        fonction de la distance."""
        y, h = BANDES[nom]
        y, h = y + 1, h - 2
        surface = surface or self.dalle
        p = np.array(chemin, float)
        # Des points aux bouts des fondus, sinon ils s'étaleraient sur toute la bande.
        d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
        L = d[-1]
        voulu = np.unique(np.round(np.r_[d, [q for q in (debut, L - fin) if 0 < q < L]], 4))
        p = np.stack([np.interp(voulu, d, p[:, i]) for i in (0, 1)], 1)
        t = np.gradient(p, axis=0)
        t /= np.linalg.norm(t, axis=1, keepdims=True) + 1e-9
        nor = np.stack([-t[:, 1], t[:, 0]], 1)
        dep = self.g.uniform(0, COTE) if dep is None else dep
        q = np.concatenate([p - nor * larg / 2, p + nor * larg / 2])
        n = len(p)
        u = dep + voulu * PX / etire
        uvs = [(a, y) for a in u] + [(a, y + h) for a in u]
        f = [min(1, w / debut if debut else 1, (L - w) / fin if fin else 1) * (force(w) if callable(force) else force) for w in voulu]
        self._ajoute(surface(q, couche), uvs, [(*teinte, max(k, 0.0)) for k in f + f], [(i, i + 1, n + i + 1, n + i) for i in range(n - 1)])

    def ligne(self, a, b, surface=None, larg=0.12, force=0.9, teinte=BLANC):
        """Trait de peinture ; 12 cm dans une bande de 18,8 cm avec ses marges."""
        n = max(2, math.ceil(math.dist(a, b) / 1.5) + 1) if surface else 2
        self.bande("ligne", np.linspace(a, b, n), larg * 48 / 31, PEINT, surface, teinte, force)

    def nombre(self, k, a, b, angle, haut=0.9, force=0.85, teinte=BLANC):
        t, c, s = str(k), math.cos(math.radians(angle)), math.sin(math.radians(angle))
        for i, z in enumerate(t):
            d = (i - (len(t) - 1) / 2) * haut * 0.40
            self.case(f"c{z}", a + d * c, b + d * s, haut * 0.5, haut * 1.75, angle, PEINT, teinte=teinte, force=force)

    def arc(self, x, z, r, a0, a1, pas=0.6):
        n = max(3, math.ceil(abs(math.radians(a1 - a0)) * r / pas))
        return [(x + r * math.cos(math.radians(t)), z + r * math.sin(math.radians(t))) for t in np.linspace(a0, a1, n + 1)]

    def essieu(self, chemin, voie=1.5, **o):
        """Deux traces parallèles : les roues gauche et droite d'une voiture."""
        p = np.array(chemin, float)
        t = np.gradient(p, axis=0)
        t /= np.linalg.norm(t, axis=1, keepdims=True)
        for c in (-voie / 2, voie / 2):
            self.bande(chemin=p + np.stack([-t[:, 1], t[:, 0]], 1) * c, **o)

    def rend(self, m):
        mat = m.matiere("marques", traversable=True)
        o = m.maille(self.som, self.faces, mat, uvs=self.uv)
        c = o.data.color_attributes.new("Couleur", "FLOAT_COLOR", "POINT")
        c.data.foreach_set("color", np.array(self.teintes, np.float32).ravel())
        o.data.color_attributes.active_color = c
        return o


def courbe(points, pas=0.7):
    """Ligne douce (Catmull-Rom) par quelques points."""
    p = [np.array(q, float) for q in (points[0], *points, points[-1])]
    r = []
    for a, b, c, d in zip(p, p[1:], p[2:], p[3:]):
        n = max(2, math.ceil(np.linalg.norm(c - b) / pas))
        for t in np.arange(n) / n:
            r.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t**2 + (3 * b - a - 3 * c + d) * t**3))
    return np.array(r + [p[-1]])


@modele("goudron_marques", "Usure et peintures du parking, du parvis et de la route : une seule matière à transparence", lisser=180)
def goudron_marques(m):
    import route
    k = Marques(route)
    parking(k)
    station(k)
    col_(k)
    k.rend(m)


def parking(k):
    g = k.g
    # Rang nord : 21 places de 3 m, numéros côté allée, à lire en venant du sud.
    for i in range(22):
        x = -31.5 + 3 * i
        k.ligne((x, -17.7), (x, -12.2), force=g.uniform(0.62, 0.95))
        if i < 21:
            k.nombre(i + 1, x + 1.5, -11.45, 0, 0.75, g.uniform(0.55, 0.9))
    # Rang sud : on y entre par le nord.
    n = 21
    for i in range(25):
        x = -36 + 3 * i
        if abs(x) > 14:
            k.ligne((x, 22.3), (x, 27.5), force=g.uniform(0.55, 0.95))
            if x < -15 or 14 < x < 36:
                n += 1
                k.nombre(n, x + 1.5, 21.55, 180, 0.75, g.uniform(0.45, 0.85))
    # Sens de circulation : est dans l'allée nord, ouest dans l'allée sud ; axe interrompu.
    for x in (-24, -2, 22):
        k.case("fleche", x, -6.0, 1.15, 2.9, 90, PEINT, teinte=BLANC, force=0.85)
    for x in (18, -6, -29):
        k.case("fleche", x, 4.6, 1.15, 2.9, 270, PEINT, teinte=BLANC, force=0.8)
    for i in range(14):
        x = -40 + 6 * i
        if min(abs(x + 1.5 - c) for c in (-33, -11, 11, 33)) > 2.6:
            k.ligne((x, -1.5), (x + 3, -1.5), force=g.uniform(0.6, 0.9))
    # Sortie : ligne d'arrêt et STOP, à droite de celui qui part vers la route.
    k.bande("bande", [(5.2, -18.9), (8.4, -18.9)], 0.5 * 144 / 128, PEINT, teinte=BLANC, force=0.85)
    k.case("stop", 6.8, -20.6, 2.3, 2.2, 0, PEINT, teinte=BLANC, force=0.85)

    # Reprises : de grands rectangles découpés, alignés sur la dalle.
    for x, z, l, h, f in ((-19, -7, 7.5, 3.0, .95), (-36, 8, 3.2, 6.5, .8), (7.5, 1.5, 5.5, 2.4, 1), (23.5, -5.5, 3.0, 4.2, .85),
                          (-6, 14.5, 9.0, 2.6, .8), (18, 24.5, 2.6, 4.0, .7), (37.5, -20, 6.0, 2.8, .9), (-28, -23.5, 5.0, 2.2, .85),
                          (42.0, 1.8, 2.4, 7.5, .9), (-2.5, -1.2, 2.6, 3.4, .9), (-14.5, 9.5, 3.2, 2.0, .9), (5.5, -9.8, 3.4, 1.8, 1), (13, -23, 2.0, 2.0, 1), (-41, -14, 2.8, 2.8, .9), (-48.6, -4.5, 3.6, 4.6, .8)):
        k.case("reprise", x, z, l, h, g.choice((0, 180)), REPRISE, force=f)
    k.bande("joint", [(-45, 1.0), (-30, 1.15), (-12, 0.9), (4, 1.05)], 0.25, FENTE, force=0.95)     # tranchée rebouchée
    k.bande("joint", [(33.0, -30), (33.1, -14), (32.9, 2), (33.0, 30)], 0.25, FENTE, force=0.9)      # joint de coulage
    k.bande("joint", [(-23.0, 30), (-22.9, 12), (-23.1, -2)], 0.25, FENTE, force=0.9)

    # Fissures : longues lignes sinueuses, étoiles et faïençage là où les roues appuient.
    for pts in ([(-45, -9.5), (-38, -8.6), (-31, -10.2), (-22, -9.4), (-14, -10.4)], [(-10, 30), (-9, 23), (-10.4, 15), (-8.6, 8), (-10, 2)],
                [(45, 15.4), (38, 14.6), (30, 15.8), (21, 14.9), (13, 16)], [(20, -30), (20.9, -24), (19.4, -18), (20.6, -10), (19.8, -3)],
                [(-45, 19.6), (-39, 18.4), (-31, 17.2), (-22, 16.6)], [(45, -8.2), (39, -7.4), (31, -9.0), (25, -8.4)],
                [(-3, -11), (-1.6, -4), (-3.2, 3), (-2, 9)]):
        k.bande("fissure", courbe(pts, 1.2), 0.375, FENTE, debut=1.5, fin=2.5, force=0.95)
    # Reflet de tranchée : fissures en travers, à peu près tous les 11 m.
    for x in (-34, -13.6, 9, 27.3, 41):
        z0 = g.uniform(-14, 0)
        k.bande("fissure", courbe([(x, z0), (x + g.uniform(-.8, .8), z0 + 5), (x + g.uniform(-.6, .6), z0 + g.uniform(9, 14))], 1.2), 0.375, FENTE, debut=1, fin=2)
    for i in range(30):
        c = g.uniform(1.6, 3.6)
        k.case(g.choice(("ramifiee_1", "ramifiee_2")), g.uniform(-43, 43), g.uniform(-28, 28), c, c, g.uniform(0, 360), FENTE, force=g.uniform(0.7, 1))
    for x, z, c in ((-6.5, -7.6, 2.6), (3.6, -13.6, 2.2), (28, -7.4, 2.8), (-17.5, 6.6, 2.4), (15.5, 7, 2.2), (39.2, 9.8, 2.8), (43.4, -11, 2.4), (-42.6, 3, 2.6), (22, 27.5, 2.6), (33.5, 4.4, 2.0),
                    (-7.2, 1.2, 2.4), (-4.4, -9.4, 2.2), (9.5, -5.0, 2.4)):
        k.case("faience", x, z, c, c * g.uniform(0.8, 1.2), g.uniform(0, 360), FENTE, force=0.95)

    # Fonte.
    for x, z, a in ((-20.5, 1.6, 20), (14.2, -8.2, 70), (39.5, 4.3, 0)):
        k.case("plaque", x, z, 0.80, 0.80, a, FONTE)
    for x, z in ((-8.5, -5.2), (26.5, 2.4), (43.6, 11.5), (-30.8, 13.0)):
        k.case("grille", x, z, 0.75, 0.75, 0, FONTE)

    # Bords : sable et gravillons poussés par le vent et les roues, plus épais dans les coins.
    def bord(a, b, dehors, larg):
        """`dehors` : côté du bord, vecteur ; la bande est serrée contre lui."""
        a, b, o = (np.array(q, float) for q in (a, b, dehors))
        t = b - a
        if t[0] * o[1] - t[1] * o[0] > 0:
            a, b = b, a
        n = max(2, round(math.dist(a, b) / 3))
        f = [g.uniform(0.35, 1.0) for _ in range(n + 1)]
        p = np.linspace(a, b, n + 1) - o * larg / 2
        k.bande("bord", p, larg, SABLE, force=lambda w: float(np.interp(w, np.linspace(0, math.dist(a, b), n + 1), f)))
    for a, b, o, l in (((-45, -30), (45, -30), (0, -1), 1.5), ((-45, 30), (45, 30), (0, 1), 1.4), ((-45, -30), (-45, -11), (-1, 0), 1.3), ((-45, 1), (-45, 30), (-1, 0), 1.3),
                       ((45, -30), (45, -14), (1, 0), 1.4), ((45, 14), (45, 30), (1, 0), 1.6), ((45, -14), (57, -14), (0, -1), 1.2), ((45, 14), (57, 14), (0, 1), 1.3),
                       ((57, 6.8), (57, 14), (1, 0), 0.9), ((57, -14), (57, -5), (1, 0), 0.9)):
        bord(a, b, o, l)
    for x, z in ((-44.2, -29.2), (44.2, -29.2), (-44.2, 29.2), (44.2, 29.2), (56.3, 13.3), (56.3, -13.3), (45.6, 13.4)):
        ox, oz = np.sign(x) if abs(x) != 45.6 else 1, np.sign(z)
        for r in (0.8, 1.5):     # deux passes en biais remplissent le coin
            d = np.array([ox, oz]) / math.sqrt(2)
            c, n = np.array([x, z]) + d * (0.9 - r), np.array([-d[1], d[0]])
            bord(c - n * r, c + n * r, d, 1.2)
    for x in (-33, -11, 11, 33):        # au pied des lampadaires et des bornes
        k.bande("bord", [(x + 1.7, -1.9), (x - 1.7, -1.9)], 0.9, SABLE, debut=0.6, fin=0.6, force=0.8)

    # Huile : une tache sous chaque moteur, des gouttes ailleurs.
    for i in range(21):
        x = -30 + 3 * i
        f = 1.0 if i % 2 == 0 else 0.6
        c = g.uniform(1.5, 2.5) * (1 if f == 1 else 0.7)
        k.case(g.choice(("huile_1", "huile_2")), x + g.uniform(-.3, .3), -13.9 + g.uniform(-.5, .4), c, c * g.uniform(0.9, 1.3), g.uniform(0, 360), HUILE, force=f * g.uniform(0.75, 1))
        if g.random() < 0.6:
            k.case("huile_3", x + g.uniform(-.5, .5), -10.3 + g.uniform(-.6, 1.4), 1.0, 1.0, g.uniform(0, 360), HUILE, force=0.85)
    for x in (16.5, 19.5, 25.5, 28.5, 34.5, -16.5):
        c = g.uniform(1.3, 2.2)
        k.case("huile_1", x, 24.6 + g.uniform(-.8, .8), c, c, g.uniform(0, 360), HUILE, force=g.uniform(0.6, 0.95))
    for _ in range(18):
        k.case("huile_3", g.uniform(-40, 42), g.uniform(-9, 18), 1.1, 1.1, g.uniform(0, 360), HUILE, force=g.uniform(0.5, 0.9))

    # Passages répétés dans les allées, puis manœuvres de sortie des places.
    use = dict(nom="trace", larg=0.42, couche=GOMME)
    for pts, f in (([(-43, -7.2), (-20, -6.8), (5, -7.3), (30, -6.7), (47, -4.8)], .62), ([(-42, -5.9), (-10, -6.2), (24, -5.8), (44, -6.6)], .45),
                   ([(43, 5.2), (20, 5.6), (-8, 5.0), (-34, 5.7), (-43, 3)], .6), ([(42, 6.5), (12, 6.3), (-20, 6.7), (-40, 6.0)], .42),
                   ([(8.4, -18), (7.9, -12), (10.5, -7.6), (17, -6.2)], .55), ([(-43, -4.5), (-50, -4.8)], .7)):
        k.essieu(courbe(pts, 1.5), force=f, debut=3, fin=3, **use)
    for i in range(11):
        x, c = -30 + 6 * i, g.choice((-1, 1))
        k.essieu(courbe([(x, -12.6), (x + .1 * c, -10.2), (x + 1.7 * c, -7.6), (x + 5.2 * c, -6.4)], 0.8), force=g.uniform(0.4, 0.75), debut=0.5, fin=2.5, **use)
    # Dérapages : le terrain de jeu des cônes, un départ brûlé, un freinage.
    noir = dict(nom="derapage", couche=GOMME)
    for r, a0, a1, f in ((4.1, 20, 330, .85), (4.6, 150, 405, .7), (3.3, -60, 190, .6)):
        k.essieu(k.arc(31, 13, r, a0, a1), larg=0.30, force=f, debut=2.5, fin=3.5, **noir)
    k.essieu(courbe([(33.6, 9.6), (28, 5.2), (20, 2.6), (12, 3.4)], 0.8), larg=0.29, force=0.7, debut=1, fin=6, **noir)
    k.essieu(courbe([(-38, 5.4), (-31, 5.0), (-25, 5.9), (-20.5, 5.2)], 0.8), larg=0.30, force=0.95, debut=0.4, fin=5, **noir)
    k.essieu(courbe([(36, -23.5), (30.5, -23.2), (26, -24.4)], 0.8), larg=0.28, force=0.75, debut=3, fin=0.3, **noir)

    # Flaques peu profondes, dans les creux : trois d'entre elles sont dans la vue de la station.
    for nom, x, z, l, h, a in (("flaque_1", 41.4, 10.3, 5.4, 2.9, 24), ("flaque_2", 38.6, 4.6, 3.4, 1.9, 65), ("flaque_1", 54.9, 11.6, 3.2, 1.9, 160),
                               ("flaque_2", -8.2, -4.7, 4.6, 2.6, 8), ("flaque_1", 26.8, 2.0, 3.0, 1.8, 100), ("flaque_2", -30.4, 12.2, 4.2, 2.8, 210),
                               ("flaque_1", 1.6, -9.6, 2.6, 1.6, 40), ("flaque_2", -47.6, -8.0, 2.4, 1.6, 0), ("flaque_1", 24.5, -20.0, 3.8, 2.2, 190)):
        k.case(nom, x, z, l, h, a, EAU)


def station(k):
    g = k.g
    # Une zone jaune de chaque côté de l'îlot, hachurée au bord, et le numéro de la piste.
    for cote, piste in ((-1, 1), (1, 2)):
        xa, xb = 50.5 + cote * 0.95, 50.5 + cote * 3.75
        for a, b in (((xa, -3.6), (xb, -3.6)), ((xa, 3.6), (xb, 3.6)), ((xb, -3.6), (xb, 3.6)), ((xa, -3.6), (xa, 3.6))):
            k.ligne(a, b, teinte=JAUNE, force=0.9)
        for z in np.arange(-3.6, 3.0, 0.8):
            k.ligne((xa, z), (xa + cote * 0.55, z + 0.6), teinte=JAUNE, force=0.8, larg=0.10)
        k.nombre(piste, 50.5 + cote * 2.5, 5.1, 0, 1.2, 0.85)
        k.case("fleche", 50.5 + cote * 2.5, 11.8 if cote < 0 else -8.2, 1.0, 2.5, 0 if cote < 0 else 180, PEINT, teinte=BLANC, force=0.8)
        # Gazole et huile sous les pistolets, passages de roues.
        for z in (-1.3, 1.2):
            c = g.uniform(1.7, 2.5)
            k.case("huile_1", 50.5 + cote * 1.75, z + g.uniform(-.3, .3), c, c * 1.2, g.uniform(0, 360), HUILE, force=0.9)
            k.case("huile_3", 50.5 + cote * 2.7, z * 1.9, 1.3, 1.3, g.uniform(0, 360), HUILE)
        k.essieu(courbe([(50.5 + cote * 2.6, 12.5), (50.5 + cote * 2.4, 4), (50.5 + cote * 2.4, -4), (50.5 + cote * 2.7, -12)], 1.5),
                 nom="trace", larg=0.42, couche=GOMME, force=0.75, debut=2.5, fin=2.5)
    # Passage piéton du parking vers la porte de la boutique, par le sud de l'îlot.
    for i in range(12):
        x = 44.6 + i * 1.0
        k.bande("bande", [(x, 6.3), (x, 8.7)], 0.5 * 144 / 128, PEINT, teinte=BLANC, force=g.uniform(0.72, 1))
    k.bande("joint", [(45, -14), (45.05, -4), (44.95, 5), (45, 14)], 0.25, FENTE)      # raccord du parvis
    k.bande("fissure", courbe([(45.5, -9), (49, -8.2), (53, -9.4), (57, -8.6)], 1.2), 0.375, FENTE, debut=1, fin=1)
    k.bande("fissure", courbe([(56.2, -2), (55.3, 3), (56.0, 9), (54.9, 13.6)], 1.2), 0.375, FENTE, debut=1, fin=1)
    k.case("reprise", 54.6, -10.6, 3.2, 2.2, 0, REPRISE)
    k.case("plaque", 47.0, -6.4, 0.80, 0.80, 45, FONTE)
    for z in (-6.3, 11.8):
        k.case("grille", 55.6, z, 0.75, 0.75, 90, FONTE)
    k.case("faience", 48.4, 12.0, 2.2, 1.8, 30, FENTE)
    k.case("huile_2", 56.4, 10.2, 0.9, 0.9, 40, HUILE)


def col_(k):
    """La route du col : (s, e), s dans le sens de la course, e vers la droite."""
    g, v, R = k.g, k.v, k.R
    rue = k.route
    # Damier du départ : quatre rangs de 50 cm sur toute la chaussée, mangé par les roues.
    S = R.DEPART
    for i in range(4):
        for j in range(14):
            e = -3.5 + 0.5 * j + 0.25
            clair = (i + j) % 2
            use = 1 - 0.55 * max(R.bosse(abs(e), 1.16, 0.35), R.bosse(abs(e), 2.64, 0.35))
            s = S - 1.0 + 0.5 * i
            y0 = BANDES["bande"][0] + 10
            u = g.uniform(0, COTE)
            q = np.array([(s, e - .25), (s + .5, e - .25), (s + .5, e + .25), (s, e + .25)])
            t = (0.95, 0.93, 0.88) if clair else (0.055, 0.055, 0.06)
            k._ajoute(rue(q, PEINT), [(u, y0), (u + 124, y0), (u + 124, y0 + 124), (u, y0 + 124)], [(*t, use * g.uniform(0.82, 1))] * 4, [(0, 1, 2, 3)])
    for d in (-1.35, 1.35):
        k.bande("ligne", [(S + d, e) for e in np.linspace(-3.45, 3.45, 5)], 0.18, PEINT, rue, BLANC, 0.85)
    # Cases de grille derrière la ligne, et départs brûlés.
    for i in range(4):
        for e in (-1.9, 1.9):
            s = S - 5.5 - 8 * i - (4 if e > 0 else 0)
            k.ligne((s, e - 1.0), (s, e + 1.0), rue, force=0.8)
            for c in (-1.0, 1.0):
                k.ligne((s, e + c), (s - 0.9, e + c), rue, force=0.8)
            if i < 3:
                L = g.uniform(9, 17)
                c = g.uniform(-0.45, 0.45)
                pts = [(s - 3.2 + L * t, e + c * math.sin(4.5 * t)) for t in np.linspace(0, 1, 11)]
                k.essieu(pts, nom="derapage", larg=0.30, couche=GOMME, surface=rue, force=g.uniform(0.65, 0.95), debut=0.3, fin=L * 0.7)

    # Virages serrés : l'arrière glisse vers l'extérieur ; freinages avant l'entrée.
    long, s = v.long, 0.0
    while s < long:
        r = float(v.rayon(s))
        if r > 78 or 450 < s < 505 or abs(s - S) < 30 or s < 8:
            s += 4
            continue
        dehors = -float(np.sign(v._i(v.courb, s)))
        if r < 60 or g.random() < 0.5:
            L = g.uniform(14, 30)
            e0, e1 = g.uniform(-1.4, 0.6) * dehors, g.uniform(1.0, 2.35) * dehors
            for d, f in ((0, 0.9), (g.uniform(0.18, 0.4), 0.6)):
                pts = [(s + L * t, float(np.clip(e0 + (e1 - e0) * math.sin(t * 2.0) + d * dehors, -2.6, 2.6))) for t in np.linspace(0, 1, math.ceil(L / 1.3))]
                k.essieu(pts, nom="derapage", larg=0.30, couche=GOMME, surface=rue, force=f * g.uniform(0.7, 1), debut=3, fin=7)
        if g.random() < 0.4:
            L, e = g.uniform(8, 16), g.choice((-1.9, 1.9)) + g.uniform(-.3, .3)
            pts = [(s - 6 - L * (1 - t), e + 0.25 * t) for t in np.linspace(0, 1, math.ceil(L / 1.3))]
            k.essieu(pts, nom="derapage", larg=0.28, couche=GOMME, surface=rue, force=0.8, debut=4, fin=0.4)
        s += g.uniform(16, 30)

    def libre(s):
        return not (452 < s < 503 or abs(s - S) < 4)

    # Vieillissement régulier : une chose tous les quelques mètres, jamais la même.
    s = 5.0
    while s < long - 12:
        s += g.uniform(3.5, 9)
        if not libre(s):
            continue
        c, e = g.random(), g.choice((-1, 1)) * g.choice((1.15, 1.9, 2.6))
        if c < 0.24:
            t = g.uniform(1.4, 2.9)
            k.case(g.choice(("ramifiee_1", "ramifiee_2")), s, e * 0.7, t, t, g.uniform(0, 360), FENTE, rue, force=g.uniform(0.75, 1))
        elif c < 0.40:
            t = g.uniform(1.5, 2.6)
            k.case("faience", s, math.copysign(2.35, e), t * 1.3, t * 0.85, g.choice((0, 180)), FENTE, rue, force=0.95)
        elif c < 0.56:
            k.case("reprise", s, e, g.uniform(1.0, 4.5), g.uniform(0.8, 1.7), 0, REPRISE, rue, force=g.uniform(0.7, 1))
        elif c < 0.72:      # fissure en travers, parfois refermée au bitume
            q = courbe([(s, -3.6), (s + g.uniform(-.4, .4), -1.2), (s + g.uniform(-.4, .4), 1.2), (s + g.uniform(-.3, .3), 3.6)], 0.9)
            nom, l = g.choice((("fissure", .375), ("joint", .25)))
            k.bande(nom, q, l, FENTE, rue, debut=0.4, fin=0.4 if g.random() < .6 else 3)
        elif c < 0.90:
            L = min(g.uniform(9, 26), long - 4 - s)
            e0 = g.choice((-3.0, -1.9, -0.35, 0.35, 1.9, 3.0))
            if libre(s + L) and libre(s + L / 2):
                pts = [(s + L * t, e0 + 0.16 * math.sin(5 * t + e0) + g.uniform(-.05, .05)) for t in np.linspace(0, 1, math.ceil(L / 1.5))]
                nom, l = g.choice((("fissure", .375), ("fissure", .375), ("joint", .25)))
                k.bande(nom, pts, l, FENTE, rue, debut=1.5, fin=2)
        elif c < 0.97:
            t = g.uniform(0.7, 1.3)
            k.case(g.choice(("huile_2", "huile_3", "huile_1")), s, math.copysign(1.9, e), t, t, g.uniform(0, 360), HUILE, rue, force=0.9)
        else:
            k.case("plaque", s, math.copysign(1.9, e), 0.8, 0.8, g.uniform(0, 90), FONTE, rue)
    # Rives : terre et gravillons qui mordent sur l'enrobé, par plaques ; devant les accès aussi.
    for cote in (-1, 1):
        s = 1.0
        while s < long - 8:
            L = min(g.uniform(6, 24), long - 1 - s)
            if libre(s) and libre(s + L):
                n = math.ceil(L / 1.6)
                larg = g.uniform(0.55, 1.1)
                # Bord serré vers l'extérieur : la bande est lue dans l'autre sens d'un côté.
                pts = [(s + L * t, cote * (3.78 - larg / 2)) for t in np.linspace(0, 1, n + 1)]
                k.bande("bord", pts[::-1] if cote > 0 else pts, larg, SABLE, rue, debut=2.5, fin=2.5, force=g.uniform(0.55, 1))
            s += L + g.uniform(0, 14)
