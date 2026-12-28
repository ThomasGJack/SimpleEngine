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


def trancher(mesh, hauteur, cote):
    """Garde le côté 1 ou -1 d'un plan, coupé droit à travers les faces. `hauteur` : distance signée d'un point au plan."""
    verts, faces, coupes = [tuple(p) for p in mesh[0]], [], {}
    for f in mesh[1]:
        out = []
        for a, b in zip(f, (*f[1:], f[0])):
            da, db = hauteur(verts[a]) * cote, hauteur(verts[b]) * cote
            if da >= 0:
                out.append(a)
            if da * db < 0:
                key = (min(a, b), max(a, b))
                if key not in coupes:
                    p, q = verts[key[0]], verts[key[1]]
                    k = hauteur(p) / (hauteur(p) - hauteur(q))
                    coupes[key] = len(verts)
                    verts.append(tuple(m + (n - m) * k for m, n in zip(p, q)))
                out.append(coupes[key])
        if len(out) > 2:
            faces.append(tuple(out))
    used = {k: i for i, k in enumerate(sorted({k for f in faces for k in f}))}
    return [verts[k] for k in used], [tuple(used[k] for k in f) for f in faces]


class Dehors(Exterieur):
    def _spot(self, c, u, v, depth, avant=1.6):
        t = self.t
        x, y = point(c, u, v)
        n = Vector(t.car.normal(t.sx.inv(x), t.sy.inv(y)))
        return Vector(t.car.above(t.sx.inv(x), t.sy.inv(y), -depth)), (n + Vector((0, avant if n.y > 0 else -avant, 0))).normalized()

    # --- Avant ---
    def _cretes(self, part, c, pas, haut, rang, lift, mat, wide=.0050, deep=.012, moitie=True):
        """Le motif de la marque : des rangs de crêtes, en zigzag, coupés par l'ouverture."""
        x1 = max(p[0] for p in c)
        y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
        bars, x0 = [], 0 if moitie else min(p[0] for p in c) - pas
        for r in range(math.ceil((y1 - y0 + haut) / rang) + 1):
            y = y0 - haut + r * rang
            for k in range(math.ceil((x1 - x0) / pas) + 1):
                x = x0 + k * pas
                bars += [((x - 1e-4 * (k == 0), y + haut), (x + pas / 2, y)), ((x + pas / 2, y), (x + pas, y + haut))]
        self.barres(part, c, bars, wide, deep, lift, mat)

    def _barreau(self, run, a, b, wide, deep, lift):
        return super()._barreau([run[0], run[-1]] if math.dist(run[0], run[-1]) < .06 else run, a, b, wide, deep, lift)

    def calandre(self):
        t, a, part = self.t, self.a, "bumper_front"
        # Bandeau : un trait noir laqué d'un phare à l'autre, semé de crêtes satinées.
        c = t.trous["calandre"]
        t.puits(part, c, .040, "laque", serre=.004, axe=True)
        self._cretes(part, c, .034, .012, .0215, -.014, "sombre", .0042, .010)
        self.jonc(part, c, .0036, -.0015, "laque", 10)
        low = sorted((p for p in dilater(c, -.004) if p[1] < min(q[1] for q in c) + .012 and p[0] > 1e-3), key=lambda p: p[0])
        a.ajouter(part, tube(self.fil([(0, low[0][1]), *low], -.003), .0022, 8), "satin", miroir=True)
        # Grande prise d'air : deux nappes de crêtes, l'une derrière l'autre.
        b = t.trous["bouche"]
        t.puits(part, b, .095, "well", serre=.006, axe=True)
        self._cretes(part, b, .062, .020, .029, -.020, "laque", .0075, .016)
        self._cretes(part, b, .062, .020, .029, -.052, "sombre", .0060, .010)
        self.jonc(part, b, .0062, -.001, "laque", 10)
        low = [p for p in dilater(b, .0085) if p[1] < min(q[1] for q in b) + .055 and p[0] > 1e-3]
        low = sorted(low, key=lambda p: p[0])
        a.ajouter(part, tube(self.fil([(0, low[0][1]), *low], .0035), .0030, 8), "satin", miroir=True)
        # Rideaux d'air verticaux : une lame de lumière sur leur bord intérieur, trois ailettes au fond.
        c = t.trous["prise"]
        t.puits(part, c, .085, "well", serre=.010)
        self.jonc(part, c, .0050, .000, "laque", 10)
        x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
        y0, y1 = min(p[1] for p in c), max(p[1] for p in c)
        for k in range(4):
            y = y0 + (y1 - y0) * (k + .7) / 4.4
            run = [(x, y + .10 * (x - x0)) for x in np.linspace(x0, x1, 25) if self._dans(dilater(c, .004), x, y + .10 * (x - x0))]
            if len(run) > 3:
                self._lame(part, [run[0], run[len(run) // 2], run[-1]], c, .006, .034, -.022, "laque")
        # Lame de bouclier, relevée en bout.
        path = [Vector(self.car.surface(u, 1.02)) + Vector((0, 0, -.004 + .010 * max(u - .80, 0) / .2)) for u in np.linspace(0, .998, 25)]
        section = [(.055, 0), (-.022, -.001), (-.030, -.006), (-.030, -.010), (-.022, -.015), (.055, -.013)]
        a.ajouter(part, balayer(path, section), "laque", miroir=True)
        # Capteurs de stationnement.
        for u, v in ((.585, 3.72), (.700, 2.55)):
            self._pastille(part, u, v)
        n = Vector(self.car.normal(0, 4.49))
        self.embleme(LOGO, repere(Vector(self.car.surface(0, 4.49)) + n * .002, n, FACE), .049)
        p, n = Vector(self.car.surface(0, 2.72)), Vector(self.car.normal(0, 2.72))
        self.plaque("bumper_front.plate", p + n * .008, n, FACE)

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

    def _boitier(self, block, c, depth, verre, fond="optique", axe=False):
        """Bloc optique : creux profond, liseré noir sous la glace, glace affleurante et bombée."""
        t = self.t
        sur = (lambda d: t.sur_axe(c, dilater(c, d))) if axe else (lambda d: dilater(c, d))
        t.puits(block, c, depth, fond, serre=.012, axe=axe)
        t.pose(block, sur(-.0022), verre, -.0010, .035)
        rings = [[t.car.above(t.sx.inv(x), t.sy.inv(y), d) for x, y in ring] for ring, d in ((sur(-.0022), -.0026), (sur(-.0075), -.0026), (sur(-.0085), -.014))]
        n = len(rings[0])
        faces = [(r * n + k, r * n + (k + 1) % n, (r + 1) * n + (k + 1) % n, (r + 1) * n + k) for r in range(2) for k in range(n)
                 if not (axe and t._axial(c[k][0]) and t._axial(c[(k + 1) % n][0]))]
        x, y = np.mean(c, 0)
        self.a.ajouter(block, ([p for r in rings for p in r], faces), "laque", orient=("vers", t.car.normal(t.sx.inv(x), t.sy.inv(y))), miroir=axe)

    def phares(self):
        t, a, block = self.t, self.a, "headlight_*"
        c = t.trous["phare"]
        self._boitier(block, c, .105, "verre")
        # Signature : un trait de lumière au fil du bord haut, qui tombe en griffe vers la calandre.
        haut = [*ligne(c, .030, .955, .885, .80, 22)]
        a.ajouter(block + ".drl", tube(suivre(t, haut, .015, 1), .0050, 12), "lamp")
        griffe = [point(c, .030 + .045 * k / 8, .885 - .75 * k / 8) for k in range(9)]
        a.ajouter(block + ".drl", tube(suivre(t, griffe, .015, 1), .0050, 12), "lamp")
        a.ajouter(block, tube(suivre(t, [(x, y - .0085) for x, y in haut], .019, 1), .0022, 8), "reflecteur")
        a.ajouter(block + ".indicator", tube(suivre(t, ligne(c, .60, .93, .62, .60, 12), .017, 1), .0034, 10), "ambre")
        # Trois modules carrés aux coins ronds, chacun dans sa bague ; deux croisements, un route.
        for k, (u, light) in enumerate(((.180, "low"), (.335, "low"), (.490, "high"))):
            p, d = self._spot(c, u, .44 + .012 * k, .046)
            self._module(block, f"{block}.{light}", p, d, .0225 - .0010 * k)
        # Ailettes de refroidissement, au fond du bloc, de plus en plus courtes.
        for k in range(9):
            u = .600 + .036 * k
            bande(t, block, c, u, u + .010, .16, .52 - .012 * k, .030 + .002 * k, "satin" if k % 3 == 0 else "sombre", .030, 1)
        bande(t, block, c, .09, .92, .055, .10, .022, "sombre", .030, 16)
        # Griffe de lumière dans la prise d'air, allumée avec les feux de jour.
        c = t.trous["prise"]
        bord = [q for q in dilater(c, -.009)]
        x_bas = [(min(p[0] for p in bord if abs(p[1] - y) < .035), y) for y in np.linspace(min(p[1] for p in c) + .045, max(p[1] for p in c) - .030, 12)]
        a.ajouter(block + ".drl", tube(suivre(t, x_bas, .010, 1), .0046, 10), "lamp")

    def _module(self, block, light, p, d, r):
        """Projecteur : bague noire, filet chromé, fût strié et lentille épaisse."""
        a, m = self.a, repere(p, d, (-1, 0, 0))

        def anneau(k, z, power=4.2):
            return [m @ Vector((x, y, z)) for x, y in rond(r * k, r * k, 36, power)]

        vers = ("vers", d)
        a.ajouter(block, loft([anneau(1.10, -.004), anneau(1.14, .004), anneau(1.30, .006), anneau(1.38, .000), anneau(1.40, -.030)], False), "laque", orient=vers)
        a.ajouter(block, loft([anneau(1.02, -.0035), anneau(1.05, .0005), anneau(1.10, .0005), anneau(1.12, -.0035)], False), "chrome", orient=vers)
        a.ajouter(block, loft([anneau(1.04, -.002), anneau(1.00, -.045)], False), "optique", orient=("dedans", tuple(m @ Vector((0, 0, .02)))))
        dome = [anneau(k, z, 4.2 - 2 * (1 - k)) for k, z in ((1.02, -.012), (.99, -.007), (.90, -.0025), (.74, .0010), (.50, .0034), (.22, .0044))]
        a.ajouter(light, loft(dome, True), "lentille", orient=vers)

    def feux(self):
        t, a = self.t, self.a
        for block, light, key in (("taillight_*", "taillight_*", "feu"), ("trunk", "trunk", "feu_hayon")):
            c, outer = t.trous[key], key == "feu"
            whole = not outer
            self._boitier(block, c, .055, "verre_rouge", "optique", axe=whole)
            lo, hi = (.05, .985) if outer else (.012, 1)
            # Un seul trait de lumière traverse l'arrière ; aux ailes, il se referme en griffe.
            a.ajouter(light + ".tail", tube(suivre(t, ligne(c, lo, hi, .80, n=22), .012, 1), .0048, 10), "tail", miroir=whole)
            if outer:
                path = [point(c, lo + .10 * k / 8, .80 - .62 * k / 8) for k in range(9)]
                a.ajouter(light + ".tail", tube(suivre(t, [*path, *ligne(c, lo + .10, hi, .18, n=14)], .012, 1), .0048, 10), "tail")
            # Crêtes en relief derrière la glace, éclairées par le trait.
            crete = lambda u, v: Vector(t.car.above(*(lambda q: (t.sx.inv(q[0]), t.sy.inv(q[1])))(point(c, u, v)), -.022))  # noqa: E731
            n = 7 if outer else 16
            u0, u1 = (.20, .97) if outer else (.02, .99)
            for k in range(n):
                w = (u1 - u0) / n
                u = u0 + w * k
                path = [crete(u + w * q, v) for q, v in ((.10, .30), (.50, .64), (.90, .30))]
                a.ajouter(light + ".tail", tube(path, .0021, 6), "tail", miroir=whole)
            self._bande(whole, light + ".brake", c, .20 if outer else .02, .97 if outer else .62, .36, .60, "tail")
            if outer:
                self._bande(False, light + ".indicator", c, .24, .97, .24, .31, "ambre")
            else:
                self._bande(True, light + ".reverse", c, .02, .30, .20, .30, "recul")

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
            self.a.ajouter(part, balayer(path, rond(.0068, .0036, 10, 3), up=(0, 0, 1)), "satin")
        # Le jonc satiné continue sous la custode et remonte derrière elle.
        fin = [(car.f_de(yy), .085 + dt) for yy, dt in ((-1.150, 0), (-1.35, .02), (-1.55, .05), (-1.75, .09), (-1.90, .16), (-1.965, .32), (-1.985, .56), (-1.955, .86))]
        path = lisse([Vector(car.cabin(f, tt)) + Vector(car.cabin_normal(f, tt)) * .0035 for f, tt in fin], 5)
        self.a.ajouter("body", balayer(path, rond(.0068, .0036, 10, 3), up=(1, 0, .2), scale=lambda k: 1 - .75 * max(0, k - .6) / .4), "satin", miroir=True)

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
        for k in range(33):
            y = base - 2 * base * (.5 - .5 * math.cos(math.pi * k / 32))
            u = car.along(y)
            p, q = Vector(car.surface(u, 2.0)), Vector(car.surface(u, 1.0))
            fade = math.sin(math.pi * k / 32) ** .35 if 0 < k < 32 else 0
            out = .024 * fade
            sections.append([(p.x - .006, y, p.z + .002), (p.x + out * .5, y, p.z - .012), (p.x + out, y, p.z - .040), (p.x + out * .9, y, p.z - .052),
                             (q.x + (p.x - q.x) * .9 + out, y, q.z + .002), (q.x + (p.x - q.x) * .7, y, q.z - .014), (q.x - .02, y, q.z - .006)])
        self.a.ajouter("body", loft(sections), "laque", miroir=True)

    def retros(self):
        car, a = self.car, self.a
        root = Vector(car.surface(car.along(.600), T_BELT + .02))
        self.a.poser("mirror_r", root + Vector((.02, 0, .04)))
        c = root + Vector((.158, -.012, .112))
        rx, rz, n = .118, .068, 64
        fond, nez = -.050, .092  # profondeur de la coque, derrière et devant son plus large

        def contour(ex=1.0):
            """Glace plus haute dehors que dedans, dessus tendu, dessous relevé vers la portière."""
            out = []
            for x, z in rond(rx * ex, rz * ex, n, 3.3):
                q = x / rx
                out.append((x, z * (1 + .07 * q) + (.004 * q if z > 0 else -.004 * q)))
            return out

        def coque(y, x, z):
            """Point de la coque à la profondeur y : le devant s'affine en lame, plus vite en hauteur qu'en largeur."""
            q = min(max(y + .022, 0) / (nez + .022), 1)
            k = max(1 - q ** 2.1, 0) ** .5
            dos = 1 - .05 * (max(-.022 - y, 0) / .028) ** 2
            return c + Vector((x * k ** .72 * dos - .034 * q * q, y - x * .20, z * k * dos - .010 * q ** 1.5))

        ys = [nez - (nez - fond) * (1 - math.cos(math.pi / 2 * i / 26)) for i in range(27)]
        ys[0] = nez - .0001
        sections = [[coque(y, x, z) for x, z in contour()] for y in ys]
        mesh = loft(sections, False)
        mesh = (mesh[0], [*mesh[1], tuple(range(n))])

        def coupe(p):
            """Hauteur au-dessus de la ligne où la peinture laisse place au noir : elle remonte vers l'extérieur."""
            return p[2] - c.z + .022 - .10 * (p[0] - c.x)

        a.ajouter("mirror_*", trancher(mesh, coupe, 1), "paint", orient=tuple(c))
        a.ajouter("mirror_*", trancher(mesh, coupe, -1), "laque", orient=tuple(c))
        # Répétiteur de clignotant : une lame posée sur la coque, dans le noir, le long de la coupe.
        lame = trancher(trancher(mesh, lambda p: coupe(p) + .0025, -1), lambda p: coupe(p) + .0095, 1)
        lame = trancher(trancher(lame, lambda p: p[1] - c.y + .035, 1), lambda p: p[0] - c.x + .030, 1)
        a.ajouter("mirror_*.indicator", ([tuple(Vector(p) + (Vector(p) - c).normalized() * .0012) for p in lame[0]], lame[1]), "ambre", orient=tuple(c))
        # Lèvre noire, puis glace bombée en retrait.
        rim = [c + Vector((x, -.040 - x * .20, z)) for x, z in contour(.90)]
        a.ajouter("mirror_*", loft([sections[-1], rim], False), "laque", orient=("vers", (0, -1, 0)))
        glass = [[c + Vector((x * k, -.041 - .003 * (1 - k * k) - x * .20, z * k)) for x, z in contour(.895)] for k in (1, .55)]
        mesh = loft(glass, False)
        a.ajouter("mirror_*", (mesh[0], [*mesh[1], tuple(range(n, 2 * n))]), "miroir", orient=("vers", (0, -1, 0)))
        # Pied : large sur la portière, il se resserre puis s'évase sous la coque.
        chemin = [Vector(p) for p in lisse([root + Vector((-.030, .016, -.022)), root + Vector((.016, .012, -.004)), root + Vector((.070, .004, .022)),
                                            c + Vector((-.034, .010, -rz * .62))], 6)]
        pied = []
        for i, p in enumerate(chemin):
            k = i / (len(chemin) - 1)
            long, haut = .056 - .064 * k * (1 - k) - .010 * k, .019 - .020 * k * (1 - k)
            d = (chemin[min(i + 1, len(chemin) - 1)] - chemin[max(i - 1, 0)]).normalized()
            up = d.cross(Vector((0, 1, 0))).normalized()
            pied.append([p + Vector((0, u, 0)) + up * w for u, w in rond(long, haut, 28, 2.6)])
        a.ajouter("mirror_*", loft(pied), "laque")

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
        # Barres de toit satinées, au ras du pavillon sur leur semelle noire.
        path, feet = [], []
        for k in range(23):
            y = .12 - 1.93 * k / 22
            f = car.f_de(y)
            p, n = Vector(car.cabin(f, 2.62)), Vector(car.cabin_normal(f, 2.62))
            end = min(k, 22 - k) / 2.2
            path.append(p + n * (.022 * min(1, end) ** .6 - .003))
            feet.append(p + n * (.010 * min(1, end) ** .6 - .004))
        a.ajouter("body", balayer(path, rond(.0125, .0085, 12, 3), up=(0, 0, 1)), "satin", miroir=True)
        a.ajouter("body", balayer(feet, rond(.0085, .0125, 10, 4), up=(0, 0, 1)), "laque", miroir=True)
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
        # Plaque dans sa niche ; la poignée d'ouverture est cachée sous le trait de lumière.
        c = t.trous["niche"]
        t.puits("trunk", c, .030, "laque", serre=.004, axe=True)
        n = Vector(car.normal(3, 3.99))
        self.plaque("trunk.plate", Vector(car.surface(3, 3.99)) - n * .016, n, DOS)
        # Nom à gauche, motorisation à droite.
        for word, x0, size in (("CÉVENNE", .52, .036), ("2.0 D", -.60, .030)):
            verts, faces = texte(word, size, .0035, None, 1.35, 4)
            out = []
            for x, yy, z in verts:
                at = -(x0 - math.copysign(.085, x0)) + x if x0 > 0 else -x0 - .04 + x
                xx, h = t.de_x(abs(at), 3.90)
                q = Vector(car.above(t.sx.inv(xx), t.sy.inv(h + yy), z))
                out.append((math.copysign(q.x, at), q.y, q.z))
            a.ajouter("trunk.badge", (out, faces), "chrome", angle=math.radians(30))
        self.embleme("trunk.badge", repere(car.above(3, 5.08, .001), car.normal(3, 5.08), DOS), .040)

    def bouclier(self):
        """Bas de pare-chocs arrière : diffuseur, sortie d'échappement double, catadioptres, capteurs."""
        car, t, a = self.car, self.t, self.a
        part = "bumper_rear"
        for x in (.09, .235, .475):
            pts = []
            for tt in (1.10, 1.5, 1.9, 2.3, 2.62):
                xx, _ = t.de_x(x, tt)
                pts.append(Vector(car.surface(t.sx.inv(xx), tt)))
            deep = [q + Vector((0, -.032 * k, 0)) for q, k in zip(pts, (1, 1, .9, .55, .05))]
            ring = [*(q + Vector((0, .01, 0)) for q in pts), *deep[::-1]]
            left, right = ([q + Vector((d, 0, 0)) for q in ring] for d in (-.004, .004))
            a.ajouter(part, loft([left, right]), "laque", miroir=True)
        # Encadrement de la double sortie d'échappement, à gauche entre deux ailettes.
        xx, yy = t.de_x(.355, 1.76)
        c = arrondir([(xx - .098, yy - .050), (xx + .098, yy - .050), (xx + .098, yy + .050), (xx - .098, yy + .050)], .045, 6)
        rings = []
        for e, d in ((.006, -.002), (.006, .008), (0, .010), (-.004, -.004)):
            ring = [car.above(t.sx.inv(x), t.sy.inv(y), d) for x, y in dilater(c, e)]
            rings.append([(-x, y, z) for x, y, z in ring])
        a.ajouter(part, loft(rings, caps=False), "laque", orient=("vers", (0, -1, 0)))
        xx, yy = t.de_x(.68, 2.28)
        c = arrondir([(xx - .095, yy - .011), (xx + .085, yy - .011), (xx + .085, yy + .011), (xx - .095, yy + .011)], .008, 3)
        rings = [[car.above(t.sx.inv(x), t.sy.inv(y), d) for x, y in dilater(c, e)] for e, d in ((0, -.002), (0, .003), (-.003, .0045))]
        a.ajouter(part, loft(rings), "catadioptre", miroir=True)
        for u, v in ((2.42, 3.05), (2.78, 3.05)):
            self._pastille(part, u, v)
        # Seuil de chargement.
        path = [Vector(car.surface(u, 3.57)) + Vector((0, 0, .002)) for u in np.linspace(2.26, 3, 14)]
        a.ajouter(part, balayer(path, rond(.012, .003, 8, 3), up=(0, 0, 1)), "trim", miroir=True)
