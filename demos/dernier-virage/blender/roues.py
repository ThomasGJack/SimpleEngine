"""Roues : pneu, jante, disque ventilé et percé ; étriers fixes, qui braquent sans tourner."""

import math

from maille import boite, deplacer, joindre, loft, repere, rond, sens, tour
from mathutils import Matrix, Vector

AXE = repere((0, 0, 0), (1, 0, 0), (0, 1, 0))  # la révolution autour de Z devient autour de X
DEHORS = ("vers", (1, 0, 0))
MOTIFS = {"orvane": "sport", "molosse": "large", "lisiere": "route"}
FACES_CLAIRES = {"orvane": "rim_clair", "molosse": "rim", "lisiere": "rim_clair"}

# Coupe d'une branche : (côté, recul de la face) ; 9 : dos. Arête vive au milieu, ou plat chanfreiné.
VIVE = ((-1, 9), (-1, .009), (0, 0), (1, .009), (1, 9))
PLATE = ((-1, 9), (-1, .007), (-.70, 0), (.70, 0), (1, .007), (1, 9))
COUPES = {"orvane": VIVE, "molosse": PLATE, "lisiere": VIVE}


def pneu(radius, width, sides=48):
    """Pneu et ses UV : un huitième de tour par carte, v du talon intérieur au talon extérieur."""
    h, rim = width / 2, radius * .73
    side = [(rim, .80 * h, 1.0), (rim + .010, .93 * h, .975), (radius * .80, h * .99, .90), (radius * .87, h, .85),
            (radius * .935, h * .975, .785), (radius * .975, h * .90, .735), (radius * .993, h * .79, .70)]
    middle = [(radius, h * .45, .612), (radius * 1.0, 0, .5), (radius, -h * .45, .388)]
    profile = [(r, -x, 1 - v) for r, x, v in side] + middle[::-1] + side[::-1]
    verts, faces = deplacer(tour([(r, x) for r, x, _ in profile], sides), AXE)
    n, uv = len(profile), []
    for f in faces:
        row = f[0] // n
        for k in f:
            i, j = divmod(k, n)
            turn = i if i >= row else i + sides
            uv.append((turn / sides * 8, profile[j][2]))
    return (verts, faces), uv


def roue(ajouter, name, s):
    """Roue droite, centre à l'origine, face visible vers +X."""
    radius, width = s["wheel"], s["tyre"]
    rim, h, n = radius * .73, width / 2, s["spokes"]
    mesh, uv = pneu(radius, width)
    ajouter(mesh, "tyre", None, uv)
    lip = "chrome" if name == "molosse" else "rim"
    barrel = [(rim * 1.005, -h * .84), (rim * .93, -h * .7), (rim * .90, h * .3), (rim * .945, h * .74)]
    ajouter(deplacer(tour(barrel, 36), AXE), "sombre" if name == "orvane" else "rim", "dedans")
    edge = [(rim * .945, h * .74), (rim * .955, h * .86), (rim * .985, h * .92), (rim * 1.03, h * .925), (rim * 1.035, h * .86)]
    ajouter(deplacer(tour(edge, 48), AXE), lip, "dehors")
    # Branches : plates devant, amincies vers la jante, en creux.
    fork = .15 if n <= 7 else .075
    if name == "molosse":
        stations = ((.17, .50, .085, .034), (.38, .50, .066, .032), (.68, .60, .058, .030), (.965, .80, .070, .026))
    elif name == "orvane":
        stations = ((.17, .54, .058, .032), (.42, .57, .044, .030), (.72, .68, .038, .026), (.965, .85, .046, .020))
    else:
        stations = ((.17, .60, .060, .030), (.42, .66, .046, .028), (.72, .74, .040, .024), (.965, .84, .046, .020))
    fronts, bodies = ([], []), ([], [])
    for i in range(n):
        for sign in (-1, 1):
            sections = []
            for r, x, w, e in stations:
                a = 2 * math.pi * i / n + sign * fork * (.35 + .65 * r)
                c, z = r * rim * math.cos(a), r * rim * math.sin(a)
                ty, tz = -math.sin(a) * w * rim, math.cos(a) * w * rim
                x = x * h + sign * .0004  # deux branches jumelles ne sont jamais dans le même plan
                sections.append([(x - dx, c + ty * k, z + tz * k) for k, dx in COUPES[name]])
                sections[-1] = [(x - e if dx > 1 else px, py, pz) for (px, py, pz), (_, dx) in zip(sections[-1], COUPES[name])]
            v, f = loft(sections)
            m = len(sections[0])
            v, f = sens((v, f))
            f, caps = f[:-2], f[-2:]
            quads = [[q for k, q in enumerate(f) if (1 < k % m < m - 2 or m == 5 and k % m in (1, 2)) == front] for front in (True, False)]
            fronts = joindre(fronts, (v, quads[0]))
            bodies = joindre(bodies, (v, quads[1] + caps))
    ajouter(fronts, FACES_CLAIRES[name], None)
    ajouter(bodies, "rim", None)
    top = stations[0][1] * h
    hub = [(0, top + .010), (rim * .115, top + .010), (rim * .13, top + .004), (rim * .13, top - .004), (rim * .22, top - .006),
           (rim * .25, top - .014), (rim * .26, h * .10)]
    ajouter(deplacer(tour(hub, 30), AXE), "rim", DEHORS)
    ring = [(rim * .085, top + .0101), (rim * .092, top + .0125), (rim * .105, top + .0125), (rim * .112, top + .0101)]
    ajouter(deplacer(tour(ring, 24), AXE), "chrome", DEHORS)
    for i in range(5):
        a = 2 * math.pi * (i + .5) / 5
        nut = tour([(0, .013), (.008, .012), (.0105, 0)], 6)
        ajouter(deplacer(nut, repere((top - .006, rim * .185 * math.cos(a), rim * .185 * math.sin(a)), (1, 0, 0), (0, 1, 0))),
                "chrome", DEHORS)
    # Disque : deux pistes séparées par des ailettes, percées, et leur cloche.
    r0, r1 = rim * .42, rim * .82
    for x0, x1 in ((h * .01, h * .075), (h * .155, h * .22)):
        ajouter(deplacer(tour([(r0, x0), (r1, x0), (r1, x1), (r0, x1), (r0, x0)], 36), AXE), "disc", "auto")
    vanes, holes = ([], []), ([], [])
    for i in range(30):
        a = 2 * math.pi * i / 30
        c, z = math.cos(a), math.sin(a)
        p = [(x, r * c, r * z) for x, r in ((h * .075, r0), (h * .155, r0), (h * .155, r1), (h * .075, r1))]
        vanes = joindre(vanes, (p, [(0, 1, 2, 3)]))
        r = r0 + (r1 - r0) * (.24 + .27 * (i % 3))
        hole = [(h * .22 + .0007, r * c + .0035 * math.cos(k * math.pi / 3), r * z + .0035 * math.sin(k * math.pi / 3)) for k in range(6)]
        holes = joindre(holes, (hole, [tuple(range(6))]))
    ajouter(vanes, "sombre", None)
    ajouter(holes, "well", ("vers", (1, 0, 0)))
    ajouter(deplacer(tour([(r0 + .002, h * .19), (r0 - .004, h * .24), (rim * .33, h * .40), (rim * .2, h * .42)], 30), AXE), "sombre", DEHORS)


