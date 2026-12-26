"""Forme du break Cévenne : lignes de caisse, arêtes, portières et hayon. Calculs purs, sans Blender.

Même repère et même surface W(u, t) que l'atelier de Dernier Virage (`forme.py`), qui fait le reste.
Le flanc se dessine comme sur une vraie tôle : des lignes de caractère (`LIGNES`) courent d'un bout à
l'autre de la voiture, des panneaux tendus les relient, et chaque arête a son rayon.
"""

import math
from bisect import bisect_right
from functools import lru_cache

import numpy as np
from forme import SPECS, T_GLASS, T_HOOD, T_SILL, Car, curve, spline

NOM = "cevenne"
SPEC = {
    "length": 4.31, "recul": -.125, "width": 1.84, "height": 1.465, "wheelbase": 2.70, "track": 1.575,
    "wheel": .328, "tyre": .235, "ride": .50, "paint": (.43, .105, .022), "doors": 2,
    "half": [(0, .900), (.06, .945), (.158, .982), (.26, .984), (.42, .982), (.6, .985), (.70, .992), (.784, .998), (.90, .985), (1, .925)],
    "bottom": [(0, .19), (.06, .165), (.3, .150), (.7, .155), (.90, .20), (1, .30)],
    "belt": [(0, .748), (.05, .805), (.13, .868), (.2575, .925), (.42, .950), (.65, .975), (.85, .998), (.95, 1.0), (1, .985)],
    "deck": [(0, .786), (.014, .823), (.04, .866), (.09, .913), (.16, .957), (.2575, .996), (.35, 1.005), (.65, 1.03), (.95, 1.055), (1, 1.045)],
    "cabin": (.262, .435, .935, .9985), "bulge": (.215, .175), "spoiler": False, "spokes": 5,
    "flank": [], "deck_lines": [],
}
SPECS[NOM] = SPEC

# Lignes de caractère, de l'avant à l'arrière : place y le long de la voiture, puis valeur, en mètres.
# `pli` est l'arête d'épaule, du phare au feu ; `bas` l'arête qui remonte au bas des portières.
Y_LIGNES = (2.03, 1.75, 1.35, .90, .40, -.15, -.70, -1.10, -1.35, -1.80, -2.28)
LIGNES = {
    "pli_x": (.826, .872, .905, .905, .902, .904, .909, .915, .918, .908, .852),
    "pli_z": (.668, .728, .780, .806, .818, .830, .844, .855, .862, .872, .876),
    "epaule": (.038, .042, .042, .042, .043, .046, .052, .060, .064, .062, .050),  # retrait de la ceinture sur le pli
    "creux": (.004, .010, .026, .054, .062, .063, .057, .044, .030, .015, .008),  # creux de la portière sous le pli
    "bas_x": (.000, .003, .008, .010, .009, .008, .007, .006, .006, .005, .004),  # retrait de l'arête basse
    "bas_z": (.425, .410, .385, .352, .372, .400, .436, .470, .492, .530, .560),
    "seuil": (.012, .016, .024, .032, .035, .035, .034, .031, .026, .020, .014),
}
PLI, PLI_BAS, PLI_CAPOT, GOUTTE = 4.42, 2.90, 6.35, 5.92  # places des arêtes, en t
Y_PORTES = (.862, -.150, -1.105)  # charnière avant, montant central, fin de la portière arrière (m)
U_HAYON = 2.235  # bord du hayon sur la face arrière
T_HAYON = 3.62  # bas du hayon, et haut du bouclier arrière jusqu'à la roue
T_BOUCLIER = 3.85  # haut du bouclier avant, du phare à la roue
Y_TOIT = -1.985  # coupe entre le toit et le hayon
PLI_JOUE = .080  # largeur du pli du bouclier avant, en u
LEVRE = .024  # largeur du rebord plat des passages de roue


class Courbe:
    """Spline cubique naturelle : la courbure est continue, donc les reflets filent sans cassure."""

    def __init__(self, xs, ys):
        order = np.argsort(xs)
        x, y = np.array(xs, float)[order], np.array(ys, float)[order]
        n, h = len(x), np.diff(x)
        m = np.eye(n)
        r = np.zeros(n)
        for i in range(1, n - 1):
            m[i, i - 1:i + 2] = h[i - 1], 2 * (h[i - 1] + h[i]), h[i]
            r[i] = 6 * ((y[i + 1] - y[i]) / h[i] - (y[i] - y[i - 1]) / h[i - 1])
        self.x, self.y, self.k = x.tolist(), y.tolist(), np.linalg.solve(m, r).tolist()

    def __call__(self, v):
        x, y, k = self.x, self.y, self.k
        v = min(max(v, x[0]), x[-1])
        i = min(max(bisect_right(x, v) - 1, 0), len(x) - 2)
        h = x[i + 1] - x[i]
        a, b = (x[i + 1] - v) / h, (v - x[i]) / h
        return a * y[i] + b * y[i + 1] + ((a**3 - a) * k[i] + (b**3 - b) * k[i + 1]) * h * h / 6


