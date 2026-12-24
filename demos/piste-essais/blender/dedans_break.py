"""Habitacle du break : l'atelier de Dernier Virage, plus les commandes qui bougent une à une.

Chaque commande est un objet `interior.button_<nom>` ou `door_xx.button_<nom>` : Z local sort vers la
main, le jeu l'enfonce le long de cet axe. Le levier, le frein à main, les pédales et les manettes ont
leur origine sur leur articulation.
"""

import math

import numpy as np
from forme import T_GLASS
from habitacle import Habitacle, doux
from maille import arrondir, balayer, boite, deplacer, dilater, joindre, lisse, loft, plaque, repere, rond, texte, tour, tube
from mathutils import Matrix, Vector

# Pictogrammes des touches : traits (x0, y0, x1, y1) dans un carré de côté 2.
TRAITS = {
    "hazard": [(-.9, -.7, .9, -.7), (.9, -.7, 0, .9), (0, .9, -.9, -.7), (-.4, -.4, .4, -.4), (.4, -.4, 0, .35), (0, .35, -.4, -.4)],
    "lock": [(-.6, -.8, .6, -.8), (.6, -.8, .6, .1), (.6, .1, -.6, .1), (-.6, .1, -.6, -.8), (-.35, .1, -.35, .8), (-.35, .8, .35, .8), (.35, .8, .35, .1)],
    "trunk": [(-.9, -.5, .9, -.5), (.9, -.5, .9, .1), (.9, .1, -.4, .1), (-.4, .1, -.9, -.5), (-.4, .1, -.9, .9)],
    "hood": [(-.9, -.5, .9, -.5), (-.9, -.5, -.9, .1), (-.9, .1, .4, .1), (.4, .1, .9, -.5), (.4, .1, .9, .9)],
    "ac": [(-.9, 0, .9, 0), (-.45, -.78, .45, .78), (-.45, .78, .45, -.78)],
    "defrost": [(-.9, -.2, -.6, .7), (-.6, .7, .6, .7), (.6, .7, .9, -.2), (.9, -.2, -.9, -.2), (-.4, -.9, -.2, .3), (.1, -.9, .3, .3)],
    "heat": [(-.5, -.8, -.2, 0), (-.2, 0, -.5, .8), (.1, -.8, .4, 0), (.4, 0, .1, .8)],
    "recirc": [(-.9, -.4, .6, -.4), (.6, -.4, .9, .1), (.9, .1, .3, .5), (.3, .5, -.7, .5), (-.7, .5, -.4, .8), (-.7, .5, -.4, .2)],
    "camera": [(-.9, -.6, .4, -.6), (.4, -.6, .4, .6), (.4, .6, -.9, .6), (-.9, .6, -.9, -.6), (.4, .1, .9, .5), (.9, .5, .9, -.5), (.9, -.5, .4, -.1)],
    "sport": [(.6, .8, -.6, .8), (-.6, .8, -.6, 0), (-.6, 0, .6, 0), (.6, 0, .6, -.8), (.6, -.8, -.6, -.8)],
    "esc": [(-.8, .6, .8, .6), (-.8, .6, -.8, -.1), (.8, .6, .8, -.1), (-.8, -.1, .8, -.1), (-.5, -.9, -.2, -.3), (.2, -.9, .5, -.3)],
    "lights": [(-.1, -.8, -.1, .8), (-.1, .8, .8, .3), (.8, .3, .8, -.3), (.8, -.3, -.1, -.8), (-.4, .5, -.9, .5), (-.4, 0, -.9, 0), (-.4, -.5, -.9, -.5)],
}


