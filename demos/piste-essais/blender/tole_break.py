"""Tôlerie du break : encadrements de vitres pris dans les portières, hayon entier, toit et barres."""

import math

import numpy as np
from carrosserie import MIROIR, OUVERTURES, Tole
from forme import T_DOOR, T_GLASS, T_HOOD, T_SILL
from forme_break import GOUTTE, LEVRE, PLI_JOUE, NOM, PLI, PLI_BAS, PLI_CAPOT, T_BOUCLIER, T_HAYON, U_HAYON, Y_TOIT, pli_joue
from maille import Nappe, arrondir, dedans, dilater, morceau, repere
from mathutils import Vector

OUVERTURES[NOM] = {
    "phare": ([(.612, 4.22), (.86, 4.20), (1.070, 4.60), (1.098, 4.90), (.600, 4.84)], [.010, .06, .010, .012, .010]),
    "calandre": ([(0, 4.18), (.592, 4.22), (.580, 4.84), (0, 4.80)], [0, .008, .008, 0]),
    "bouche": ([(0, 1.72), (.610, 1.72), (.655, 2.10), (.505, 3.42), (0, 3.42)], [0, .03, .03, .035, 0]),
    "prise": ([(.765, 1.74), (.955, 1.88), (.945, 3.62), (.875, 3.55)], [.02, .02, .015, .015]),
    "feu": ([(1.940, 4.46), (2.222, 4.34), (2.222, 4.80), (1.952, 4.92)], [.012, .008, .008, .03]),
    "feu_hayon": ([(2.250, 4.34), (3, 4.42), (3, 4.72), (2.250, 4.80)], [.008, 0, 0, .008]),
}


def _garder(verts, normals, faces):
    """Le morceau de maillage que ces faces utilisent, et ses normales."""
    used = sorted({k for f in faces for k in f})
    index = {k: i for i, k in enumerate(used)}
    mesh = [verts[k] for k in used], [tuple(index[k] for k in f) for f in faces]
    return mesh, [tuple(normals[k]) for k in used]


