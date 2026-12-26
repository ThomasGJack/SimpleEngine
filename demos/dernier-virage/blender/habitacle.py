"""Habitacles : planche, combiné à aiguilles, volant, console, sièges, garnitures, moquette.

Places du moteur : assises à x = ±0,40 m et y = -0,16 m, rangs tous les 0,90 m. Le volant et les
aiguilles sont des objets à part, origine sur leur axe, Z local vers le conducteur.
"""

import math

import numpy as np
from forme import T_GLASS, T_SILL, curve
from maille import (arrondir, balayer, boite, coiffe, deplacer, dilater, joindre, lisse, loft, plaque, repere, rond, texte, tour, tube)
from mathutils import Matrix, Vector

MIN, MAX = math.radians(210), math.radians(240)  # aiguille à zéro, puis course horaire

STYLES = {
    "orvane": {
        "moyeu": (-.4, .17, .715), "pente": 1.2, "rayon": .172, "oeil": (-.4, -.34, 1.07), "plancher": .165, "assise": .425,
        "planche": .785, "levre": .435, "vitesse": (320, 40, 10), "regime": (9000, 1000, 250, 7600), "cadran": .054, "ecart": .064,
        "dossier": (.30, .70), "pedales": 3,
    },
    "molosse": {
        "moyeu": (-.4, .12, .800), "pente": 1.16, "rayon": .182, "oeil": (-.4, -.34, 1.17), "plancher": .21, "assise": .475,
        "planche": .905, "levre": .37, "vitesse": (280, 40, 10), "regime": (8000, 1000, 250, 7000), "cadran": .056, "ecart": .072,
        "dossier": (.26, .60), "pedales": 2,
    },
    "lisiere": {
        "moyeu": (-.4, .20, .800), "pente": 1.14, "rayon": .180, "oeil": (-.4, -.34, 1.18), "plancher": .21, "assise": .49,
        "planche": .890, "levre": .465, "vitesse": (240, 30, 10), "regime": (8000, 1000, 250, 6500), "cadran": .055, "ecart": .070,
        "dossier": (.24, .60), "pedales": 2,
    },
}


def doux(x, a, b):
    """Passage progressif de 0 (en a) à 1 (en b)."""
    k = min(max((x - a) / (b - a), 0), 1)
    return k * k * (3 - 2 * k)


