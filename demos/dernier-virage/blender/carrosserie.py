"""Tôlerie : caisse et panneaux à jours réels, ouvertures, toit, vitres et passages de roue."""

import math

import numpy as np
from forme import T_BUMPER, T_DOOR, T_GLASS, T_HOOD, T_SILL
from maille import Echelle, Nappe, arrondir, dedans, dilater, morceau

MIROIR = ("hood", "trunk", "body", "bumper_front", "bumper_rear", "spoiler", "windshield", "rear_window", "interior")

# Ouvertures de chaque voiture, en (u, t) : contour, rayon des coins (0 sur l'axe) et pièce qui les remplit.
OUVERTURES = {
    "orvane": {
        "phare": ([(.60, 4.37), (1.078, 4.80), (1.083, 5.32), (.62, 5.12)], [.02, .012, .03, .03]),
        "feu": ([(1.955, 4.42), (2.60, 4.42), (2.60, 4.98), (1.955, 5.02)], [.02, .03, .03, .03]),
        "calandre": ([(0, 1.62), (.56, 1.62), (.63, 2.6), (.52, 3.2), (0, 3.2)], [0, .03, .03, .04, 0]),
        "prise": ([(.725, 1.75), (.95, 1.85), (.965, 3.15), (.80, 2.95)], [.02, .02, .03, .03]),
        "ouie": ([(1.665, 2.9), (1.688, 2.9), (1.712, 4.55), (1.678, 4.55)], [.008, .008, .012, .012]),
    },
    "molosse": {
        "phare": ([(.60, 3.72), (.985, 3.72), (.985, 4.92), (.60, 4.92)], [.02, .03, .03, .02]),
        "feu": ([(2.05, 3.95), (2.66, 3.95), (2.66, 4.80), (2.05, 4.80)], [.03, .02, .02, .03]),
        "calandre": ([(0, 3.66), (.575, 3.66), (.575, 4.98), (0, 4.98)], [0, .02, .02, 0]),
        "bouche": ([(0, 1.55), (.62, 1.55), (.55, 2.95), (0, 2.95)], [0, .03, .03, 0]),
        "prise": ([(.76, 1.7), (.94, 1.7), (.94, 2.8), (.76, 2.8)], [.02, .02, .02, .02]),
    },
    "lisiere": {
        "phare": ([(.545, 4.08), (1.062, 4.36), (1.066, 5.08), (.56, 4.98)], [.03, .012, .04, .04]),
        "feu": ([(1.945, 4.12), (2.58, 4.18), (2.58, 4.82), (1.945, 4.95)], [.02, .03, .03, .04]),
        "calandre": ([(0, 3.62), (.49, 3.72), (.47, 4.58), (0, 4.70)], [0, .04, .04, 0]),
        "bouche": ([(0, 1.55), (.64, 1.55), (.58, 2.75), (0, 2.75)], [0, .03, .04, 0]),
        "prise": ([(.75, 1.7), (.95, 1.8), (.95, 2.6), (.79, 2.5)], [.02, .02, .02, .02]),
    },
}


