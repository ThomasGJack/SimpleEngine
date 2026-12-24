"""Forme du break Cévenne : lignes de caisse, arêtes, portières et hayon. Calculs purs, sans Blender.

Même repère et même surface W(u, t) que l'atelier de Dernier Virage (`forme.py`), qui fait le reste.
Les courbes de `SPEC` suivent la longueur f, de 0 (coin avant) à 1 (coin arrière).
"""

import math
from functools import lru_cache

from forme import SPECS, T_BUMPER, T_GLASS, T_HOOD, T_SILL, Car, curve, spline, window

NOM = "cevenne"
SPEC = {
    "length": 4.31, "recul": -.125, "width": 1.84, "height": 1.465, "wheelbase": 2.70, "track": 1.575,
    "wheel": .328, "tyre": .235, "ride": .50, "paint": (.43, .105, .022), "doors": 2,
    "half": [(0, .835), (.04, .915), (.10, .965), (.158, .985), (.30, .968), (.5, .966), (.68, .982), (.784, 1), (.90, .982), (.965, .945), (1, .905)],
    "bottom": [(0, .19), (.06, .165), (.3, .150), (.7, .155), (.90, .20), (1, .30)],
    "belt": [(0, .715), (.05, .785), (.13, .862), (.2575, .922), (.42, .948), (.65, .975), (.85, 1.0), (.95, 1.0), (1, .985)],
    "deck": [(0, .790), (.03, .838), (.08, .885), (.16, .930), (.2575, .985), (.35, 1.0), (.65, 1.03), (.95, 1.055), (1, 1.045)],
    "cabin": (.262, .435, .935, .9985), "bulge": (.215, .175), "spoiler": False, "spokes": 5,
    "flank": [], "deck_lines": [],
}
SPECS[NOM] = SPEC

# Arêtes vives : (t, retrait dessous, retrait dessus, largeur dessous, largeur dessus, f0, f1), en mètres.
ARETES = [(4.42, .044, .016, .50, .26, .09, .985), (2.55, .018, .034, .22, .55, .27, .69)]
PLI_CAPOT = 6.35  # nervure du capot, du phare au pied de pare-brise
Y_PORTES = (.862, -.150, -1.105)  # charnière avant, montant central, fin de la portière arrière (m)
U_HAYON = 2.235  # bord du hayon sur la face arrière
T_HAYON = 3.62  # bas du hayon
Y_TOIT = -1.985  # coupe entre le toit et le hayon


@lru_cache(maxsize=None)
def lignes(f):
    """Demi-largeur, bas, ceinture et capot à la part f : lus des milliers de fois."""
    return curve(SPEC["half"], f) * SPEC["width"] / 2, *(curve(SPEC[k], f) for k in ("bottom", "belt", "deck"))


class Break(Car):
    def __init__(self):
        super().__init__(NOM)
        self.arch = self.s["wheel"] + .047
        a, b, c, d = self.s["cabin"]
        y0, y1, y2 = Y_PORTES
        self.doors = [(self.along(y0), self.along(y1)), (self.along(y1), self.along(y2))]
        self.hood = (1.010, 1 + a + .006)
        self.trunk = (1 + d - .0015, U_HAYON)
        self.deck_edge = 1 + d - .003
        base = self.s["wheelbase"] / 2
        self.bumpers = (self.along(base + self.arch + .028), self.along(-base - self.arch - .035))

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
        if u < self.hood[0] or (u < self.bumpers[0] and t < T_BUMPER):
            return "bumper_front"
        if u > U_HAYON and t > T_HAYON:
            return "trunk"
        if (u > self.bumpers[1] and t < T_BUMPER) or (u > 2.0 and t < T_HAYON):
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
        half, low, belt, deck = lignes(f)
        tall = belt - low
        section = [(0, low), (.80 * half, low), (.945 * half, low + .055 * tall), (.968 * half, low + .30 * tall),
                   (half, low + .70 * tall), (.952 * half, belt), (.80 * half, belt + .62 * (deck - belt)),
                   (.42 * half, belt + .95 * (deck - belt)), (0, deck)]
        x, z = spline(section, t)
        y = self.y_de(f)
        for t0, below, above, w0, w1, f0, f1 in ARETES:
            k = window(f, f0, f1, .10)
            x -= below * k * (1 - math.exp(-max(t0 - t, 0) / w0)) * math.exp(-max(t0 - t, 0) / 1.1)
            x -= above * k * (1 - math.exp(-max(t - t0, 0) / w1)) * math.exp(-max(t - t0, 0) / .8)
        if t > 5.3:
            k = window(f, -.02, .30, .10)
            z += .012 * k * (math.exp(-max(PLI_CAPOT - t, 0) / .30) if t < PLI_CAPOT else math.exp(-((t - PLI_CAPOT) / 1.5) ** 2))
        # Ailes : un méplat net au bord du passage de roue, puis la tôle se creuse.
        if 1.0 < t < 5.3:
            for axle in self.axles:
                r = math.hypot(y - axle, z - s["wheel"]) - self.arch
                k = 1 if r < .026 else math.exp(-((r - .026) / .036) ** 2)
                x += .017 * k * (1 if t > 1.6 else (t - 1) / .6)
        return (min(max(x, 0.0), s["width"] / 2 + .006), y, z)

    def surface(self, u, t):
        front, rear = self.s["bulge"]
        if u < 1:
            x, y, z = self.body(0, t)
            return (x * u, y + front * (1 - max(u, 0) ** 2.7) ** .5 * self._nez(t), z)
        if u > 2:
            k = 3 - u
            x, y, z = self.body(1, t)
            return (x * k, y - rear * (1 - max(k, 0) ** 3.0) ** .5 * self._dos(t), z)
        return self.body(u - 1, t)

    @staticmethod
    def _nez(t):
        """Museau presque droit, qui bascule vers le capot au-dessus des phares."""
        return .48 + .52 * math.exp(-((t - 2.7) / 2.9) ** 2) if t > 2.7 else .78 + .22 * math.exp(-((t - 2.7) / 1.1) ** 2)

    @staticmethod
    def _dos(t):
        """Pare-chocs en avancée ; le hayon s'incline vers la lunette."""
        return (1 if 2.0 < t < 3.45 else .90 + .10 * math.exp(-((t - 2.0) / .8) ** 2) if t <= 2.0
                else .34 + .52 * math.exp(-((t - 3.45) / 1.5) ** 2) + .14 * math.exp(-((t - 3.45) / .10) ** 2))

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


def _pas(x):
    x = min(max(x, 0.0), 1.0)
    return x * x * (3 - 2 * x)