def monter(a, name, s):
    """Quatre roues et quatre étriers à leur place ; l'atelier compte en hauteur depuis le sol."""
    base, x, z = s["wheelbase"] / 2, s["track"] / 2, s["wheel"]
    for key, sx, sy in (("fr", 1, 1), ("fl", -1, 1), ("rr", 1, -1), ("rl", -1, -1)):
        place = Matrix.Translation((sx * x, sy * base, z))
        turn = place @ (Matrix.Identity(4) if sx > 0 else Matrix.Rotation(math.pi, 4, "Z"))
        a.poser(f"wheel_{key}", (sx * x, sy * base, z))

        def ajouter(mesh, mat, orient, uv=None, part=f"wheel_{key}", m=turn):
            mesh = deplacer(mesh, m)
            c = m.translation
            if uv is not None:
                a.ajouter(part, mesh, mat, orient=tuple(c), uv=uv)
            elif orient == "dedans":
                a.ajouter(part, mesh, mat, orient=("dedans", tuple(c)))
            elif orient == "dehors":
                a.ajouter(part, mesh, mat, orient=("vers", m.to_3x3() @ Vector((1, 0, 0))))
            elif isinstance(orient, tuple) and orient[0] == "vers":
                a.ajouter(part, mesh, mat, orient=("vers", m.to_3x3() @ Vector(orient[1])))
            else:
                a.ajouter(part, mesh, mat, orient=orient)

        roue(ajouter, name, s)
    for key, sy in (("f*", 1), ("r*", -1)):
        part = f"hub_{key}"
        a.poser(part.replace("*", "r"), (x, sy * base, z))
        etrier(a, part, Matrix.Translation((x, sy * base, z)) @ Matrix.Rotation(0 if sy < 0 else math.pi, 4, "X"), s, sy)


def etrier(a, part, m, s, sy):
    """Étrier à pistons, porte-moyeu et fond de plaquettes, sans toucher les branches."""
    rim, h = s["wheel"] * .73, s["tyre"] / 2
    r0, r1, x0, x1 = rim * .50, rim * .865, -h * .24, h * .345
    wide = .60 if sy > 0 else .46
    sections = []
    for k in range(9):
        t = -1 + 2 * k / 8
        ang = t * wide
        thin = 1 - .20 * abs(t) ** 4
        inner = r0 + (r1 - r0) * .24 * abs(t) ** 3
        mid, tall = (inner + r1) / 2, (r1 - inner) / 2
        sections.append([((x0 + x1) / 2 + p * (x1 - x0) / 2 * thin, (mid + q * tall) * math.cos(ang), (mid + q * tall) * math.sin(ang))
                         for p, q in rond(1, 1, 12, 7)])
    a.ajouter(part, deplacer(loft(sections), m), "caliper")
    for k in (-1, 1):
        ang = k * wide * .45
        c = rim * .70
        dome = tour([(0, .004), (.013, .0035), (.017, 0)], 12)
        a.ajouter(part, deplacer(dome, m @ repere((x1 - .0005, c * math.cos(ang), c * math.sin(ang)), (1, 0, 0), (0, 1, 0))), "metal",
                  orient=("vers", (1, 0, 0)))
    hub = tour([(0, -h * .05), (rim * .24, -h * .05), (rim * .24, -h * .5), (rim * .12, -h * .9), (0, -h * .9)], 16)
    a.ajouter(part, deplacer(hub, m @ AXE), "sombre")
    a.ajouter(part, deplacer(boite((-h * .5, 0, 0), (.03, rim * 1.1, .05), .008), m), "sombre")