class Tole:
    """Carrosserie d'une voiture : garde les surfaces pour que feux et habitacle s'y appuient."""

    def __init__(self, car, atelier):
        self.car, self.a = car, atelier
        s = car.s
        us, ms = [0.0], [0.0]
        for k in range(1, 601):
            u = 3 * k / 600
            ms.append(ms[-1] + math.dist(car.surface(us[-1], 3), car.surface(u, 3)))
            us.append(u)
        self.sx = Echelle(us, ms)
        self.sy = Echelle([0, 1, 2, 3, 4, 5, 6, 7, 8], [0, .6, .72, .89, 1.11, 1.29, 1.43, 1.79, 2.15])
        self.axe = self.sx(3)
        self.trous = {k: self.contour(*v) for k, v in OUVERTURES[car.name].items()}
        for k, (_, u1) in enumerate(car.doors):
            self.trous[f"poignee_{k}"] = self.contour([(u1 - .060, 4.24), (u1 - .014, 4.24), (u1 - .014, 4.60), (u1 - .060, 4.60)], .020)
        # Niche de la plaque arrière, puis sorties d'échappement.
        low, high = 3.12, 3.80
        half = self.axe - self.sx(3) + .285
        y0, y1 = self.sy(low), self.sy(high)
        self.trous["niche"] = arrondir([(self.axe, y0), (self.axe - half, y0), (self.axe - half, y1), (self.axe, y1)], [0, .02, .02, 0])
        self.tubes = [self.de_x(x, 2.52) for x in ((.42, .56) if car.name != "lisiere" else (.50,))]
        for k, (x, y) in enumerate(self.tubes):
            r = .054
            self.trous[f"tube_{k}"] = [(x + r * math.cos(a * math.pi / 12), y + r * math.sin(a * math.pi / 12)) for a in range(24)]
        # Contours longs : assez de points pour épouser la tôle (la découpe, elle, garde les coins).
        self.coins, self.trous = self.trous, {k: self.serrer(c) for k, c in self.trous.items()}
        cabin = s["cabin"]
        self.cx = Echelle([cabin[0], cabin[3]], [0, (cabin[3] - cabin[0]) * s["length"]])
        self.cy = Echelle([0, 1, 2, 3, 4, 5], [0, .20, .38, .53, .76, 1.03])

    @staticmethod
    def serrer(contour, pas=.025):
        out = []
        for a, b in zip(contour, contour[1:] + contour[:1]):
            n = max(1, math.ceil(math.dist(a, b) / pas - 1e-6))
            out += [(a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n) for k in range(n)]
        return out

    def contour(self, points, radius):
        return arrondir([(self.sx(u), self.sy(t)) for u, t in points], radius)

    def de_x(self, x, t):
        """Point (plan déplié) de la face arrière situé à `x` mètres de l'axe."""
        lo, hi = 2.0, 3.0
        for _ in range(40):
            mid = (lo + hi) / 2
            lo, hi = (mid, hi) if self.car.surface(mid, t)[0] > x else (lo, mid)
        return self.sx(lo), self.sy(t)

    def dans(self, contour, u, t):
        return dedans(contour, self.sx(u), self.sy(t))

    def coque(self):
        car, a, s = self.car, self.a, self.car.s
        wheels = [[(self.sx(u), self.sy(t)) for u, t in car.arche(axle)] for axle in car.axles]
        holes = [*self.coins.values(), *wheels]
        (h0, h1), (k0, k1), (b0, b1) = car.hood, car.trunk, car.bumpers
        d0, d1 = car.doors[0][0], car.doors[-1][1]
        base = s["wheelbase"] / 2
        lines = [[(0, 1), (3, 1)], [(h0, T_HOOD), (h0, 8)], [(h1, T_HOOD), (h1, 8)], [(h0, T_HOOD), (h1, T_HOOD)],
                 [(k0, T_HOOD), (k0, 8)], [(k1, T_HOOD), (k1, 8)], [(k0, T_HOOD), (k1, T_HOOD)], [(h1, T_GLASS), (k0, T_GLASS)],
                 [(h0, T_HOOD), (h0, T_BUMPER)], [(h0, T_BUMPER), (b0, T_BUMPER)], [(b0, T_BUMPER), (b0, 1)],
                 [(k1, T_HOOD), (k1, T_BUMPER)], [(k1, T_BUMPER), (b1, T_BUMPER)], [(b1, T_BUMPER), (b1, 1)],
                 [(car.along(base), T_SILL), (car.along(-base), T_SILL)], [(d0, T_DOOR), (d1, T_DOOR)],
                 [(0, 1.42), (b0, 1.42)], [(b1, 1.42), (2.1, 1.42), (2.1, 2.98), (3, 2.98)]]
        lines.append([(car.deck_edge, T_GLASS), (car.deck_edge, 8)])
        panel = (2.612, 4.42, 4.98) if car.name == "orvane" else None  # bandeau laqué entre les feux
        if panel:
            u, t0, t1 = panel
            lines += [[(3, t0), (u, t0), (u, t1), (3, t1)]]
        for u in {u for door in car.doors for u in door}:
            lines.append([(u, 1), (u, T_GLASS)])

        def cle(u, t, x, y):
            if any(dedans(c, x, y) for c in holes):
                return None
            part = car.part_of(u, t)
            if part is None:
                return None
            if part.startswith("door") and t > T_DOOR:
                return part, "joint"
            if part == "bumper_rear" and t < 2.98 and u > 2.1 or part.startswith("bumper") and t < 1.42 or (T_SILL > t > 1 and b0 < u < b1):
                return ("body" if b0 < u < b1 else part), "trim"
            if panel and u > panel[0] and panel[1] < t < panel[2]:
                return part, "laque"
            return part, "paint"

        us = []
        for k in range(3):
            m0, m1 = self.sx(k), self.sx(k + 1)
            n = math.ceil((m1 - m0) / .053)
            us += [self.sx.inv(m0 + (m1 - m0) * i / n) for i in range(n)]
        us.append(3.0)
        n = 31
        ts = [0, .5] + [self.sy.inv(.6 + 1.55 * i / n) for i in range(n + 1)]
        self.nappe = Nappe(car.surface, car.normal, us, ts, self.sx, self.sy, holes, lines, cle)

        def libre(u, t):
            return t < 1.001 or any(abs(math.dist(car.surface(u, t)[1:], (axle, s["wheel"])) - car.arch) < .004 for axle in car.axles)

        for (part, mat), faces in self.nappe.regions.items():
            whole = part in MIROIR
            loose = part.split("_")[0] in ("hood", "trunk", "door", "fender", "bumper") and mat == "paint"
            depth = .040 if part.startswith("door") else .016
            mesh, normals, ring = self.nappe.panneau(faces, chant=depth, libre=libre)
            a.ajouter(part, mesh, mat, normals=normals, miroir=whole)
            if loose and not part.startswith("door"):
                mesh, normals = self.nappe.revers(faces, .016, ring)
                a.ajouter(part, mesh, "well", normals=normals, miroir=whole)
        self._passages(wheels)
        self._joints()

    def _passages(self, wheels):
        """Doublure des passages de roue : rebord peint, puis conduit sombre fermé au fond."""
        car, a, s = self.car, self.a, self.car.s
        inner = .56 * s["width"] / 2
        for axle in car.axles:
            edge = [car.surface(u, t) for u, t in car.arche(axle)[2:-2]]
            rings = []
            for x, y, z in edge:
                dy, dz = y - axle, z - s["wheel"]
                r = math.hypot(dy, dz)
                big = (r + .014) / r
                rings.append([(x, y, z), (x - .012, y, z), (x - .016, axle + dy * big, s["wheel"] + dz * big),
                              (inner, axle + dy * big, s["wheel"] + dz * big)])
            n = 4
            verts = [p for r in rings for p in r]
            lip = [(i * n + j, i * n + j + 1, i * n + n + j + 1, i * n + n + j) for i in range(len(rings) - 1) for j in (0, 1)]
            duct = [(i * n + 2, i * n + 3, i * n + n + 3, i * n + n + 2) for i in range(len(rings) - 1)]
            middle = ("dedans", (.6, axle, s["wheel"]))
            a.ajouter("body", (verts, lip), "well", orient=middle, miroir=True)
            a.ajouter("body", (verts, duct), "well", orient=middle, miroir=True)
            fond = [r[3] for r in rings]
            a.ajouter("body", (fond, [tuple(range(len(fond)))]), "well", orient=("vers", (1, 0, 0)), miroir=True)

    def _joints(self):
        """Fond sombre sous chaque jour, solidaire de la caisse."""
        car, a = self.car, self.a
        (h0, h1), (k0, k1), (b0, b1) = car.hood, car.trunk, car.bumpers
        paths = [[(h0, 8), (h0, T_HOOD), (h1, T_HOOD), (h1, 8)], [(k1, 8), (k1, T_HOOD), (k0, T_HOOD), (k0, 8)],
                 [(h0, T_HOOD), (h0, T_BUMPER), (b0, T_BUMPER), (b0, 1.0)],
                 [(k1, T_HOOD), (k1, T_BUMPER), (b1, T_BUMPER), (b1, 1.0)]]
        for u0, u1 in car.doors:
            paths.append([(u0, T_GLASS), (u0, T_SILL), (u1, T_SILL), (u1, T_GLASS)])
        for path in paths:
            mesh = car.groove(path)
            # Un joint ne traverse pas une ouverture.
            faces = [f for f in mesh[1] if not self._ouvert(mesh[0], f)]
            a.ajouter("body.seams", (mesh[0], faces), "well", orient=(0, 0, .5), miroir=True)

    def _ouvert(self, verts, face):
        x, y, z = (sum(verts[k][i] for k in face) / 4 for i in range(3))
        for c in self.trous.values():
            for px, py in c[::3]:
                if math.dist(self.car.surface(self.sx.inv(px), self.sy.inv(py)), (x, y, z)) < .02:
                    return True
        return any(self._dans_trou(c, (x, y, z)) for c in self.trous.values())

    def _dans_trou(self, c, p):
        """Vrai si `p`, proche de la tôle, tombe dans le contour (recherche du point le plus proche)."""
        best = min(((self.sx.inv(c[0][0] + (q[0] - c[0][0]) * k), self.sy.inv(c[0][1] + (q[1] - c[0][1]) * k))
                    for q in c for k in (.25, .5, .75)), key=lambda q: math.dist(self.car.surface(*q), p))
        return math.dist(self.car.surface(*best), p) < .03

    # --- Greffes sur la tôle ---
    def pose(self, part, contour, mat, lift, pas=.045, sens=1, miroir=None):
        """Morceau de surface d'un contour (x, y), à `lift` de la tôle."""
        mesh, normals = morceau(self.car.surface, self.car.normal, self.sx, self.sy, contour, lift, pas, sens)
        self.a.ajouter(part, mesh, mat, normals=normals, miroir=part in MIROIR if miroir is None else miroir)

    def _axial(self, x):
        return x < 1e-6 or x > self.axe - 1e-6

    def sur_axe(self, contour, decale):
        """Ramène sur l'axe de symétrie les points d'un contour décalé qui y étaient."""
        return [(p[0] if self._axial(p[0]) else min(max(q[0], 0), self.axe), q[1]) for p, q in zip(contour, decale)]

    def puits(self, part, contour, depth, mat, top=-.010, serre=.0, fond=True, axe=False):
        """Parois et fond en creux derrière une ouverture. `axe` : contour ouvert sur l'axe de symétrie."""
        c0, c1 = dilater(contour, .002), dilater(contour, -serre)
        if axe:
            c0, c1 = (self.sur_axe(contour, c) for c in (c0, c1))
        rows = [[(*p, d) for p in c] for c, d in ((c0, top), (c1, -depth))]
        pts = [[self.car.above(self.sx.inv(x), self.sy.inv(y), d) for x, y, d in row] for row in rows]
        n = len(pts[0])
        faces = [(j, (j + 1) % n, n + (j + 1) % n, n + j) for j in range(n)
                 if not (axe and all(self._axial(rows[0][q][0]) for q in (j, (j + 1) % n)))]
        center = np.mean(pts[0] + pts[1], 0)
        mesh = pts[0] + pts[1], faces
        # Les parois regardent le creux.
        p = [np.array(mesh[0][k]) for k in faces[0]]
        if np.cross(p[1] - p[0], p[2] - p[0]) @ (center - p[0]) < 0:
            faces[:] = [f[::-1] for f in faces]
        self.a.ajouter(part, mesh, mat, orient=None, miroir=part in MIROIR)
        if fond:
            self.pose(part, c1, mat, -depth, .07)

    # --- Toit et vitres ---
    def baies(self):
        """Contours des vitres sur la surface du toit, en mètres dépliés."""
        car = self.car
        a, b, c, d = car.s["cabin"]
        x, y = self.cx, self.cy
        bays = {}
        f0, f1 = a + .13 * (b - a), b - .02 * (b - a)
        bays["windshield"] = ([(x(f0), y(5)), (x(f0), y(2.38)), (x(f1), y(2.62)), (x(f1), y(5))], [0, .05, .06, 0])
        f0, f1 = c + .06 * (d - c), d - .14 * (d - c)
        bays["rear_window"] = ([(x(f0), y(5)), (x(f0), y(2.62)), (x(f1), y(2.42)), (x(f1), y(5))], [0, .06, .05, 0])
        start, end = a + .36 * (b - a), c + (.40 if car.s["doors"] == 1 else .46) * (d - c)
        cuts = [start, *car.pillars(), end] if car.pillars()[-1] < end - .04 else [start, *car.pillars()[:-1], end]
        names = ["window_f*", "window_r*", "body.quarter_*"] if car.s["doors"] == 2 else ["window_f*", "body.quarter_*"]
        low, high = y(.13), y(1.74)
        for k, name in enumerate(names[:len(cuts) - 1]):
            p, q = x(cuts[k]) + (.016 if k else 0), x(cuts[k + 1]) - (.016 if k < len(cuts) - 2 else 0)
            first, last = k == 0, k == len(cuts) - 2
            lean = .07 if first else 0
            tail = (.12 if car.s["doors"] == 1 else .10) if last else 0
            bays[name] = ([(p, low), (q, low), (q - tail, high), (p + lean, high)],
                          [.012 if first else .015, .03 if last else .015, .09 if last else .02, .09 if first else .02])
        return {k: arrondir(*v) for k, v in bays.items()}

    def toit(self):
        car, a = self.car, self.a
        bays = self.baies()
        frames = {}
        for k, c in bays.items():
            axis = k in ("windshield", "rear_window")
            wide = .022 if axis else .013
            big = dilater(c, wide)
            top = self.cy(5)
            frames[k] = [(x, top if axis and abs(y - top) < 1e-6 or y > top else y) for x, y in big]
            if axis:  # l'axe de symétrie reste sur l'axe
                n = len(c)
                frames[k] = [(big[i][0], top) if abs(c[i][1] - top) < 1e-6 else big[i] for i in range(n)]
        self.bays = bays
        side_top = self.cy(1.74)
        sides = [min(q[0] for q in c) for k, c in bays.items() if k.startswith(("window_", "body.quarter"))]
        inner_pillars = [p for p in car.pillars() if any(abs(left - self.cx(p)) < .05 for left in sides)]

        def cle(f, t, x, y):
            for k, c in bays.items():
                if dedans(c, x, y):
                    return None
            for k, c in frames.items():
                if dedans(c, x, y):
                    return "laque"
            if .02 < y < side_top and any(abs(x - self.cx(p)) < .03 for p in inner_pillars):
                return "laque"  # montant entre deux vitres
            return "paint"

        length, height = self.cx(car.s["cabin"][3]), self.cy(5)
        nf, nt = math.ceil(length / .068), 15
        fs = [self.cx.inv(length * i / nf) for i in range(nf + 1)]
        ts = [self.cy.inv(height * i / nt) for i in range(nt + 1)]
        nappe = Nappe(car.cabin, car.cabin_normal, fs, ts, self.cx, self.cy, [*bays.values(), *frames.values()], [], cle)
        self.nappe_toit = nappe
        for mat, faces in nappe.regions.items():
            used = sorted({k for q in faces for k in q})
            index = {k: i for i, k in enumerate(used)}
            mesh = [tuple(nappe.pos[k]) for k in used], [tuple(index[k] for k in q) for q in faces]
            a.ajouter("body", mesh, mat, normals=[nappe.nor[k] for k in used], miroir=True)
        # Pieds du toit : la surface descend sous le capot et le coffre, sans jour dans les angles.
        for f, mat, dy in ((car.s["cabin"][0] + .0005, "trim", -.004), (car.s["cabin"][3] - .0005, "paint", .004)):
            top = [car.cabin(f, t) for t in np.linspace(0, 5, 17)]
            low = [(x, y + dy, z - .06) for x, y, z in top]
            n = len(top)
            faces = [(k, k + 1, n + k + 1, n + k) for k in range(n - 1)]
            a.ajouter("body", (top + low, faces), mat, orient=("vers", (0, -dy, 0)), miroir=True)
            back = [(x, y + dy * 1.5, z) for x, y, z in top + low]
            a.ajouter("body", (back, faces), "well", orient=("vers", (0, dy, 0)), miroir=True)
        # Ciel de toit et garniture des montants, cousus au bord des vitres.
        faces = [q for v in nappe.regions.values() for q in v]
        thick = .020
        mesh, normals = nappe.decalee(faces, -thick, -1)
        a.ajouter("body.headliner", mesh, "ciel", normals=normals, miroir=True)
        verts, quads = [], []
        for p, q in nappe.bord(faces):
            if min(nappe.dom[p][1], nappe.dom[q][1]) < 1e-5 and abs(nappe.dom[p][1] - nappe.dom[q][1]) < 1e-5:
                continue
            n = len(verts)
            for k in (p, q):
                verts += [tuple(nappe.pos[k] - nappe.nor[k] * .0005), tuple(nappe.pos[k] - nappe.nor[k] * thick)]
            quads.append((n + 2, n, n + 1, n + 3))
        a.ajouter("body.headliner", (verts, quads), "joint", orient=None, miroir=True)
        # Vitres affleurantes, prises sous leur cadre.
        for k, c in bays.items():
            big = dilater(c, .008)
            if k in ("windshield", "rear_window"):
                big = [(x, min(y, height)) if abs(c[i][1] - height) > 1e-6 else (x, height) for i, (x, y) in enumerate(big)]
            mesh, normals = morceau(car.cabin, car.cabin_normal, self.cx, self.cy, self._alleger(big), -.004, .16)
            part = k
            dark = k.startswith("body") or k == "window_r*"
            if k.startswith("body"):
                a.poser("body.quarter_r", np.mean(mesh[0], 0).tolist())
            a.ajouter(part, mesh, "glass_noir" if dark else "glass", normals=normals, miroir=k in MIROIR)

    @staticmethod
    def _alleger(contour):
        """Garde un point d'arrondi sur deux : une vitre reste légère, le moteur la fend lui-même."""
        out = []
        for p in contour:
            if not out or math.dist(p, out[-1]) > .012:
                out.append(p)
        return out
