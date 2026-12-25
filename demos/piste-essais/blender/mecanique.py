"""Mécanique du break : moteur diesel, boîte 6, direction, suspension, transmission, échappement, baie.

Chaque pièce mobile est un objet dont l'origine est sur son axe, Z local le long de cet axe ; le jeu
déduit course, longueur et phase de ces seules places (docs/wiki/Mecanique-visible.md). Le moteur est
dessiné cylindre 1 au point mort haut. Cotes en mètres.
"""

import math

import numpy as np
from maille import arrondir, balayer, boite, deplacer, joindre, lisse, loft, plaque, repere, rond, texte, tour, tube
from mathutils import Matrix, Vector

X, Z = Vector((1, 0, 0)), Vector((0, 0, 1))
# --- Moteur : 4 cylindres en ligne, 1 998 cm³ (85 × 88 mm), posé en travers ---
VILO = Vector((0, 1.520, .392))
COURSE, BIELLE, ALESAGE = .088, .146, .085
CYL = [.373, .281, .189, .097]  # du côté distribution au volant moteur
MANETONS = [0, math.pi, math.pi, 0]
R = COURSE / 2
PLAN = VILO.z + BIELLE + R + .046  # plan de joint de culasse
ARBRES = (("in", VILO.y + .034), ("ex", VILO.y - .034))
Z_CAMES = PLAN + .118
# --- Boîte : rapports et pont (les mêmes que dans cevenne.sevehicle) ---
RAPPORTS = (3.73, 1.95, 1.25, .87, .70, .59)
PONT = 3.90
ENTRAXE, PIGNON = .084, .0235
DIFF = Vector((-.115, 1.350, .335))


def _arbre_secondaire():
    """Place de l'arbre secondaire : à l'entraxe du primaire et au contact de la couronne."""
    p, q = Vector((VILO.y, VILO.z)), Vector((DIFF.y, DIFF.z))
    d, r0, r1 = (q - p).length, ENTRAXE, PIGNON * (1 + PONT)
    a = (d * d + r0 * r0 - r1 * r1) / (2 * d)
    h = math.sqrt(max(r0 * r0 - a * a, 0))
    e = (q - p) / d
    return p + e * a + Vector((-e.y, e.x)) * h


SECOND = _arbre_secondaire()
if SECOND.y > VILO.z:
    raise SystemExit("arbre secondaire au-dessus du primaire")

# --- Trains roulants, côté droit (reflet à gauche) ---
ROUE_AV, ROUE_AR = Vector((.7875, 1.35, .328)), Vector((.7875, -1.35, .328))
JAMBE = (Vector((.560, 1.325, .800)), Vector((.648, 1.345, .400)))
BRAS = (Vector((.345, 1.350, .228)), Vector((.668, 1.350, .212)))
BIELLETTE = (Vector((.335, 1.168, .268)), Vector((.655, 1.205, .262)))
CREMAILLERE = Vector((0, 1.168, .268))
PIGNON_DIR = Vector((-.255, 1.160, .285))


def cyl(p, q, r, sides=20, chanfrein=.0, r1=None):
    """Cylindre plein de p à q."""
    p, q = Vector(p), Vector(q)
    long, r1 = (q - p).length, r if r1 is None else r1
    c = min(chanfrein, long * .3)
    prof = [(0, 0), (r - c, 0), (r, c), (r1, long - c), (r1 - c, long), (0, long)] if c else [(0, 0), (r, 0), (r1, long), (0, long)]
    return deplacer(tour(prof, sides), repere(p, q - p, (0, 1, 0) if abs((q - p).normalized().x) > .9 else (1, 0, 0)))


def tore(center, axis, r, w, sides=24):
    m = repere(center, axis, (0, 1, 0) if abs(Vector(axis).normalized().x) > .9 else (1, 0, 0))
    return deplacer(tour([(r - w, -w), (r + w, -w), (r + w, w), (r - w, w), (r - w, -w)], sides), m)


def engrenage(r, wide, trou, module=.0024, voile=None, helice=.35):
    """Pignon à denture taillée, épaisseur `wide` centrée, axe Z."""
    n = max(9, round(2 * r / module))
    m = 2 * r / n
    outer = []
    for k in range(n):
        for da, dr in ((-.50, -1.15), (-.29, -1.15), (-.13, .92), (.13, .92), (.29, -1.15)):
            outer.append((2 * math.pi * (k + da) / n, r + dr * m))
    twist = helice * wide / r
    count = len(outer)
    rings = []
    for z, tw in ((-wide / 2, -twist / 2), (wide / 2, twist / 2)):
        rings.append([(rr * math.cos(a + tw), rr * math.sin(a + tw), z) for a, rr in outer])
    inner = r - 2.4 * m
    hub = [[(min(inner, r - 1.15 * m) * math.cos(a + tw), min(inner, r - 1.15 * m) * math.sin(a + tw), z) for a, _ in outer] for z, tw in ((-wide / 2, -twist / 2), (wide / 2, twist / 2))]
    verts = rings[0] + rings[1] + hub[0] + hub[1]
    faces = []
    for j in range(count):
        k = (j + 1) % count
        faces += [(j, k, count + k, count + j), (2 * count + j, 2 * count + k, k, j), (count + j, count + k, 3 * count + k, 3 * count + j)]
    web = voile or wide * .55
    disc = tour([(trou, -wide * .62), (trou * 1.55, -wide * .62), (trou * 1.6, -web / 2), (inner, -web / 2), (inner, web / 2), (trou * 1.6, web / 2),
                 (trou * 1.55, wide * .62), (trou, wide * .62), (trou, -wide * .62)] if inner > trou * 1.7 else [(trou, -wide / 2), (inner, -wide / 2), (inner, wide / 2), (trou, wide / 2), (trou, -wide / 2)], 28)
    return (verts, faces), disc


