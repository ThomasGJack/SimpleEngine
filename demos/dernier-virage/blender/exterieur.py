"""Détails extérieurs : calandres, prises d'air, rétroviseurs, poignées, essuie-glaces, plaques, emblèmes."""

import math

import numpy as np
from forme import T_BELT, curve
from maille import (arrondir, balayer, boite, dedans, deplacer, dilater, joindre, lisse, loft, plaque, repere, rond, texte, tour, tube)
from mathutils import Matrix, Vector

FACE, DOS = (-1, 0, 0), (1, 0, 0)  # X d'un détail vu de devant, vu de derrière


class Exterieur:
    def __init__(self, tole):
        self.t, self.car, self.a, self.name = tole, tole.car, tole.a, tole.car.name
        self.s = self.car.s

    def tout(self):
        self.calandres()
        self.prises()
        self.flancs()
        self.retros()
        self.balais()
        self.arriere()
        self.emblemes()
        self.aileron()
        self.sous_capot()

    # --- Outils ---
    def fil(self, points, lift, pas=.045):
        t, out = self.t, []
        for a, b in zip(points, points[1:]):
            n = max(1, math.ceil(math.dist(a, b) / pas))
            out += [t.car.above(t.sx.inv(a[0] + (b[0] - a[0]) * k / n), t.sy.inv(a[1] + (b[1] - a[1]) * k / n), lift) for k in range(n)]
        x, y = points[-1]
        return [*out, t.car.above(t.sx.inv(x), t.sy.inv(y), lift)]

    def barres(self, part, contour, lignes, wide, deep, lift, mat):
        """Barreaux en V, coupés par le contour, à `lift` de la tôle."""
        t, whole = self.t, ([], [])
        big = [(max(x, -1e-4), y) for x, y in dilater(contour, .003)]
        for a, b in lignes:
            n = max(2, math.ceil(math.dist(a, b) / .006))
            run = []
            for k in range(n + 1):
                p = a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n
                inside = p[0] >= 0 and dedans(big, *p)
                if inside:
                    run.append(p)
                if (not inside or k == n) and len(run) > 2:
                    whole = joindre(whole, self._barreau([run[0], *run[9:-4:9], run[-1]], a, b, wide, deep, lift))
                if not inside:
                    run = []
        self.a.ajouter(part, whole, mat, orient=("vers", t.car.normal(*self._centre(contour))), miroir=True, angle=math.radians(25))

    def _barreau(self, run, a, b, wide, deep, lift):
        t = self.t
        d = Vector(b) - Vector(a)
        side = Vector((-d.y, d.x)).normalized() * wide / 2
        verts = []
        for x, y in run:
            for k, z in ((-1, lift - deep), (0, lift), (1, lift - deep)):
                verts.append(t.car.above(max(t.sx.inv(x + side.x * k), 0), t.sy.inv(y + side.y * k), z))
        faces = [(i * 3 + j, i * 3 + j + 1, i * 3 + j + 4, i * 3 + j + 3) for i in range(len(run) - 1) for j in (0, 1)]
        return verts, faces

    def _centre(self, contour):
        x, y = np.mean(contour, 0)
        return self.t.sx.inv(x), self.t.sy.inv(y)

    def jonc(self, part, contour, r, lift, mat, sides=6):
        """Baguette qui suit un contour, ouvert sur l'axe de symétrie."""
        t = self.t
        open_at = next((i for i in range(len(contour)) if t._axial(contour[i][0]) and t._axial(contour[i - 1][0])), None)
        if open_at is None:
            path = self.fil([*contour, contour[0]], lift)[:-1]
            self.a.ajouter(part, tube(path, r, sides, True), mat, miroir=part in ("bumper_front", "bumper_rear"))
        else:
            n = len(contour)
            line = contour[open_at:] + contour[:open_at]
            line = [p for i, p in enumerate(line) if not (t._axial(p[0]) and t._axial(line[i - 1][0]) and t._axial(line[(i + 1) % n][0]))]
            self.a.ajouter(part, tube(self.fil(line, lift), r, sides), mat, miroir=True)

    # --- Avant ---
    def calandres(self):
        t, name, part = self.t, self.name, "bumper_front"
        for key in ("calandre", "bouche"):
            if key in t.trous:
                t.puits(part, t.trous[key], .085, "well", serre=.006, axe=True)
        c = t.trous["calandre"]
        x1 = max(p[0] for p in c) + .02
        y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
        if name == "orvane":
            self._losanges(part, c, .036, -.030, "laque")
            self.jonc(part, c, .0035, -.002, "laque")
            y = y0 + (y1 - y0) * .5
            self._lame(part, [(k * (x1 + .01) / 14, y) for k in range(15)], c, .014, .026, -.012, "trim")
        elif name == "molosse":
            self._losanges(part, c, .060, -.045, "well")
            for k in range(5):
                y = y0 + (y1 - y0) * (k + .5) / 5
                self._lame(part, [(j * x1 / 12, y) for j in range(13)], c, .013, .026, -.014, "chrome")
            self.jonc(part, c, .0062, .001, "chrome", 8)
            b = t.trous["bouche"]
            self._losanges(part, b, .052, -.030, "laque")
            self.jonc(part, b, .0035, -.002, "laque")
        else:
            for k in range(7):  # lamelles fines, qui se resserrent vers le bas
                y = y0 + (y1 - y0) * ((k + .5) / 7) ** .9
                self._lame(part, [(j * (x1 + .01) / 13, y - .012 * (j / 13) ** 2 * (k - 3) / 3) for j in range(14)], c, .0085, .024, -.012, "laque" if k % 2 else "sombre")
            self.jonc(part, c, .0055, .001, "chrome", 8)
            b = t.trous["bouche"]
            yb0, yb1 = min(p[1] for p in b), max(p[1] for p in b)
            for k in range(4):
                y = yb0 + (yb1 - yb0) * (k + .5) / 4
                self._lame(part, [(j * .68 / 12, y) for j in range(13)], b, .007, .022, -.016, "laque")
            self.jonc(part, b, .0035, -.002, "laque")
        # Lame de bouclier, sous le museau.
        s = self.s
        path = [self.car.surface(u, 1.02) for u in np.linspace(0, .985, 13)]
        section = [(-.050, 0), (.012, -.002), (.016, -.008), (.010, -.013), (-.050, -.012)]
        path = [Vector((x, y - .010, z - .002)) for x, y, z in path]
        self.a.ajouter(part, balayer(path, [(-a, b) for a, b in section]), "deco" if name == "orvane" else "trim", miroir=True)

    def _losanges(self, part, c, pitch, lift, mat):
        x1 = max(p[0] for p in c)
        y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
        tall, bars = y1 - y0, []
        k = -math.ceil(tall / pitch)
        while k * pitch < x1 + tall:
            x = k * pitch
            bars += [((x, y0), (x + tall, y1)), ((x, y1), (x + tall, y0))]
            k += 1
        # Motif symétrique autour de l'axe : les fils se croisent sur x = 0.
        self.barres(part, c, bars, .0055, .008, lift, mat)

    def _lame(self, part, line, contour, tall, deep, lift, mat):
        """Barre horizontale profilée ; s'arrête au bord de l'ouverture."""
        t = self.t
        big = [(max(x, -1e-4), y) for x, y in dilater(contour, .004)]
        line = [p for p in line if dedans(big, max(p[0], 1e-5), p[1])]
        edge = line[-1]
        while dedans(big, *edge):
            line[-1] = edge
            edge = edge[0] + .004, edge[1]
        sections = []
        for x, y in line:
            ring = []
            for dy, d in ((-.5, -deep), (-.5, -.006), (-.25, 0), (.25, 0), (.5, -.006), (.5, -deep)):
                ring.append(t.car.above(t.sx.inv(x), t.sy.inv(y + dy * tall), lift + d))
            sections.append(ring)
        self.a.ajouter(part, loft(sections), mat, miroir=True)

    def prises(self):
        t, part = self.t, "bumper_front"
        c = t.trous["prise"]
        t.puits(part, c, .07, "well", serre=.008)
        x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
        y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
        for k in range(3):
            y = y0 + (y1 - y0) * (k + .6) / 3.2
            run = [(x, y + .008 * i / 6) for i, x in enumerate(np.linspace(x0, x1, 7)) if dedans(dilater(c, .004), x, y + .008 * i / 6)]
            if len(run) > 2:
                self._lame(part, run, c, .007, .030, -.012, "laque")
        self.jonc(part, c, .0028, -.002, "laque")
        if "ouie" in t.trous:
            c = t.trous["ouie"]
            t.puits("fender_r*", c, .055, "well", serre=.004)
            self.jonc("fender_r*", c, .0030, -.001, "laque")
            x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
            y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
            for k in range(1, 6):
                y = y0 + (y1 - y0) * k / 6
                run = [(x, y + (x - x0) * .3) for x in np.linspace(x0, x1, 25) if dedans(dilater(c, .003), x, y + (x - x0) * .3)]
                if len(run) > 3:
                    pts = [run[0], run[len(run) // 2], run[-1]]
                    sections = [[t.car.above(t.sx.inv(x), t.sy.inv(yy + dy), d) for dy, d in ((-.002, -.034), (-.004, -.010), (0, -.006), (.004, -.010), (.006, -.034))]
                                for x, yy in pts]
                    self.a.ajouter("fender_r*", loft(sections), "laque")
        if self.name == "molosse":  # prise d'air sur le bossage du capot
            car = self.car
            sections = []
            for k in range(9):
                f = .125 + .11 * k / 8
                z = car.body(f, 8)[2]
                tall = .030 * (1 - (k / 8) ** 1.6) + .0005
                wide = .19 - .02 * k / 8
                sections.append([(wide * p, (.5 - f) * self.s["length"], z - .012 + (tall + .012) * q)
                                 for p, q in ((1.12, 0), (1.03, .55), (.94, .9), (.8, 1), (.4, 1.04), (0, 1.05))])
            mesh = loft(sections, False, False)
            self.a.ajouter("hood", mesh, "paint", orient=(0, .9, .3), miroir=True)
            first = [Vector(p) for p in sections[0]]
            inner = [Vector((p.x * .93, p.y - .002, first[0].z + (p.z - first[0].z) * .80)) for p in first]
            deep = [Vector((p.x, p.y - .05, p.z - .004)) for p in inner]
            self.a.ajouter("hood", loft([first, inner], False, False), "paint", orient=("vers", (0, 1, 0)), miroir=True)
            self.a.ajouter("hood", loft([inner, deep], False, False), "well", orient=("dedans", (0, first[0].y - .03, first[0].z)), miroir=True)
            base = [Vector((p.x, p.y, first[0].z)) for p in deep]
            self.a.ajouter("hood", loft([deep, base], False, False), "well", orient=("vers", (0, 1, 0)), miroir=True)

    # --- Flancs ---
    def flancs(self):
        t, car, s = self.t, self.car, self.s
        for k, (_, u1) in enumerate(car.doors):
            part = ("door_f*", "door_r*")[k]
            c = t.trous[f"poignee_{k}"]
            t.puits(part, c, .020, "paint", serre=.012)
            x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
            y = sum(p[1] for p in c) / len(c) + .004
            path = []
            for q in np.linspace(0, 1, 11):
                lift = -.012 + .023 * min(1, math.sin(math.pi * q) * 2.4)
                path.append(car.above(t.sx.inv(x0 - .006 + (x1 - x0 + .012) * q), t.sy.inv(y), lift))
            mat = {"orvane": "paint", "molosse": "chrome", "lisiere": "chrome"}[self.name]
            n = car.normal(t.sx.inv((x0 + x1) / 2), t.sy.inv(y))
            self.a.ajouter(part + ".handle", balayer(path, rond(.011, .0042, 10, 2.6), up=n), mat)
        # Trappe à essence : un seul côté.
        c = arrondir([(t.sx(car.along(-s["wheelbase"] / 2 + dy)), t.sy(tt)) for dy, tt in ((.075, 4.42), (-.075, 4.42), (-.075, 5.02), (.075, 5.02))], .022)
        rings = [[car.above(t.sx.inv(x), t.sy.inv(y), .0018) for x, y in t.serrer(dilater(c, d), .012)] for d in (0, .0028)]
        self.a.ajouter("fender_rr", loft(rings, False), "well", orient=("vers", (1, 0, .3)))
        # Bas de caisse sculpté entre les roues.
        base = s["wheelbase"] / 2 - car.arch - .03
        sections = []
        for k in range(17):
            y = base - 2 * base * k / 16
            u = car.along(y)
            p, q = Vector(car.surface(u, 2.0)), Vector(car.surface(u, 1.0))
            fade = min(1, (min(k, 16 - k) / 2.5) ** .6)
            out = .020 * fade
            sections.append([(p.x - .004, y, p.z), (p.x + out * .55, y, p.z - .018), (p.x + out, y, p.z - .05),
                             (q.x + (p.x - q.x) * .9 + out, y, q.z + .004), (q.x + (p.x - q.x) * .7, y, q.z - .012), (q.x - .02, y, q.z - .006)])
        self.a.ajouter("body", loft(sections), "deco" if self.name == "orvane" else "trim", miroir=True)

    def retros(self):
        """Coques de rétroviseurs, glace en retrait et pied fixé sur la portière."""
        car, s = self.car, self.s
        a, b, _, _ = s["cabin"]
        root = Vector(car.surface(1 + a + .42 * (b - a), T_BELT))
        self.ancre = root + Vector((0, 0, .04))
        self.a.poser("mirror_r", self.ancre)
        c = root + Vector((.125, .0, .125))
        rx, rz = {"orvane": (.098, .058), "molosse": (.092, .070), "lisiere": (.100, .066)}[self.name]
        power = {"orvane": 2.7, "molosse": 3.4, "lisiere": 3.0}[self.name]
        sections = []
        for y, k in ((.082, .10), (.078, .36), (.066, .62), (.042, .86), (.010, .985), (-.028, 1.0), (-.042, .985), (-.046, .955)):
            shift = .018 * (y + .046) / .13  # la coque file vers l'arrière et l'extérieur
            sections.append([c + Vector((x * k - shift, y - x * .10, z * k)) for x, z in rond(rx, rz, 26, power)])
        mesh = loft(sections, False)
        n = 26
        self.a.ajouter("mirror_*", (mesh[0], [*mesh[1], tuple(range(n))]), "paint", orient=tuple(c))
        back = sections[-1]
        rim = [c + Vector((x * .90, -.040 - x * .10, z * .90)) for x, z in rond(rx, rz, n, power)]
        self.a.ajouter("mirror_*", loft([back, rim], False), "laque", orient=("vers", (0, -1, 0)))
        glass = [[c + Vector((x * k, -.040 - .003 * (1 - k * k) - x * .10, z * k)) for x, z in rond(rx * .895, rz * .895, n, power)] for k in (1, .55)]
        mesh = loft(glass, False)
        self.a.ajouter("mirror_*", (mesh[0], [*mesh[1], tuple(range(n, 2 * n))]), "miroir", orient=("vers", (0, -1, 0)))
        foot = [root + Vector((-.030, .012, .004)), root + Vector((.010, .010, .030)), root + Vector((.055, .008, .062)), c + Vector((-.045, .006, -rz * .55))]
        self.a.ajouter("mirror_*", balayer(lisse(foot, 3), rond(.030, .010, 12, 3), up=(0, .1, 1)), "laque")

    def balais(self):
        """Essuie-glaces au repos, à la base du pare-brise."""
        car, (a, b, _, _) = self.car, self.s["cabin"]

        def sur(x, f, lift):
            lo, hi = 2.0, 5.0
            for _ in range(30):
                mid = (lo + hi) / 2
                lo, hi = (mid, hi) if car.cabin(f, mid)[0] > abs(x) else (lo, mid)
            p, n = car.cabin(f, lo), car.cabin_normal(f, lo)
            side = 1 if x >= 0 else -1
            return Vector((x, p[1] + n[1] * lift, p[2] + n[2] * lift)) + Vector((side * n[0] * lift, 0, 0))

        f0 = a + .13 * (b - a)
        for x0, x1 in ((-.60, -.06), (-.03, .50)):
            blade = [sur(x0 + (x1 - x0) * k / 8, f0 - .001 + .005 * k / 8, .010) for k in range(9)]
            self.a.ajouter("body.wipers", balayer(blade, [(-.004, -.006), (.004, -.006), (.0015, .001), (.009, .009), (-.009, .009), (-.0015, .001)]), "trim")
            pivot = sur(x1 + .02, a + .035 * (b - a), .012)
            mid = sur((x0 + x1) / 2 + .10, f0 + .001, .024)
            end = sur((x0 + x1) / 2, f0 + .002, .020)
            self.a.ajouter("body.wipers", balayer(lisse([pivot, mid, end], 5), rond(.0085, .004, 8, 3), scale=lambda k: 1.1 - .5 * k), "trim")
            self.a.ajouter("body.wipers", deplacer(tour([(0, .016), (.012, .014), (.016, 0), (.016, -.03)], 14), repere(pivot, car.cabin_normal(a + .05 * (b - a), 4))), "trim",
                           orient="auto")

    # --- Arrière ---
    def arriere(self):
        t, car, s = self.t, self.car, self.s
        c = t.trous["niche"]
        t.puits("bumper_rear", c, .030, "laque", serre=.004, axe=True)
        n = Vector(car.normal(3, 3.45))
        p = Vector(car.surface(3, 3.45))
        self.plaque("bumper_rear.plate", p - n * .016, n, DOS)
        for k, (x, y) in enumerate(t.tubes):
            hole = t.trous[f"tube_{k}"]
            t.puits("bumper_rear", hole, .12, "well")
            q = Vector(car.surface(t.sx.inv(x), t.sy.inv(y)))
            pipe = [(.038, -.13), (.040, .012), (.0425, .018), (.046, .016), (.046, -.05)]
            m = repere(q + Vector((0, -.012, 0)), (0, -1, -.04), DOS)
            self.a.ajouter("bumper_rear", deplacer(tour(pipe[1:], 28), m), "chrome", orient="auto", miroir=True)
            v, f = deplacer(tour(pipe[:2], 28), m)
            self.a.ajouter("bumper_rear", (v, f), "sombre", orient=None, miroir=True)
        # Dérives du diffuseur.
        for x in ((.10, .22, .32) if self.name != "lisiere" else ()):
            pts = []
            for tt in (1.06, 1.6, 2.2, 2.85):
                xx, yy = t.de_x(x, tt)
                pts.append(Vector(car.surface(t.sx.inv(xx), tt)))
            deep = [q + Vector((0, -.030 * k, 0)) for q, k in zip(pts, (1, .95, .7, .1))]
            ring = [*(q + Vector((0, .01, 0)) for q in pts), *deep[::-1]]
            left, right = ([q + Vector((d, 0, 0)) for q in ring] for d in (-.004, .004))
            self.a.ajouter("bumper_rear", loft([left, right]), "deco" if self.name == "orvane" else "trim", miroir=True)
        # Catadioptres.
        if self.name != "orvane":
            xx, yy = t.de_x(.70, 3.2)
            c = arrondir([(xx - .075, yy - .010), (xx + .075, yy - .010), (xx + .075, yy + .010), (xx - .075, yy + .010)], .006, 3)
            rings = [[car.above(t.sx.inv(x), t.sy.inv(y), d) for x, y in dilater(c, e)] for e, d in ((0, -.002), (0, .003), (-.003, .0045))]
            self.a.ajouter("bumper_rear", loft(rings), "catadioptre", miroir=True)

    def plaque(self, part, place, normal, x):
        """Plaque 520 × 110 mm : support sombre, tôle à la carte, coins arrondis."""
        m = repere(place, normal, x)
        self.a.ajouter(part, deplacer(plaque(arrondir([(-.268, -.063), (.268, -.063), (.268, .063), (-.268, .063)], .010, 3), .006, chamfer=.0015), m), "trim")
        pts = arrondir([(-.26, -.055), (.26, -.055), (.26, .055), (-.26, .055)], .008, 3)
        verts = [m @ Vector((px, py, .0075)) for px, py in pts]
        uv = [(px / .52 + .5, (py / .11 + .5)) for px, py in pts]
        order = tuple(range(len(pts)))
        self.a.ajouter(part, (verts, [order]), "plate", orient=None, uv=uv)

    # --- Emblèmes et nom ---
    def emblemes(self):
        t, car = self.t, self.car
        tt, lift, size = {"orvane": (4.75, .001, .036), "molosse": (4.30, -.006, .046), "lisiere": (5.12, .001, .036)}[self.name]
        n = car.normal(0, tt)
        if self.name == "molosse":
            n = (0, 1, .05)
        self.embleme("bumper_front.badge", repere(car.above(0, tt, lift), n, FACE), size)
        y = {"orvane": 2.32, "molosse": 3.30, "lisiere": 3.08}[self.name]
        p, n = Vector(car.surface(0, y)), Vector(car.normal(0, y))
        self.plaque("bumper_front.plate", p + n * .008, n, FACE)
        rear = {"orvane": 4.70, "molosse": 4.40, "lisiere": 4.05}[self.name]
        verts, faces = texte(self.name.upper(), .052 if self.name != "lisiere" else .046, .004, None, 1.45, 4)
        out = []
        for x, yy, z in verts:  # les lettres suivent le galbe de la face arrière
            xx, h = t.de_x(abs(x), rear) if abs(x) > 1e-4 else (t.axe, t.sy(rear))
            q = Vector(car.above(t.sx.inv(xx), t.sy.inv(h + yy), z))
            out.append((math.copysign(q.x, x), q.y, q.z))
        self.a.ajouter("bumper_rear.badge", (out, faces), "laque" if self.name == "lisiere" else "chrome", orient="auto", angle=math.radians(30))
        rear_t = 5.55
        if self.name != "molosse":
            self.embleme("bumper_rear.badge", repere(car.above(3, rear_t, .001), car.normal(3, rear_t), DOS), size * .8)

    def embleme(self, part, m, r):
        """Orvane : un O ouvert par une lame. Molosse : écu barré, deux clous. Lisière : trois arbres."""
        a = self.a

        def barre(points, w, thick=.0045, mat="chrome", z=0.0):
            path = [Vector((*p, z)) for p in points]
            a.ajouter(part, deplacer(balayer(path, [(-w / 2, 0), (w / 2, 0), (w / 2, thick * .7), (w * .3, thick), (-w * .3, thick), (-w / 2, thick * .7)]), m), mat,
                      angle=math.radians(30))

        if self.name == "orvane":
            a.ajouter(part, deplacer(tour([(0, .002), (r * .80, .002), (r * .80, 0)], 28), m), "laque", orient=("vers", m.to_3x3().col[2]))
            arc = [(r * .86 * math.cos(q), r * .86 * math.sin(q)) for q in np.linspace(math.radians(68), math.radians(382), 30)]
            barre(arc, r * .22)
            barre([(-r * .30, -r * .42), (r * .62, r * 1.02)], r * .17, .006)
        elif self.name == "molosse":
            ecu = lisse([(-r * .9, r * .95, 0), (0, r * 1.08, 0), (r * .9, r * .95, 0), (r * .86, 0, 0), (r * .52, -r * .75, 0), (0, -r * 1.15, 0), (-r * .52, -r * .75, 0),
                         (-r * .86, 0, 0)], 4, True)
            a.ajouter(part, deplacer(plaque([(p.x, p.y) for p in ecu], .006, chamfer=.002), m), "laque")
            barre([(p.x, p.y) for p in ecu] + [(ecu[0].x, ecu[0].y)], r * .13, .009)
            barre([(-r * .70, -r * .42), (r * .70, r * .50)], r * .30, .004, z=.006)
            for x, y in ((-.34, .46), (.32, -.42)):
                a.ajouter(part, deplacer(tour([(0, .0105), (r * .13, .0095), (r * .17, .0055)], 14), m @ Matrix.Translation((x * r, y * r, 0))), "chrome",
                          orient=("vers", m.to_3x3().col[2]))
        else:
            a.ajouter(part, deplacer(plaque(rond(r, r * .92, 32, 4), .004, chamfer=.001), m), "laque")
            edge = rond(r, r * .92, 32, 4)
            barre([*edge, edge[0]], r * .12)
            for x, h0, h1 in ((-.42, -.45, .30), (0, -.55, .66), (.42, -.45, .10)):
                leaf = [(x * r, h0 * r), ((x + .15) * r, (h0 * .6 + h1 * .4) * r), (x * r, h1 * r), ((x - .15) * r, (h0 * .6 + h1 * .4) * r)]
                a.ajouter(part, deplacer(plaque(leaf, .0065, chamfer=.0012), m), "chrome")

    def aileron(self):
        s, car = self.s, self.car
        if not s["spoiler"]:
            return
        deck = Vector(car.surface(1.965, 8))
        lift = .040 if self.name == "molosse" else .060
        w = s["width"] * .345
        sections = []
        for k in range(15):
            x = -1 + 2 * k / 14
            drop = (lift + .016) * abs(x) ** 7
            y0, z0 = deck.y + .035 - .05 * (1 - x * x) + .03 * abs(x) ** 3, deck.z + lift - drop + .014 * (1 - abs(x) ** 3)
            chord = .19 * (1 - .22 * abs(x) ** 3)
            wing = [(.5, .0), (.36, .0085), (.1, .0125), (-.25, .0135), (-.47, .018), (-.5, .015), (-.44, .006), (-.1, .0), (.3, -.004)]
            sections.append([(x * w, y0 + p * chord, z0 + q) for p, q in wing])
        self.a.ajouter("spoiler", loft(sections), "deco" if self.name == "orvane" else "paint")
        for sign in (-1, 1):
            foot = [[(sign * (w * .62) + dx, deck.y + .035 + dy * (1 - .25 * k), deck.z - .03 + (lift + .034) * k) for dx, dy in rond(.007, .055, 10, 3)]
                    for k in (0, .5, 1)]
            self.a.ajouter("spoiler", loft(foot), "laque")

    # --- Sous le capot et le coffre ---
    def sous_capot(self):
        car, s, a = self.car, self.s, self.a
        a0 = s["cabin"][0]
        y0, y1 = (.5 - a0) * s["length"] + .02, s["length"] / 2 - .14
        z = curve(s["bottom"], .15) + .05
        a.ajouter("body", boite((0, (y0 + y1) / 2, z), (s["width"] * .56, y1 - y0, .012), .003), "well")
        middle, top = y0 + (y1 - y0) * .42, curve(s["deck"], .17) - .115
        a.poser("engine", (0, middle, top - .15))
        a.ajouter("engine", boite((0, middle, top - .18), (.42, .56, .26), .03), "sombre")
        for x in (-.12, .12):
            a.ajouter("engine", boite((x, middle, top - .025), (.13, .50, .055), .018, (0, .25 * (1 if x > 0 else -1), 0)), "caliper")
            for k in range(4):
                a.ajouter("engine", boite((x, middle - .18 + .12 * k, top + .004), (.055, .05, .018), .006, (0, .25 * (1 if x > 0 else -1), 0)), "trim")
        a.ajouter("engine", boite((0, middle, top - .012), (.085, .46, .05), .02), "metal")
        a.ajouter("engine", tube(lisse([(0, middle + .24, top), (.05, middle + .34, top - .01), (.24, middle + .40, top - .04), (.30, middle + .30, top - .08)], 5), .032, 12), "trim")
        a.ajouter("body", boite((-.33, middle - .28, top - .10), (.17, .24, .17), .01), "trim")
        a.ajouter("body", boite((0, y1 - .02, z + .20), (s["width"] * .50, .035, .34), .006), "sombre")
        k0 = car.trunk[0]
        z0, z1 = (.5 - (k0 - 1)) * s["length"] + .05, -s["length"] / 2 + .07
        a.ajouter("body", boite((0, (z0 + z1) / 2, .40), (s["width"] * .54, z0 - z1, .015), .003), "moquette")
        for x in (-1, 1):
            a.ajouter("body", boite((x * s["width"] * .27, (z0 + z1) / 2, .56), (.012, z0 - z1, .33), .003), "moquette")
        a.ajouter("body", boite((0, z1 + .01, .55), (s["width"] * .54, .012, .30), .003), "moquette")
