"""Sellerie du break : vraies coutures point par point, sièges sport matelassés, volant à méplat.

`Sellerie` complète l'habitacle de l'atelier. Toute « surpiqûre » qu'il trace en fil continu devient
une rangée de points, chacun un brin tendu entre deux trous du cuir.
"""

import math

import cartes
import numpy as np
from habitacle import Habitacle, doux
from maille import arrondir, balayer, boite, deplacer, dilater, joindre, lisse, loft, plaque, repere, rond, tour, tube
from mathutils import Matrix, Vector

POINT, TROU, FIL = .0044, .0022, .00095  # longueur d'un point, vide jusqu'au suivant et rayon du fil (m)


# --- Cartes ---
def _tuile(size):
    y, x = np.mgrid[0:size, 0:size] / size
    return x, y


def carte_cuir():
    """Cuir pleine fleur : cellules fines, plis entre elles et pores."""
    s = 512
    gros = np.clip(cartes.cellules(s, 900, 41) * 2.0, 0, 1)
    fin = np.clip(cartes.cellules(s, 3600, 42) * 1.6, 0, 1)
    return cartes.relief(cartes.flou(gros * 1.0 + fin * .45, 2) + cartes.bruit(s, 6, 43) * .8, 1.9)


def carte_perfore():
    """Cuir perforé : trous de 1 mm en quinconce, sur le même grain."""
    s = 512
    x, y = _tuile(s)
    grain = cartes.flou(np.clip(cartes.cellules(s, 1600, 44) * 2.0, 0, 1), 2) * .5
    n = 10
    d = np.minimum(np.hypot((x * n) % 1 - .5, (y * n) % 1 - .5), np.hypot((x * n + .5) % 1 - .5, (y * n + .5) % 1 - .5))
    return cartes.relief(grain + np.clip((d - .15) / .07, 0, 1) * 7, 1.3)


def carte_matelas():
    """Tissu tissé, matelassé en crêtes : des coussins bombés entre des piqûres en zigzag."""
    s = 1024
    x, y = _tuile(s)
    fil = 72
    chaine = np.abs(np.sin(np.pi * x * fil)) * (.6 + .4 * np.cos(np.pi * (y * fil + np.floor(x * fil))))
    trame = np.abs(np.sin(np.pi * y * fil)) * (.6 - .4 * np.cos(np.pi * (x * fil + np.floor(y * fil))))
    tissu = np.maximum(chaine, trame) * 1.5
    phase = (y * 4 + .55 * (2 * np.abs((x * 2) % 1 - .5))) % 1  # zigzag : quatre rangs, deux crêtes par tuile
    coussin = np.sin(np.pi * phase) ** .45 * 26
    pli = np.abs(phase - .5) > .47
    return cartes.relief(cartes.flou(coussin + tissu * ~pli, 1), .85)