COURBES = {k: Courbe(Y_LIGNES, v) for k, v in LIGNES.items()}
COURBES.update({k: Courbe([p[0] for p in SPEC[k]], [p[1] for p in SPEC[k]]) for k in ("bottom", "belt", "deck", "half")})


def brisee(points, t):
    """Ligne brisée aux angles arrondis. Points : (t, x, z, rayon), le rayon compté en t.

    Un petit rayon fait une arête vive ; deux grands rayons voisins, un panneau bombé.
    """
    n = len(points)
    i = 0
    while i < n - 2 and t > points[i + 1][0]:
        i += 1

    def pente(j):
        p, q = points[j], points[j + 1]
        return (q[1] - p[1]) / (q[0] - p[0]), (q[2] - p[2]) / (q[0] - p[0])

    (t0, x0, z0, r0), (t1, x1, z1, r1) = points[i], points[i + 1]
    a = pente(i)
    x, z = x0 + a[0] * (t - t0), z0 + a[1] * (t - t0)
    for k, tk, r, side in ((i, t0, r0, 1), (i + 1, t1, r1, -1)):
        if 0 < k < n - 1 and abs(t - tk) < r:
            b = pente(k - 1 if side > 0 else k)
            w = (r - abs(t - tk)) ** 2 / (4 * r)
            x += (a[0] - b[0]) * w * side
            z += (a[1] - b[1]) * w * side
    return x, z


@lru_cache(maxsize=None)
def lignes(f):
    """Demi-largeur, bas, ceinture et capot à la part f : lus des milliers de fois."""
    return COURBES["half"](f) * SPEC["width"] / 2, *(COURBES[k](f) for k in ("bottom", "belt", "deck"))


@lru_cache(maxsize=None)
def section(f):
    """Demi-section de la caisse à la part f : du milieu du dessous (t = 0) au milieu du capot (t = 8)."""
    y = (.5 - f) * SPEC["length"] + SPEC["recul"]
    _, low, belt, deck = lignes(f)
    c = {k: COURBES[k](y) for k in LIGNES}
    x, z = c["pli_x"], c["pli_z"]
    bx, bz = x - c["bas_x"], c["bas_z"]
    sx, sz = bx - c["seuil"], low + (bz - low) * .46
    cx = x - c["epaule"]
    capot = _pas((y - .55) / .45)  # sous les vitres, la tôle finit au pied du pavillon
    up = deck - belt
    k5, k6 = .955 - .015 * capot, .905 - .050 * capot
    return ((0, 0, low, 0), (1, .89 * sx, low, .10), (1.42, sx - .004, low + .040, .16), (T_SILL, sx, sz, .55),
            (PLI_BAS, bx, bz, .16), (3.72, x - c["creux"], bz + (z - bz) * .60, .50), (PLI, x, z, .035),
            (5.0, cx, belt, .42), (T_HOOD, cx * k5, belt + up * .30, .16), (GOUTTE, cx * k6, belt + up * (.44 - .06 * capot), .18),
            (PLI_CAPOT, cx * .66, belt + up * .90, .07), (7.35, cx * .33, belt + up * 1.0, .60), (8, 0, deck, 0))


# Profil des deux faces, vu de côté : avancée à la hauteur t, en part du galbe, et rayon de l'angle.
NEZ = ((0, .70, 0), (1.0, .74, .2), (1.45, .93, .12), (2.6, .97, .5), (3.55, 1.0, .25), (4.10, .965, .12), (4.95, .845, .30), (5.35, .72, .22), (6.4, .50, .7), (8, .42, 0))
DOS = ((0, .60, 0), (1.0, .72, .2), (1.6, .93, .3), (2.72, 1.0, .10), (3.40, 1.0, .06), (3.60, .82, .08), (4.22, .745, .05), (4.33, .80, .05), (4.86, .73, .10), (5.5, .52, .3), (6.6, .37, .8), (8, .32, 0))


