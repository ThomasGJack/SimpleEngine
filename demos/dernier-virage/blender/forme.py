"""Formes des voitures de Dernier Virage : calculs purs, sans Blender.

Repère Blender : +Y vers l'avant, Z en haut, X vers la droite ; sol à z = 0 pendant le calcul.
Une carrosserie est une surface W(u, t) :
  - t (0 à 8) fait le tour d'une demi-section, du dessous (0) au milieu du capot (8) ;
  - u (0 à 1) traverse la face avant, du milieu au coin ; au-delà, u - 1 avance le long de la
    voiture (0 = avant, 1 = arrière) ; de 2 à 3, la face arrière, du coin au milieu.
Phares, joints de portes et calandres sont des morceaux de cette même surface : ils épousent
la tôle.
"""

import math

SPECS = {
    "orvane": {
        "length": 4.4, "width": 1.88, "height": 1.25, "wheelbase": 2.5, "track": 1.6,
        "wheel": 0.34, "tyre": 0.27, "ride": 0.45, "paint": (0.42, 0.012, 0.016), "doors": 1,
        "half": [(0, .74), (.05, .86), (.16, .965), (.3, .96), (.5, .95), (.68, .985), (.8, 1), (.93, .93), (1, .82)],
        "bottom": [(0, .17), (.08, .13), (.5, .12), (.9, .16), (1, .27)],
        "belt": [(0, .55), (.06, .62), (.2, .735), (.36, .76), (.55, .79), (.76, .86), (.9, .86), (1, .82)],
        "deck": [(0, .60), (.06, .68), (.2, .76), (.33, .84), (.6, .88), (.82, .93), (.93, .925), (1, .885)],
        "cabin": (.29, .47, .60, .87), "bulge": (.30, .20), "spoiler": True, "spokes": 10,
        "flank": [(2.9, .6, -.016, .33, .70), (4.45, .28, .005, .10, .92)], "deck_lines": [(6.75, .38, .013, .02, .30)],
    },
    "molosse": {
        "length": 4.85, "width": 1.92, "height": 1.38, "wheelbase": 2.8, "track": 1.6,
        "wheel": 0.35, "tyre": 0.26, "ride": None, "paint": (0.015, 0.03, 0.075), "doors": 1,
        "half": [(0, .86), (.04, .93), (.15, .98), (.35, .955), (.55, .955), (.72, 1), (.85, .985), (.96, .93), (1, .87)],
        "bottom": [(0, .21), (.08, .17), (.5, .16), (.9, .2), (1, .3)],
        "belt": [(0, .76), (.05, .82), (.2, .87), (.4, .87), (.58, .885), (.72, .95), (.88, .94), (1, .89)],
        "deck": [(0, .82), (.05, .89), (.2, .945), (.36, .97), (.6, .97), (.84, 1.0), (.95, .99), (1, .95)],
        "cabin": (.37, .505, .66, .84), "bulge": (.17, .13), "spoiler": True, "spokes": 5,
        "flank": [(2.8, .55, -.014, .30, .72), (4.5, .25, .006, .05, .95)],
        "deck_lines": [(8.0, .75, .024, .07, .372), (6.0, .2, .006, .02, .372)],
    },
    "lisiere": {
        "length": None, "width": None, "height": None, "wheelbase": None, "track": None,
        "wheel": None, "tyre": 0.225, "ride": None, "paint": (0.30, 0.33, 0.35), "doors": 2,
        "half": [(0, .78), (.05, .89), (.16, .97), (.35, .985), (.6, .99), (.8, .985), (.94, .91), (1, .82)],
        "bottom": [(0, .2), (.08, .17), (.5, .16), (.9, .2), (1, .29)],
        "belt": [(0, .66), (.05, .73), (.2, .84), (.4, .885), (.6, .91), (.8, .95), (.93, .95), (1, .9)],
        "deck": [(0, .71), (.05, .79), (.2, .9), (.3, .965), (.6, .98), (.86, 1.03), (.95, 1.03), (1, .99)],
        "cabin": (.265, .42, .68, .885), "bulge": (.26, .19), "spoiler": False, "spokes": 7,
        "flank": [(2.6, .5, -.010, .30, .72), (4.15, .20, .007, .08, .95)], "deck_lines": [(6.5, .26, .009, .02, .27)],
    },
}
# Dimensions par défaut du moteur (RealCarParams), pour les cases à None.
T_SILL, T_BUMPER, T_BELT, T_HOOD = 2.2, 3.3, 5.0, 5.45  # découpes, en t
T_DOOR, T_GLASS = 5.22, 5.62  # haut de la tôle des portières, puis bord sous les vitres
ENGINE_DEFAULTS = {
    "length": 4.4, "width": 1.8, "height": 1.45, "wheelbase": 2.7, "track": 1.55, "wheel": 0.32, "ride": 0.5,
}