class Mecanique:
    def __init__(self, tole):
        self.t, self.a, self.car, self.s = tole, tole.a, tole.car, tole.car.s

    def tourne(self, part, origin, axis=X):
        """Pose une pièce qui tourne ou coulisse le long de `axis`."""
        self.a.poser(part, matrix=repere(origin, axis, (0, 1, 0) if abs(Vector(axis).normalized().x) > .9 else (1, 0, 0)))

    def cote(self, fait):
        """Fait la pièce de droite puis son reflet : `fait(suffixe, reflet)`."""
        for key, sign in (("r", 1), ("l", -1)):
            fait(key, lambda p, sign=sign: Vector((p[0] * sign, p[1], p[2])))

    # --- Attelage mobile ---
    def vilebrequin(self):
        a, part = self.a, "engine.crankshaft"
        self.tourne(part, VILO)
        up = [Vector((0, math.sin(q), math.cos(q))) * R for q in MANETONS]
        x0, x1 = CYL[-1] - .066, CYL[0] + .092
        a.ajouter(part, cyl(VILO + X * x0, VILO + X * (CYL[-1] - .021), .0275, 24), "acier")
        a.ajouter(part, cyl(VILO + X * (CYL[0] + .021), VILO + X * x1, .0200, 24, .002), "acier")
        for k in range(3):
            a.ajouter(part, cyl(VILO + X * (CYL[k + 1] + .021), VILO + X * (CYL[k] - .021), .0275, 24), "acier")
        for c, pin in zip(CYL, up):
            a.ajouter(part, cyl(VILO + pin + X * (c - .021), VILO + pin + X * (c + .021), .0240, 22), "acier")
            for side in (-1, 1):
                # Joue et contrepoids : contour en éventail.
                e = pin.normalized()
                s = X.cross(e)
                pts = [(math.sin(q) * .034, R + math.cos(q) * .034) for q in np.linspace(-1.75, 1.75, 11)]
                pts += [(math.sin(q) * .066, -math.cos(q) * .066) for q in np.linspace(1.05, -1.05, 13)]
                at = VILO + X * (c + side * .0185)
                rings = [[at + s * u * k + e * v * k + X * dx for u, v in pts] for dx, k in ((-.0085, .97), (-.0065, 1), (.0065, 1), (.0085, .97))]
                a.ajouter(part, loft(rings), "fonte")
        fly = "engine.flywheel"
        self.tourne(fly, VILO + X * .012)
        g, d = engrenage(.134, .012, .030, .0032, .010, 0)
        m = repere(VILO + X * .012, X, (0, 1, 0))
        a.ajouter(fly, deplacer(g, m), "acier")
        a.ajouter(fly, deplacer(d, m), "fonte")
        # Embrayage : mécanisme et diaphragme.
        cover = tour([(.030, -.036), (.060, -.040), (.098, -.030), (.112, -.012), (.118, -.007)], 36)
        a.ajouter(fly, deplacer(cover, m), "metal")
        for k in range(12):
            q = 2 * math.pi * k / 12
            a.ajouter(fly, deplacer(boite((.052 * math.cos(q), .052 * math.sin(q), -.0405), (.040, .008, .002), .0006, (0, 0, q)), m), "acier")

    def pistons(self):
        a = self.a
        for i, (c, q) in enumerate(zip(CYL, MANETONS), 1):
            pin = VILO + X * c + Vector((0, math.sin(q), math.cos(q))) * R
            axe = Vector((pin.x, VILO.y, pin.z + BIELLE))
            part = f"engine.piston_{i}"
            self.tourne(part, axe)
            r = ALESAGE / 2 - .0006
            crown = .045
            prof = [(0, crown - .013), (.012, crown - .009), (.022, crown - .015), (.0275, crown - .002), (.030, crown), (r - .001, crown), (r, crown - .001)]
            for z in (.036, .029, .021):
                prof += [(r, z + .0016), (r - .003, z + .0016), (r - .003, z - .0004), (r, z - .0004)]
            prof += [(r, -.004), (r - .004, -.006), (r - .004, .012), (0, .012)]
            a.ajouter(part, deplacer(tour(prof, 36), Matrix.Translation(axe)), "alu")
            for z in (.0366, .0296, .0216):
                a.ajouter(part, deplacer(tour([(r - .002, z - .0008), (r + .0004, z - .0008), (r + .0004, z + .0008), (r - .002, z + .0008)], 36), Matrix.Translation(axe)), "acier")
            # Jupe coupée sur les côtés, bossages et axe.
            for sy in (-1, 1):
                arc = [[axe + Vector((math.sin(k) * rr, sy * math.cos(k) * rr, z)) for k in np.linspace(-.85, .85, 11)] for rr, z in ((r, -.003), (r, -.030), (r - .0035, -.030), (r - .0035, -.003))]
                v = [p for row in arc for p in row]
                f = [(j * 11 + k, j * 11 + k + 1, (j + 1) % 4 * 11 + k + 1, (j + 1) % 4 * 11 + k) for j in range(4) for k in range(10)]
                a.ajouter(part, (v, f), "alu")
            a.ajouter(part, cyl(axe - X * .031, axe + X * .031, .0145, 18), "acier")
            # Bielle : tête en deux parties, fût en I, pied.
            rod = f"engine.rod_{i}"
            self.tourne(rod, pin)
            e = (axe - pin).normalized()
            for center, r0, r1, w in ((pin, .0245, .0370, .0105), (axe, .0147, .0215, .0105)):
                ring = deplacer(tour([(r0, -w), (r1 - .001, -w), (r1, -w + .001), (r1, w - .001), (r1 - .001, w), (r0, w), (r0, -w)], 28), repere(center, X, (0, 1, 0)))
                a.ajouter(rod, ring, "metal")
            for sx in (-1, 1):
                sections = [[pin + e * d + Vector((sx * .0062 + dx, dy * w, 0)) for dx, dy in ((-.0028, -1), (.0028, -1), (.0028, 1), (-.0028, 1))] for d, w in ((.034, .0175), (.070, .0120), (BIELLE - .019, .0095))]
                a.ajouter(rod, loft(sections), "metal")
            sections = [[pin + e * d + Vector((dx * .006, dy * w, 0)) for dx, dy in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for d, w in ((.034, .0060), (BIELLE - .019, .0040))]
            a.ajouter(rod, loft(sections), "metal")
            for sy in (-1, 1):
                a.ajouter(rod, cyl(pin + Vector((0, sy * .0335, -.030)), pin + Vector((0, sy * .0335, .022)), .0058, 10), "acier")
                a.ajouter(rod, cyl(pin + Vector((0, sy * .0335, -.036)), pin + Vector((0, sy * .0335, -.029)), .0085, 6), "acier")

    def distribution(self):
        a = self.a
        ordre = {1: 0, 3: 1, 4: 2, 2: 3}  # combustions, un demi-tour de vilebrequin chacune
        for key, y in ARBRES:
            part = f"engine.camshaft_{key}"
            axe = Vector((0, y, Z_CAMES))
            self.tourne(part, axe)
            a.ajouter(part, cyl(axe + X * .050, axe + X * (CYL[0] + .078), .0115, 18), "acier")
            for i, c in enumerate(CYL, 1):
                # Au PMH de combustion du cylindre 1 : l'échappement s'ouvre 250° après, l'admission 470° après.
                peak = (470 if key == "in" else 250) + 180 * ordre[i]
                lobe = math.radians(-90 + peak / 2)  # vers le bas quand l’arbre a tourné de −peak / 2 autour de +X (marche avant)
                for dx in (-.017, .017):
                    ring = []
                    for q in np.linspace(0, 2 * math.pi, 26, endpoint=False):
                        lift = .0088 * max(math.cos((q - lobe + math.pi) % (2 * math.pi) - math.pi), 0) ** 2.2
                        rr = .0165 + lift
                        ring.append((rr * math.cos(q), rr * math.sin(q)))
                    m = repere(axe + X * (c + dx - .0055), X, (0, 1, 0))
                    a.ajouter(part, deplacer(plaque(ring, .011, chamfer=.0008), m), "acier")
                part_v = f"engine.valve_{key}_{i}"
                foot = Vector((c, y, PLAN - .002))
                self.tourne(part_v, foot, -Z)
                for dx in (-.017, .017):
                    v = foot + X * dx
                    head = tour([(0, .0), (.0135, 0), (.0142, .0018), (.0060, .0085), (.0030, .016), (.0030, .092), (0, .092)], 18)
                    a.ajouter(part_v, deplacer(head, Matrix.Translation(v)), "acier")
                    a.ajouter(part_v, deplacer(tour([(0, .101), (.0120, .101), (.0135, .0995), (.0135, .084), (0, .084)], 18), Matrix.Translation(v)), "metal")
            wheel = engrenage(.0480, .012, .011, .0045, .008, 0)
            m = repere(axe + X * (CYL[0] + .088), X, (0, 1, 0))
            a.ajouter(part, deplacer(wheel[0], m), "metal")
            a.ajouter(part, deplacer(wheel[1], m), "metal")
        # Ressorts de soupapes : dans la culasse.
        for _, y in ARBRES:
            for c in CYL:
                for dx in (-.017, .017):
                    path = [Vector((c + dx + .0095 * math.cos(q), y + .0095 * math.sin(q), PLAN + .040 + .040 * q / (2 * math.pi * 5))) for q in np.linspace(0, 10 * math.pi, 41)]
                    a.ajouter("engine.springs", tube(path, .0014, 4), "ressort")
        # Courroie crantée : du pignon de vilebrequin aux deux arbres.
        px = CYL[0] + .088
        small = engrenage(.0240, .012, .010, .0045, .010, 0)
        m = repere(VILO + X * px, X, (0, 1, 0))
        for mesh in small:
            a.ajouter("engine.crankshaft", deplacer(mesh, m), "metal")
        wheels = [(VILO.y, VILO.z, .0255), (ARBRES[1][1], Z_CAMES, .0495), (ARBRES[0][1], Z_CAMES, .0495)]
        self._courroie("engine.timing_belt", px, wheels, .012, "caoutchouc")

    def _courroie(self, part, x, wheels, wide, mat):
        """Courroie tendue autour de poulies (y, z, rayon), par l'enveloppe convexe."""
        pts = [(y + r * math.cos(q), z + r * math.sin(q)) for y, z, r in wheels for q in np.linspace(0, 2 * math.pi, 40, endpoint=False)]
        pts = sorted(set((round(p, 6), round(q, 6)) for p, q in pts))

        def half(points):
            out = []
            for p in points:
                while len(out) > 1 and (out[-1][0] - out[-2][0]) * (p[1] - out[-2][1]) - (out[-1][1] - out[-2][1]) * (p[0] - out[-2][0]) <= 0:
                    out.pop()
                out.append(p)
            return out[:-1]

        ring = half(pts) + half(pts[::-1])
        c = np.mean(ring, 0)
        sections = []
        for y, z in ring:
            d = Vector((y - c[0], z - c[1])).normalized() * .003
            sections.append([(x - wide / 2, y, z), (x + wide / 2, y, z), (x + wide / 2, y + d.x, z + d.y), (x - wide / 2, y + d.x, z + d.y)])
        self.a.ajouter(part, loft(sections, False, True, True), mat)

    def accessoires(self):
        """Poulies, alternateur, climatisation, pompe à eau, turbo."""
        a, px = self.a, CYL[0] + .118

        def poulie(part, center, r, trou=.008, mat="noir_epoxy"):
            self.tourne(part, center)
            m = repere(center, X, (0, 1, 0))
            prof = [(trou, -.010), (r * .55, -.010), (r * .60, -.004), (r * .84, -.004), (r * .86, -.0125), (r, -.0125)]
            for k in range(5):
                z = -.010 + .005 * k
                prof += [(r, z - .0008), (r - .0025, z + .0005), (r, z + .0018)]
            prof += [(r, .0125), (r * .86, .0125), (r * .84, .004), (r * .60, .004), (r * .55, .010), (trou, .010)]
            a.ajouter(part, deplacer(tour(prof, 36), m), mat)
            for k in range(3):  # trous : la rotation se voit
                q = 2 * math.pi * k / 3
                a.ajouter(part, deplacer(tour([(0, .0046), (r * .10, .0046)], 12), m @ Matrix.Translation((r * .72 * math.cos(q), r * .72 * math.sin(q), 0))), "acier", orient=("vers", X))
            a.ajouter(part, deplacer(tour([(0, .016), (.011, .016), (.013, .010)], 6), m), "acier", orient=("vers", X))

        centers = {"crank": (VILO + X * px, .070), "alternator": (Vector((px, 1.690, .560)), .029), "water": (Vector((px, 1.500, .560)), .050), "ac": (Vector((px, 1.690, .345)), .055)}
        for key, (center, r) in centers.items():
            poulie(f"engine.pulley_{key}", center, r)
        self._courroie("engine.belt", px, [(c.y, c.z, r) for c, r in centers.values()], .022, "caoutchouc")
        # Corps d'alternateur et de compresseur.
        for center, r, long in ((centers["alternator"][0], .062, .135), (centers["ac"][0], .056, .165)):
            a.ajouter("engine.accessories", cyl(center - X * .018, center - X * long, r, 28, .010), "alu")
            for k in range(14):
                q = 2 * math.pi * k / 14
                p = center + Vector((0, math.cos(q), math.sin(q))) * (r + .0005)
                a.ajouter("engine.accessories", boite(p - X * (long / 2), (long * .5, .005, .005), .001, (q, 0, 0)), "metal")
        a.ajouter("engine.accessories", cyl(centers["water"][0] - X * .015, centers["water"][0] - X * .045, .040, 24, .006), "alu")
        # Démarreur et filtre à huile.
        a.ajouter("engine.accessories", cyl((.040, 1.655, .330), (.230, 1.655, .330), .036, 22, .006), "noir_epoxy")
        a.ajouter("engine.accessories", cyl((.150, 1.640, .520), (.150, 1.640, .420), .038, 24, .008), "noir_epoxy")
        # Collecteur et turbo, derrière la culasse.
        back = VILO.y - .092
        turbo = Vector((.225, back - .085, PLAN - .025))
        for c in CYL:
            path = lisse([(c, back + .004, PLAN + .042), (c, back - .034, PLAN + .036), ((c + turbo.x) / 2, back - .060, PLAN + .012), turbo + Vector((0, .030, .006))], 5)
            a.ajouter("engine.manifold", tube(path, .0165, 12), "fonte")
            a.ajouter("engine.manifold", boite((c, back + .003, PLAN + .042), (.058, .010, .050), .006), "fonte")

        def volute(center, side, r, mat):
            path, radii = [], []
            for k in range(25):
                q = 2 * math.pi * k / 24
                path.append(center + Vector((side * .0, math.cos(q) * r, math.sin(q) * r)))
                radii.append(.30 + .70 * k / 24)
            a.ajouter("engine.turbo", tube(path, r * .52, 12, scale=lambda k: .35 + .65 * k, up=(1, 0, 0)), mat)
            a.ajouter("engine.turbo", cyl(center - X * side * .012, center + X * side * .030, r * .62, 24, .004), mat)

        hot, cold = turbo - X * .045, turbo + X * .052
        volute(hot, -1, .040, "fonte")
        volute(cold, 1, .042, "alu")
        a.ajouter("engine.turbo", cyl(hot, cold, .026, 20), "fonte")
        shaft = "engine.turbo_shaft"
        self.tourne(shaft, turbo)
        a.ajouter(shaft, cyl(hot - X * .010, cold + X * .020, .0045, 12), "acier")
        for center, sign, r, n in ((cold + X * .012, 1, .024, 11), (hot - X * .006, -1, .022, 9)):
            for k in range(n):
                q = 2 * math.pi * k / n
                rows = []
                for dx, rr, dq in ((.013, .85, .55), (.004, .92, .2), (-.006, 1, -.15)):
                    e = Vector((0, math.cos(q + dq), math.sin(q + dq)))
                    rows.append([center + X * dx * sign + e * .005, center + X * dx * sign + e * r * rr])
                a.ajouter(shaft, loft(rows, False, False), "alu", orient=None)
                a.ajouter(shaft, ([p for row in rows for p in row], [(1, 0, 2, 3), (3, 2, 4, 5)]), "alu", orient=None)
        self.turbo_sortie, self.turbo_entree = hot - X * .034, cold + X * .036

    # --- Carters ---
    def carters(self):
        a = self.a
        x0, x1 = CYL[-1] - .056, CYL[0] + .062
        mid, long = (x0 + x1) / 2, x1 - x0
        part = "engine.block"

        def bloc(part, z0, z1, d0, d1, mat, bevel=.010, dy=0):
            sections = [[(x, VILO.y + dy + y * d, z) for x, y in arrondir([(x0, -1), (x1, -1), (x1, 1), (x0, 1)], .001, 2)] for z, d in ((z0, d0), (z1, d1))]
            a.ajouter(part, loft(sections), mat)

        bloc(part, VILO.z - .012, VILO.z + .070, .090, .088, "fonte")
        bloc(part, VILO.z + .070, PLAN - .001, .066, .066, "fonte")
        for k in range(6):
            x = x0 + long * (k + .5) / 6
            for sy in (-1, 1):
                a.ajouter(part, boite((x, VILO.y + sy * .069, VILO.z + .125), (.010, .012, .110), .003), "fonte")
            for sy in (-1, 1):
                a.ajouter(part, cyl((x, VILO.y + sy * .088, VILO.z + .030), (x, VILO.y + sy * .097, VILO.z + .030), .008, 6), "metal")
        for z in (VILO.z + .085, PLAN - .018):
            for sy in (-1, 1):
                a.ajouter(part, boite((mid, VILO.y + sy * .069, z), (long, .012, .012), .003), "fonte")
        for c in CYL:  # chemises, vues par transparence
            a.ajouter("engine.block", deplacer(tour([(ALESAGE / 2, -.150), (ALESAGE / 2 + .004, -.150), (ALESAGE / 2 + .004, 0), (ALESAGE / 2, 0), (ALESAGE / 2, -.150)], 32), Matrix.Translation((c, VILO.y, PLAN - .001))), "metal")
        # Culasse, couvre-culasse et carter d'huile.
        head = "engine.head"
        sections = [[(x, VILO.y + y * d, z) for x, y in arrondir([(x0, -1), (x1, -1), (x1, 1), (x0, 1)], .001, 2)] for z, d in ((PLAN, .078), (PLAN + .100, .082))]
        a.ajouter(head, loft(sections), "alu")
        a.ajouter(head, boite((mid, VILO.y, PLAN), (long + .004, .158, .0022), 0), "sombre")
        rocker = "engine.rocker_cover"
        sections = []
        for z, w, dx in ((PLAN + .100, .084, 0), (PLAN + .108, .084, 0), (PLAN + .112, .078, .004), (PLAN + .148, .070, .010), (PLAN + .156, .060, .018)):
            sections.append([(x, y, z) for x, y in arrondir([(x0 + dx, VILO.y - w), (x1 - dx, VILO.y - w), (x1 - dx, VILO.y + w), (x0 + dx, VILO.y + w)], .014, 4)])
        a.ajouter(rocker, loft(sections), "noir_epoxy")
        sump = "engine.sump"
        sections = []
        for z, w, dx, dy in ((VILO.z - .012, .092, 0, 0), (VILO.z - .022, .092, 0, 0), (VILO.z - .028, .084, .008, 0), (VILO.z - .120, .078, .020, .004), (VILO.z - .172, .066, .050, .012), (VILO.z - .180, .056, .060, .012)):
            sections.append([(x, y + dy, z) for x, y in arrondir([(x0 + dx, VILO.y - w), (x1 - dx, VILO.y - w), (x1 - dx, VILO.y + w), (x0 + dx, VILO.y + w)], .014, 4)])
        a.ajouter(sump, loft(sections), "alu")
        a.ajouter(sump, cyl((mid, VILO.y + .012, VILO.z - .176), (mid, VILO.y + .012, VILO.z - .188), .010, 6), "acier")
        # Carter de distribution.
        cover = "engine.timing_cover"
        prof = lisse([(VILO.y - .060, VILO.z - .03, 0), (VILO.y - .064, VILO.z + .10, 0), (VILO.y - .088, Z_CAMES - .02, 0), (VILO.y - .070, Z_CAMES + .052, 0), (VILO.y + .070, Z_CAMES + .052, 0),
                      (VILO.y + .088, Z_CAMES - .02, 0), (VILO.y + .064, VILO.z + .10, 0), (VILO.y + .060, VILO.z - .03, 0)], 4, True)
        rings = [[(x1 + dx, VILO.y + (p.x - VILO.y) * k, p.y) for p in prof] for dx, k in ((.0, 1), (.034, 1), (.040, .95))]
        a.ajouter(cover, loft(rings), "noir_epoxy")
        # Cache acoustique et ses détails : ce qu'on voit capot ouvert.
        top = "engine.cover"
        z = PLAN + .176
        sections = []
        for dz, k in ((-.034, 1.0), (-.006, 1.0), (.004, .975), (.010, .93)):
            sections.append([(mid + x * k, VILO.y + .012 + y * k, z + dz) for x, y in arrondir([(-.205, -.120), (.205, -.120), (.205, .098), (.170, .128), (-.170, .128), (-.205, .098)], .026, 5)])
        a.ajouter(top, loft(sections), "trim")
        for k in range(5):
            a.ajouter(top, boite((mid, VILO.y - .060 + .021 * k, z + .0112), (.300 - .010 * k, .0075, .004), .0015), "laque")
        a.ajouter(top, boite((mid, VILO.y + .083, z + .011), (.210, .034, .004), .0018), "satin")
        word = texte("CÉVENNE  2.0 D", .020, .0015, Matrix.Translation((mid, VILO.y + .083, z + .0128)) @ Matrix.Rotation(math.pi, 4, "Z"), 1.2, 3)
        a.ajouter(top, word, "laque")
        a.ajouter(top, deplacer(tour([(0, .016), (.019, .016), (.022, .013), (.022, 0)], 24), Matrix.Translation((mid + .150, VILO.y - .098, z - .002))), "laque")
        a.ajouter(top, boite((mid + .150, VILO.y - .098, z + .016), (.034, .007, .006), .002), "jaune")
        # Rampe commune, injecteurs et tuyaux haute pression.
        rail = "engine.injection"
        ry, rz = VILO.y + .100, PLAN + .118
        a.ajouter(rail, cyl((x0 + .03, ry, rz), (x1 - .03, ry, rz), .011, 16, .002), "acier")
        for c in CYL:
            inj = Vector((c, VILO.y, PLAN + .060))
            a.ajouter(rail, cyl(inj - Z * .058, inj + Z * .098, .0085, 14), "metal")
            a.ajouter(rail, tube(lisse([(c, ry, rz), (c, ry - .012, rz + .034), (c, VILO.y + .030, PLAN + .164), inj + Z * .094], 5), .0032, 7), "acier")
        # Collecteur d'admission, devant.
        plenum = "engine.intake"
        front = VILO.y + .082
        a.ajouter(plenum, cyl((x0 + .02, front + .072, PLAN + .050), (x1 - .01, front + .072, PLAN + .050), .034, 22, .012), "trim")
        for c in CYL:
            a.ajouter(plenum, balayer(lisse([(c, front + .060, PLAN + .056), (c, front + .030, PLAN + .066), (c, front - .004, PLAN + .056)], 4), rond(.026, .017, 14, 3), up=(1, 0, 0)), "trim")

    # --- Boîte ---
    def boite_vitesses(self):
        a = self.a
        axe, second = VILO.copy(), Vector((0, SECOND.x, SECOND.y))
        self.tourne("engine.shaft_in", axe - X * .20)
        self.tourne("engine.shaft_out", second - X * .20)
        a.ajouter("engine.shaft_in", cyl(axe + X * .004, axe - X * .375, .0115, 18, .002), "acier")
        a.ajouter("engine.shaft_out", cyl(second - X * .060, second - X * .378, .0140, 18, .002), "acier")
        # Couronne et différentiel d'abord, puis 1-2, 3-4, 5-6 deux à deux de part et d'autre d'un crabot.
        places = {1: -.150, 2: -.206, 3: -.232, 4: -.288, 5: -.314, 6: -.366}
        for n, i in enumerate(RAPPORTS, 1):
            r_in = ENTRAXE / (1 + i)
            x = places[n]
            for part, center, r, mat in (("engine.shaft_in", axe, r_in, "acier"), (f"engine.gear_{n}", second, ENTRAXE - r_in, "metal")):
                if part.startswith("engine.gear"):
                    self.tourne(part, second + X * x)
                g, d = engrenage(r, .015, .0145 if part.startswith("engine.gear") else .0110)
                m = repere(center + X * x, X, (0, 1, 0))
                for mesh in (g, d):
                    a.ajouter(part, deplacer(mesh, m), mat)
        for key, x in (("12", -.178), ("34", -.260), ("56", -.340)):
            part = f"engine.dog_{key}"
            self.tourne(part, second + X * x)
            m = repere(second + X * x, X, (0, 1, 0))
            ring = [(.0145, -.007), (.030, -.007), (.030, -.0030), (.0255, -.0022), (.0255, .0022), (.030, .0030), (.030, .007), (.0145, .007), (.0145, -.007)]
            a.ajouter(part, deplacer(tour(ring, 24), m), "laiton")
            for k in range(6):
                q = 2 * math.pi * k / 6
                a.ajouter(part, deplacer(boite((.021 * math.cos(q), .021 * math.sin(q), 0), (.006, .006, .0195), .001, (0, 0, q)), m), "acier")
            # Fourchette, qui glisse avec le crabot.
            fork = f"engine.fork_{key}"
            self.tourne(fork, second + X * x)
            arc = [second + X * x + Vector((0, math.cos(q), math.sin(q))) * .0305 for q in np.linspace(-2.6, -.2, 14)]
            a.ajouter(fork, balayer(arc, rond(.0020, .0055, 8, 3), up=(1, 0, 0)), "laiton")
            a.ajouter(fork, tube([arc[7], arc[7] + Vector((0, -.004, -.028))], .0042, 8), "laiton")
            a.ajouter(fork, cyl(arc[7] + Vector((-.030, -.004, -.028)), arc[7] + Vector((.030, -.004, -.028)), .0048, 10), "acier")
        g, d = engrenage(PIGNON, .024, .0135)
        m = repere(second + X * DIFF.x, X, (0, 1, 0))
        for mesh in (g, d):
            a.ajouter("engine.shaft_out", deplacer(mesh, m), "acier")
        ring = "engine.differential"
        self.tourne(ring, DIFF)
        m = repere(DIFF, X, (0, 1, 0))
        g, d = engrenage(PIGNON * PONT, .022, .046, .0026, .010)
        for mesh in (g, d):
            a.ajouter(ring, deplacer(mesh, m), "metal")
        a.ajouter(ring, deplacer(tour([(.016, -.052), (.030, -.050), (.050, -.030), (.052, .026), (.030, .046), (.016, .050)], 30), m), "fonte", orient="auto")
        a.ajouter(ring, cyl(DIFF - X * .066, DIFF + X * .066, .018, 20), "acier")
        # Carter nervuré.
        case = "engine.gearbox_case"
        outline = lisse([(VILO.y + .118, VILO.z, 0), (VILO.y + .080, VILO.z + .098, 0), (VILO.y - .030, VILO.z + .112, 0), (DIFF.y - .040, DIFF.z + .110, 0), (DIFF.y - .106, DIFF.z, 0),
                         (DIFF.y - .070, DIFF.z - .092, 0), (SECOND.x + .03, SECOND.y - .100, 0), (VILO.y + .088, VILO.z - .090, 0)], 5, True)
        big = [(p.x, p.y) for p in outline]
        cy, cz = VILO.y - .03, VILO.z - .02
        rings = []
        for x, k in ((.020, 1.18), (.004, 1.18), (-.004, 1.12), (-.060, 1.0), (-.170, 1.0)):
            rings.append([(x, cy + (y - cy) * k, cz + (z - cz) * k) for y, z in big])
        for x, ky, kz, sy in ((-.190, .80, .86, .035), (-.370, .66, .78, .048), (-.392, .56, .66, .048)):
            rings.append([(x, cy + sy + (y - cy) * ky, cz + (z - cz) * kz) for y, z in big])
        a.ajouter(case, loft(rings), "alu")
        for k in range(8):
            j = int(k * len(big) / 8)
            y, z = big[j]
            e = Vector((0, y - cy, z - cz)).normalized()
            p, q = Vector((-.020, y, z)) + e * .010, Vector((-.165, y, z)) + e * .002
            a.ajouter(case, loft([[c + X.cross(e) * s + e * h for s, h in ((-.004, -.012), (.004, -.012), (.003, .004), (-.003, .004))] for c in (p, q)]), "alu")

    # --- Direction ---
    def direction(self, moyeu, pente):
        a = self.a
        self.tourne("chassis.rack", CREMAILLERE)
        a.ajouter("chassis.rack", cyl(CREMAILLERE - X * BIELLETTE[0].x, CREMAILLERE + X * BIELLETTE[0].x, .0125, 18), "acier")
        for k in range(34):
            x = PIGNON_DIR.x - .085 + .005 * k
            a.ajouter("chassis.rack", boite((x, CREMAILLERE.y - .004, CREMAILLERE.z + .0125), (.0028, .020, .005), .0006), "acier")
        a.ajouter("chassis.rack_housing", cyl(CREMAILLERE - X * .165, CREMAILLERE + X * .245, .0220, 22, .003), "alu")
        a.ajouter("chassis.rack_housing", cyl((.050, 1.168, .268), (.200, 1.135, .268), .034, 22, .006), "noir_epoxy")
        for x in (-.12, .19):
            a.ajouter("chassis.rack_housing", tore((x, CREMAILLERE.y, CREMAILLERE.z), X, .027, .007), "caoutchouc")
        # Pignon incliné vers la colonne.
        joint = Vector((-.330, 1.030, .480))
        axis = (joint - PIGNON_DIR).normalized()
        self.tourne("chassis.pinion", PIGNON_DIR, axis)
        m = repere(PIGNON_DIR, axis, (1, 0, 0))
        g, d = engrenage(.0103, .030, .004, .0034, .030, .3)
        a.ajouter("chassis.pinion", deplacer(g, m), "acier")
        a.ajouter("chassis.pinion", cyl(PIGNON_DIR, joint, .0085, 14), "acier")
        case = [PIGNON_DIR + axis * .016, PIGNON_DIR + axis * .075]
        a.ajouter("chassis.rack_housing", deplacer(tour([(.011, 0), (.026, 0), (.024, .050), (.012, .058)], 22), repere(case[0], axis, (1, 0, 0))), "alu", orient="auto")
        # Colonne en deux arbres, un croisillon à chaque angle.
        hub = Vector(moyeu)
        down = Vector((0, math.sin(pente), -math.cos(pente)))
        knee = hub + down * .400
        for part, p, q, r in (("chassis.column_1", knee, hub + down * .050, .011), ("chassis.column_2", joint, knee, .0095)):
            self.tourne(part, p, q - p)
            a.ajouter(part, cyl(p, q, r, 14), "acier")
            e = (q - p).normalized()
            s = e.orthogonal().normalized()
            for at in (p, q) if part.endswith("2") else (p,):
                for sign in (-1, 1):
                    a.ajouter(part, boite(at + s * .0125 * sign, (.010, .010, .026), .002, tuple(e.to_track_quat("Z", "Y").to_euler())), "metal")
                a.ajouter(part, cyl(at - s * .019, at + s * .019, .0055, 10), "acier")

    # --- Trains ---
    def rotule(self, part, p, r=.014, mat="acier"):
        q = np.linspace(.2, math.pi - .2, 9)
        self.a.ajouter(part, deplacer(tour([(r * math.sin(k), -r * math.cos(k)) for k in q], 16), Matrix.Translation(p)), mat, orient=tuple(p))

    def ressort(self, part, p, q, r, fil, tours, r1=None):
        """Ressort hélicoïdal de p (fixe) à q (qui suit la roue), bouts posés à plat."""
        p, q = Vector(p), Vector(q)
        m = repere(p, q - p, (1, 0, 0))
        long = (q - p).length
        path = []
        n = int(tours * 14)
        for k in range(n + 1):
            t = k / n
            flat = min(max((t * tours - .75) / (tours - 1.5), 0), 1)
            a = 2 * math.pi * tours * t
            rr = r + ((r1 or r) - r) * t
            path.append(m @ Vector((rr * math.cos(a), rr * math.sin(a), fil + (long - 2 * fil) * flat)))
        self.a.ajouter(part, tube(path, fil, 8, up=(q - p).normalized()), "ressort")

    def train_avant(self):
        a = self.a

        def un(key, m):
            top, low = m(JAMBE[0]), m(JAMBE[1])
            e = (low - top).normalized()
            self.tourne(f"chassis.strut_f{key}", top, e)
            a.ajouter(f"chassis.strut_f{key}", cyl(top, top + e * .240, .0100, 16), "chrome")
            a.ajouter(f"chassis.strut_f{key}", deplacer(tour([(0, -.012), (.030, -.012), (.056, .004), (.060, .012), (.040, .016), (.012, .020)], 28), repere(top, e, (1, 0, 0))), "noir_epoxy", orient="auto")
            a.ajouter(f"chassis.strut_f{key}", deplacer(tour([(.011, .020), (.022, .022), (.024, .034), (.018, .038), (.024, .044), (.018, .050), (.022, .060), (.011, .064)], 20), repere(top, e, (1, 0, 0))), "jaune", orient="auto")
            seat = top + e * .195
            self.tourne(f"chassis.damper_f{key}", top, e)
            a.ajouter(f"chassis.damper_f{key}", cyl(top + e * .150, low + e * .004, .0235, 22, .003), "noir_epoxy")
            a.ajouter(f"chassis.damper_f{key}", deplacer(tour([(.022, .006), (.060, -.002), (.064, .002), (.062, .008), (.022, .014)], 28), repere(seat, e, (1, 0, 0))), "noir_epoxy", orient="auto")
            self.tourne(f"chassis.spring_f{key}", top + e * .014, e)
            self.ressort(f"chassis.spring_f{key}", top + e * .014, seat, .052, .0062, 5.2)
            # Triangle inférieur forgé.
            p, q = m(BRAS[0]), m(BRAS[1])
            part = f"chassis.arm_f{key}"
            self.tourne(part, p, q - p)
            for dy in (-.105, .075):
                foot = p + Vector((0, dy, 0))
                a.ajouter(part, balayer(lisse([foot, foot.lerp(q, .5) + Vector((0, -dy * .10, .006)), q], 6), rond(.020, .009, 12, 3), up=(0, 0, 1), scale=lambda k: 1.15 - .25 * k), "noir_epoxy")
                a.ajouter(part, cyl(foot - Vector((0, .022, 0)), foot + Vector((0, .022, 0)), .0190, 18, .002), "caoutchouc")
                a.ajouter(part, cyl(foot - Vector((0, .025, 0)), foot + Vector((0, .025, 0)), .0070, 10), "acier")
            a.ajouter(part, plaque_entre(p, q), "noir_epoxy")
            self.rotule(part, q, .016)
            # Biellette de direction, avec son soufflet.
            p, q = m(BIELLETTE[0]), m(BIELLETTE[1])
            part = f"chassis.tie_rod_{key}"
            self.tourne(part, p, q - p)
            a.ajouter(part, cyl(p, q, .0070, 12), "acier")
            a.ajouter(part, cyl(p.lerp(q, .70), p.lerp(q, .95), .0100, 6), "acier")
            self.rotule(part, p, .015)
            self.rotule(part, q, .013, "noir_epoxy")
            e = (q - p).normalized()
            prof = []
            for k in range(9):
                prof += [(.0245 - .0012 * k, -.055 + .013 * k), (.0170 - .0008 * k, -.0485 + .013 * k)]
            a.ajouter(part, deplacer(tour(prof, 18), repere(p, e, (0, 1, 0))), "caoutchouc", orient=tuple(p))
            # Porte-moyeu, qui braque avec la roue.
            hub = f"hub_f{key}"
            center = m(ROUE_AV)
            inner = m((.700, 1.35, .328))
            a.ajouter(hub, cyl(inner - X * .02 * (1 if key == "r" else -1), center, .040, 24, .004), "fonte")
            for tip, w in ((m(JAMBE[1]) + Vector((0, 0, .02)), .020), (m(BRAS[1]) + Vector((0, 0, .016)), .018), (m(BIELLETTE[1]), .013)):
                a.ajouter(hub, balayer(lisse([inner, inner.lerp(tip, .55) + Vector((0, 0, .0)), tip], 4), rond(w, w * .75, 10, 3), up=(1, 0, 0)), "fonte")
            a.ajouter(hub, cyl(m(JAMBE[1]) + Vector((0, -.030, .0)), m(JAMBE[1]) + Vector((0, .030, .0)), .0085, 6), "acier")
            # Arbre de transmission : tulipe, arbre, joint homocinétique et soufflets.
            sign = 1 if key == "r" else -1
            p, q = DIFF + X * .075 * sign, m((.690, 1.350, .328))
            part = f"chassis.driveshaft_f{key}"
            self.tourne(part, p, q - p)
            e = (q - p).normalized()
            f = repere(p, e, (0, 1, 0))
            long = (q - p).length
            a.ajouter(part, cyl(p, q, .0125, 16), "acier")
            a.ajouter(part, deplacer(tour([(0, -.010), (.034, -.010), (.036, .000), (.036, .052), (.030, .056), (0, .056)], 24), f), "acier")
            a.ajouter(part, deplacer(tour([(0, long - .040), (.036, long - .036), (.041, long - .010), (.030, long + .014), (0, long + .014)], 24), f), "acier")
            for z0, z1, r0, r1 in ((.050, .125, .035, .016), (long - .118, long - .034, .016, .039)):
                prof = []
                for k in range(6):
                    t = k / 5
                    prof += [(r0 + (r1 - r0) * t + .003, z0 + (z1 - z0) * t), (r0 + (r1 - r0) * t - .004, z0 + (z1 - z0) * min(t + .1, 1))]
                a.ajouter(part, deplacer(tour(prof, 22), f), "caoutchouc", orient=tuple(p + e * (z0 + z1) / 2))
            for k in range(3):  # repères : la rotation de l'arbre se voit
                c = 2 * math.pi * k / 3
                a.ajouter(part, deplacer(boite((.036 * math.cos(c), .036 * math.sin(c), .026), (.010, .012, .040), .002, (0, 0, c)), f), "acier")

        self.cote(un)
        # Berceau et barre antiroulis.
        ring = [Vector(p) for p in ((-.40, 1.16, .200), (-.42, 1.40, .195), (-.34, 1.62, .190), (.34, 1.62, .190), (.42, 1.40, .195), (.40, 1.16, .200), (.0, 1.10, .205))]
        a.ajouter("chassis.subframe", balayer(lisse(ring, 6, True), rond(.036, .017, 14, 4), closed=True), "noir_epoxy")
        bar = [(-.575, 1.27, .30), (-.50, 1.115, .305), (-.38, 1.095, .235), (.38, 1.095, .235), (.50, 1.115, .305), (.575, 1.27, .30)]
        a.ajouter("chassis.antiroll_bar", tube(lisse(bar, 7), .0105, 12), "noir_epoxy")
        for x in (-.27, .27):
            a.ajouter("chassis.subframe", boite((x, 1.095, .233), (.034, .040, .042), .008), "caoutchouc")

    def train_arriere(self):
        a = self.a

        def un(key, m):
            hub, center, inner = f"hub_r{key}", m(ROUE_AR), m((.690, -1.35, .328))
            a.ajouter(hub, cyl(inner, center, .038, 22, .004), "fonte")
            links = (("arm", (.500, -.930, .300), (.655, -1.300, .300), .030, .010), ("link", (.225, -1.395, .268), (.655, -1.385, .240), .030, .012),
                     ("upper", (.250, -1.345, .452), (.650, -1.345, .440), .016, .010), ("toe", (.225, -1.500, .285), (.650, -1.470, .275), .011, .008))
            for name, p, q, w, h in links:
                p, q = m(p), m(q)
                part = f"chassis.{name}_r{key}"
                self.tourne(part, p, q - p)
                a.ajouter(part, balayer(lisse([p, p.lerp(q, .5) + Vector((0, 0, -.006)), q], 5), rond(w, h, 12, 3), up=(0, 0, 1)), "noir_epoxy")
                for at in (p, q):
                    d = Vector((0, 1, 0)) if name != "arm" else X
                    a.ajouter(part, cyl(at - d * .018, at + d * .018, .0165, 16, .002), "caoutchouc")
                    a.ajouter(part, cyl(at - d * .021, at + d * .021, .0060, 8), "acier")
                a.ajouter(hub, balayer([inner, inner.lerp(q, .6), q], rond(.016, .013, 10, 3), up=(1, 0, 0)), "fonte")
            top, low = m((.470, -1.400, .520)), m((.500, -1.392, .262))
            part = f"chassis.spring_r{key}"
            self.tourne(part, top, low - top)
            self.ressort(part, top, low, .056, .0064, 5.6, .050)
            a.ajouter(f"chassis.link_r{key}", deplacer(tour([(0, -.004), (.062, -.004), (.066, .004), (.040, .010), (0, .012)], 24), Matrix.Translation(low)), "noir_epoxy")
            top, low = m((.585, -1.485, .690)), m((.652, -1.440, .268))
            e = (low - top).normalized()
            long = (low - top).length
            self.tourne(f"chassis.strut_r{key}", top, e)
            a.ajouter(f"chassis.strut_r{key}", cyl(top, top + e * .230, .0065, 12), "chrome")
            a.ajouter(f"chassis.strut_r{key}", cyl(top - e * .010, top + e * .016, .024, 18, .003), "caoutchouc")
            a.ajouter(f"chassis.strut_r{key}", cyl(top + e * .014, top + e * .150, .0270, 20, .003), "noir_epoxy")
            self.tourne(f"chassis.damper_r{key}", top, e)
            a.ajouter(f"chassis.damper_r{key}", cyl(top + e * (long - .270), top + e * (long - .012), .0215, 20, .003), "bleu")
            a.ajouter(f"chassis.damper_r{key}", cyl(low - Vector((0, .020, 0)), low + Vector((0, .020, 0)), .0165, 16, .002), "caoutchouc")

        self.cote(un)
        ring = [Vector(p) for p in ((-.36, -1.22, .345), (-.235, -1.36, .335), (-.33, -1.55, .345), (.33, -1.55, .345), (.235, -1.36, .335), (.36, -1.22, .345))]
        a.ajouter("chassis.subframe", balayer(lisse(ring, 6, True), rond(.034, .026, 14, 4), closed=True), "noir_epoxy")

    # --- Échappement, réservoir, soubassement ---
    def ligne_echappement(self):
        a, part = self.a, "chassis.exhaust"
        start = self.turbo_sortie
        dpf = Vector((.120, 1.285, .470))
        a.ajouter("engine.exhaust", tube(lisse([start, start + Vector((-.030, -.010, -.020)), dpf + Vector((.02, 0, .090))], 6), .026, 16), "inox")
        a.ajouter("engine.exhaust", loft([[dpf + Vector((x * k, y * k, z)) for x, y in rond(.066, .058, 26, 2.4)] for z, k in ((.095, .40), (.070, 1), (-.095, 1), (-.120, .42))]), "inox")
        for z in (.066, -.090):
            a.ajouter("engine.exhaust", loft([[dpf + Vector((x, y, z + dz)) for x, y in rond(.069, .061, 26, 2.4)] for dz in (-.004, .004)]), "metal")
        path = lisse([dpf + Vector((0, 0, -.118)), (.110, 1.240, .290), (.050, 1.060, .232), (.0, .860, .232), (.0, .30, .236), (.0, -.55, .236), (.02, -.98, .262), (.09, -1.20, .275), (.09, -1.56, .270), (.14, -1.74, .285)], 6)
        a.ajouter(part, tube(path, .0255, 16), "inox")
        a.ajouter(part, tube([(0, .66, .234), (0, .56, .234)], .032, 16), "metal")

        def pot(center, rx, ry, long, axis, mat="inox"):
            m = repere(center, axis, (1, 0, 0) if abs(Vector(axis).x) < .5 else (0, 1, 0))
            rings = [[(x * k, y * k, z) for x, y in rond(rx, ry, 30, 2.6)] for z, k in ((-long / 2 - .024, .35), (-long / 2, .97), (-long / 2 + .004, 1), (long / 2 - .004, 1), (long / 2, .97), (long / 2 + .024, .35))]
            a.ajouter(part, deplacer(loft(rings), m), mat)
            for z in (-long / 2 + .012, long / 2 - .012):
                a.ajouter(part, deplacer(loft([[(x * 1.025, y * 1.025, z + dz) for x, y in rond(rx, ry, 30, 2.6)] for dz in (-.004, .004)]), m), "metal")

        pot((0, -.20, .238), .062, .048, .36, (0, 1, 0))
        pot((-.08, -1.86, .310), .092, .078, .46, (1, 0, 0))
        # Deux sorties à gauche, qui traversent le diffuseur.
        end = [Vector((-.330, -1.86, .305)), Vector((-.372, -1.93, .312)), Vector((-.355, -2.10, .352)), Vector((-.355, -2.24, .372))]
        a.ajouter(part, tube(lisse(end, 6), .024, 14), "inox")
        for x in (-.401, -.309):
            a.ajouter(part, tube(lisse([(-.355, -2.20, .368), (x, -2.30, .377), (x, -2.38, .377)], 4), .021, 14), "inox")
            m = repere((x, -2.452, .377), (0, -1, 0), (1, 0, 0))
            a.ajouter(part, deplacer(tour([(.034, -.10), (.0365, -.10), (.0400, .010), (.0385, .014), (.0350, .012), (.0320, -.09), (.034, -.10)], 30), m), "chrome")
            a.ajouter(part, deplacer(tour([(0, -.070), (.0325, -.070)], 24), m), "well", orient=("vers", (0, -1, 0)))
        for p in ((-.32, -1.94, .375), (.17, -1.90, .375), (.03, .30, .285)):
            a.ajouter(part, tore(p, (0, 1, 0), .015, .006, 14), "caoutchouc")
        # Réservoir devant l'essieu arrière.
        tank = []
        for z, k in ((.212, .90), (.222, 1), (.300, 1), (.330, .92)):
            tank.append([(.115 + (x + .5) * .40 * k, -.86 + y * .19 * k, z) for x, y in arrondir([(-.5, -1), (.5, -1), (.5, 1), (-.5, 1)], .06, 3)])
        a.ajouter("chassis.fuel_tank", loft(tank), "trim")

    def soubassement(self):
        """Plancher nervuré vu de dessous, longerons et tablier : la caisse reste ouverte autour du moteur."""
        a, s = self.a, self.s
        rows = []
        for y in (.985, .90, .60, .20, -.20, -.60, -.70, -.80, -1.00, -1.72, -1.82, -2.12):
            back = min(max((-.62 - y) / .30, 0), 1)
            z = .196 + (.462 - .196) * back * back * (3 - 2 * back)
            wide = .500 if y < -.90 else .700
            tunnel = .135 * (1 - back)
            rows.append([(0, y, z + tunnel), (.075, y, z + tunnel), (.105, y, z + tunnel * .8), (.120, y, z), (.30, y, z), (.315, y, z - .008), (.43, y, z - .008), (.445, y, z), (wide, y, z)])
        verts = [p for r in rows for p in r]
        n = len(rows[0])
        faces = [(i * n + j, i * n + j + 1, (i + 1) * n + j + 1, (i + 1) * n + j) for i in range(len(rows) - 1) for j in range(n - 1)]
        a.ajouter("body.floor", (verts, faces), "dessous", orient=("vers", (0, 0, -1)), miroir=True)
        # Longerons et tablier côté moteur.
        rail = [(.470, 2.02, .520), (.470, 1.60, .520), (.465, 1.15, .500), (.440, .98, .300), (.420, .60, .182), (.420, -.55, .182), (.440, -.95, .420), (.440, -1.60, .440), (.44, -2.15, .43)]
        a.ajouter("body.floor", balayer(lisse(rail, 5), arrondir([(-.030, -.040), (.030, -.040), (.030, .040), (-.030, .040)], .008, 2), up=(0, 0, 1)), "dessous", miroir=True)
        z1 = self.car.cabin(s["cabin"][0], 3.5)[2] - .045
        wall = [[(x, y, z) for x in (0, .25, .515, .66)] for y, z in ((.985, .33), (.990, .56), (.965, .60), (.960, .80), (.925, z1))]
        verts = [p for r in wall for p in r]
        faces = [(i * 4 + j, i * 4 + j + 1, i * 4 + j + 5, i * 4 + j + 4) for i in range(4) for j in range(3)]
        a.ajouter("body.bay", (verts, faces), "sombre", orient=("vers", (0, 1, 0)), miroir=True)
        # Joues d'aile et chapelles d'amortisseur.
        cheek = [[(.520, y, z0), (.520, y, .72), (.545, y, .795), (.640, y, .815)] for y, z0 in ((.96, .50), (1.10, .62), (1.35, .70), (1.60, .62), (1.98, .48))]
        for r in cheek:  # le capot plonge vers l'avant : le bord de la joue descend avec lui
            baisse = .055 * min(max((r[0][1] - 1.55) / .43, 0), 1)
            r[2], r[3] = (r[2][0], r[2][1], r[2][2] - baisse), (r[3][0], r[3][1], r[3][2] - baisse)
        verts = [p for r in cheek for p in r]
        faces = [(i * 4 + j, i * 4 + j + 1, i * 4 + j + 5, i * 4 + j + 4) for i in range(4) for j in range(3)]
        a.ajouter("body.bay", (verts, faces), "paint", orient=("vers", (-1, 0, 1)), miroir=True)
        top = JAMBE[0]
        a.ajouter("body.bay", deplacer(tour([(.020, .012), (.060, .010), (.078, -.004), (.090, -.10)], 28), repere(top, (JAMBE[0] - JAMBE[1]), (1, 0, 0))), "paint", orient=("vers", (0, 0, 1)), miroir=True)
        for k in range(3):
            q = 2 * math.pi * k / 3
            a.ajouter("body.bay", cyl(top + Vector((.045 * math.cos(q), .045 * math.sin(q), .006)), top + Vector((.045 * math.cos(q), .045 * math.sin(q), .022)), .0065, 6), "acier", miroir=True)

    def baie(self):
        """Radiateur, ventilateurs, batterie, filtre à air, bocaux, durites."""
        a, y = self.a, 1.905
        a.ajouter("body.bay", boite((0, y + .040, .480), (.74, .030, .400), .006), "sombre")
        for k in range(30):
            a.ajouter("body.bay", boite((0, y + .057, .30 + .0125 * k), (.70, .003, .0018), 0), "metal")
        for x in (-.385, .385):
            a.ajouter("body.bay", boite((x, y + .040, .480), (.040, .044, .410), .008), "trim")
        a.ajouter("body.bay", boite((0, y + .030, .722), (.90, .070, .045), .010), "paint")
        a.ajouter("body.bay", boite((0, y + .040, .232), (.90, .060, .050), .010), "noir_epoxy")
        for i, x in enumerate((-.185, .185), 1):
            c = Vector((x, y + .004, .480))
            m = repere(c, (0, -1, 0), (1, 0, 0))
            a.ajouter("body.bay", deplacer(tour([(.150, -.018), (.162, -.018), (.162, .018), (.150, .018), (.150, -.018)], 36), m), "trim")
            for k in range(4):
                q = math.pi * k / 4
                a.ajouter("body.bay", deplacer(boite((0, 0, .016), (.310, .008, .005), .001, (0, 0, q)), m), "trim")
            part = f"engine.fan_{i}"
            self.tourne(part, c, (0, -1, 0))
            a.ajouter(part, deplacer(tour([(0, .010), (.030, .010), (.036, .004), (.036, -.012)], 22), m), "trim")
            for k in range(7):
                q = 2 * math.pi * k / 7
                rows = []
                for r, w, lift in ((.034, .40, .008), (.090, .36, .010), (.145, .36, .008)):
                    rows.append([m @ Vector((r * math.cos(q + d * w), r * math.sin(q + d * w), d * lift + e)) for d, e in ((-1, -.001), (1, -.001), (1, .001), (-1, .001))])
                a.ajouter(part, loft(rows), "trim")
        # Batterie, boîte à fusibles, filtre à air, à gauche au-dessus de la boîte.
        a.ajouter("body.bay", boite((-.335, 1.135, .640), (.190, .270, .190), .008), "noir_epoxy")
        a.ajouter("body.bay", boite((-.335, 1.135, .742), (.180, .262, .016), .006), "trim")
        for dy, mat in ((-.095, "rouge_mat"), (.095, "noir_epoxy")):
            a.ajouter("body.bay", cyl((-.285, 1.135 + dy, .748), (-.285, 1.135 + dy, .772), .012, 14), mat)
        a.ajouter("body.bay", boite((-.345, 1.560, .690), (.230, .270, .170), .022), "trim")
        a.ajouter("body.bay", boite((-.345, 1.560, .690), (.238, .278, .012), .003), "laque")
        for k in range(5):
            a.ajouter("body.bay", boite((-.345, 1.480 + .040 * k, .777), (.170, .010, .006), .002), "trim")
        a.ajouter("body.bay", boite((-.420, 1.330, .720), (.120, .130, .100), .010), "trim")
        entree = self.turbo_entree
        hose = lisse([(-.235, 1.520, .710), (-.150, 1.440, .765), (.050, 1.330, .765), (.250, 1.310, .740), entree + Vector((.045, -.02, .05)), entree], 6)
        a.ajouter("engine.hoses", tube(hose, .030, 16), "trim")
        for k in range(8):
            i = 8 + k
            a.ajouter("engine.hoses", tore(hose[i], hose[i + 1] - hose[i], .031, .0035, 18), "trim")
        for pts, r in ((((.30, 1.92, .650), (.36, 1.80, .700), (.33, 1.68, .690), (.30, 1.61, .650)), .018), (((-.30, 1.92, .330), (-.20, 1.80, .300), (.02, 1.70, .420), (.06, 1.62, .500)), .018)):
            a.ajouter("engine.hoses", tube(lisse(pts, 7), r, 14), "caoutchouc")
        # Bocaux : liquide de refroidissement et lave-glace.
        a.ajouter("body.bay", boite((.420, 1.130, .700), (.130, .170, .140), .030), "verre_lampe")
        a.ajouter("body.bay", cyl((.420, 1.130, .768), (.420, 1.130, .800), .026, 20, .004), "noir_epoxy")
        a.ajouter("body.bay", tube(lisse([(.440, 1.660, .560), (.455, 1.660, .700), (.440, 1.640, .785)], 5), .020, 14), "verre_lampe")
        a.ajouter("body.bay", cyl((.440, 1.638, .782), (.440, 1.632, .800), .027, 20, .004), "bleu")
        a.ajouter("body.bay", cyl((-.455, 1.000, .740), (-.455, 1.000, .800), .036, 20, .006), "verre_lampe")
        a.ajouter("body.bay", cyl((-.455, 1.000, .800), (-.455, 1.000, .820), .024, 18, .004), "jaune")
        a.ajouter("engine.dipstick", tube([(.225, 1.632, .560), (.225, 1.655, .765)], .0035, 8), "acier")
        a.ajouter("engine.dipstick", tore((.225, 1.656, .780), (1, 0, 0), .013, .0035, 16), "jaune")
        # Faisceaux.
        for pts in (((-.24, 1.10, .70), (-.10, 1.30, .70), (.02, 1.44, .74), (.10, 1.44, .75)), ((-.42, 1.40, .70), (-.46, 1.70, .70), (-.40, 1.86, .70), (0, 1.90, .765), (.40, 1.86, .70))):
            a.ajouter("body.bay", tube(lisse(pts, 7), .0085, 8), "caoutchouc")

    def verins(self):
        a = self.a
        for name, feet in (("trunk", (Vector((.560, -2.060, 1.300)), Vector((.600, -2.160, .960)))), ("hood", (Vector((.590, 1.690, .700)), Vector((.560, 1.300, .858))))):
            tete, pied = feet[0], feet[1]
            if name == "hood":
                pied, tete = feet
            for key, sign in (("r", 1), ("l", -1)):
                p, q = Vector((pied.x * sign, pied.y, pied.z)), Vector((tete.x * sign, tete.y, tete.z))
                e, long = (q - p).normalized(), (q - p).length
                self.tourne(f"body.gas_tube_{name}_{key}", p, e)
                a.ajouter(f"body.gas_tube_{name}_{key}", cyl(p, p + e * long * .86, .0095, 14, .001), "noir_epoxy")
                self.rotule(f"body.gas_tube_{name}_{key}", p, .009)
                self.tourne(f"body.gas_rod_{name}_{key}", p, e)
                a.ajouter(f"body.gas_rod_{name}_{key}", cyl(p + e * long * .14, q, .0042, 10), "chrome")
                self.rotule(f"body.gas_rod_{name}_{key}", q, .009)

    def sous_capot(self):
        """Isolant et gâche sous le capot."""
        car, a = self.car, self.a
        rows = []
        for k in range(10):
            f = .040 + .200 * k / 9
            rows.append([Vector(car.surface(1 + f, t)) - Vector((0, 0, .030)) for t in (8, 7.4, 6.9, 6.5, 6.2)])
        verts = [p for r in rows for p in r]
        faces = [(i * 5 + j, i * 5 + j + 1, i * 5 + j + 6, i * 5 + j + 5) for i in range(9) for j in range(4)]
        a.ajouter("hood", (verts, faces), "moquette", orient=("vers", (0, 0, -1)), miroir=True)
        p = Vector(car.surface(1.024, 8)) - Vector((0, 0, .035))
        a.ajouter("hood", tube([p + Vector((-.025, 0, 0)), p + Vector((-.022, 0, -.035)), p + Vector((.022, 0, -.035)), p + Vector((.025, 0, 0))], .004, 8), "acier")


def plaque_entre(p, q):
    """Âme du triangle, entre ses deux branches."""
    mid = p.lerp(q, .42)
    return boite(mid + Vector((0, -.008, -.002)), (.090, .110, .006), .002)


def tout(tole, moyeu, pente):
    m = Mecanique(tole)
    m.a.poser("engine", VILO)  # le groupe bascule autour du vilebrequin
    m.a.poser("chassis", (0, 0, m.s["ride"]))
    m.vilebrequin()
    m.pistons()
    m.distribution()
    m.accessoires()
    m.carters()
    m.boite_vitesses()
    m.direction(moyeu, pente)
    m.train_avant()
    m.train_arriere()
    m.ligne_echappement()
    m.soubassement()
    m.baie()
    m.verins()
    m.sous_capot()