class Dedans(Habitacle):
    GOBELETS = ((-.048, -.030), (-.048, -.112))

    def tout(self):
        self.moquette()
        self.portieres()
        self.planche()
        self.combine()
        self._comme("lisiere", self.volant)
        self.console()
        self.ecran()
        self.climatisation()
        self.touches_volant()
        self.contact()
        self.frein_a_main()
        self.pedales()
        for x in (.4, -.4):
            self._comme("lisiere", self.siege, x)
        self._comme("lisiere", self.banquette)
        self.ceintures()
        self.plafond()
        self.coffre()

    def _comme(self, style, do, *args):
        """Reprend le dessin d'une autre voiture de l'atelier, aux cotes de celle-ci."""
        own, self.name = self.name, style
        try:
            do(*args)
        finally:
            self.name = own

    # --- Outils ---
    def _touche(self, part, m, w, h, mat="trim", signe=None, haut=.005, lampe="chiffre"):
        """Touche enfonçable : origine au ras de la façade, Z local vers la main."""
        a = self.a
        a.poser(part, matrix=m)
        a.ajouter(part, deplacer(plaque(arrondir([(-w / 2, -h / 2), (w / 2, -h / 2), (w / 2, h / 2), (-w / 2, h / 2)], min(w, h) * .18, 3), haut + .006, chamfer=.0012), m @ Matrix.Translation((0, 0, -.006))), mat)
        if signe:
            size, n = min(w, h) * .26, m.to_3x3().col[2]
            mesh = ([], [])
            for x0, y0, x1, y1 in TRAITS[signe]:
                p, q = Vector((x0, y0, 0)) * size, Vector((x1, y1, 0)) * size
                d = (q - p).normalized()
                s = Vector((-d.y, d.x, 0)) * size * .10
                z = Vector((0, 0, haut + .0004))
                mesh = joindre(mesh, ([p - s - d * size * .1 + z, q - s + d * size * .1 + z, q + s + d * size * .1 + z, p + s - d * size * .1 + z], [(0, 1, 2, 3)]))
            a.ajouter(part, deplacer(mesh, m), lampe, orient=("vers", n))

    def _molette(self, part, m, r, haut=.018):
        """Bouton rotatif cranté, avec son repère."""
        a, n = self.a, m.to_3x3().col[2]
        a.poser(part, matrix=m)
        side = [[(x * (1 if k % 2 else .955), y * (1 if k % 2 else .955), z) for k, (x, y) in enumerate(rond(rr, rr, 40))] for rr, z in ((r, .001), (r * .96, haut))]
        a.ajouter(part, deplacer(loft(side, False), m), "satin", angle=math.radians(12))
        a.ajouter(part, deplacer(tour([(0, haut - .001), (r * .80, haut - .0005), (r * .90, haut + .0012), (r * .97, haut - .001)], 32), m), "laque", orient=("vers", n))
        a.ajouter(part, deplacer(boite((0, r * .55, haut + .0004), (.0016, r * .5, .0008), 0), m), "accent")

    # --- Portières ---
    def leve_vitres(self, part, k, arm):
        """Quatre commandes de vitres côté conducteur, une seule ailleurs, chacune à bascule."""
        a = self.a
        for side, sign in (("r", 1), ("l", -1)):
            own = part.replace("*", side)
            door = own.split(".")[0]
            x = arm.x + .026
            rows = [(door[5:], 0, 0)]
            if door == "door_fl":  # conducteur : avant gauche, avant droite, arrière gauche, arrière droite
                rows = [("fl", .012, 0), ("fr", -.014, 0), ("rl", .012, -.040), ("rr", -.014, -.040)]
            wide, long = (.062, .092) if len(rows) == 4 else (.036, .046)
            mid = (x, arm.y - (.020 if len(rows) == 4 else 0), arm.z + .008)
            a.ajouter(own, boite((mid[0] * sign, mid[1], mid[2]), (wide, long, .010), .004), "laque")
            for name, dx, dy in rows:
                m = Matrix.Translation(((x + dx) * sign, arm.y + dy, arm.z + .0135))
                key = f"{door}.button_window_{name}"
                a.poser(key, matrix=m)
                a.ajouter(key, deplacer(loft([[(xx, y, z) for y, z in ((-.014, -.004), (.014, -.004), (.0145, .0075), (.008, .0045), (-.010, .0035), (-.0145, .0025))] for xx in (-.0095, .0095)]), m), "trim")
                a.ajouter(key, deplacer(boite((0, .0118, .0068), (.007, .0014, .0010), 0), m), "chiffre")

    # --- Volant et manettes ---
    def commodos(self, root, axis):
        a = self.a
        for key, s in (("l", -1), ("r", 1)):
            part = f"interior.stalk_{key}"
            # L'axe local de la manette suit la colonne : le jeu la bascule autour.
            a.poser(part, matrix=repere(root + Vector((s * .036, 0, 0)), -axis, (1, 0, 0)))
            path = [root + Vector((s * .036, 0, 0)), root + Vector((s * .085, -.004, .008)), root + Vector((s * .158, -.012, .022))]
            a.ajouter(part, balayer(lisse(path, 5), rond(.0085, .0060, 12, 2.6), up=tuple(axis), scale=lambda k: .8 + .45 * k), "trim")
            tip = path[-1]
            d = (path[-1] - path[1]).normalized()
            a.ajouter(part, deplacer(tour([(0, .0145), (.0085, .0140), (.0105, .012), (.0108, 0), (0, 0)], 18), repere(tip - d * .004, d, (0, 1, 0))), "laque")
            for k in (.42, .56):
                p = path[1].lerp(tip, k + .1)
                a.ajouter(part, deplacer(tour([(.0092, -.0008), (.0098, -.0008), (.0098, .0008), (.0092, .0008), (.0092, -.0008)], 18), repere(p, d, (0, 1, 0))), "chiffre")

    def touches_volant(self):
        """Commandes sur les branches : musique à gauche, régulateur à droite ; elles tournent avec le volant."""
        a, c, part = self.a, self.c, "interior.steering_wheel"
        m = Matrix.Translation(c["moyeu"]) @ Matrix.Rotation(c["pente"], 4, "X")
        for s in (-1, 1):
            at = m @ Matrix.Translation((s * .088, .002, .0042))
            pad = [(x, y) for x, y in rond(.021, .017, 24, 3.2)]
            a.ajouter(part, deplacer(plaque(pad, .0050, chamfer=.0015), at), "laque")
            for dx, dy, w, h in ((0, 0, .010, .010), (-.0135, 0, .006, .012), (.0135, 0, .006, .012), (0, .0115, .014, .005), (0, -.0115, .014, .005)):
                a.ajouter(part, deplacer(boite((dx, dy, .0062), (w, h, .0030), .0010), at), "trim")
                a.ajouter(part, deplacer(boite((dx, dy, .0079), (w * .4, h * .22, .0004), 0), at), "chiffre")

    # --- Écran central : le jeu y pose son écran vivant ---
    def ecran(self):
        a, c = self.a, self.c
        zt, yl = c["planche"], c["levre"]
        w, h = .270, .152
        m = repere(Vector((0, yl - .022, zt + .026)), Vector((-.10, -1, .20)), (1, 0, 0))
        box = arrondir([(-w / 2 - .007, -h / 2 - .007), (w / 2 + .007, -h / 2 - .007), (w / 2 + .007, h / 2 + .007), (-w / 2 - .007, h / 2 + .007)], .010, 5)
        a.ajouter("interior", deplacer(plaque(box, .011, chamfer=.002), m @ Matrix.Translation((0, 0, -.011))), "laque")
        a.ajouter("interior", deplacer(tube([Vector((x, y, -.003)) for x, y in dilater(box, .0008)], .0015, 5, True), m), "satin")
        a.poser("interior.screen", matrix=m)
        verts = [m @ Vector((x * w / 2, y * h / 2, .0006)) for x, y in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        a.ajouter("interior.screen", (verts, [(0, 1, 2, 3)]), "ecran_noir", orient=None, uv=[(0, 1), (1, 1), (1, 0), (0, 0)])
        a.ajouter("interior", boite((0, yl + .016, zt - .03), (.12, .05, .10), .014), "laque")

    def climatisation(self):
        """Façade basse : deux molettes de température, volume, et deux rangées de touches."""
        a, c = self.a, self.c
        zt, yl = c["planche"], c["levre"]
        n = Vector((0, -1, .40))
        g = repere(Vector((0, yl - .012, zt - .186)), n, (1, 0, 0))
        wide = .128
        base = arrondir([(-wide, -.036), (wide, -.036), (wide, .036), (-wide, .036)], .010, 4)
        a.ajouter("interior", deplacer(plaque(base, .040, chamfer=.002), g @ Matrix.Translation((0, 0, -.040))), "laque")
        a.ajouter("interior", deplacer(tube([Vector((x, y, -.001)) for x, y in dilater(base, .0006)], .0014, 5, True), g), "satin")
        for key, x, y, r in (("temp_l", -.102, .006, .0175), ("temp_r", .102, .006, .0175), ("volume", 0, .016, .0125)):
            m = g @ Matrix.Translation((x, y, 0))
            self._molette(f"interior.knob_{key}", m, r)
            a.ajouter("interior.dial", deplacer(tour([(r + .0030, .0005), (r + .0038, .0005)], 30, (math.radians(-40), math.radians(220))), m), "accent" if key != "volume" else "chiffre", orient=("vers", n))
        for k, name in enumerate(("ac", "defrost", "recirc", "heat")):
            x = (-.066, -.034, .034, .066)[k]
            self._touche(f"interior.button_{name}", g @ Matrix.Translation((x, .016, 0)), .028, .017, signe=name)
        for k, name in enumerate(("lock", "sport", "hazard", "esc", "camera")):
            self._touche(f"interior.button_{name}", g @ Matrix.Translation((-.064 + .032 * k, -.018, 0)), .029, .017, signe=name, lampe="rouge" if name == "hazard" else "chiffre")

    def contact(self):
        """Bouton de démarrage, feux, coffre et capot, de part et d'autre du volant."""
        a = self.a
        p = self._point_planche(-.325, 7.6, .0)
        m = repere(p, (0, -1, .25), (1, 0, 0))
        a.ajouter("interior", deplacer(tour([(.0175, -.004), (.0175, .003), (.0205, .0042), (.0225, .001), (.0225, -.006)], 32), m), "satin", orient="auto")
        part = "interior.button_start"
        a.poser(part, matrix=m)
        a.ajouter(part, deplacer(tour([(0, .0046), (.0150, .0040), (.0168, .0025), (.0168, -.006)], 32), m), "laque", orient=("vers", m.to_3x3().col[2]))
        for k, (word, y) in enumerate((("START", .0032), ("STOP", -.0042))):
            a.ajouter(part, deplacer(texte(word, .0050, 0, None, 1.1, 2), m @ Matrix.Translation((0, y, .0049))), "accent" if k == 0 else "chiffre", orient=("vers", m.to_3x3().col[2]))
        for k, name in enumerate(("lights", "trunk", "hood")):
            p = self._point_planche(-.74 + .075 * k, 8.4, .001)
            self._touche(f"interior.button_{name}", repere(p, (0, -1, .15), (1, 0, 0)), .034, .022, signe=name)

    # --- Levier et frein à main ---
    def _levier(self, p):
        a = self.a
        part = "interior.gear_lever"
        pivot = p - Vector((0, 0, .055))
        a.poser(part, matrix=Matrix.Translation(pivot))  # Z monte : le jeu le bascule autour de X et de Y
        up = Vector((0, -.10, 1)).normalized()
        folds = []
        for k in range(9):
            r = .045 - .034 * (k / 8) ** .7 + (.0028 if k % 2 else 0)
            at = p + up * .062 * k / 8
            folds.append([at + Vector((x, y, 0)) for x, y in rond(r, r * 1.12, 22, 3)])
        a.ajouter(part, loft(folds), "seat")
        a.ajouter(part, tube([pivot, p + up * .118], .0060, 12), "satin")
        a.ajouter(part, deplacer(tour([(.0060, .058), (.0125, .060), (.0130, .066), (.0060, .070)], 20), repere(p, up)), "chrome", orient="auto")
        m = repere(p + up * .128, up)
        ball = [(.0245 * math.sin(q), -.0270 * math.cos(q)) for q in np.linspace(.30, math.pi - .55, 14)]
        a.ajouter(part, deplacer(tour([(0, ball[0][1]), *ball], 26), m), "seat", orient="auto")
        top = ball[-1]
        a.ajouter(part, deplacer(tour([(0, top[1] + .0012), (top[0] * .9, top[1] + .0008), (top[0], top[1] - .0006)], 26), m), "laque", orient=("vers", up))
        n, z = m.to_3x3().col[2], top[1] + .0016
        grid = ([], [])
        for q in range(4):  # R à gauche, puis 1-2, 3-4, 5-6
            x = -.0062 + .0041 * q
            grid = joindre(grid, boite((x, .0012 if q == 0 else 0, z), (.0006, .0050 if q == 0 else .0076, .0004), 0))
        grid = joindre(grid, boite((0, 0, z), (.0129, .0006, .0004), 0))
        a.ajouter(part, deplacer(grid, m), "chiffre")
        for word, x, y in (("R", -.0062, .0058), ("1", -.0021, .0058), ("2", -.0021, -.0058), ("3", .0020, .0058), ("4", .0020, -.0058), ("5", .0061, .0058), ("6", .0061, -.0058)):
            a.ajouter(part, deplacer(texte(word, .0030, 0, None, 1, 1), m @ Matrix.Translation((x, y, z))), "chiffre", orient=("vers", n))
        frame = [p + Vector((x, y, .001)) for x, y in rond(.049, .056, 30, 3.4)]
        a.ajouter("interior", tube(frame, .0032, 6, True), "satin")
        a.ajouter("interior", (frame, [tuple(range(len(frame)))]), "well", orient=("vers", (0, 0, 1)))

    def frein_a_main(self):
        a, part = self.a, "interior.handbrake"
        top = self.c["assise"] + .035
        pivot = Vector((.050, -.150, top - .008))
        a.poser(part, matrix=repere(pivot, (1, 0, 0), (0, 1, 0)))
        path = [pivot, pivot + Vector((0, .035, .014)), pivot + Vector((0, .085, .030)), pivot + Vector((0, .178, .036))]
        a.ajouter(part, balayer(lisse(path, 5), rond(.0135, .0120, 16, 2.6), up=(1, 0, 0), scale=lambda k: .85 + .22 * doux(k, .3, .6)), "seat")
        tip = path[-1]
        d = (path[-1] - path[-2]).normalized()
        a.ajouter(part, deplacer(tour([(0, .013), (.0070, .0125), (.0075, .0), (0, 0)], 18), repere(tip, d, (1, 0, 0))), "chrome")
        a.ajouter(part, deplacer(tour([(.0130, -.004), (.0150, -.002), (.0150, .001), (.0070, .003)], 22), repere(tip, d, (1, 0, 0))), "satin", orient="auto")
        a.ajouter(part, tube([p + Vector((0, 0, .0135)) for p in lisse(path[1:], 5)], .0011, 4), "surpiqure")
        slot = [Vector((.050 + x, -.108 + y, top + .0022)) for x, y in rond(.020, .056, 24, 4)]
        a.ajouter("interior", (slot, [tuple(range(len(slot)))]), "well", orient=("vers", (0, 0, 1)))
        a.ajouter("interior", tube(slot, .0022, 6, True), "satin")

    # --- Pédalier suspendu : chaque pédale tourne autour de son axe, en haut ---
    def pedales(self):
        a, c = self.a, self.c
        front = min(self.s["wheelbase"] / 2 - self.car.arch + .06, .95)
        z0, y0 = c["plancher"], front - .20
        axis_z, axis_y = z0 + .36, front - .06
        a.ajouter("interior", tube([(-.545, axis_y, axis_z), (-.265, axis_y, axis_z)], .009, 12), "acier")
        a.ajouter("interior", boite((-.405, axis_y + .030, axis_z + .012), (.30, .040, .080), .006), "noir_epoxy")
        rows = (("gas", -.300, .050, .150, .000), ("brake", -.400, .074, .068, .030), ("clutch", -.500, .066, .068, .030))
        for name, x, wide, tall, up in rows:
            part = f"interior.pedal_{name}"
            pivot = Vector((x, axis_y, axis_z))
            a.poser(part, matrix=repere(pivot, (1, 0, 0), (0, 1, 0)))
            m = repere((x, y0 + (.018 if name == "gas" else 0), z0 + .050 + tall / 2 + up), (0, -1, .55), (1, 0, 0))
            pts = arrondir([(-wide / 2, -tall / 2), (wide / 2, -tall / 2), (wide / 2, tall / 2), (-wide / 2, tall / 2)], .010, 3)
            a.ajouter(part, deplacer(plaque(pts, .007, chamfer=.002), m), "satin")
            n = max(3, round(tall / .020))
            for k in range(n):
                a.ajouter(part, deplacer(boite((0, (k - (n - 1) / 2) * tall / (n + .3), .0078), (wide * .74, .0065, .004), .0015), m), "joint")
            top = m @ Vector((0, tall * .25, -.001))
            a.ajouter(part, balayer(lisse([top, top + Vector((0, .055, .040)), pivot + Vector((0, .010, -.11)), pivot], 6), rond(.0050, .0105, 12, 3), up=(1, 0, 0)), "noir_epoxy")
            a.ajouter(part, tube([pivot - Vector((.016, 0, 0)), pivot + Vector((.016, 0, 0))], .0150, 16), "metal")
        # Repose-pied.
        m = repere((-.585, y0 + .02, z0 + .115), (0, -1, .62), (1, 0, 0))
        a.ajouter("interior", deplacer(plaque(arrondir([(-.030, -.085), (.030, -.085), (.030, .085), (-.030, .085)], .010, 3), .010, chamfer=.002), m), "satin")

    # --- Coffre ---
    def _plage_arriere(self):
        """Passages de roue habillés et marche derrière les sièges avant ; le reste est dans `coffre`."""
        axle, r, inner = -self.s["wheelbase"] / 2, self.car.arch + .030, .56 * self.s["width"] / 2 - .014
        arc = [(axle + r * math.cos(q), self.s["wheel"] + r * math.sin(q)) for q in np.linspace(-.35, 2.9, 20)]
        rows = [[(inner, y, z), (self.paroi(y, max(z, .35)) - .05, y, z)] for y, z in arc]
        self.nappe("interior", rows, "moquette", ("vers", (0, .4, 1)), True)
        self.a.ajouter("interior", ([(inner, y, z) for y, z in arc], [tuple(range(len(arc)))]), "moquette", orient=("vers", (-1, 0, 0)), miroir=True)
        rows = [[(x * .66, y, z) for x in (0, .5, 1)] for y, z in ((-.86, self.c["plancher"]), (-.875, self.c["plancher"] + .16))]
        self.nappe("interior", rows, "moquette", ("vers", (0, 1, 0)), True)

    def coffre(self):
        """Plancher de chargement plat, flancs garnis, rails, anneaux, cache-bagages et prise 12 V."""
        a, car = self.a, self.car
        z0, y0, y1 = .600, -1.36, -2.205
        inner = .56 * self.s["width"] / 2 - .016
        rows = []
        for y in np.linspace(y0, y1, 8):
            wide = max(inner, 0) if y > -1.35 - car.arch - .03 else self.paroi(y, .62) - .070
            rows.append([(x * wide, y, z0) for x in (0, .25, .5, .75, 1)])
        self.nappe("interior", rows, "moquette", ("vers", (0, 0, 1)), True)
        for x in (.18, .44):
            a.ajouter("interior", boite((x, (y0 + y1) / 2 - .05, z0 + .003), (.020, .66, .006), .002), "satin", miroir=True)
        # Flancs, du plancher au bas des vitres.
        rows = []
        for y in np.linspace(-1.14, y1, 13):
            top = car.surface(car.along(max(y, -2.14)), T_GLASS)[2] - .010
            past = y < -1.35 - car.arch - .02
            low = z0 if past else self.s["wheel"] + math.sqrt(max((car.arch + .030) ** 2 - (y + 1.35) ** 2, 0))
            low = min(max(low, z0), top - .05)
            rows.append([(self.paroi(max(y, -2.14), low + (top - low) * v) - .062 - .010 * math.sin(math.pi * v), y, low + (top - low) * v) for v in np.linspace(0, 1, 7)])
        self.nappe("interior", rows, lambda i, j: "tableau" if j > 3 else "bas", ("vers", (-1, 0, 0)), True)
        # Seuil de chargement.
        half = self.paroi(-2.10, .62) - .055
        a.ajouter("interior", boite((0, y1 - .010, z0 + .002), (half * 1.94, .045, .030), .008), "trim")
        for k in range(9):
            a.ajouter("interior", boite(((k - 4) * .105, y1 - .010, z0 + .0178), (.070, .022, .0030), .001), "satin")
        # Anneaux d'arrimage.
        for y in (-1.50, -2.08):
            a.ajouter("interior", deplacer(tube([(.014 * math.cos(q), .014 * math.sin(q), 0) for q in np.linspace(0, 2 * math.pi, 16, endpoint=False)], .0026, 6, True), repere((.44, y, z0 + .015), (0, .3, 1))), "chrome", miroir=True)
        # Enrouleur du cache-bagages.
        y = -1.555
        z = car.surface(car.along(y), T_GLASS)[2] - .040
        wide = self.paroi(y, z) - .070
        a.ajouter("interior", balayer([(-wide, y, z), (wide, y, z)], rond(.030, .026, 18, 2.6), up=(0, 0, 1)), "trim")
        a.ajouter("interior", boite((0, y - .034, z - .002), (wide * 1.7, .016, .010), .003), "tableau")
        a.ajouter("interior", boite((0, y - .044, z - .002), (.14, .014, .014), .004), "satin")
        # Plafonnier de coffre et prise 12 V.
        a.ajouter("interior", boite((self.paroi(-2.0, .82) - .078, -1.98, .84), (.010, .060, .030), .004), "verre_lampe", miroir=True)


def tout(tole):
    Dedans(tole).tout()