def spec(name):
    s = dict(SPECS[name])
    for key, value in s.items():
        if value is None:
            s[key] = ENGINE_DEFAULTS[key]
    return s


def curve(points, x):
    """Courbe douce sans dépassement (Hermite monotone) à travers des points (x, valeur)."""
    n = len(points)
    x = min(max(x, points[0][0]), points[-1][0])
    i = 0
    while i < n - 2 and x > points[i + 1][0]:
        i += 1
    slope = [(points[k + 1][1] - points[k][1]) / (points[k + 1][0] - points[k][0]) for k in range(n - 1)]

    def tangent(k):
        if k == 0:
            return slope[0]
        if k == n - 1:
            return slope[-1]
        a, b = slope[k - 1], slope[k]
        return 0.0 if a * b <= 0 else 2 * a * b / (a + b)

    (x0, y0), (x1, y1) = points[i], points[i + 1]
    h = x1 - x0
    t = (x - x0) / h
    return (
        (2 * t**3 - 3 * t**2 + 1) * y0 + (t**3 - 2 * t**2 + t) * h * tangent(i)
        + (3 * t**2 - 2 * t**3) * y1 + (t**3 - t**2) * h * tangent(i + 1)
    )


def spline(points, t):
    """Catmull-Rom à travers des points 2D, t de 0 à len(points) - 1."""
    n = len(points)
    i = min(max(int(t), 0), n - 2)
    k = t - i
    p = [points[min(max(i + d, 0), n - 1)] for d in (-1, 0, 1, 2)]
    return tuple(
        0.5 * (2 * p[1][a] + (p[2][a] - p[0][a]) * k
               + (2 * p[0][a] - 5 * p[1][a] + 4 * p[2][a] - p[3][a]) * k * k
               + (3 * p[1][a] - p[0][a] - 3 * p[2][a] + p[3][a]) * k**3)
        for a in (0, 1)
    )


def window(f, f0, f1, soft=.07):
    """1 entre f0 et f1, 0 dehors, en douceur."""
    def step(x):
        x = min(max(x, 0), 1)
        return x * x * (3 - 2 * x)
    return step((f - f0) / soft) * step((f1 - f) / soft)