class Sellerie(Habitacle):
    def _coudre(self, part, mesh, miroir):
        """Remplace un fil continu à quatre pans par ses points de couture."""
        v = np.array([tuple(p) for p in mesh[0]])
        n = len(v) // 4
        axe = v[:n * 4].reshape(n, 4, 3).mean(1)
        if len(mesh[1]) == n * 4:  # sans bouchon : la boucle est fermée
            axe = np.vstack([axe, axe[:1]])
        long = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(axe, axis=0), axis=1))])
        pas = POINT + TROU
        count = max(1, round(long[-1] / pas))
        whole = ([], [])
        for k in range(count):
            a = long[-1] * (k + TROU / pas / 2) / count
            b = long[-1] * (k + 1 - TROU / pas / 2) / count
            p, m, q = (np.array([np.interp(s, long, axe[:, i]) for i in range(3)]) for s in (a, (a + b) / 2, b))
            d = Vector(q - p).normalized()
            side = d.cross(Vector((.31, .52, .80))).normalized()
            up = side.cross(d)
            sections = [[Vector(c) + (side * math.cos(w) + up * math.sin(w)) * FIL * e for w in (0, 2.0944, 4.1888)] for c, e in ((p, .45), (m, 1.0), (q, .45))]
            whole = joindre(whole, loft(sections, False))
        self.a.ajouter(part, whole, "surpiqure", miroir=miroir)

    def coutures(self):
        """À partir d'ici, l'atelier coud pour de vrai."""
        pose = self.a.ajouter

        def ajouter(part, mesh, mat, orient="auto", normals=None, uv=None, miroir=False, **autres):
            if mat == "surpiqure" and len(mesh[0]) % 4 == 0 and normals is None and pose is not None:
                self.a.ajouter = pose
                self._coudre(part, mesh, miroir)
                self.a.ajouter = ajouter
                return
            pose(part, mesh, mat, orient=orient, normals=normals, uv=uv, miroir=miroir, **autres)

        self.a.ajouter = ajouter
        return pose

    # --- Sièges ---
    def siege(self, cx):
        """Siège sport : bourrelets hauts, épaules galbées, matelassé en crêtes, coque et réglages."""
        a, c, part = self.a, self.c, "interior"
        z, z0 = c["assise"], c["plancher"]
        lean, tall = c["dossier"]
        split, cols, rows = .60, 48, 34

        def bourrelet(p):
            return doux(abs(p), split - .03, .84) * (1 - .40 * doux(abs(p), .84, 1))

        def piqure(p):
            return -.0060 * math.exp(-((abs(p) - split) / .028) ** 2)

        def dessus(p, q):
            nez = .034 * (1 - q) ** 1.5 - .006 * doux(q, .10, .16) * (1 - doux(q, .16, .24))
            return z + nez - .010 * math.sin(math.pi * q) + .064 * bourrelet(p) * (.62 + .38 * math.sin(math.pi * min(q * 1.1, 1))) + piqure(p)

        def mats(p, q):
            return "insert" if abs(p) < split and .13 < q < .97 else "seat"

        grid = self._coussin(part, cx, .262, .112, -.44, z - .13, dessus, cols, rows, mats, "seat")
        seam = [j for j in range(cols + 1) if abs(abs(-1 + 2 * j / cols) - split) < 1 / cols]
        bords = (min(seam), max(seam))
        for j in bords:
            for dx in (-.0042, .0042):
                a.ajouter(part, tube([Vector(row[j]) + Vector((dx, 0, .0022)) for row in grid[2:-1]], .0008, 4), "surpiqure")
        # Coque de l'assise, glissières et commandes, côté portière.
        out = math.copysign(1, cx)
        for s in (-1, 1):
            pts = arrondir([(-.450, -.060), (.070, -.050), (.100, .012), (.060, .030), (-.300, .040), (-.470, .070)], .020, 5)
            m = Matrix(((0, 0, s, cx + s * .240), (1, 0, 0, 0), (0, 1, 0, z - .070), (0, 0, 0, 1)))
            a.ajouter(part, deplacer(plaque(pts, .020, chamfer=.006), m), "trim")
        for y, h, long in ((-.120, -.062, .070), (-.235, -.055, .030)):
            a.ajouter(part, boite((cx + out * .264, y, z + h), (.012, long, .018), .005), "satin")
        a.ajouter(part, boite((cx, -.17, z0 + (z - .15 - z0) / 2 + .01), (.40, .42, max(z - .15 - z0 - .01, .03)), .015), "trim")
        for dx in (-.17, .17):
            a.ajouter(part, boite((cx + dx, -.15, z0 + .012), (.035, .56, .022), .004), "sombre")
            a.ajouter(part, boite((cx + dx, .135, z0 + .016), (.042, .014, .030), .005), "trim")
        # Dossier : creux lombaire, bourrelets qui enserrent, épaules plus larges que la taille.
        foot = (0, -.435, z - .015)
        up, fwd = Vector((0, -math.sin(lean), math.cos(lean))), Vector((0, math.cos(lean), math.sin(lean)))
        tiers = 38

        def half(v):
            return .232 + .034 * math.exp(-((v - .56) / .24) ** 2) - .062 * doux(v, .72, 1.02)

        def creux(p, v):
            tient = .082 * bourrelet(p) * doux(v, 0, .12) * (1 - .62 * doux(v, .58, .84))
            return tient + .017 * math.exp(-((v - .28) / .16) ** 2) + .010 * doux(v, .80, .92) + piqure(p) * (v < .88) - .0050 * math.exp(-((v - .885) / .018) ** 2) * (abs(p) < split)

        def garni(p, v):
            return "insert" if abs(p) < split and .03 < v < .885 else "seat"

        grid = self._dossier(part, cx, foot, lean, tall, half, creux, lambda v: .092 - .034 * v, cols, tiers, garni, "tableau")
        stop = int(tiers * .885)
        for j in bords:
            for dx in (-.0042, .0042):
                a.ajouter(part, tube([row[j] + Vector((dx, 0, 0)) + fwd * .0022 for row in grid[1:stop + 1]], .0008, 4), "surpiqure")
        a.ajouter(part, tube([grid[stop][j] + fwd * .0020 + up * .0050 for j in range(bords[0], bords[1] + 1)], .0008, 4), "surpiqure")
        # Étiquette de marque, puis vide-poche au dos.
        p = Vector((cx, 0, 0)) + Vector(foot) + up * tall * .935 + fwd * (creux(0, .935) + .0004)
        self.crete(part, repere(p, fwd, (-1, 0, 0)), .020, "satin")
        dos = Vector((cx, 0, 0)) + Vector(foot) + up * tall * .34 - fwd * .092
        a.ajouter(part, deplacer(plaque(arrondir([(-.170, -.13), (.170, -.13), (.165, .11), (-.165, .11)], .03, 5), .012, chamfer=.005), repere(dos, -fwd, (1, 0, 0))), "trim")
        self._tete(cx, Vector((cx, 0, 0)) + Vector(foot) + up * tall, lean, .128, .082, self.name, .022)

    # --- Planche et console : lumière d'ambiance, tablette de recharge ---
    def ambiance(self):
        """Filet lumineux au ras de la planche et prises de la console."""
        a, c = self.a, self.c
        for x0, x1 in ((-.93, -.52), (.13, .93)):
            a.ajouter("interior.dial", tube([self._point_planche(x, 5.70, .0004) for x in np.linspace(x0, x1, 25)], .0013, 6), "accent")
        # Tablette de recharge : tapis nervuré dans un cadre, au pied de la façade.
        yl, seat = c["levre"], c["assise"]
        p, q = Vector((0, yl - .075, c["planche"] - .357)), Vector((0, yl - .175, seat + .057))
        n = (q - p).cross(Vector((1, 0, 0))).normalized()
        n = n if n.z > 0 else -n
        m = repere((p + q) / 2 + n * .001, n, (1, 0, 0))
        bord = arrondir([(-.060, -.056), (.060, -.056), (.060, .056), (-.060, .056)], .014, 5)
        a.ajouter("interior", deplacer(plaque(bord, .0040, chamfer=.0012), m), "trim")
        a.ajouter("interior", deplacer(tube([Vector((x, y, .0036)) for x, y in dilater(bord, -.0030)], .0011, 6, True), m), "satin")
        for k in range(13):
            a.ajouter("interior", deplacer(boite((0, -.045 + .0075 * k, .0046), (.100, .0030, .0016), .0006), m), "joint")
        self.crete("interior", m @ Matrix.Translation((0, 0, .0052)), .011, "chiffre")
        for s in (-1, 1):
            at = m @ Matrix.Translation((s * .030, .072, .0004))
            a.ajouter("interior", deplacer(plaque(rond(.0085, .0050, 20, 3), .0018, chamfer=.0005), at), "satin")
            a.ajouter("interior", deplacer(plaque(rond(.0052, .0021, 16, 2.4), .0021), at), "well")

    def crete(self, part, m, r, mat):
        """Le motif de la marque, en relief : deux versants."""
        for s in (-1, 1):
            quad = [(0, r * .55), (0, r * .15), (s * r * .75, -r * .55), (s * r, -r * .55)]
            self.a.ajouter(part, deplacer(plaque(quad if s < 0 else quad[::-1], .0012, chamfer=.0003), m), mat)

    # --- Volant ---
    def volant(self):
        """Trois branches, méplat en bas, poignées perforées, moyeu en cuir et branches satinées."""
        a, c, part = self.a, self.c, "interior.steering_wheel"
        m = Matrix.Translation(c["moyeu"]) @ Matrix.Rotation(c["pente"], 4, "X")
        a.poser(part, matrix=m)
        R = c["rayon"]

        def jante(q, k=1.0):
            x, y = R * k * math.cos(q), R * k * math.sin(q)
            plat = -R * .87 * k
            if y < plat:
                y = plat + (y - plat) * .20
            return Vector((x, y, 0))

        def boudin(q):  # poignées : plus épaisses à neuf heures quart, avec un repose-pouce
            return 1 + .13 * math.exp(-((math.sin(q) - .20) / .26) ** 2) + .06 * math.exp(-((math.sin(q) - .52) / .10) ** 2)

        arcs = ((-.36, .72, "perfore"), (.72, math.pi - .72, "tableau"), (math.pi - .72, math.pi + .36, "perfore"), (math.pi + .36, 2 * math.pi - .36, "tableau"))
        for q0, q1, mat in arcs:
            qs = np.linspace(q0, q1, max(10, round((q1 - q0) * 16)))
            path = [jante(q) for q in qs]
            a.ajouter(part, deplacer(balayer(path, rond(.0152, .0172, 18, 2.2), caps=False, scale=lambda k, q0=q0, q1=q1: boudin(q0 + (q1 - q0) * k)), m), mat)
            rang = [(jante(q).normalized() * (jante(q).length - .0154 * boudin(q))) + Vector((0, 0, .0036)) for q in qs]
            a.ajouter(part, deplacer(tube(rang, .0009, 4), m), "surpiqure")
            bague = [jante(q0) + (jante(q0).normalized() * x + Vector((0, 0, y))) * boudin(q0) for x, y in rond(.0154, .0174, 18, 2.2)]
            a.ajouter(part, deplacer(tube(bague, .0007, 5, True), m), "joint")
        # Branches horizontales : corps noir, cadre satiné en boomerang.
        for s in (-1, 1):
            rows = []
            for k in np.linspace(0, 1, 9):
                x = .050 + (R * .955 - .050) * k
                haut = .020 - .007 * math.sin(math.pi * k) + .004 * k
                bas = -.021 + .005 * math.sin(math.pi * k) - .002 * k
                zc = -.010 * (1 - k) ** 2 - .0015
                rows.append([Vector((s * x, y, zc + z)) for y, z in ((bas, -.012), (bas, -.001), (bas + .004, .0036), (haut - .004, .0036), (haut, -.001), (haut, -.012))])
            a.ajouter(part, deplacer(loft(rows), m), "laque")
            cadre = lisse([(s * .056, -.0235, -.004), (s * .090, -.0195, .0012), (s * .128, -.0175, .0014), (s * R * .945, -.0225, .0005)], 6)
            a.ajouter(part, deplacer(balayer(cadre, rond(.0030, .0022, 8, 3)), m), "satin")
        # Branche basse : deux lames satinées qui se rejoignent au méplat.
        for s in (-1, 1):
            path = lisse([(s * .017, -.040, -.012), (s * .019, -.080, -.0075), (s * .024, -.115, -.0035), (s * .034, -R * .868, -.0005)], 6)
            a.ajouter(part, deplacer(balayer(path, rond(.0062, .0034, 10, 3.5), scale=lambda k: 1.15 - .35 * math.sin(math.pi * k)), m), "satin")
        # Moyeu : coussin de cuir plus large en haut, joint net, écu.
        def moyeu(k, z):
            out = []
            for x, y in rond(1, 1, 44, 2.9):
                out.append((x * k * (.061 + .008 * y), y * k * .047 - .002, z))
            return out
        rings = [moyeu(k, z) for k, z in ((.88, -.030), (1.0, -.016), (1.0, .0035), (.985, .0085), (.94, .0120), (.80, .0150), (.72, .0158), (.68, .0142), (.55, .0148), (.25, .0152))]
        a.ajouter(part, deplacer(loft(rings), m), "tableau")
        a.ajouter(part, deplacer(tube([Vector(p) for p in moyeu(.90, .0135)], .0008, 4, True), m), "surpiqure")
        a.ajouter(part, deplacer(tube([Vector(p) for p in moyeu(1.012, .0010)], .0010, 6, True), m), "joint")
        self.embleme_volant(part, m @ Matrix.Translation((0, -.002, .0146)))
        a.ajouter(part, deplacer(tour([(.032, -.012), (.036, -.058), (.036, -.070), (0, -.070)], 28), m), "trim", orient="auto")
        d = (m.to_3x3() @ Vector((0, 0, -1))).normalized()
        hub0 = Vector(c["moyeu"])
        sections = []
        for k, rx, ry in ((.045, .034, .032), (.055, .046, .042), (.12, .052, .050), (.26, .058, .060)):
            g = repere(hub0 + d * k, -d, (1, 0, 0))
            sections.append([g @ Vector((x, y, 0)) for x, y in rond(rx, ry, 26, 3)])
        a.ajouter("interior", loft(sections), "trim")
        self.commodos(hub0 + d * .085, d)

    def embleme_volant(self, part, m):
        from dehors import Dehors
        Dehors(self.t).embleme(part, m, .0165)

    def touches_volant(self):
        """Commandes sur les branches : musique à gauche, régulateur à droite ; elles tournent avec le volant."""
        a, c, part = self.a, self.c, "interior.steering_wheel"
        m = Matrix.Translation(c["moyeu"]) @ Matrix.Rotation(c["pente"], 4, "X")
        for s in (-1, 1):
            at = m @ Matrix.Translation((s * .094, .0010, .0018))
            # Molette crantée au centre, quatre touches autour, liseré satiné.
            tour_ = rond(.0225, .0145, 40, 3.4)
            a.ajouter(part, deplacer(tube([Vector((x, y, .0014)) for x, y in dilater(tour_, .0006)], .0007, 6, True), at), "satin")
            for q0, dx, dy in ((0, .0145, 0), (1, 0, .0088), (2, -.0145, 0), (3, 0, -.0088)):
                w, h = (.0115, .0165) if q0 % 2 == 0 else (.0150, .0062)
                a.ajouter(part, deplacer(plaque(arrondir([(-w / 2, -h / 2), (w / 2, -h / 2), (w / 2, h / 2), (-w / 2, h / 2)], .0022, 4), .0032, chamfer=.0008), at @ Matrix.Translation((dx, dy, 0))), "trim")
                signe = boite((dx, dy, .0034), (.0042, .0007, .0003), 0)
                if q0 < 2:
                    signe = joindre(signe, boite((dx, dy, .0034), (.0007, .0042, .0003), 0))
                a.ajouter(part, deplacer(signe, at), "chiffre")
            roue = [[(x, .0036 * math.cos(q) * k, .0036 * math.sin(q) * k + .0008) for q, k in ((2 * math.pi * j / 32, 1 if j % 2 else .90) for j in range(32))] for x in (-.0040, .0040)]
            a.ajouter(part, deplacer(loft(roue), at), "satin", angle=math.radians(12))