class Break(Car):
    def __init__(self):
        super().__init__(NOM)
        self.arch = self.s["wheel"] + .036
        a, b, c, d = self.s["cabin"]
        y0, y1, y2 = Y_PORTES
        self.doors = [(self.along(y0), self.along(y1)), (self.along(y1), self.along(y2))]
        self.hood = (1.010, 1 + a + .006)
        self.trunk = (1 + d - .0015, U_HAYON)
        self.deck_edge = 1 + d - .003
        base = self.s["wheelbase"] / 2
        self.bumpers = (self.along(base + .12), self.along(-base - .10))

    # --- Portière arrière : son bord suit le passage de roue ---
    def bord_porte(self, z):
        """Place y du bord arrière de la portière arrière à la hauteur z."""
        axle, r, dz = self.axles[1], self.arch + .048, z - self.s["wheel"]
        y = Y_PORTES[2]
        if abs(dz) < r:
            y = max(y, axle + math.sqrt(r * r - dz * dz))
        return max(y, axle + r) if dz < 0 else y

    def ligne_porte(self, n=36):
        return [(self.along(self.bord_porte(self.surface(self.along(Y_PORTES[2]), t)[2])), t)
                for t in (T_SILL + (T_GLASS - T_SILL) * k / n for k in range(n + 1))]

    def part_of(self, u, t):
        if t < 1:
            return "body"
        if u < self.hood[0] or (u < self.bumpers[0] and t < T_BOUCLIER):
            return "bumper_front"
        if u > U_HAYON and t > T_HAYON:
            return "trunk"
        if u > self.bumpers[1] and t < T_HAYON:
            return "bumper_rear"
        if t > T_HOOD and u < self.hood[1]:
            return "hood"
        if t > T_GLASS:
            return None
        y = self.y_de(u - 1)
        if u < self.doors[0][0] or u >= 2:
            return "fender_f*" if u < 2 else "fender_r*"
        if t < T_SILL:
            return "body" if u < self.bumpers[1] else "fender_r*"
        if y < self.bord_porte(self.surface(u, t)[2]):
            return "fender_r*"
        return "door_f*" if u < self.doors[0][1] else "door_r*"

    # --- Tôle ---
    def body(self, f, t):
        s = self.s
        x, z = brisee(section(f), t)
        y = self.y_de(f)
        # Ailes : un rebord plat autour de la roue, un angle net, puis la tôle rejoint le flanc.
        if 1.0 < t < 5.3:
            for axle in self.axles:
                r = math.hypot(y - axle, z - s["wheel"]) - self.arch
                if r < LEVRE + .16:
                    k = 1 if r < LEVRE else (1 - (r - LEVRE) / .16) ** 2.6
                    x += .017 * k * _pas((t - 1) / .7) * (1 - _pas((t - 4.55) / .7))
        return (min(max(x, 0.0), s["width"] / 2 + .006), y, z)

    def surface(self, u, t):
        front, rear = self.s["bulge"]
        if u < 1:
            x, y, z = self.body(0, t)
            # Joues : de part et d'autre de la calandre, la tôle avance d'un pli doux sous les phares.
            joue = .008 * _pas((u - pli_joue(t)) / PLI_JOUE) * _pas((1 - u) / .16) * _pas((4.16 - t) / .5) * _pas((t - 1.15) / .4)
            return (x * u, y + front * _rond(u, 2.5) * brisee1(NEZ, t) + joue, z)
        if u > 2:
            k = 3 - u
            x, y, z = self.body(1, t)
            return (x * k, y - rear * _rond(k, 3.0) * brisee1(DOS, t), z)
        return self.body(u - 1, t)

    # --- Pavillon ---
    def _roof(self):
        if not hasattr(self, "_roof_points"):
            s = self.s
            a, b, c, d = s["cabin"]
            low, back = curve(s["deck"], a) - .012, curve(s["deck"], d) - .012
            self._roof_points = [(a, low), (a + .5 * (b - a), low + (1.392 - low) * .54), (b, 1.392), (.50, 1.438), (.60, s["height"]), (.72, 1.460), (.84, 1.432), (c, 1.385),
                                 (c + .5 * (d - c), back + (1.385 - back) * .56), (d, back)]
        return self._roof_points

    @lru_cache(maxsize=None)  # noqa: B019
    def _dessus(self, f):
        return curve(self._roof(), f)

    def cabin(self, f, t):
        s = self.s
        a, b, c, d = s["cabin"]
        half, _, belt, _ = lignes(f)
        belt, top = belt - .02, self._dessus(f)
        rise = max(top - belt, .01) / (s["height"] - belt)
        foot, head = .905 * half, (.905 - .225 * min(rise, 1)) * half
        section = [(foot, belt), (foot + (head - foot) * .46 + .010, belt + (top - belt) * .46), (head, belt + (top - belt) * .87),
                   (.80 * head, belt + (top - belt) * .970), (.42 * head, belt + (top - belt) * .996), (0, top)]
        x, z = spline(section, t)
        x = max(x, 0.0)
        # Pare-brise et lunette galbés vus de dessus ; l'arrière se resserre au montant.
        q = 1 - min(x / max(foot, .01), 1) ** 2
        y = self.y_de(f) + .085 * q * (1 - _pas((f - a) / (b - a + .05))) - .075 * q * _pas((f - c + .06) / (d - c + .06))
        x *= 1 - .045 * _pas((f - c + .10) / (d - c + .10)) ** 2
        return (x, y, z)

    def pillars(self):
        return [self.f_de(Y_PORTES[1]), self.f_de(Y_PORTES[2] - .035)]


def pli_joue(t):
    """Place u du pli qui descend du phare vers le bas du bouclier."""
    return .715 - .085 * _pas((t - 1.6) / 2.4)


def brisee1(points, t):
    return brisee([(a, b, 0.0, r) for a, b, r in points], t)[0]


def _rond(k, power):
    """Face vue de dessus, du coin (1) au milieu (0) : tangente au flanc, donc sans arête."""
    return max(1 - max(k, 0.0) ** power, 0.0) ** .5


def _pas(x):
    x = min(max(x, 0.0), 1.0)
    return x * x * (3 - 2 * x)
