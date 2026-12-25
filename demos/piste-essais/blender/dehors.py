"""Extérieur du break : calandre, feux, rétroviseurs, barres de toit, essuie-glaces, becquet, échappement."""

import math

import numpy as np
from exterieur import DOS, FACE, Exterieur
from feux import bande, boitier, ligne, module, point, suivre
from forme import T_BELT, T_GLASS
from maille import (arrondir, balayer, boite, deplacer, dilater, joindre, lisse, loft, plaque, repere, rond, texte, tour, tube)
from mathutils import Matrix, Vector

LOGO = "bumper_front.badge"


def tout(tole):
    d = Dehors(tole)
    for step in (d.calandre, d.phares, d.feux, d.poignees, d.trappe, d.jupes, d.retros, d.balais, d.toit, d.hayon, d.bouclier):
        step()


class Dehors(Exterieur):
    def _spot(self, c, u, v, depth, avant=1.6):
        t = self.t
        x, y = point(c, u, v)
        n = Vector(t.car.normal(t.sx.inv(x), t.sy.inv(y)))
        return Vector(t.car.above(t.sx.inv(x), t.sy.inv(y), -depth)), (n + Vector((0, avant if n.y > 0 else -avant, 0))).normalized()

    # --- Avant ---
    def calandre(self):
        t, a, part = self.t, self.a, "bumper_front"
        c = t.trous["calandre"]
        t.puits(part, c, .075, "well", serre=.006, axe=True)
        self._losanges(part, c, .044, -.018, "laque")
        self._losanges(part, c, .044, -.034, "well")
        # Cadre large, noir laqué, souligné d'un jonc clair par-dessous.
        self.jonc(part, c, .0085, -.001, "laque", 10)
        low = [p for p in dilater(c, .011) if p[1] < min(q[1] for q in c) + .11 and p[0] > 1e-3]
        low = sorted(low, key=lambda p: p[0])
        a.ajouter(part, tube(self.fil([(0, low[0][1]), *low], .001), .0030, 8), "satin", miroir=True)
        b = t.trous["bouche"]
        t.puits(part, b, .085, "well", serre=.006, axe=True)
        y0, y1 = min(p[1] for p in b), max(p[1] for p in b)
        x1 = max(p[0] for p in b)
        for k in range(4):
            y = y0 + (y1 - y0) * (k + .6) / 4.2
            self._lame(part, [(j * (x1 + .01) / 13, y) for j in range(14)], b, .008, .030, -.016, "laque")
        self.jonc(part, b, .0040, -.001, "laque")
        # Rideaux d'air verticaux.
        c = t.trous["prise"]
        t.puits(part, c, .075, "well", serre=.008)
        self.jonc(part, c, .0045, .000, "laque", 8)
        x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
        y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
        for k in range(3):
            y = y0 + (y1 - y0) * (k + .7) / 3.6
            run = [(x, y) for x in np.linspace(x0, x1, 9) if self._dans(dilater(c, .004), x, y)]
            if len(run) > 2:
                self._lame(part, run, c, .006, .028, -.014, "laque")
        # Lame de bouclier.
        path = [Vector(self.car.surface(u, 1.02)) + Vector((0, -.004, -.004)) for u in np.linspace(0, .995, 17)]
        section = [(.055, 0), (-.022, -.001), (-.027, -.007), (-.020, -.013), (.055, -.012)]
        a.ajouter(part, balayer(path, section), "laque", miroir=True)
        # Capteurs de stationnement.
        for u, v in ((.42, 2.80), (.70, 2.70)):
            self._pastille(part, u, v)
        self.embleme(LOGO, repere(self.car.above(0, 4.20, -.004), (0, 1, .06), FACE), .050)
        p, n = Vector(self.car.surface(0, 2.86)), Vector(self.car.normal(0, 2.86))
        self.plaque("bumper_front.plate", p + n * .010, n, FACE)

    @staticmethod
    def _dans(c, x, y):
        from maille import dedans
        return dedans(c, x, y)

    def _pastille(self, part, u, v):
        m = repere(self.car.surface(u, v), self.car.normal(u, v), (1, 0, 0))
        disc = tour([(0, .0016), (.0075, .0014), (.0088, .0002), (.0100, .0008), (.0106, -.002)], 20)
        self.a.ajouter(part, deplacer(disc, m), "paint", orient=("vers", self.car.normal(u, v)), miroir=True)

    def embleme(self, part, m, r):
        """Écu rond : trois crêtes de montagne sous un filet clair."""
        a, up = self.a, m.to_3x3().col[2]
        a.ajouter(part, deplacer(tour([(0, .004), (r * .88, .0036), (r * .90, .002)], 40), m), "laque", orient=("vers", up))
        a.ajouter(part, deplacer(tour([(r * .88, .001), (r * .89, .0062), (r * .95, .0072), (r, .005), (r, -.002)], 48), m), "chrome", orient="auto")
        for x0, h, w, z in ((-.30, .30, .50, .0038), (.34, .16, .44, .0038), (.02, .56, .62, .0046)):
            pts = [((x0 - w) * r, -.40 * r), ((x0 - w + .15) * r, -.40 * r), (x0 * r, (h - .16) * r), ((x0 + w - .15) * r, -.40 * r), ((x0 + w) * r, -.40 * r), (x0 * r, h * r)]
            pts = [(max(min(x, .80 * r), -.80 * r), y) for x, y in pts]
            left, right = [pts[0], pts[1], pts[2], pts[5]], [pts[2], pts[3], pts[4], pts[5]]
            for quad in (left, right):
                a.ajouter(part, deplacer(plaque(quad, .0030, chamfer=.0008), m @ Matrix.Translation((0, 0, z))), "chrome")

    def phares(self):
        t, a, block = self.t, self.a, "headlight_*"
        c = t.trous["phare"]
        boitier(t, block, c, .085, "verre")
        # Signature : une lame de lumière en équerre, clignotant au bord extérieur.
        path = [*ligne(c, .05, .965, .90, .86, 18)]
        a.ajouter(block + ".drl", tube(suivre(t, path, .013, 1), .0052, 10), "lamp")
        path = [point(c, .05 + .07 * k / 6, .90 - .66 * k / 6) for k in range(7)]
        a.ajouter(block + ".drl", tube(suivre(t, path, .014, 1), .0052, 10), "lamp")
        a.ajouter(block + ".indicator", tube(suivre(t, ligne(c, .56, .94, .70, .74, 12), .014, 1), .0040, 8), "ambre")
        for u, v, light, r in ((.205, .47, "low", .031), (.395, .47, "high", .029)):
            p, d = self._spot(c, u, v, .040)
            module(t, block, f"{block}.{light}", p, d, r, r, sides=30)
            m = repere(p, d, (-1, 0, 0))
            a.ajouter(block, deplacer(tour([(r * 1.20, -.010), (r * 1.24, .006), (r * 1.30, .007), (r * 1.34, -.012)], 36), m), "laque", orient="auto")
        for k in range(6):
            bande(t, block, c, .545 + .058 * k, .585 + .058 * k, .22, .60 + .01 * k, .038 - .002 * k, "reflecteur", .012, 2)
        bande(t, block, c, .10, .90, .05, .12, .030, "laque", .02, 14)

    def feux(self):
        t, a = self.t, self.a
        for block, light, key in (("taillight_*", "taillight_*", "feu"), ("trunk", "trunk", "feu_hayon")):
            c = t.trous[key]
            boitier(t, block, c, .055, "verre_rouge")
            outer = key == "feu"
            whole = not outer
            lo, hi = (.06, .985) if outer else (.015, .93)
            # Contour lumineux, continu d'un bloc à l'autre.
            for v in (.86, .14):
                a.ajouter(light + ".tail", tube(suivre(t, ligne(c, lo, hi, v, n=12), .012, 1), .0052, 8), "tail", miroir=whole)
            side = lo if outer else hi
            path = [point(c, side + (.004 if outer else -.004), .14 + .72 * k / 8) for k in range(9)]
            a.ajouter(light + ".tail", tube(suivre(t, path, .012, 1), .0052, 8), "tail", miroir=whole)
            self._bande(whole, light + ".brake", c, lo + .06, hi - .05, .56, .73, "tail")
            if outer:
                self._bande(whole, light + ".indicator", c, lo + .06, hi - .05, .29, .44, "ambre")
            else:
                self._bande(whole, light + ".reverse", c, lo + .06, hi - .05, .29, .44, "recul")

    def _bande(self, whole, part, c, u0, u1, v0, v1, mat):
        t = self.t
        n = 14
        sections = []
        for k in range(n + 1):
            u = u0 + (u1 - u0) * k / n
            lo, hi = point(c, u, v0), point(c, u, v1)
            sections.append([t.car.above(t.sx.inv(lo[0]), t.sy.inv(lo[1] + (hi[1] - lo[1]) * v), -.020 - d) for v, d in ((0, .010), (0, .002), (.12, 0), (.88, 0), (1, .002), (1, .010))])
        self.a.ajouter(part, loft(sections), mat, miroir=whole)

    # --- Flancs ---
    def poignees(self):
        t, car = self.t, self.car
        for k in range(2):
            part = ("door_f*", "door_r*")[k]
            c = t.trous[f"poignee_{k}"]
            t.puits(part, c, .024, "paint", serre=.012)
            x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
            y = sum(p[1] for p in c) / len(c)
            path = []
            for q in np.linspace(0, 1, 15):
                lift = -.014 + .029 * min(1, math.sin(math.pi * q) * 2.0)
                path.append(Vector(car.above(t.sx.inv(x0 - .012 + (x1 - x0 + .024) * q), t.sy.inv(y), lift)))
            n = car.normal(t.sx.inv((x0 + x1) / 2), t.sy.inv(y))
            handle = part + ".handle"
            self.a.poser(handle.replace("*", "r"), path[0])
            self.a.ajouter(handle, balayer(path, rond(.0125, .0055, 12, 2.8), up=n), "paint")
            line = [p + Vector(n) * .0056 for p in path[3:-3]]
            self.a.ajouter(handle, balayer(line, rond(.0016, .0012, 6, 2), up=n), "chrome")
        # Barrillet, côté conducteur seulement.
        c = t.trous["poignee_0"]
        x, y = min(p[0] for p in c) - .030, sum(p[1] for p in c) / len(c)
        u, v = t.sx.inv(x), t.sy.inv(y)
        p, n = Vector(car.surface(u, v)), Vector(car.normal(u, v))
        p.x, n.x = -p.x, -n.x
        self.a.ajouter("door_fl", deplacer(tour([(0, .001), (.009, .001), (.011, .0024), (.013, .0002)], 20), repere(p, n, (0, 1, 0))), "chrome", orient=("vers", n))
        # Baguettes de bas de vitre et protections de bas de portière.
        for k, (y0, y1) in enumerate(((.700, -.140), (-.160, -1.125))):
            part = ("door_f*", "door_r*")[k]
            path = [Vector(car.cabin(car.f_de(yy), .085)) + Vector(car.cabin_normal(car.f_de(yy), .085)) * .0035 for yy in np.linspace(y0, y1, 12)]
            self.a.ajouter(part, balayer(path, rond(.0070, .0035, 8, 3), up=(0, 0, 1)), "laque")

    def trappe(self):
        t, car = self.t, self.car
        pts = [(t.sx(car.along(-1.62 + dy)), t.sy(tt)) for dy, tt in ((.080, 4.62), (-.080, 4.62), (-.080, 5.10), (.080, 5.10))]
        c = arrondir(pts, .024)
        rings = [[car.above(t.sx.inv(x), t.sy.inv(y), .0006) for x, y in t.serrer(dilater(c, d), .012)] for d in (0, .0028)]
        self.a.ajouter("fender_rr", loft(rings, False), "well", orient=("vers", (1, 0, .3)))

    def jupes(self):
        """Bas de caisse sculpté, noir laqué."""
        car, s = self.car, self.s
        base = s["wheelbase"] / 2 - car.arch - .012
        sections = []
        for k in range(25):
            y = base - 2 * base * k / 24
            u = car.along(y)
            p, q = Vector(car.surface(u, 2.0)), Vector(car.surface(u, 1.0))
            fade = min(1, (min(k, 24 - k) / 2.0) ** .6)
            out = .024 * fade
            sections.append([(p.x - .006, y, p.z + .002), (p.x + out * .5, y, p.z - .012), (p.x + out, y, p.z - .040), (p.x + out * .9, y, p.z - .052),
                             (q.x + (p.x - q.x) * .9 + out, y, q.z + .002), (q.x + (p.x - q.x) * .7, y, q.z - .014), (q.x - .02, y, q.z - .006)])
        self.a.ajouter("body", loft(sections), "laque", miroir=True)

    def retros(self):
        car, a = self.car, self.a
        root = Vector(car.surface(car.along(.600), T_BELT + .02))
        self.a.poser("mirror_r", root + Vector((.02, 0, .04)))
        c = root + Vector((.150, -.012, .118))
        rx, rz, n = .112, .070, 32
        sections = []
        for y, k in ((.098, .08), (.093, .34), (.078, .62), (.050, .86), (.014, .985), (-.026, 1.0), (-.042, .985), (-.046, .955)):
            shift = .030 * (y + .046) / .14
            sections.append([c + Vector((x * k - shift, y - x * .16, z * k * (1 - .10 * x / rx))) for x, z in rond(rx, rz, n, 2.9)])
        mesh = loft(sections, False)
        high = [f for f in mesh[1] if np.mean([mesh[0][k][2] for k in f]) > c.z - .022]
        low = [f for f in mesh[1] if np.mean([mesh[0][k][2] for k in f]) <= c.z - .022]
        a.ajouter("mirror_*", (mesh[0], [*high, tuple(range(n))]), "paint", orient=tuple(c))
        a.ajouter("mirror_*", (mesh[0], low), "laque", orient=tuple(c))
        # Répétiteur de clignotant dans la coque.
        strip = [[c + Vector((x * k - .030 * (y + .046) / .14 + .002, y - x * .16 + .002, z)) for z in (-.020, -.011)]
                 for x, y, k in ((.030, .073, 1), (.060, .060, 1), (.088, .040, 1), (.106, .014, 1), (.1125, -.010, 1))]
        a.ajouter("mirror_*.indicator", loft(strip, False, False), "ambre", orient=tuple(c))
        rim = [c + Vector((x * .91, -.038 - x * .16, z * .91)) for x, z in rond(rx, rz, n, 2.9)]
        a.ajouter("mirror_*", loft([sections[-1], rim], False), "laque", orient=("vers", (0, -1, 0)))
        glass = [[c + Vector((x * k, -.040 - .003 * (1 - k * k) - x * .16, z * k)) for x, z in rond(rx * .905, rz * .905, n, 2.9)] for k in (1, .55)]
        mesh = loft(glass, False)
        a.ajouter("mirror_*", (mesh[0], [*mesh[1], tuple(range(n, 2 * n))]), "miroir", orient=("vers", (0, -1, 0)))
        foot = [root + Vector((-.020, .012, -.004)), root + Vector((.018, .008, .014)), root + Vector((.070, .002, .040)), c + Vector((-.030, .004, -rz * .70))]
        a.ajouter("mirror_*", balayer(lisse(foot, 4), rond(.034, .011, 14, 3), up=(0, .1, 1)), "laque")

    # --- Vitrages et toit ---
    def _sur_vitre(self, x, f, lift):
        car = self.car
        lo, hi = 1.5, 5.0
        for _ in range(30):
            mid = (lo + hi) / 2
            lo, hi = (mid, hi) if car.cabin(f, mid)[0] > abs(x) else (lo, mid)
        p, n = Vector(car.cabin(f, lo)), Vector(car.cabin_normal(f, lo))
        if x < 0:
            p.x, n.x = -p.x, -n.x
        return p + n * lift, n

    def balais(self):
        """Deux essuie-glaces, chacun sur son axe : ils balaient la vitre en jeu."""
        a0, b0 = self.s["cabin"][:2]
        # Pivot, bout du bras au repos ; le balai conducteur est le plus long.
        for part, px, x0, x1 in (("body.wiper_l", -.60, -.66, -.02), ("body.wiper_r", .06, .00, .52)):
            pivot, n = self._sur_vitre(px, a0 + .045 * (b0 - a0), .016)
            sx = 1
            m = repere(pivot, n, (1, 0, 0))
            self.a.poser(part, matrix=m)
            f0 = a0 + .115 * (b0 - a0)
            blade = [self._sur_vitre(x0 + (x1 - x0) * k / 10, f0 + .004 * k / 10, .009)[0] for k in range(11)]
            shape = [(-.0035, -.007), (.0035, -.007), (.0015, .001), (.010, .008), (.004, .013), (-.010, .008), (-.0015, .001)]
            self.a.ajouter(part, balayer(blade, shape, up=n), "trim")
            top = blade[5]
            arm = lisse([pivot + n * .004, pivot.lerp(top, .45) + n * .018, top + n * .014], 6)
            self.a.ajouter(part, balayer(arm, rond(.0090, .0045, 10, 3), up=n, scale=lambda k: 1.15 - .45 * k), "trim")
            self.a.ajouter(part, deplacer(tour([(0, .016), (.012, .014), (.017, 0), (.017, -.03)], 18), m), "trim")
        # Lunette arrière : un balai, sur le hayon.
        d = self.s["cabin"][3]
        pivot, n = self._sur_vitre(0, d - .0055, .014)
        m = repere(pivot, n, (-1, 0, 0))
        self.a.poser("trunk.wiper", matrix=m)
        blade = [self._sur_vitre(.02 + .36 * k / 8, d - .0100, .008)[0] for k in range(9)]
        self.a.ajouter("trunk.wiper", balayer(blade, [(-.003, -.006), (.003, -.006), (.007, .007), (-.007, .007)], up=n), "trim")
        self.a.ajouter("trunk.wiper", balayer(lisse([pivot, pivot.lerp(blade[4], .5) + n * .014, blade[4] + n * .009], 5), rond(.008, .0045, 10, 3), up=n), "trim")
        self.a.ajouter("trunk.wiper", deplacer(tour([(0, .018), (.016, .015), (.020, 0), (.020, -.02)], 18), m), "trim")

    def toit(self):
        car, a = self.car, self.a
        # Barres de toit posées sur trois pieds.
        path, feet = [], []
        for k in range(23):
            y = .12 - 1.93 * k / 22
            f = car.f_de(y)
            p, n = Vector(car.cabin(f, 2.62)), Vector(car.cabin_normal(f, 2.62))
            end = min(k, 22 - k) / 2.2
            path.append(p + n * (.030 * min(1, end) ** .6 - .003))
            if k in (4, 11, 18):
                feet.append((p, n))
        a.ajouter("body", balayer(path, rond(.0125, .0085, 12, 3), up=(0, 0, 1)), "satin", miroir=True)
        for p, n in feet:
            sections = [[p + n * h + Vector((dx, dy * w, 0)) for dx, dy in rond(.010, .045, 14, 3)] for h, w in ((-.004, 1.25), (.010, 1), (.026, .9))]
            a.ajouter("body", loft(sections), "laque", miroir=True)
        # Antenne en aileron.
        y0 = -1.72
        z0 = car.cabin(car.f_de(y0), 5)[2]
        sections = []
        for h, long, wide, back in ((-.004, .098, .030, 0), (.010, .086, .026, .008), (.028, .056, .015, .026), (.046, .026, .006, .046), (.054, .010, .003, .056)):
            sections.append([(x, y0 + y - back, z0 + h) for x, y in rond(wide, long, 20, 2)])
        a.ajouter("body", loft(sections), "paint")
        # Rainures de toit soudées, au laser.
        for side in (3.06,):
            path = [Vector(car.cabin(car.f_de(y), side)) + Vector((0, 0, .0004)) for y in np.linspace(.20, -1.95, 24)]
            a.ajouter("body", balayer(path, rond(.0022, .0010, 6, 2), up=(0, 0, 1)), "joint", miroir=True)

    # --- Arrière ---
    def hayon(self):
        car, t, a, s = self.car, self.t, self.a, self.s
        # Becquet : prolonge le toit au-dessus de la lunette, feu stop dans son bord.
        y0 = -1.995
        f = car.f_de(y0)
        sections = []
        half = .565
        for k in range(29):
            x = -1 + 2 * k / 28
            p, n = self._sur_vitre(x * half, f, .0)
            q = 1 - abs(x) ** 6
            out = .128 * (.42 + .58 * q) - .030 * (1 - x * x) * 0
            back = -.028 * (1 - x * x)
            sections.append([(p.x, y0 + .012, p.z + .0015), (p.x, y0 - .055 + back, p.z - .001), (p.x, y0 - out + back, p.z - .012), (p.x, y0 - out - .004 + back, p.z - .020),
                             (p.x, y0 - out + .012 + back, p.z - .030), (p.x, y0 - .070 + back, p.z - .034), (p.x, y0 - .012, p.z - .030)])
        a.ajouter("trunk", loft(sections), "paint")
        lamp = []
        for k in range(9):
            x = -.17 + .34 * k / 8
            i = 14 + (x / half) * 14
            j = int(i)
            p = Vector(sections[j][3]).lerp(Vector(sections[min(j + 1, 28)][3]), i - j)
            lamp.append([(x, p.y + dy, p.z + dz) for dy, dz in ((.004, .003), (-.0025, .0025), (-.0025, -.0055), (.004, -.006))])
        a.ajouter("trunk.brake", loft(lamp), "tail")
        # Plaque dans sa niche, bandeau et poignée d'ouverture au-dessus.
        c = t.trous["niche"]
        t.puits("trunk", c, .030, "laque", serre=.004, axe=True)
        n = Vector(car.normal(3, 4.12))
        self.plaque("trunk.plate", Vector(car.surface(3, 4.12)) - n * .018, n, DOS)
        y = t.sy(4.70)
        run = [(t.axe - .330 * (1 - k / 12), y) for k in range(13)]
        sections = [[t.car.above(t.sx.inv(px), t.sy.inv(py + dy), d) for dy, d in ((-.012, -.004), (-.010, .008), (.004, .011), (.012, .005), (.013, -.004))] for px, py in run]
        a.ajouter("trunk", loft(sections), "chrome", miroir=True)
        # Nom à gauche, motorisation à droite.
        for word, x0, size in (("CÉVENNE", .52, .036), ("2.0 D", -.60, .030)):
            verts, faces = texte(word, size, .0035, None, 1.35, 4)
            out = []
            for x, yy, z in verts:
                at = -(x0 - math.copysign(.085, x0)) + x if x0 > 0 else -x0 - .04 + x
                xx, h = t.de_x(abs(at), 3.80)
                q = Vector(car.above(t.sx.inv(xx), t.sy.inv(h + yy), z))
                out.append((math.copysign(q.x, at), q.y, q.z))
            a.ajouter("trunk.badge", (out, faces), "chrome", angle=math.radians(30))
        self.embleme("trunk.badge", repere(car.above(3, 5.06, .001), car.normal(3, 5.06), DOS), .040)

    def bouclier(self):
        """Bas de pare-chocs arrière : diffuseur, sortie d'échappement double, catadioptres, capteurs."""
        car, t, a = self.car, self.t, self.a
        part = "bumper_rear"
        for x in (.12, .27, .42):
            pts = []
            for tt in (1.10, 1.5, 1.9, 2.3, 2.62):
                xx, _ = t.de_x(x, tt)
                pts.append(Vector(car.surface(t.sx.inv(xx), tt)))
            deep = [q + Vector((0, -.032 * k, 0)) for q, k in zip(pts, (1, 1, .9, .55, .05))]
            ring = [*(q + Vector((0, .01, 0)) for q in pts), *deep[::-1]]
            left, right = ([q + Vector((d, 0, 0)) for q in ring] for d in (-.004, .004))
            a.ajouter(part, loft([left, right]), "laque", miroir=True)
        xx, yy = t.de_x(.68, 2.28)
        c = arrondir([(xx - .095, yy - .011), (xx + .085, yy - .011), (xx + .085, yy + .011), (xx - .095, yy + .011)], .008, 3)
        rings = [[car.above(t.sx.inv(x), t.sy.inv(y), d) for x, y in dilater(c, e)] for e, d in ((0, -.002), (0, .003), (-.003, .0045))]
        a.ajouter(part, loft(rings), "catadioptre", miroir=True)
        for u, v in ((2.42, 3.05), (2.78, 3.05)):
            self._pastille(part, u, v)
        # Seuil de chargement.
        path = [Vector(car.surface(u, 3.57)) + Vector((0, 0, .002)) for u in np.linspace(2.26, 3, 14)]
        a.ajouter(part, balayer(path, rond(.012, .003, 8, 3), up=(0, 0, 1)), "trim", miroir=True)