class Car:
    def __init__(self, name):
        self.name = name
        self.s = spec(name)
        self.arch = self.s["wheel"] + 0.055
        base = self.s["wheelbase"] / 2
        self.axles = (base, -base)
        # Lignes de découpe de la carrosserie, en u.
        a, b, c, d = self.s["cabin"]
        first, last = 1 + a + .28 * (b - a), 1 + c + .12 * (d - c)
        middle = 1 + b + (c - b) * (.78 if self.s["doors"] == 1 else .42)
        self.doors = [(first, middle)] if self.s["doors"] == 1 else [(first, middle), (middle, last)]
        self.hood = (1.012, 1 + a + .012)
        self.trunk = (1 + d + .01, 1.965)
        self.deck_edge = 1 + d - .022
        self.bumpers = (self.along(base + self.arch + .03), self.along(-base - self.arch - .03))

    def along(self, y):
        """Place u, sur le flanc, d'un point à y mètres du centre."""
        return 1 + self.f_de(y)

    def y_de(self, f):
        """Place y (m) de la part f de la longueur ; `recul` décale la caisse sur ses roues."""
        return (0.5 - f) * self.s["length"] + self.s.get("recul", 0.0)

    def f_de(self, y):
        return 0.5 - (y - self.s.get("recul", 0.0)) / self.s["length"]

    def part_of(self, u, t):
        """Pièce à laquelle appartient un point de la tôle ; `*` : une à droite, une à gauche."""
        if t < 1:
            return "body"
        if u < self.hood[0] or (u < self.bumpers[0] and t < T_BUMPER):
            return "bumper_front"
        if u > self.trunk[1] or (u > self.bumpers[1] and t < T_BUMPER):
            return "bumper_rear"
        if t > T_HOOD:
            if u < self.hood[1]:
                return "hood"
            if u > self.trunk[0]:
                return "trunk"
            if t > T_GLASS:
                # Ouvert sous les vitres et le toit ; un tablier de tôle reste au pied de la lunette.
                return "body" if u > self.deck_edge else None
        if u < self.doors[0][0]:
            return "fender_f*"
        if u > self.doors[-1][1]:
            return "fender_r*"
        if t > T_SILL:
            return "door_f*" if u < self.doors[0][1] else "door_r*"
        return "body"

    # --- Surface ---
    def body(self, f, t):
        """Point du flanc droit : f de 0 (avant) à 1 (arrière)."""
        s = self.s
        half = curve(s["half"], f) * s["width"] / 2
        low, belt, deck = (curve(s[k], f) for k in ("bottom", "belt", "deck"))
        tall = belt - low
        section = [
            (0, low), (.8 * half, low), (.95 * half, low + .06 * tall), (.972 * half, low + .34 * tall),
            (half, low + .7 * tall), (.955 * half, belt), (.8 * half, belt + .6 * (deck - belt)),
            (.4 * half, belt + .93 * (deck - belt)), (0, deck),
        ]
        x, z = spline(section, t)
        y = self.y_de(f)
        for t0, wide, high, f0, f1 in s["flank"]:
            x += high * math.exp(-((t - t0) / wide) ** 2) * window(f, f0, f1)
        for t0, wide, high, f0, f1 in s["deck_lines"]:
            z += high * math.exp(-((t - t0) / wide) ** 2) * window(f, f0, f1)
        # Ailes légèrement gonflées autour des roues.
        if 1.0 < t < 5.5:
            for axle in self.axles:
                r = math.hypot(y - axle, z - s["wheel"])
                x += 0.018 * math.exp(-((r - self.arch) / 0.07) ** 2)
        return (min(max(x, 0.0), s["width"] / 2), y, z)

    def surface(self, u, t):
        if u < 1:
            x, y, z = self.body(0, t)
            return (x * u, y + self.s["bulge"][0] * self._round(u) * self._lean(t), z)
        if u > 2:
            k = 3 - u
            x, y, z = self.body(1, t)
            return (x * k, y - self.s["bulge"][1] * self._round(k) * self._lean(t), z)
        return self.body(u - 1, t)

    @staticmethod
    def _round(k):
        """Profil vu de dessus, du coin (0) au milieu (1) : tangent au flanc, donc sans arête."""
        return max(1 - max(k, 0) ** 2.3, 0) ** .5

    @staticmethod
    def _lean(t):
        """La face est la plus avancée à hauteur de pare-chocs, et rentre vers le capot."""
        return 0.55 + 0.45 * math.exp(-((t - 3.2) / 2.2) ** 2)

    def normal(self, u, t):
        e = 1e-3
        u, t = min(max(u, e), 3 - e), min(max(t, e), 8 - e)
        a, b = self.surface(u - e, t), self.surface(u + e, t)
        c, d = self.surface(u, t - e), self.surface(u, t + e)
        p, q = [b[i] - a[i] for i in range(3)], [d[i] - c[i] for i in range(3)]
        n = (p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0])
        size = math.sqrt(sum(v * v for v in n)) or 1.0
        n = [v / size for v in n]
        if min(abs(u - 0), abs(u - 3), abs(t - 0), abs(t - 8)) < 2e-3:  # axe de symétrie
            n[0] = 0.0
        # Vers l'extérieur : loin de l'axe de la voiture, à mi-hauteur.
        x, y, z = self.surface(u, t)
        out = (x, y * 0.35, z - 0.55)
        return n if sum(n[i] * out[i] for i in range(3)) >= 0 else [-v for v in n]

    def above(self, u, t, d):
        p, n = self.surface(u, t), self.normal(u, t)
        return tuple(p[i] + n[i] * d for i in range(3))

    # --- Maillages : (sommets, faces), demi-voiture côté droit ---
    def arche(self, axle, n=40, marge=0.0):
        """Contour (u, t) du passage de roue, du dessous avant au dessous arrière ; `marge` l'agrandit."""
        inner = 0.58 * self.s["width"] / 2
        r, zc = self.arch + marge, self.s["wheel"]

        def t_at(u, z):
            lo, hi = 1.0, 5.0
            for _ in range(40):
                mid = (lo + hi) / 2
                lo, hi = (mid, hi) if self.surface(u, mid)[2] < z else (lo, mid)
            return (lo + hi) / 2

        def t_in(u):
            lo, hi = 0.0, 1.0
            for _ in range(40):
                mid = (lo + hi) / 2
                lo, hi = (mid, hi) if self.surface(u, mid)[0] < inner else (lo, mid)
            return lo

        low = min(self.surface(self.along(axle + d), 1)[2] for d in (-r, 0, r))
        start = math.asin(max((low - zc) / r, -1)) + .02
        out = []
        for k in range(n + 1):
            a = start + (math.pi - 2 * start) * k / n
            u = self.along(axle + r * math.cos(a))
            out.append((u, t_at(u, zc + r * math.sin(a))))
        first, last = out[0][0], out[-1][0]
        return [(first, t_in(first)), (first, 1.0), *out, (last, 1.0), (last, t_in(last))]

    def groove(self, path, width=0.022, lift=-0.0125):
        """Fond sombre d'un jour, sous la tôle, le long d'un chemin [(u, t), …]."""
        points = []
        for (u0, t0), (u1, t1) in zip(path, path[1:]):
            points += [(u0 + (u1 - u0) * k / 16, t0 + (t1 - t0) * k / 16) for k in range(16)]
        points.append(path[-1])
        verts, faces = [], []
        for i, (u, t) in enumerate(points):
            p, n = self.above(u, t, lift), self.normal(u, t)
            a = self.above(*points[max(i - 1, 0)], lift)
            b = self.above(*points[min(i + 1, len(points) - 1)], lift)
            d = [b[k] - a[k] for k in range(3)]
            side = (d[1] * n[2] - d[2] * n[1], d[2] * n[0] - d[0] * n[2], d[0] * n[1] - d[1] * n[0])
            size = math.sqrt(sum(v * v for v in side)) or 1.0
            for sign in (-0.5, 0.5):
                verts.append(tuple(p[k] + side[k] / size * width * sign for k in range(3)))
            if i:
                faces.append((2 * i - 2, 2 * i - 1, 2 * i + 1, 2 * i))
        return verts, faces

    # --- Vitres et toit : surface C(f, t), t de 0 (ceinture) à 5 (axe du toit) ---
    def _roof(self):
        if not hasattr(self, "_roof_points"):
            s = self.s
            a, b, c, d = s["cabin"]
            roof = [(a, curve(s["deck"], a) - .015), (a + .45 * (b - a), 0), (b, s["height"] - .03),
                    ((b + c) / 2, s["height"]), (c, s["height"] - .035), (c + .55 * (d - c), 0),
                    (d, curve(s["deck"], d) - .015)]
            # Pare-brise et lunette presque droits, à peine bombés.
            for k, (lo, hi) in ((1, (0, 2)), (5, (4, 6))):
                f = roof[k][0]
                (f0, z0), (f1, z1) = roof[lo], roof[hi]
                roof[k] = (f, z0 + (z1 - z0) * (f - f0) / (f1 - f0) + .02)
            self._roof_points = roof
        return self._roof_points

    def cabin(self, f, t):
        s = self.s
        half = curve(s["half"], f) * s["width"] / 2
        belt, top = curve(s["belt"], f) - .02, curve(self._roof(), f)
        rise = max(top - belt, .01) / (s["height"] - belt)
        foot, head = .9 * half, (.9 - .235 * min(rise, 1)) * half
        section = [(foot, belt), (foot + (head - foot) * .5 + .008, belt + (top - belt) * .46),
                   (head, belt + (top - belt) * .87), (.8 * head, belt + (top - belt) * .965),
                   (.42 * head, belt + (top - belt) * .995), (0, top)]
        x, z = spline(section, t)
        return (max(x, 0.0), self.y_de(f), z)

    def cabin_normal(self, f, t):
        e = 1e-3
        a, _, _, d = self.s["cabin"]
        f, t = min(max(f, a + e), d - e), min(max(t, e), 5 - e)
        p, q = self.cabin(f - e, t), self.cabin(f + e, t)
        r, w = self.cabin(f, t - e), self.cabin(f, t + e)
        p, q = [q[i] - p[i] for i in range(3)], [w[i] - r[i] for i in range(3)]
        n = (p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0])
        size = math.sqrt(sum(v * v for v in n)) or 1.0
        n = [v / size for v in n]
        return n if n[0] * self.cabin(f, t)[0] + n[2] * .3 >= 0 else [-v for v in n]

    def pillars(self):
        """Milieu des montants latéraux, en f : à la fin de chaque portière."""
        return [last - 1 for _, last in self.doors]