class ToleBreak(Tole):
    def __init__(self, car, atelier):
        super().__init__(car, atelier)
        # La plaque et les poignées ont leur place à elles.
        for k, (_, u1) in enumerate(car.doors):
            f = u1 - 1
            y = car.y_de(f) + (.045 if k == 0 else .105)
            u, v = car.along(y), car.along(y + .185)
            self.trous[f"poignee_{k}"] = self.contour([(v, 4.60), (u, 4.60), (u, 4.82), (v, 4.82)], .018)
        low, high = self.sy(3.74), self.sy(4.24)
        half = .285
        self.trous["niche"] = arrondir([(self.axe, low), (self.axe - half, low), (self.axe - half, high), (self.axe, high)], [0, .02, .02, 0])
        for key in [k for k in self.trous if k.startswith("tube_")]:
            del self.trous[key]
        self.tubes = []
        self.coins = dict(self.trous)
        for k, v in OUVERTURES[NOM].items():
            self.coins[k] = self.contour(*v)
        self.trous = {k: self.serrer(c) for k, c in self.coins.items()}

    def coque(self):
        car, a, s = self.car, self.a, self.car.s
        wheels = [[(self.sx(u), self.sy(t)) for u, t in car.arche(axle)] for axle in car.axles]
        holes = [*self.coins.values(), *wheels]
        (h0, h1), (b0, b1) = car.hood, car.bumpers
        d0, dm = car.doors[0][0], car.doors[0][1]
        base = s["wheelbase"] / 2
        porte = car.ligne_porte()
        first = porte[0][0]
        bas = [(b1, 1.42), (2.30, 1.42), (2.47, 2.55), (3, 2.55)]  # le noir du bas ne monte qu'au milieu : le diffuseur
        lines = [[(0, 1), (3, 1)], [(h0, T_HOOD), (h0, 8)], [(h1, T_HOOD), (h1, 8)], [(h0, T_HOOD), (h1, T_HOOD)], [(h1, T_GLASS), (car.deck_edge, T_GLASS), (3, T_GLASS)],
                 [(h0, T_HOOD), (h0, T_BOUCLIER)], [(h0, T_BOUCLIER), (b0, T_BOUCLIER)], [(b0, T_BOUCLIER), (b0, 1)], [(b1, T_HAYON), (3, T_HAYON)],
                 [(b1, T_HAYON), (b1, 1)], [(U_HAYON, T_HAYON), (U_HAYON, 8)],
                 [(d0, 1), (d0, T_GLASS)], [(dm, T_SILL), (dm, T_GLASS)], porte, [(car.along(base), T_SILL), (car.along(-base), T_SILL)],
                 [(d0, T_DOOR), (car.along(-1.105), T_DOOR)], [(0, 1.42), (b0, 1.42)], bas]
        lines += [[(pli_joue(t) + du, t) for t in np.linspace(1.2, 4.1, 16)] for du in np.linspace(0, PLI_JOUE, 6)]
        # La maille suit chaque arête de tôle, avec une rangée de part et d'autre de son arrondi.
        for t0, wide, u0, u1 in ((PLI, .085, 0, 3), (PLI_BAS, .22, 0, 3), (GOUTTE, .18, h0, h1), (PLI_CAPOT, .13, h0, h1)):
            lines += [[(u0, t0 + dt), (u1, t0 + dt)] for dt in (-wide, -wide / 2, 0, wide / 2, wide)]
        for axle in car.axles:
            lines += [car.arche(axle, 48, big)[2:-2] for big in (LEVRE - .003, LEVRE + .003, LEVRE + .018, LEVRE + .045)]

        def cle(u, t, x, y):
            if any(dedans(c, x, y) for c in holes):
                return None
            part = car.part_of(u, t)
            if part is None or t < 1:  # dessous ouvert : le plancher et la mécanique s'y logent
                return None
            if part.startswith("door") and t > T_DOOR or part == "trunk" and t > T_GLASS:
                return part, "laque"
            if part == "bumper_rear" and t < np.interp(u, [q[0] for q in bas], [q[1] for q in bas]) or part == "bumper_front" and t < 1.42 or (part == "body" and t > 1):
                return part, "trim"
            return part, "paint"

        us = []
        for k in range(3):
            m0, m1 = self.sx(k), self.sx(k + 1)
            n = math.ceil((m1 - m0) / .034)
            us += [self.sx.inv(m0 + (m1 - m0) * i / n) for i in range(n)]
        us.append(3.0)
        n = 46
        ts = [0, .5] + [self.sy.inv(.6 + 1.55 * i / n) for i in range(n + 1)]
        self.nappe = Nappe(car.surface, car.normal, us, ts, self.sx, self.sy, holes, lines, cle)

        def libre(u, t):
            return t < 1.001 or any(abs(math.dist(car.surface(u, t)[1:], (axle, s["wheel"])) - car.arch) < .004 for axle in car.axles)

        for (part, mat), faces in self.nappe.regions.items():
            whole = part in MIROIR
            depth = .040 if part.startswith("door") else .016
            mesh, normals, ring = self.nappe.panneau(faces, jour=.0019, chant=depth, libre=libre)
            self._tole(part, mesh, normals, len(faces), mat, whole)
            if mat == "paint" and part.split("_")[0] in ("hood", "trunk", "fender", "bumper"):
                mesh, normals = self.nappe.revers(faces, .016, ring)
                a.ajouter(part, mesh, "well", normals=normals, miroir=whole)
            elif part.startswith("door"):  # par le jour entre deux garnitures, on ne voit pas l'envers peint
                mesh, normals = self.nappe.revers(faces, .034, ring)
                a.ajouter(part, mesh, "well", normals=normals, miroir=whole)
        self._passages(wheels)
        self._fonds()

    def _tole(self, part, mesh, normals, nb, mat, whole):
        """Pose la tôle et son arête, puis le chant à part, mat et sombre.

        Dans un jour de 4 mm le ciel n'arrive pas : un chant peint renverrait des pointillés clairs.
        """
        verts, faces = mesh
        arete, chant = faces[nb::2], faces[nb + 1::2]
        normals = [np.array(n) for n in normals]
        for b0, a0, a1, b1 in arete:
            for haut, bas in ((a0, a1), (b0, b1)):
                n = normals[haut] + .35 * (normals[bas] - normals[haut])
                normals[bas] = n / np.linalg.norm(n)
        m, n = _garder(verts, normals, faces[:nb] + arete)
        self.a.ajouter(part, m, mat, normals=n, miroir=whole)
        if chant:
            m, n = _garder(verts, normals, chant)
            self.a.ajouter(part, m, "jour", normals=n, miroir=whole)

    def _hors_arches(self, verts, faces):
        """Arrête les fonds au bord des passages de roue : au-delà, ils pendraient devant le pneu."""
        car, verts, dedans = self.car, [tuple(v) for v in verts], set()
        for i, (x, y, z) in enumerate(verts):
            for essieu in car.axles:
                d = math.dist((y, z), (essieu, car.s["wheel"]))
                if abs(x) > .60 and d < car.arch + .004:
                    k = (car.arch + .004) / d
                    verts[i] = (x, essieu + (y - essieu) * k, car.s["wheel"] + (z - car.s["wheel"]) * k)
                    dedans.add(i)
        return verts, [f for f in faces if not dedans.issuperset(f)]

    def _fonds(self):
        """Fond sombre sous chaque jour, solidaire de la caisse."""
        car, a = self.car, self.a
        (h0, h1), (b0, b1) = car.hood, car.bumpers
        d0, dm = car.doors[0][0], car.doors[0][1]
        porte = car.ligne_porte(12)
        paths = [[(h0, 8), (h0, T_HOOD), (h1, T_HOOD)], [(h0, T_HOOD), (h0, T_BOUCLIER), (b0, T_BOUCLIER)],
                 [(U_HAYON, T_GLASS), (U_HAYON, T_HAYON), (3, T_HAYON)], [(U_HAYON, T_HAYON), (b1, T_HAYON)],
                 [(d0, T_GLASS), (d0, T_SILL), (porte[0][0], T_SILL)], [(dm, T_SILL), (dm, T_GLASS)], porte]
        for path in paths:
            mesh = car.groove(path)
            faces = [f for f in mesh[1] if not self._ouvert(mesh[0], f)]
            verts, faces = self._hors_arches(mesh[0], faces)
            a.ajouter("body.seams", (verts, faces), "jour", orient=(0, 0, .5), miroir=True)

    # --- Toit ---
    def baies(self):
        car = self.car
        a, b, c, d = car.s["cabin"]
        x, y = self.cx, self.cy
        f0, f1 = a + .10 * (b - a), b - .015 * (b - a)
        bays = {"windshield": ([(x(f0), y(5)), (x(f0), y(2.30)), (x(f1), y(2.66)), (x(f1), y(5))], [0, .05, .06, 0])}
        f0, f1 = car.f_de(Y_TOIT) + .30 * (d - c), d - .10 * (d - c)
        bays["rear_window"] = ([(x(f0), y(5)), (x(f0), y(2.70)), (x(f1), y(2.30)), (x(f1), y(5))], [0, .05, .05, 0])
        low, high = y(.15), y(1.80)
        pillar, rear = (x(p) for p in car.pillars())
        start, end = x(car.f_de(.70)), x(car.f_de(-1.955))
        bays["window_f*"] = ([(start, low), (pillar - .030, low), (pillar - .030, high), (x(car.f_de(.165)), high - .004)], [.010, .010, .012, .16])
        bays["window_r*"] = ([(pillar + .030, low), (rear - .042, low + .004), (rear - .026, high), (pillar + .030, high)], [.010, .03, .012, .012])
        bays["body.quarter_*"] = ([(rear + .030, low + .012), (end - .02, low + .085), (end - .10, high - .020), (rear + .030, high)], [.02, .05, .08, .012])
        return {k: arrondir(*v) for k, v in bays.items()}

    def _coupes(self, bays):
        """Contours des encadrements de portières et du hayon, sur la surface du pavillon."""
        car, x, y = self.car, self.cx, self.cy
        f, r = bays["window_f*"], bays["window_r*"]
        pillar, rear = (x(p) for p in car.pillars())
        up = .040
        big = dilater(f, up)
        front = [(min(px, pillar), max(py, 0)) for px, py in big]
        front = self._fermer(front, x(car.f_de(.862)) + .002, pillar)
        big = dilater(r, up)
        back = [(max(min(px, rear), pillar), max(py, 0)) for px, py in big]
        top = y(5)
        hayon = [(q[0], min(q[1], top)) for q in dilater(bays["rear_window"], .055)]
        cut = x(car.f_de(Y_TOIT))
        hayon = [(cut if q[0] < min(p[0] for p in bays["rear_window"]) + .02 else x(car.s["cabin"][3]) if q[0] > max(p[0] for p in bays["rear_window"]) else q[0], q[1]) for q in hayon]
        return {"door_f*": self._net(front), "door_r*": self._net(back), "trunk": self._net(hayon)}

    @staticmethod
    def _net(contour):
        out = []
        for p in contour:
            if not out or math.dist(p, out[-1]) > 1e-4:
                out.append(p)
        return out[:-1] if math.dist(out[0], out[-1]) < 1e-4 else out

    @staticmethod
    def _fermer(contour, start, end):
        """Le bas du cadre descend droit jusqu'à la ceinture, de `start` à `end`."""
        high = [p for p in contour if p[1] > .045]
        order = sorted(range(len(high)), key=lambda k: high[k][0])
        ring = [high[k] for k in order]
        return [(start, 0), *ring, (end, 0)]

    def toit(self):
        car, a = self.car, self.a
        bays = self.bays = self.baies()
        cuts = self._coupes(bays)
        top = self.cy(5)
        frames = {}
        for k, c in bays.items():
            axis = k in ("windshield", "rear_window")
            big = dilater(c, .022 if axis else .014)
            frames[k] = [(big[i][0], top if axis and abs(c[i][1] - top) < 1e-6 else min(big[i][1], top)) for i in range(len(c))]
        pillar, rear = (self.cx(p) for p in car.pillars())
        high = self.cy(1.80) + .014

        def cle(f, t, x, y):
            if any(dedans(c, x, y) for c in bays.values()):
                return None
            part = next((k for k, c in cuts.items() if dedans(c, x, y)), "body")
            if any(dedans(c, x, y) for c in frames.values()):
                return part, "laque"
            if y < high and (abs(x - pillar) < .05 or abs(x - rear) < .05):
                return part, "laque"
            return part, "paint"

        length, height = self.cx(car.s["cabin"][3]), top
        nf, nt = math.ceil(length / .055), 18
        fs = [self.cx.inv(length * i / nf) for i in range(nf + 1)]
        ts = [self.cy.inv(height * i / nt) for i in range(nt + 1)]
        nappe = self.nappe_toit = Nappe(car.cabin, car.cabin_normal, fs, ts, self.cx, self.cy, [*bays.values(), *frames.values(), *cuts.values()], [], cle)
        border = {}
        for (part, mat), faces in nappe.regions.items():
            border.setdefault(part, []).extend(faces)
        for part, group in border.items():
            # Bord extérieur de la pièce : en retrait du jour ; les bords de vitre restent en place.
            edges = [e for e in nappe.bord(group) if not self._sur_baie(nappe, e, bays)]
            inward = nappe.retrait(group, edges) if part != "body" else {}
            pos = {k: nappe.pos[k] + inward[k] * .0019 if k in inward and nappe.dom[k][1] > .002 else nappe.pos[k] for q in group for k in q}
            for (own, mat), faces in nappe.regions.items():
                if own != part:
                    continue
                used = sorted({k for q in faces for k in q})
                index = {k: i for i, k in enumerate(used)}
                mesh = [tuple(pos[k]) for k in used], [tuple(index[k] for k in q) for q in faces]
                a.ajouter(part, mesh, mat, normals=[nappe.nor[k] for k in used], miroir=part in MIROIR)
            self._doublure(nappe, part, group, pos)
        self._pieds()
        for k, c in bays.items():
            big = dilater(c, .008)
            if k in ("windshield", "rear_window"):
                big = [(x, min(y, height)) if abs(c[i][1] - height) > 1e-6 else (x, height) for i, (x, y) in enumerate(big)]
            mesh, normals = morceau(car.cabin, car.cabin_normal, self.cx, self.cy, self._alleger(big), -.004, .12)
            dark = k.startswith("body") or k in ("window_r*", "rear_window")
            if k.startswith("body"):
                a.poser("body.quarter_r", np.mean(mesh[0], 0).tolist())
            if k.startswith("window"):
                # La vitre file dans la portière : elle descend le long de son plan.
                p = np.array(mesh[0])
                foot, head = p[p[:, 2] < p[:, 2].min() + .03].mean(0), p[p[:, 2] > p[:, 2].max() - .03].mean(0)
                way = Vector(head - foot).normalized()
                a.poser(k.replace("*", "r"), matrix=repere(Vector(p.mean(0)), way, (0, 1, 0)))
            a.ajouter(k, mesh, "glass_noir" if dark else "glass", normals=normals, miroir=k in MIROIR)

    @staticmethod
    def _sur_baie(nappe, edge, bays):
        m = [(nappe.dom[edge[0]][i] + nappe.dom[edge[1]][i]) / 2 for i in (0, 1)]
        for c in bays.values():
            for p, q in zip(c, c[1:] + c[:1]):
                d = (q[0] - p[0], q[1] - p[1])
                size = d[0] ** 2 + d[1] ** 2
                k = min(max(((m[0] - p[0]) * d[0] + (m[1] - p[1]) * d[1]) / size, 0), 1) if size else 0
                if math.hypot(p[0] + d[0] * k - m[0], p[1] + d[1] * k - m[1]) < .0015:
                    return True
        return False

    def _doublure(self, nappe, part, group, pos):
        """Garniture intérieure d'un encadrement et chants : la tôle a une épaisseur."""
        thick = .020 if part == "body" else .034
        owner = "body.headliner" if part == "body" else part
        mesh, normals = nappe.decalee(group, -thick, -1)
        self.a.ajouter(owner, mesh, "ciel" if part in ("body", "trunk") else "trim", normals=normals, miroir=part in MIROIR)
        verts, quads = [], []
        for p, q in nappe.bord(group):
            if max(nappe.dom[p][1], nappe.dom[q][1]) < 1e-5:
                continue
            n = len(verts)
            for k in (p, q):
                verts += [tuple(pos[k]), tuple(nappe.pos[k] - nappe.nor[k] * thick)]
            quads.append((n + 2, n, n + 1, n + 3))
        self.a.ajouter(owner, (verts, quads), "joint", orient=None, miroir=part in MIROIR)

    def _pieds(self):
        """Pied du pare-brise et de la lunette, sans jour dans les angles."""
        car, a = self.car, self.a
        cab = car.s["cabin"]
        for f, mat, dy, part in ((cab[0] + .0005, "trim", -.004, "body"), (cab[3] - .0005, "joint", .004, "trunk")):
            top = [Vector(car.cabin(f, t)) for t in np.linspace(0, 5, 17)]
            low = [p + Vector((0, dy, -.06)) for p in top]
            n = len(top)
            faces = [(k, k + 1, n + k + 1, n + k) for k in range(n - 1)]
            a.ajouter(part, (top + low, faces), mat, orient=("vers", (0, -dy, 0)), miroir=True)