class Habitacle:
    GOBELETS = ((0, -.045), (0, -.125))  # porte-gobelets de la console, (x, y)

    def __init__(self, tole):
        self.t, self.car, self.a, self.s = tole, tole.car, tole.a, tole.car.s
        self.name = self.car.name
        self.c = STYLES[self.name]
        self.eye = Vector(self.c["oeil"])

    def tout(self):
        self.moquette()
        self.portieres()
        self.planche()
        self.combine()
        self.volant()
        self.console()
        self.ecran()
        self.pedales()
        for x in (.4, -.4):
            self.siege(x)
        if self.name != "orvane":
            self.banquette()
        self.ceintures()
        self.plafond()

    # --- Outils ---
    def paroi(self, y, z):
        """Demi-largeur extérieure de la caisse à cette place."""
        u, lo, hi = self.car.along(y), 1.2, T_GLASS
        if self.car.surface(u, hi)[2] <= z:
            return self.car.surface(u, hi)[0]
        for _ in range(26):
            mid = (lo + hi) / 2
            lo, hi = (mid, hi) if self.car.surface(u, mid)[2] < z else (lo, mid)
        return self.car.surface(u, lo)[0]

    def toit(self, y):
        """Hauteur du ciel de toit sur l'axe."""
        a, _, _, d = self.s["cabin"]
        return curve(self.car._roof(), min(max(self.car.f_de(y), a), d)) - .02

    def nappe(self, part, points, choix, orient, miroir=False, ferme=False, angle=math.radians(40)):
        """Grille de points répartie entre matières par `choix(i, j)` ; None : pas de face."""
        rows, cols, groups = len(points), len(points[0]), {}
        verts = [tuple(p) for row in points for p in row]
        for i in range(rows - 1):
            for j in range(cols if ferme else cols - 1):
                k = (j + 1) % cols
                mat = choix(i, j) if callable(choix) else choix
                if mat:
                    groups.setdefault(mat, []).append((i * cols + j, i * cols + k, (i + 1) * cols + k, (i + 1) * cols + j))
        if orient == "auto":  # sens commun à toute la surface, matières comprises
            p, c = np.array(verts), np.mean(verts, 0)
            total = sum(np.cross(p[f[1]] - p[f[0]], p[f[2]] - p[f[0]]) @ (p[f[0]] - c) for q in groups.values() for f in q)
            if total < 0:
                groups = {k: [f[::-1] for f in q] for k, q in groups.items()}
            orient = None
        for mat, faces in groups.items():
            self.a.ajouter(part, (verts, faces), mat, orient=orient, miroir=miroir, angle=angle)

    def boutons(self, m, n, pitch, size, mat="trim", part="interior", haut=.004):
        for k in range(n):
            self.a.ajouter(part, deplacer(boite(((k - (n - 1) / 2) * pitch, 0, haut / 2), (size[0], size[1], haut), .0015), m), mat)

    # --- Plancher, seuils, tablier ---
    def moquette(self):
        s, c, car = self.s, self.c, self.car
        z0, base = c["plancher"], s["wheelbase"] / 2
        arch = base - car.arch
        front = min(arch + .06, .95)
        rows_y = [(front + .02, .47), (front, .36), (front - .06, .20), (front - .16, .06), (front - .26, .0)]
        back = -.58 if self.name == "orvane" else -.86
        n = 7
        rows_y += [(front - .26 + (back - front + .26) * k / n, 0) for k in range(1, n + 1)]
        tunnel = .19
        rows = []
        for y, up in rows_y:
            z = z0 + up
            u = car.along(y)
            sill = car.surface(u, T_SILL)
            edge = min(self.paroi(y, sill[2] + .02) - .055, 9)
            wide = .52 if y > arch - .05 else min(edge - .10, .66)
            top = max(z0 + tunnel, z)
            out = [(wide + .03, z + .02), (edge - .03, sill[2] + .004), (edge, sill[2] + .012)] if y < arch - .05 else [(wide + .004, z + .03), (wide + .008, z0 + .40), (wide + .008, z0 + .62)]
            rows.append([(0, y, top), (.10, y, top - .006), (.145, y, top - .035), (.165, y, z + .025), (.19, y, z + .002), (.34, y, z), (wide, y, z),
                         *((x, y, max(zz, z)) for x, zz in out)])
        self.nappe("body.carpet", rows, "moquette", ("vers", (0, -.2, 1)), True)
        # Tablier : ferme l'habitacle vers le moteur.
        a0 = s["cabin"][0]
        yw = car.y_de(a0)
        wall = [[(x * .60, y, z) for x in (0, .5, .9)] + [(self.paroi(min(y, arch - .06), z) - .05 if y < arch - .05 else .56, y, z)]
                for y, z in ((front + .02, z0 + .40), (front + .02, z0 + .47), (max(yw, front - .3) + .01, c["planche"] - .12), (yw + .02, curve(s["belt"], a0) + .01))]
        self.nappe("body.carpet", wall, "well", ("vers", (0, -1, 0)), True)
        # Bavettes au pied des deux vitres : le bord du capot et celui du coffre restent cachés.
        d0, ts = s["cabin"][3], np.linspace(0, 5, 11)
        for steps, dy in ((((.0175, .0205), (.0150, .040), (.0010, .040)), .012), (((-.0270, .0205), (-.0245, .070), (-.0010, .045)), -.012)):
            rows = [[Vector(car.cabin((a0 if dy > 0 else d0) + df, t)) - Vector(car.cabin_normal((a0 if dy > 0 else d0) + df, t)) * deep for t in ts] for df, deep in steps]
            for row in rows:
                for p in row:
                    p.x = max(p.x, 0)
                row[-1].x = 0
            rows.append([p + Vector((0, dy, -.10 if dy > 0 else -.05)) for p in rows[-1]])
            self.nappe("body.carpet", rows, "joint", ("vers", (0, -dy, -.004)), True)
        # Tapis surpiqués.
        for x in (-.36, .36):
            yb, yt = .02, front - .27
            m = Matrix.Translation((x, (yb + yt) / 2, z0 + .0015))
            pts = arrondir([(-.155, -(yt - yb) / 2), (.155, -(yt - yb) / 2), (.155, (yt - yb) / 2), (-.155, (yt - yb) / 2)], .03, 4)
            self.a.ajouter("body.carpet", deplacer(plaque(pts, .007, chamfer=.003), m), "tableau")
            self.a.ajouter("body.carpet", deplacer(tube([(px, py, .0065) for px, py in dilater(pts, -.007)], .0018, 4, True), m), "surpiqure")
        if self.name == "orvane":
            self._plage()
        else:
            self._plage_arriere()

    def _plage(self):
        """Cloison et plage à bagages derrière les deux sièges."""
        s, c = self.s, self.c
        d = s["cabin"][3]
        end = self.car.y_de(d) + .04
        rows = []
        prof = [(-.575, c["plancher"]), (-.60, .42), (-.70, .70), (-.735, .745), (-.79, .76), (-1.05, .765), (-1.30, .785), (end, curve(s["deck"], d) - .055)]
        for y, z in prof:
            w = self.paroi(y, max(z, .32)) - (.065 if z > .5 else .10)
            rows.append([(x * w, y, z + (.012 if abs(x) in (.22, .55) and y < -.75 else 0)) for x in (0, .2, .22, .40, .53, .55, .8, 1)])
        self.nappe("interior", rows, lambda i, j: "bas" if i < 3 else "moquette", ("vers", (0, .5, 1)), True)
        for x in (.21, .54):  # sangles et rails de la plage
            self.a.ajouter("interior", tube([(x, y, z + .016) for y, z in prof[4:]], .005, 6), "satin", miroir=True)

    def _plage_arriere(self):
        s = self.s
        d = s["cabin"][3]
        end = self.car.y_de(d) + .04
        z1 = curve(s["deck"], d) - .05
        y0 = -1.44
        rows = [[(x * (self.paroi(y, z - .02) - .06), y, z) for x in (0, .5, .8, 1)] for y, z in ((y0, z1 - .05), (y0 - .03, z1 - .02), (end, z1))]
        self.nappe("interior", rows, "tableau", ("vers", (0, .2, 1)), True)
        # Passages de roue habillés, de part et d'autre de la banquette.
        axle, r, inner = -s["wheelbase"] / 2, self.car.arch + .030, .56 * s["width"] / 2 - .014
        arc = [(axle + r * math.cos(q), s["wheel"] + r * math.sin(q)) for q in np.linspace(-.35, 2.6, 18)]
        rows = [[(inner, y, z), (self.paroi(y, max(z, .35)) - .05, y, z)] for y, z in arc]
        self.nappe("interior", rows, "moquette", ("vers", (0, .4, 1)), True)
        self.a.ajouter("interior", ([(inner, y, z) for y, z in arc], [tuple(range(len(arc)))]), "moquette", orient=("vers", (-1, 0, 0)), miroir=True)
        rows = [[(x * .66, y, z) for x in (0, .5, 1)] for y, z in ((-.86, self.c["plancher"]), (-.875, self.c["plancher"] + .16))]
        self.nappe("interior", rows, "moquette", ("vers", (0, 1, 0)), True)

    # --- Garnitures ---
    def _garniture(self, part, y0, y1, bras, cols=17):
        """Panneau sculpté qui suit la tôle de y0 (avant) à y1 (arrière)."""
        car = self.car
        rows = 21
        pts = []
        for i in range(cols + 1):
            k = i / cols
            y = y0 + (y1 - y0) * k
            u = car.along(y)
            low, high = car.surface(u, T_SILL + .06)[2], car.surface(u, T_GLASS)[2] - .004
            edge = min(doux(k, 0, .06), doux(1 - k, 0, .06))
            arm = doux(k, .22, .40) * doux(1 - k, .02, .10) * bras
            pocket = doux(k, .05, .16) * doux(1 - k, .08, .2) * bras
            row = []
            for j in range(rows):
                v = j / (rows - 1)
                z = low + (high - low) * v
                deep = .050 + .012 * doux(v, .02, .10) * edge
                deep += .030 * pocket * doux(v, .05, .09) * (1 - doux(v, .27, .33))
                deep += .052 * arm * doux(v, .48, .60) * (1 - doux(v, .625, .665))
                deep += .012 * edge * doux(v, .78, .86) * (1 - .55 * doux(v, .93, 1.0))
                x = self.paroi(y, z) - (.041 + (deep - .041) * max(edge, .15))
                if v > .93:  # le bord haut file vers la vitre
                    x += .012 * doux(v, .93, 1)
                row.append((x, y, z))
            pts.append(row)

        def choix(i, j):
            v = (j + .5) / (rows - 1)
            if v > .80:
                return "tableau"
            if .70 < v < .765 and 1 <= i < cols - 1:
                return "deco"
            if .33 < v < .47 and 1 <= i < cols - 1:
                return "insert"
            return "seat" if v > .47 else "bas"

        self.nappe(part, pts, choix, ("vers", (-1, 0, 0)))
        return pts

    def portieres(self):
        car, a = self.car, self.a
        for k, (u0, u1) in enumerate(car.doors):
            part = ("door_f*", "door_r*")[k] + ".panel"
            y0, y1 = (car.y_de(u - 1) - e for u, e in ((u0, .008), (u1, -.008)))
            pts = self._garniture(part, y0, y1, 1)
            cols, at = len(pts) - 1, lambda i, j, d=0: Vector(pts[i][j]) + Vector((-d, 0, 0))
            seam = [at(i, 16, .001) for i in range(1, cols)]
            a.ajouter(part, tube(seam, .0013, 4), "surpiqure")
            # Poignée d'ouverture dans son creux, tirette chromée.
            c = at(int(cols * .34), 15, .002)
            m = repere(c, (-1, 0, .12), (0, -1, 0))
            a.ajouter(part, deplacer(plaque(arrondir([(-.058, -.017), (.058, -.017), (.058, .017), (-.058, .017)], .016, 4), .004, chamfer=.002), m), "laque")
            a.ajouter(part, deplacer(tube(lisse([(-.040, 0, .003), (-.028, 0, .013), (.020, 0, .017), (.044, 0, .014)], 4), .0052, 8), m), "satin")
            # Commandes de vitres sur l'accoudoir.
            arm = at(int(cols * .50), 12)
            self.leve_vitres(part, k, arm)
            # Haut-parleur : bague et grille bombée.
            f = int(cols * .15)
            c = at(f, 6, .001)
            n = -(at(f + 2, 6) - at(f - 1, 6)).cross(at(f, 8) - at(f, 4)).normalized()
            n = n if n.x < 0 else -n
            m = repere(c, n, (0, -1, 0))
            r = .066 if k == 0 else .05
            a.ajouter(part, deplacer(tour([(r, -.012), (r, .006), (r * .93, .0085), (r * .88, .005)], 28), m), "satin" if self.name != "orvane" else "laque", orient="auto")
            a.ajouter(part, deplacer(tour([(0, .010), (r * .5, .0085), (r * .89, .0045)], 28), m), "trim", orient=("vers", n))
            for ring in (.3, .6):
                a.ajouter(part, deplacer(tour([(r * ring, .0095 - .004 * ring**2), (r * ring + .0022, .0105 - .004 * ring**2), (r * ring + .0044, .0092 - .004 * ring**2)], 22), m),
                          "laque", orient=("vers", n))
        # Joues fixes : pied avant, puis panneau derrière la dernière portière.
        first = car.y_de(car.doors[0][0] - 1)
        arch = self.s["wheelbase"] / 2 - car.arch
        self._garniture("interior", min(arch - .03, first + .28), first - .004, 0, cols=4)
        last = car.y_de(car.doors[-1][1] - 1)
        end = -arch + .03
        if last - end > .06:
            self._garniture("interior", last + .004, end, 0, cols=6)
        # Au-dessus du passage de roue arrière.
        rows = []
        low = self.s["wheel"] + car.arch + .015
        stop = car.y_de(self.s["cabin"][3]) + .10
        for k in range(7):
            y = end + .004 + (stop - end) * k / 6
            high = car.surface(car.along(y), T_GLASS)[2] - .004
            z0 = min(low, high - .03)
            rows.append([(self.paroi(y, z0 + (high - z0) * v) - .06 + .015 * doux(v, .8, 1), y, z0 + (high - z0) * v) for v in np.linspace(0, 1, 6)])
        self.nappe("interior", rows, lambda i, j: "tableau" if j > 2 else "bas", ("vers", (-1, 0, 0)), True)

    def leve_vitres(self, part, k, arm):
        """Commandes de vitres de la portière k (0 à l'avant), posées sur l'accoudoir."""
        for q in range(2 if k == 0 else 1):
            self.a.ajouter(part, boite((arm.x + .024, arm.y - .040 * q, arm.z + .012), (.022, .028, .010), .003), "trim")

    # --- Planche de bord ---
    def _sous_vitre(self, xi):
        """Hauteur du bord avant : la planche monte se glisser sous le pare-brise."""
        car, f = self.car, self.s["cabin"][0] + .004
        x = abs(xi) * (car.cabin(f, 0)[0] + .03)
        lo, hi = 0.0, 5.0
        for _ in range(24):
            mid = (lo + hi) / 2
            lo, hi = (mid, hi) if car.cabin(f, mid)[0] > x else (lo, mid)
        return max(car.cabin(f, lo)[2] - .024, self.c["planche"] - .05)

    def _profil(self, xi):
        """Coupe de la planche à la place xi (-1 à 1) : liste (y, z), de la vitre aux genoux."""
        c, s = self.c, self.s
        zt, yl = c["planche"], c["levre"]
        yf = self.car.y_de(s["cabin"][0]) - .015
        side = abs(xi) ** 3
        zt -= .035 * side
        yl += .03 * abs(xi) ** 2 + .03 * side
        q = 1.0 if self.name != "lisiere" else .85
        return [(yf, self._sous_vitre(xi)), ((yf + yl) / 2 + .06, zt + .004), (yl + .05, zt), (yl + .008, zt - .010), (yl, zt - .030), (yl + .016, zt - .058 * q),
                (yl + .020, zt - .066 * q), (yl + .016, zt - .118 * q), (yl + .012, zt - .126 * q), (yl - .004, zt - .150 * q), (yl + .010, zt - .21), (yl + .07, zt - .28), (yl + .17, zt - .33)]

    def _point_planche(self, xi, k, lift=0.0):
        """Point de la planche ; k suit le profil (indices décimaux)."""
        prof = [Vector((0, *p)) for p in self._profil(xi)]
        i = min(int(k), len(prof) - 2)
        p = prof[i].lerp(prof[i + 1], k - i)
        d = prof[i + 1] - prof[i]
        n = Vector((0, d.z, -d.y)).normalized()
        n = -n if n.y > 0 and k > 2 or n.z < 0 and k <= 2 else n
        x = xi * (self.paroi(min(p.y, self.arriere_aile), p.z) - .070)
        return Vector((x, p.y, p.z)) + n * lift

    @property
    def arriere_aile(self):
        return self.s["wheelbase"] / 2 - self.car.arch - .06

    def planche(self):
        a, name = self.a, self.name
        cols = 26
        rows = []
        for i in range(cols + 1):
            xi = -1 + 2 * i / cols
            prof = self._profil(xi)
            pts = [Vector((0, *p)) for p in prof]
            smooth = lisse(pts[:6], 3)[:-1] + pts[5:9] + lisse(pts[8:], 3)[1:]
            rows.append([(xi * (self.paroi(min(p.y, self.arriere_aile), p.z) - .070), p.y, p.z) for p in smooth])
        self.nappe("interior", rows, lambda i, j: "deco" if j == 16 else "seat" if j > 19 and name != "orvane" else "tableau",
                   ("vers", (0, -1, .6)))
        # Surpiqûre double le long de la lèvre.
        for k in (2.55, 2.95):
            a.ajouter("interior", tube([self._point_planche(xi, k, .0012) for xi in np.linspace(-.97, .97, 31)], .0012, 4), "surpiqure")
        for k in (5.95, 7.10):
            a.ajouter("interior", tube([self._point_planche(xi, k, .0010) for xi in np.linspace(-.985, .985, 25)], .0016, 5), "satin")
        # Boîte à gants : jour, puis poignée.
        g = [self._point_planche(xi, k, .0010) for xi, k in [(.30, 8.7), (.86, 8.7), (.86, 10.6), (.30, 10.6)]]
        line = []
        for p, q in zip(g, g[1:] + g[:1]):
            line += [p.lerp(q, k / 6) for k in range(6)]
        line = [self._coller(p) for p in line]
        a.ajouter("interior", tube(line, .0016, 4, True), "joint")
        p = self._point_planche(.58, 9.0, .002)
        a.ajouter("interior", boite(p, (.070, .010, .013), .004), "satin")
        # Aérateurs.
        zc = 6.65
        for xi in (-.89, .89):
            self.aerateur(self._point_planche(xi, zc, .004), (-.25 * xi, -1, .10), .042, .033)
        if name == "molosse":
            for x in (-.105, 0, .105):
                self.aerateur(self._au_centre(x, zc, .004), (0, -1, .1), .041, .041)
        elif name == "orvane":
            for x in (-.075, .075):
                self.aerateur(self._au_centre(x, zc, .004), (0, -1, .1), .052, .027)
        else:
            for x in (-.10, .10):
                self.aerateur(self._au_centre(x, zc, .004), (0, -1, .1), .088, .021, 7)
        # Dégivrage au pied du pare-brise.
        for x in (-.36, .36):
            y, z = [(p[0], p[1]) for p in self._profil(0)][0]
            for q in range(3):
                a.ajouter("interior", boite((x, y - .05 - .014 * q, self.c["planche"] - .004), (.42, .006, .006), .002), "laque")

    def _au_centre(self, x, k, lift):
        p = self._point_planche(0, k, lift)
        return Vector((x, p.y, p.z))

    def _coller(self, p):
        """Ramène un point sur la face basse de la planche, à 1 mm."""
        w = self.paroi(min(p.y, self.arriere_aile), p.z) - .070
        xi = p.x / w
        best = min((self._point_planche(xi, 8 + k * .05, .0010) for k in range(70)), key=lambda q: abs(q.z - p.z))
        return Vector((p.x, best.y, best.z))

    def aerateur(self, place, normal, rx, ry, power=None):
        """Bouche d'air creuse : bague satinée, fond noir, volets."""
        a = self.a
        power = power or (2 if abs(rx - ry) < .001 else 4.5)
        m = repere(place, normal, (1, 0, 0))
        n = 28

        def ring(k, z):
            e = (k - 1) * min(rx, ry)
            return [(x, y, z) for x, y in rond(rx + e, ry + e, n, power)]

        a.ajouter("interior", deplacer(loft([ring(1.16, -.012), ring(1.16, .002), ring(1.10, .006), ring(1.0, .005), ring(.96, .0)], False), m), "satin", orient="auto")
        a.ajouter("interior", deplacer(loft([ring(.965, .001), ring(.93, -.022)], False), m), "laque", orient=("dedans", m @ Vector((0, 0, -.011))))
        v = [Vector(p) for p in ring(.94, -.020)]
        a.ajouter("interior", deplacer((v, [tuple(range(n))]), m), "well", orient=("vers", normal))
        for q in range(-2, 3):
            y = ry * .36 * q
            half = rx * .95 * (1 - (abs(y) / ry) ** power) ** (1 / power)
            a.ajouter("interior", deplacer(boite((0, y, -.004), (half * 2, .0016, .012), 0, (.35, 0, 0)), m), "trim")
        a.ajouter("interior", deplacer(boite((0, 0, .001), (.010, ry * .5, .008), .002), m), "satin")

    # --- Combiné ---
    def _repere_cadrans(self):
        """Plan des cadrans : dans l'axe de l'œil, par le haut du volant."""
        c = self.c
        hub, tilt = Vector(c["moyeu"]), c["pente"]
        up = Vector((0, math.cos(tilt), math.sin(tilt)))
        eye = self.eye
        d = hub + up * (c["rayon"] * .60) - eye
        y = c["levre"] - .022
        center = eye + d * ((y - eye.y) / d.y)
        return repere(center, (0, *(eye - center).yz), (1, 0, 0))

    def combine(self):
        c, a, name = self.c, self.a, self.name
        m = self._repere_cadrans()
        r, gap = c["cadran"], c["ecart"]
        # Casquette : visière qui avance en haut, puits noir, dos noyé dans la planche.
        if name == "molosse":
            shapes = [(-gap, r + .010, r + .010, 2), (gap, r + .010, r + .010, 2)]
        else:
            shapes = [(0, gap + r + .016, r + .014, 3.4 if name == "orvane" else 5)]
        for cx, rx, ry, power in shapes:
            n = 34 if len(shapes) > 1 else 48

            def ring(e, z0, z1, cx=cx, rx=rx, ry=ry, power=power, n=n):
                return [(cx + x, y, z0 + (z1 - z0) * doux(y / ry, -.7, .9)) for x, y in rond(rx + e, ry + e, n, power)]

            inner = loft([ring(0, -.003, -.003), ring(.003, .034, .078)], False)
            a.ajouter("interior", deplacer(inner, m), "trim", orient=("dedans", m @ Vector((cx, 0, .03))))
            outer = loft([ring(.003, .034, .078), ring(.007, .037, .082), ring(.012, .033, .077), ring(.020, -.03, -.01), ring(.022, -.09, -.09)], False)
            a.ajouter("interior", deplacer(outer, m), "deco" if name == "molosse" else "tableau", orient="auto")
            back = [(x, y, z) for x, y, z in ring(.001, -.002, -.002)]
            a.ajouter("interior", deplacer((back, [tuple(range(n))]), m), "cadran", orient=("vers", m.to_3x3().col[2]))
            stitch = [Vector(p) for p in ring(.0125, .024, .066)]
            a.ajouter("interior", deplacer(tube(stitch, .0012, 4, True), m), "surpiqure")
        top, step, minor = c["vitesse"]
        self._cadran(m @ Matrix.Translation((-gap, 0, 0)), r, top, step, minor, 1, None, f"interior.needle_speed_{top}", "km/h", "fuel")
        top, step, minor, red = c["regime"]
        self._cadran(m @ Matrix.Translation((gap, 0, 0)), r, top, step, minor, 1000, red, f"interior.needle_rpm_{top}", "×1000", "temp")
        # Témoins et rapport engagé, entre les cadrans.
        if name != "molosse" and not c.get("afficheur"):
            a.ajouter("interior.dial", deplacer(texte("D" if c["pedales"] == 2 else "N", .013, 0, None, 1, 2), m @ Matrix.Translation((0, .034, .0008))), "accent",
                      orient=("vers", m.to_3x3().col[2]))

    def _trait(self, m, r0, r1, angle, wide, mat, z=.0008):
        d, p = Vector((math.cos(angle), math.sin(angle), 0)), Vector((-math.sin(angle), math.cos(angle), 0))
        verts = [d * r0 - p * wide / 2, d * r1 - p * wide / 2, d * r1 + p * wide / 2, d * r0 + p * wide / 2]
        return deplacer(([v + Vector((0, 0, z)) for v in verts], [(0, 1, 2, 3)]), m), mat

    def _cadran(self, m, r, top, step, minor, unit, red, needle, label, small):
        a, up = self.a, m.to_3x3().col[2]
        lit = {}
        ring = tour([(r + .001, 0), (r + .0015, .004), (r + .004, .005), (r + .006, .002), (r + .006, -.001)], 40)
        a.ajouter("interior", deplacer(ring, m), "satin" if self.name != "molosse" else "chrome", orient="auto")

        def pose(mesh, mat):
            lit[mat] = joindre(lit.get(mat, ([], [])), mesh)

        for k in range(round(top / minor) + 1):
            v = k * minor
            angle = MIN - MAX * v / top
            major, middle = v % step == 0, v % (step // 2) == 0
            hot = red is not None and v >= red
            pose(*self._trait(m, r * (.84 if major else .895 if middle else .92), r * .975, angle, .0016 if major else .0008, "rouge" if hot else "chiffre"))
            if major:
                size = r * (.21 if unit == 1 else .27)
                p = Vector((math.cos(angle), math.sin(angle), 0)) * r * (.665 if unit == 1 else .69)
                pose(deplacer(texte(str(v // unit), size, 0, None, .95, 2), m @ Matrix.Translation(p + Vector((0, 0, .0008)))), "rouge" if hot else "chiffre")
        if red is not None:
            a0, a1 = MIN - MAX * red / top, MIN - MAX
            arc = [[Vector((math.cos(q), math.sin(q), 0)) * rr + Vector((0, 0, .0005)) for rr in (r * .985, r * 1.0)] for q in np.linspace(a0, a1, 12)]
            pose(deplacer(loft(arc, False, False), m), "rouge")
        pose(deplacer(texte(label, r * .115, 0, None, 1.05, 1), m @ Matrix.Translation((0, r * .34, .0008))), "chiffre")
        # Petite jauge dans le creux du bas : 0 à 90°, de gauche à droite.
        g = m @ Matrix.Translation((0, -r * .80, 0))
        s = r * .36
        for k in range(5):
            q = math.radians(135 - 22.5 * k)
            hot = k == (0 if small == "fuel" else 4)
            pose(*self._trait(g, s * .80, s, q, .0011 if k % 2 == 0 else .0007, "rouge" if hot else "chiffre"))
        for word, x in (("0", -1), ("1", 1)) if small == "fuel" else (("C", -1), ("H", 1)):
            pose(deplacer(texte(word, r * .13, 0, None, 1, 1), g @ Matrix.Translation((x * s * .98, s * .52, .0008))), "chiffre")
        for mat, mesh in lit.items():
            a.ajouter("interior.dial", mesh, mat, orient=("vers", up))
        self._aiguille(f"interior.needle_{small}", g @ Matrix.Translation((0, 0, .0022)), s * .92, math.radians(135), .0016, .0032)
        self._aiguille(needle, m @ Matrix.Translation((0, 0, .0045)), r * .90, MIN, .0026, .0085)

    def _aiguille(self, part, m, length, angle, wide, cap):
        """Aiguille dessinée à zéro ; origine sur son axe."""
        a = self.a
        a.poser(part, matrix=m)
        d, p = Vector((math.cos(angle), math.sin(angle), 0)), Vector((-math.sin(angle), math.cos(angle), 0))
        sections = []
        for k, w in ((-.16, 1.0), (0, 1.0), (.75, .55), (1, .25)):
            c = d * length * k
            sections.append([c - p * wide * w / 2, c - p * wide * w / 2 + Vector((0, 0, .0010)), c + p * wide * w / 2 + Vector((0, 0, .0010)), c + p * wide * w / 2])
        a.ajouter(part, deplacer(loft(sections), m), "accent")
        a.ajouter(part, deplacer(tour([(0, cap * .36), (cap * .75, cap * .32), (cap, cap * .1), (cap, -.0008)], 16), m), "laque", orient=("vers", m.to_3x3().col[2]))

    # --- Volant ---
    def volant(self):
        a, c, name, part = self.a, self.c, self.name, "interior.steering_wheel"
        m = Matrix.Translation(c["moyeu"]) @ Matrix.Rotation(c["pente"], 4, "X")
        a.poser(part, matrix=m)
        R = c["rayon"]

        def jante(q, k=1.0):
            x, y = R * k * math.cos(q), R * k * math.sin(q)
            if name == "orvane":  # méplat en bas
                floor = -R * .84 * k
                if y < floor * .86:
                    y = floor * .86 + (y - floor * .86) * .22
            return Vector((x, y, 0))

        n = 56
        path = [jante(2 * math.pi * i / n) for i in range(n)]
        # Boudins à neuf heures quart.
        def gros(k):
            q = 2 * math.pi * k * (n - 1) / n
            return 1 + .10 * math.exp(-((math.sin(q) - .28) / .22) ** 2)
        a.ajouter(part, deplacer(balayer(path, rond(.0150, .0168, 12, 2.2), closed=True, caps=False, scale=gros), m), "tableau" if name != "molosse" else "seat")
        inner = [jante(2 * math.pi * i / n, 1 - .0152 / R) + Vector((0, 0, .002)) for i in range(n)]
        a.ajouter(part, deplacer(tube(inner, .0015, 4, True), m), "surpiqure")
        if name == "orvane":  # repère de ligne droite
            top = [jante(math.pi / 2 + q) for q in np.linspace(-.045, .045, 4)]
            a.ajouter(part, deplacer(balayer(top, rond(.0156, .0174, 12, 2.2)), m), "ceinture")
        rays = {"orvane": (8, 172, 250, 290), "molosse": (0, 180, 270), "lisiere": (2, 178, 236, 304)}[name]
        mat = {"orvane": "deco", "molosse": "deco", "lisiere": "satin"}[name]
        for deg in rays:
            q = math.radians(deg)
            flat = deg < 20 or 160 < deg < 200
            end = jante(q, .975)
            d = end.normalized()
            p = Vector((-d.y, d.x, 0))
            wide = (.021 if flat else .010) if name != "molosse" else .019
            sections = []
            for k in np.linspace(0, 1, 6):
                at = d * .036 + (end - d * .036) * k
                w = wide * (1.15 - .75 * k + .70 * k * k)
                z = -.012 * (1 - k) ** 2 - .001
                sections.append([at + p * x * w + Vector((0, 0, z + y)) for x, y in ((-1, -.005), (-1, .001), (-.8, .004), (.8, .004), (1, .001), (1, -.005))])
            a.ajouter(part, deplacer(loft(sections), m), mat)
            if name == "molosse":
                for k in (.38, .56, .74):  # allégements
                    at = d * .036 + (end - d * .036) * k + Vector((0, 0, .0036 - .012 * (1 - k) ** 2 + .0016))
                    disc = tour([(0, .0), (.0065 - .001 * abs(k - .5), 0)], 14)
                    a.ajouter(part, deplacer(disc, m @ Matrix.Translation(at)), "well", orient=("vers", m.to_3x3().col[2]))
            elif flat:
                for k in (-1, 0, 1):
                    at = d * .082 + d * .016 * k + Vector((0, 0, .0035))
                    a.ajouter(part, deplacer(boite(at, (.013, .016, .005), .002), m), "laque")
        # Moyeu bombé et emblème.
        hub = {"orvane": rond(.052, .047, 30, 3.0), "molosse": rond(.050, .050, 30, 2), "lisiere": rond(.060, .044, 30, 3.6)}[name]
        rings = [[(x * k, y * k, z) for x, y in hub] for k, z in ((.86, -.030), (1.0, -.014), (1.0, .004), (.95, .011), (.75, .0155), (.4, .018))]
        a.ajouter(part, deplacer(loft(rings), m), "tableau")
        ring = [(x * .985, y * .985, .0065) for x, y in hub]
        a.ajouter(part, deplacer(tube([Vector(p) for p in ring], .0011, 4, True), m), "surpiqure" if name != "molosse" else "chrome")
        self.embleme_volant(part, m @ Matrix.Translation((0, 0, .0172)))
        a.ajouter(part, deplacer(tour([(.030, -.012), (.034, -.06), (.034, -.07), (0, -.07)], 20), m), "trim", orient="auto")
        if name == "orvane":  # palettes en carbone
            for s in (-1, 1):
                pts = arrondir([(s * .058, -.018), (s * .108, -.006), (s * .118, .058), (s * .100, .066), (s * .060, .030)], .010, 4)
                a.ajouter(part, deplacer(plaque(pts, .0035, chamfer=.001), m @ Matrix.Translation((0, 0, -.034))), "deco")
        # Colonne, puis commodos.
        d = (m.to_3x3() @ Vector((0, 0, -1))).normalized()
        hub0 = Vector(c["moyeu"])
        sections = []
        for k, rx, ry in ((.045, .034, .032), (.055, .046, .042), (.12, .052, .050), (.26, .058, .060)):
            g = repere(hub0 + d * k, -d, (1, 0, 0))
            sections.append([g @ Vector((x, y, 0)) for x, y in rond(rx, ry, 18, 3)])
        a.ajouter("interior", loft(sections), "trim")
        self.commodos(hub0 + d * .085, d)

    def commodos(self, root, axis):
        """Manettes de part et d'autre de la colonne, d'axe `axis`."""
        for s in (-1, 1):
            path = [root + Vector((s * .04, 0, 0)), root + Vector((s * .085, -.004, .008)), root + Vector((s * .150, -.012, .022))]
            self.a.ajouter("interior", tube(lisse(path, 4), .0062, 8, scale=lambda k: .8 + .45 * k), "trim")

    def embleme_volant(self, part, m):
        from exterieur import Exterieur
        Exterieur(self.t).embleme(part, m, .0145)

    # --- Console centrale ---
    def console(self):
        a, c, name = self.a, self.c, self.name
        z0, zt, yl = c["plancher"], c["planche"], c["levre"]
        seat = c["assise"]
        front = zt - .30 if name != "molosse" else zt - .34
        rail = [(yl + .10, front + .05, .120), (yl + .02, front + .02, .118), (yl - .07, front - .055, .112), (yl - .18, seat + .055, .104), (.05, seat + .035, .100),
                (-.14, seat + .035, .098), (-.17, seat + .040, .098)]
        rail = [r for i, r in enumerate(rail) if i == 0 or r[0] < rail[i - 1][0] - .004]
        rows = []
        for y, z, w in rail:
            rows.append([(x * w, y, z + q) for x, q in ((0, 0), (.62, 0), (.80, .002), (.92, -.002), (1.0, -.018), (1.04, -.06))] + [(w * 1.06, y, z0 + .10), (w * 1.12, y, z0 + .01)])
        self.nappe("interior", rows, lambda i, j: "deco" if j == 0 else "laque" if j == 1 else "tableau" if j < 5 else "bas", ("vers", (.2, -.1, 1)), True)
        a.ajouter("interior", tube([Vector((w * .84, y, z + .0025)) for y, z, w in rail], .0012, 4), "surpiqure", miroir=True)
        # Accoudoir.
        ys, zc = [-.165, -.18, -.24, -.36, -.44, -.47], seat + .105
        rows = []
        for y, k in zip(ys, (.0, .75, 1, 1, .92, .5)):
            rows.append([(x * .098, y, zc - .055 + (.055 + q) * k) for x, q in ((0, .006), (.5, .005), (.85, -.002), (1, -.018), (1.0, -.055))])
        self.nappe("interior", rows, "seat", (0, -.32, zc - .06), True)
        a.ajouter("interior", tube([Vector((.045, y, zc + .0062)) for y in (-.20, -.28, -.36, -.43)], .0012, 4), "surpiqure", miroir=True)
        for x in (-1, 1):
            a.ajouter("interior", ([(x * .099, -.165, z0), (x * .099, -.48, z0), (x * .099, -.48, zc - .045), (x * .099, -.165, zc - .045)], [(0, 1, 2, 3)]), "bas", orient=("vers", (x, 0, 0)))
        a.ajouter("interior", ([(-.099, -.165, z0), (.099, -.165, z0), (.099, -.165, zc - .045), (-.099, -.165, zc - .045)], [(0, 1, 2, 3)]), "bas", orient=("vers", (0, 1, 0)))
        a.ajouter("interior", ([(-.099, -.48, z0), (.099, -.48, z0), (.099, -.48, zc - .045), (-.099, -.48, zc - .045)], [(0, 1, 2, 3)]), "bas", orient=("vers", (0, -1, 0)))
        a.ajouter("interior", ([(-.099, -.47, zc - .03), (.099, -.47, zc - .03), (.099, -.48, zc - .045), (-.099, -.48, zc - .045)], [(0, 1, 2, 3)]), "bas", orient=("vers", (0, -1, 1)))
        # Porte-gobelets : anneaux et fonds sombres.
        top = seat + .035
        for x, y in self.GOBELETS:
            m = Matrix.Translation((x, y, top + .0006))
            a.ajouter("interior", deplacer(tour([(.0335, -.001), (.034, .003), (.037, .0036), (.0385, 0)], 26), m), "satin", orient="auto")
            a.ajouter("interior", deplacer(tour([(0, .0004), (.034, .0004)], 26), m), "well", orient=("vers", (0, 0, 1)))
        self._levier(Vector((0, .075, top + .002)))

    def _levier(self, p):
        a, name = self.a, self.name
        lean = Vector((-.015, -.045, 1)).normalized()
        if name == "lisiere":  # molette
            m = repere(p, (0, -.10, 1), (1, 0, 0))
            a.ajouter("interior", deplacer(tour([(.047, -.004), (.047, .002), (.044, .004), (.036, .004)], 36), m), "laque", orient="auto")
            a.ajouter("interior.dial", deplacer(tour([(.0385, .0044), (.0400, .0044)], 36), m), "accent", orient=("vers", (0, 0, 1)))
            knob = [[(x * (1 if k % 2 else .965), y * (1 if k % 2 else .965), z) for k, (x, y) in enumerate(rond(r, r, 48))] for r, z in ((.033, .002), (.032, .030))]
            a.ajouter("interior", deplacer(loft(knob, False), m), "satin", angle=math.radians(12))
            a.ajouter("interior", deplacer(tour([(0, .031), (.026, .031), (.030, .033), (.032, .030)], 36), m), "laque", orient=("vers", (0, 0, 1)))
            for k, word in enumerate("PRND"):
                q = math.radians(150 - 40 * k)
                a.ajouter("interior.dial", deplacer(texte(word, .008, 0, None, 1, 2), m @ Matrix.Translation((.054 * math.cos(q), .054 * math.sin(q), .0012))), "chiffre", orient=("vers", (0, 0, 1)))
            return
        # Soufflet, tige et pommeau.
        folds = []
        for k in range(7):
            r = .044 - .033 * (k / 6) ** .7 + (.003 if k % 2 else 0)
            at = p + lean * .055 * k / 6
            folds.append([at + Vector((x, y, 0)) for x, y in rond(r, r * 1.15, 18, 3)])
        a.ajouter("interior", loft(folds), "seat")
        frame = [p + Vector((x, y, .001)) for x, y in rond(.048, .055, 28, 3.4)]
        a.ajouter("interior", tube(frame, .0032, 6, True), "satin")
        if name == "orvane":
            a.ajouter("interior", tube([p + lean * .04, p + lean * .115], .0062, 12), "satin")
            m = repere(p + lean * .128, lean)
            ball = [(.024 * math.sin(q), -.024 * math.cos(q)) for q in np.linspace(.25, math.pi, 12)]
            a.ajouter("interior", deplacer(tour(ball, 22), m), "satin", orient="auto")
            a.ajouter("interior", deplacer(tour([(0, .0244), (.0095, .0238), (.0105, .0218)], 18), m), "laque", orient=("vers", lean))
            for x in (-.004, 0, .004):
                a.ajouter("interior", deplacer(boite((x, 0, .0247), (.0008, .0095, .0008), 0), m), "surpiqure")
            a.ajouter("interior", deplacer(boite((0, 0, .0247), (.0085, .0008, .0008), 0), m), "surpiqure")
        else:
            a.ajouter("interior", tube([p + lean * .04, p + lean * .125], .0075, 12), "chrome")
            top = p + lean * .135
            bar = [top + Vector((x, 0, .004 - 1.5 * x * x)) for x in np.linspace(-.046, .046, 9)]
            a.ajouter("interior", balayer(bar, rond(.0135, .0115, 14, 2.4), up=(0, 0, 1)), "seat")
            for x in (-.047, .047):
                m = repere(top + Vector((x, 0, .001)), (x, 0, 0), (0, 1, 0))
                a.ajouter("interior", deplacer(tour([(0, .006), (.009, .0045), (.0142, 0), (.0142, -.004)], 16), m), "chrome", orient="auto")

    # --- Écran central et climatisation ---
    def ecran(self):
        a, c, name = self.a, self.c, self.name
        zt, yl = c["planche"], c["levre"]
        if name == "lisiere":
            center, normal, w, h = Vector((0, yl - .012, zt + .030)), Vector((-.10, -1, .22)), .30, .150
        elif name == "orvane":
            center, normal, w, h = Vector((0, yl - .024, zt - .197)), Vector((-.10, -1, .38)), .20, .100
        else:
            center, normal, w, h = Vector((0, yl - .020, zt - .208)), Vector((-.08, -1, .28)), .19, .095
        m = repere(center, normal, (1, 0, 0))
        box = arrondir([(-w / 2 - .009, -h / 2 - .009), (w / 2 + .009, -h / 2 - .009), (w / 2 + .009, h / 2 + .009), (-w / 2 - .009, h / 2 + .009)], .010, 4)
        a.ajouter("interior", deplacer(plaque(box, .012, chamfer=.002), m @ Matrix.Translation((0, 0, -.012))), "laque")
        rim = [Vector((x, y, -.003)) for x, y in dilater(box, .0008)]
        a.ajouter("interior", deplacer(tube(rim, .0016, 5, True), m), "satin")
        verts = [m @ Vector((x * w / 2, y * h / 2, .0008)) for x, y in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        a.ajouter("interior.dial", (verts, [(0, 1, 2, 3)]), "ecran", orient=None, uv=[(0, 0), (1, 0), (1, 1), (0, 1)])
        if name == "lisiere":
            a.ajouter("interior", boite((0, yl + .012, zt - .03), (.10, .04, .10), .012), "laque")
        else:  # platine qui porte l'écran
            back = [m @ Vector((x, y, -.012)) for x, y in dilater(box, .010)]
            deep = [Vector((p.x * 1.05, yl + .06, p.z + .004)) for p in back]
            a.ajouter("interior", loft([deep, back]), "tableau")
        # Molettes et touches de climatisation.
        low = zt - .182 if name == "lisiere" else center.z - h / 2 - .042
        face = Vector((0, yl - .010 if name == "lisiere" else yl - .030, low))
        n = Vector((0, -1, .45))
        g = repere(face, n, (1, 0, 0))
        wide = .125
        base = arrondir([(-wide, -.023), (wide, -.023), (wide, .023), (-wide, .023)], .010, 4)
        a.ajouter("interior", deplacer(plaque(base, .035, chamfer=.002), g @ Matrix.Translation((0, 0, -.035))), "laque" if name != "molosse" else "deco")
        for x in (-.088, 0, .088) if name == "molosse" else (-.098, .098):
            k = g @ Matrix.Translation((x, 0, .0))
            a.ajouter("interior", deplacer(tour([(0, .017), (.0125, .017), (.0142, .0155), (.0148, .001)], 24), k), "satin", orient=("vers", n))
            a.ajouter("interior.dial", deplacer(boite((0, .008, .0172), (.0015, .007, .0006), 0), k), "accent")
            a.ajouter("interior.dial", deplacer(tour([(.0178, .0006), (.0188, .0006)], 28, (math.radians(-30), math.radians(210))), k), "chiffre", orient=("vers", n))
        if name != "molosse":
            for k in range(5):
                a.ajouter("interior", deplacer(boite((-.060 + .030 * k, 0, .001), (.024, .016, .005), .002), g), "trim")
                a.ajouter("interior.dial", deplacer(boite((-.060 + .030 * k, .0035, .0036), (.009, .0012, .0006), 0), g), "chiffre" if k != 2 else "rouge")
        else:
            for x in (-.044, .044):  # basculeurs
                for dx in (-.013, .013):
                    a.ajouter("interior", deplacer(boite((x + dx, 0, .006), (.010, .020, .012), .003, (.3, 0, 0)), g), "chrome")

    def pedales(self):
        a, c, car = self.a, self.c, self.car
        front = min(self.s["wheelbase"] / 2 - car.arch + .06, .95)
        z0, y0 = c["plancher"], front - .20
        rows = [(-.31, .054, .15, .0), (-.41 if c["pedales"] == 3 else -.43, .072 if c["pedales"] == 3 else .105, .075, .02)]
        if c["pedales"] == 3:
            rows.append((-.50, .062, .075, .02))
        for x, wide, tall, up in rows:
            m = repere((x, y0, z0 + .055 + tall / 2 + up), (0, -1, .55), (1, 0, 0))
            pts = arrondir([(-wide / 2, -tall / 2), (wide / 2, -tall / 2), (wide / 2, tall / 2), (-wide / 2, tall / 2)], .010, 3)
            a.ajouter("interior", deplacer(plaque(pts, .008, chamfer=.002), m), "satin")
            n = max(3, round(tall / .022))
            for k in range(n):
                a.ajouter("interior", deplacer(boite((0, (k - (n - 1) / 2) * tall / (n + .3), .0088), (wide * .74, .007, .004), .0015), m), "joint")
            top = m @ Vector((0, tall * .3, -.002))
            a.ajouter("interior", tube(lisse([top, top + Vector((0, .05, .05)), Vector((x, front - .02, z0 + .40))], 4), .008, 8), "sombre")

    # --- Sièges ---
    def _coussin(self, part, cx, half, front, rear, z0, plans, cols, rows, mats, bas):
        """Coussin fermé : `plans(p, q)` donne la hauteur du dessus (p de -1 à 1, q de l'avant à l'arrière)."""
        grid = []
        for i in range(rows + 1):
            q = i / rows
            y = front + (rear - front) * q
            pull = 1 - .06 * doux(abs(q - .5), .40, .5)
            row = []
            for j in range(cols + 1):
                p = -1 + 2 * j / cols
                nose = doux(q, 0, .12)
                z = plans(p, q) - .050 * (1 - nose) ** 2
                edge = doux(abs(p), .90, 1.0)
                row.append((cx + p * half * pull, y + .010 * (1 - nose), z - .030 * edge))
            for x, z in ((.99, z0 + .02), (.90, z0), (-.90, z0), (-.99, z0 + .02)):
                row.append((cx + x * half * pull, y + .030 * (1 - doux(q, 0, .10)), z))
            grid.append(row)
        n = len(grid[0])
        self.nappe(part, grid, lambda i, j: bas if j >= cols else mats(-1 + 2 * (j + .5) / cols, (i + .5) / rows), "auto", ferme=True, angle=math.radians(55))
        for row, d in ((grid[0], 1), (grid[-1], -1)):
            self.a.ajouter(part, coiffe(row, (0, .006 * d, 0)), bas, orient=("vers", (0, d, 0)))
        return grid

    def _dossier(self, part, cx, foot, lean, height, half, creux, thick, cols, rows, mats, bas):
        """Dossier fermé, incliné : `half(v)` demi-largeur, `creux(p, v)` avancée de la face."""
        up, fwd = Vector((0, -math.sin(lean), math.cos(lean))), Vector((0, math.cos(lean), math.sin(lean)))
        grid = []
        for i in range(rows + 1):
            v = i / rows
            w = half(v)
            cap = doux(v, .93, 1.0)
            c = Vector((cx, 0, 0)) + Vector(foot) + up * height * v
            row = []
            for j in range(cols + 1):
                p = -1 + 2 * j / cols
                edge = doux(abs(p), .88, 1.0)
                row.append(c + Vector((p * w, 0, 0)) + fwd * (creux(p, v) * (1 - .35 * cap) - .030 * edge * (1 - .8 * cap) - .016 * cap**2))
            for x, d in ((1.0, -.45), (.86, -.93), (.4, -1), (-.4, -1), (-.86, -.93), (-1.0, -.45)):
                row.append(c + Vector((x * w, 0, 0)) + fwd * (thick(v) * d))
            grid.append(row)
        n = len(grid[0])
        self.nappe(part, grid, lambda i, j: bas if j >= cols else mats(-1 + 2 * (j + .5) / cols, (i + .5) / rows), "auto", ferme=True, angle=math.radians(55))
        self.a.ajouter(part, coiffe(grid[-1], up * .010), bas, orient=("vers", (0, 0, 1)))
        self.a.ajouter(part, (grid[0], [tuple(range(n))]), bas, orient=("vers", (0, 0, -1)))
        return grid

    def siege(self, cx):
        a, c, name, part = self.a, self.c, self.name, "interior"
        z, z0 = c["assise"], c["plancher"]
        lean, tall = c["dossier"]
        maintien = {"orvane": .068, "molosse": .036, "lisiere": .044}[name]
        split = {"orvane": .56, "molosse": .66, "lisiere": .60}[name]
        cols, rows = 24, 20

        def bourrelet(p):
            return doux(abs(p), split - .02, .86) * (1 - .35 * doux(abs(p), .86, 1))

        def plis(p, q, rangs):
            """Creux de couture calés sur le maillage : un creux toutes les trois mailles au plus."""
            if abs(p) > split - .04:
                return 0
            if name == "molosse":  # tuyaux dans la longueur
                return -.0060 * (round((p + 1) * cols / 2) % 3 == 0)
            k = round(q * rangs)
            return -.0050 * (k % (3 if name == "orvane" else 5) == 0)

        def dessus(p, q):
            return z + .040 * (1 - q) ** 1.5 - .008 * math.sin(math.pi * q) + maintien * bourrelet(p) * (.75 + .25 * q) + plis(p, q, rows)

        def mats(p, q):
            return "insert" if abs(p) < split and .06 < q < .97 else "seat"

        grid = self._coussin(part, cx, .255, .105, -.44, z - .13, dessus, cols, rows, mats, "tableau" if name != "molosse" else "seat")
        seam = [j for j in range(cols + 1) if abs(abs(-1 + 2 * j / cols) - split) < 1 / cols]
        for j in (min(seam), max(seam)):
            a.ajouter(part, tube([Vector(row[j]) + Vector((0, 0, .001)) for row in grid[2:-1]], .0016, 4), "surpiqure")
        # Socle et glissières.
        a.ajouter(part, boite((cx, -.17, z0 + (z - .13 - z0) / 2 + .01), (.40, .42, max(z - .13 - z0 - .01, .03)), .015), "trim")
        for dx in (-.17, .17):
            a.ajouter(part, boite((cx + dx, -.15, z0 + .012), (.035, .56, .022), .004), "sombre")
        # Dossier : baquet d'un seul tenant pour l'Orvane, appui-tête séparé ailleurs.
        foot = (0, -.435, z - .015)
        bucket = name == "orvane"
        head = self.toit(-.62) - .035
        up = Vector((0, -math.sin(lean), math.cos(lean)))
        full = min((head - foot[2]) / up.z, .82)
        height = full if bucket else tall

        tiers = 26 if bucket else 22

        def half(v):
            if bucket:
                return .235 + .030 * math.sin(math.pi * min(v / .72, 1)) - .115 * doux(v, .66, .84) - .020 * doux(v, .92, 1)
            return .232 + .026 * math.sin(math.pi * min(v, 1) * .9) - .040 * doux(v, .78, 1)

        def creux(p, v):
            hold = maintien * 1.25 * bourrelet(p) * (doux(v, 0, .10) * (1 - .75 * doux(v, .60, .80)))
            lomb = .016 * math.exp(-((v - .28) / .16) ** 2) + (.020 * doux(v, .78, .88) if bucket else 0)
            groove = plis(p, v, tiers) if v < (.70 if bucket else .92) else 0
            return hold + lomb + groove

        def garni(p, v):
            if bucket and v > .70:
                return "insert" if abs(p) < .72 and .80 < v < .95 else "seat"
            return "insert" if abs(p) < split and .03 < v < .90 else "seat"

        back = "deco" if bucket else "tableau" if name == "lisiere" else "seat"
        grid = self._dossier(part, cx, foot, lean, height, half, creux, lambda v: .085 - .035 * v, cols, tiers, garni, back)
        rows = len(grid) - 1
        stop = int(rows * (.70 if bucket else .90))
        for j in (min(seam), max(seam)):
            a.ajouter(part, tube([row[j] + Vector((0, .0012, 0)) for row in grid[1:stop + 1]], .0016, 4), "surpiqure")
        if bucket:  # passages de harnais
            fwd = Vector((0, math.cos(lean), math.sin(lean)))
            for s in (-1, 1):
                p = Vector((cx, 0, 0)) + Vector(foot) + up * height * .745 + fwd * .006 + Vector((s * .068, 0, 0))
                m = repere(p, fwd, (1, 0, 0))
                a.ajouter(part, deplacer(loft([[(x, y, d) for x, y in rond(.026 * k, .011 * k, 16, 3)] for k, d in ((1.25, -.004), (1.2, .003), (1, .004), (.95, -.012))]), m), "laque")
        else:
            self._tete(cx, Vector((cx, 0, 0)) + Vector(foot) + up * height, lean, .118, .070, name, .030)

    def _tete(self, cx, base, lean, rx, rz, name, tiges=.055):
        """Appui-tête sur deux tiges."""
        a, part = self.a, "interior"
        up, fwd = Vector((0, -math.sin(lean), math.cos(lean))), Vector((0, math.cos(lean), math.sin(lean)))
        mid = base + up * (tiges + rz) + fwd * .018
        for s in (-1, 1):
            a.ajouter(part, tube([base + Vector((s * .045, 0, 0)) - up * .04 - fwd * .01, mid + Vector((s * .045, 0, 0))], .0055, 8), "chrome" if name == "molosse" else "satin")
        sections = []
        for k in np.linspace(-1, 1, 11):
            w = (1 - abs(k) ** 5) ** .5 if abs(k) < 1 else .0
            w = max(w, .30)
            ring = [mid + Vector((x * (1 - .12 * max(k, 0) ** 2), 0, 0)) + fwd * (y - .012 * (1 - (x / rx) ** 2) * (1 if y > 0 else 0) + .010 * k) + up * rz * k for x, y in rond(rx * (.72 + .28 * w), .038 * w, 20, 2.8)]
            sections.append(ring)
        a.ajouter(part, loft(sections), "seat")

    def banquette(self):
        """Deux places arrière sculptées, sous la pente du toit."""
        a, c, name, part = self.a, self.c, self.name, "interior"
        z = c["assise"] - .015
        inner = .56 * self.s["width"] / 2 - .020  # entre les passages de roue
        half, place = inner, (.27 if name == "molosse" else .255)
        lean = .34 if name == "molosse" else .30
        cols = 40

        def hollow(p):
            d = abs(abs(p) * half - place) / .20
            return doux(d, .62, 1.05)

        def plis(p, q, rangs):
            if hollow(p) > .3:
                return 0
            if name == "molosse":
                return -.0060 * (round((p + 1) * cols / 2) % 4 == 0)
            return -.0050 * (round(q * rangs) % 4 == 0)

        def mats(p, q):
            return "insert" if hollow(p) < .35 and .08 < q < .95 else "seat"

        self._coussin(part, 0, half, -.855, -1.27, z - .16, lambda p, q: z + .030 * (1 - q) + .026 * hollow(p) + plis(p, q, 12), cols, 12, mats, "seat")
        foot = (0, -1.265, z - .02)
        up = Vector((0, -math.sin(lean), math.cos(lean)))
        height = .54
        while height > .3:
            y = foot[1] - math.sin(lean) * height - .05
            if foot[2] + up.z * height < self.toit(y) - .10:
                break
            height -= .01
        self._dossier(part, 0, foot, lean, height, lambda v: half - .02 * v, lambda p, v: .030 * hollow(p) * (1 - .5 * v) + .010 * math.exp(-((v - .3) / .2) ** 2) + (plis(p, v, 13) if v < .9 else 0), lambda v: .07,
                      cols, 13, lambda p, v: "insert" if hollow(p) < .35 and .04 < v < .88 else "seat", "seat")
        # Joues qui ferment les côtés du dossier.
        rows = []
        for v in np.linspace(.05, 1.02, 6):
            p = Vector(foot) + up * height * v
            wall = self.paroi(p.y, p.z) - .058 if p.z > self.s["wheel"] + self.car.arch + .04 else inner + .004
            rows.append([(x, p.y + d, p.z) for x, d in ((half - .10, -.02), (half - .02, .004), (max(wall - .02, half), .012), (max(wall, half + .01), .05))])
        self.nappe(part, rows, "seat", ("vers", (0, 1, 0)), True)
        base = Vector(foot) + up * height
        room = self.toit(base.y - .05) - .045 - base.z
        rz = min(.055, room / 2 - .008)
        if rz > .025:
            for s in (-1, 1):
                self._tete(s * place, base + Vector((s * place, 0, 0)), lean, .105, rz, name, .012)

    # --- Ceintures ---
    def ceintures(self):
        a, car, c = self.a, self.car, self.c
        door = car.y_de(car.doors[0][1] - 1)
        y = door - .035
        f = self.car.f_de(y)
        lo = Vector(car.cabin(f, 1.45))
        top = Vector((lo.x - .045, y, lo.z))
        bottom = Vector((self.paroi(y, c["plancher"] + .22) - .10, y + .01, c["plancher"] + .20))
        belt = Vector((self.paroi(y, car.surface(car.along(y), T_GLASS)[2] - .05) - .085, y, car.surface(car.along(y), T_GLASS)[2] - .03))
        flat = rond(.0235, .0011, 8, 5)
        path = lisse([top, belt, bottom], 5)
        a.ajouter("interior", balayer(path, flat, up=(1, 0, .2)), "ceinture", miroir=True)
        m = repere(top + Vector((-.004, 0, .010)), (-1, 0, -.15), (0, -1, 0))
        a.ajouter("interior", deplacer(plaque(arrondir([(-.032, -.016), (.032, -.016), (.024, .030), (-.024, .030)], .010, 3), .010, chamfer=.003), m @ Matrix.Translation((0, 0, -.004))), "trim", miroir=True)
        tongue = belt.lerp(bottom, .28) + Vector((-.006, 0, 0))
        a.ajouter("interior", boite(tongue, (.010, .052, .030), .004), "trim", miroir=True)
        a.ajouter("interior", boite(tongue + Vector((-.002, .036, -.004)), (.003, .030, .022), .001), "chrome", miroir=True)
        a.ajouter("interior", boite(bottom + Vector((.01, 0, -.02)), (.05, .09, .09), .012), "trim", miroir=True)
        z = c["assise"]
        a.ajouter("interior", boite((.128, -.335, z + .015), (.022, .042, .085), .006, (-.25, 0, 0)), "trim", miroir=True)
        a.ajouter("interior", boite((.128, -.346, z + .060), (.015, .022, .004), .001, (-.25, 0, 0)), "rouge_mat", miroir=True)

    # --- Rétroviseur, pare-soleil, plafonnier ---
    def plafond(self):
        a, car, s = self.a, self.car, self.s
        fa, fb, _, _ = s["cabin"]
        f = fb - .13 * (fb - fa)
        root = Vector(car.cabin(f, 5)) + Vector((0, 0, -.006))
        c = root + Vector((-.0, -.050, -.052))
        look = ((self.eye - c).normalized() + Vector((0, -1, .05)).normalized()).normalized()
        m = repere(c, look, (1, 0, 0))
        shape = rond(.118, .034, 30, 3.4)
        rings = [[(x * k, y * k, z) for x, y in shape] for k, z in ((.45, -.026), (.85, -.019), (1.0, -.006), (1.0, .002), (.95, .0035))]
        a.ajouter("interior", deplacer(loft(rings), m), "trim")
        glass = [m @ Vector((x * .94, y * .94, .0040)) for x, y in shape]
        a.ajouter("interior", (glass, [tuple(range(len(glass)))]), "miroir", orient=("vers", look))
        a.ajouter("interior", tube(lisse([root, root + Vector((0, -.022, -.020)), c - look * .020], 4), .009, 10), "trim")
        a.ajouter("interior", boite(root + Vector((0, .010, -.010)), (.055, .060, .020), .007, (-.5, 0, 0)), "trim")
        # Pare-soleil plaqués sous le ciel.
        fv = fb + .035
        for x in (-.36, .36):
            lo, hi = 2.0, 5.0
            for _ in range(30):
                mid = (lo + hi) / 2
                lo, hi = (mid, hi) if car.cabin(fv, mid)[0] > abs(x) else (lo, mid)
            p, n = Vector(car.cabin(fv, lo)), Vector(car.cabin_normal(fv, lo))
            n.x = math.copysign(n.x, x)
            g = repere(p - n * .036, -n, (1, 0, 0))
            pts = arrondir([(-.155, -.062), (.155, -.062), (.155, .062), (-.155, .062)], .022, 4)
            a.ajouter("interior", deplacer(plaque(pts, .012, chamfer=.004), g @ Matrix.Translation((0, 0, -.004))), "ciel")
            a.ajouter("interior", deplacer(plaque(arrondir([(-.05, -.030), (.05, -.030), (.05, .030), (-.05, .030)], .008, 3), .0025, chamfer=.001), g @ Matrix.Translation((0, 0, .0078))), "trim")
        y = car.y_de(fb + .02) - .16
        z = self.toit(y)
        a.ajouter("interior", boite((0, y, z - .010), (.13, .085, .020), .008), "ciel")
        for x in (-.030, .030):
            a.ajouter("interior", boite((x, y, z - .0205), (.040, .040, .004), .0015), "verre_lampe")