def submesh(verts, faces):
    """Garde les seuls sommets utilisés par ces faces."""
    used = sorted({k for q in faces for k in q})
    index = {k: i for i, k in enumerate(used)}
    return [verts[k] for k in used], [tuple(index[k] for k in q) for q in faces]


def lathe(profile, sides, axis_x=True):
    """Révolution d'un profil [(rayon, x), …] autour de l'axe X."""
    verts, faces, n = [], [], len(profile)
    for i in range(sides):
        a = 2 * math.pi * i / sides
        verts += [(x, r * math.cos(a), r * math.sin(a)) for r, x in profile]
    for i in range(sides):
        k = (i + 1) % sides
        faces += [(i * n + j, i * n + j + 1, k * n + j + 1, k * n + j) for j in range(n - 1)]
    return verts, faces


def wheel_profiles(radius, width):
    """Pneu et jante (rayon, x) ; x positif = côté extérieur."""
    h, rim = width / 2, radius * .73
    tread = [(radius, -h * .8)]
    for x in (-.45, -.15, .15, .45):  # quatre rainures
        c = x * h * 1.1
        tread += [(radius, c - .006), (radius - .007, c - .004), (radius - .007, c + .004), (radius, c + .006)]
    tread.append((radius, h * .8))
    tyre = ([(rim, -h * .82), (rim + .012, -h * .96), (radius * .87, -h), (radius * .965, -h * .93)]
            + tread + [(radius * .965, h * .93), (radius * .87, h), (rim + .012, h * .96), (rim, h * .82)])
    barrel = [(rim, -h * .84), (rim * .93, -h * .7), (rim * .9, h * .3), (rim * .95, h * .76),
              (rim * 1.015, h * .86), (rim * 1.015, h * .92), (rim * .965, h * .93), (rim * .945, h * .8)]
    disc = [(rim * .36, h * .02), (rim * .82, h * .02), (rim * .82, h * .22), (rim * .36, h * .22)]
    hub = [(0, h * .74), (rim * .1, h * .74), (rim * .13, h * .66), (rim * .24, h * .6), (rim * .26, h * .3)]
    return tyre, barrel, disc, hub
