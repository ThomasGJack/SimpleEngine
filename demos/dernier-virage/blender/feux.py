"""Feux : boîtiers creux, optiques, guides de lumière et verres affleurants.

Chaque surface lumineuse est un détail à part (`headlight_l.low`, `taillight_l.brake`…) : le jeu
règle son émission sans toucher au reste du bloc.
"""

import math

import numpy as np
from maille import arrondir, boite, deplacer, dilater, loft, repere, rond, tour, tube
from mathutils import Vector


def suivre(t, points, depth, per=6):
    """Points de la tôle le long d'une ligne (x, y) du plan déplié, à `depth` dessous."""
    out = []
    for a, b in zip(points, points[1:]):
        out += [t.car.above(t.sx.inv(a[0] + (b[0] - a[0]) * k / per), t.sy.inv(a[1] + (b[1] - a[1]) * k / per), -depth) for k in range(per)]
    x, y = points[-1]
    return [*out, t.car.above(t.sx.inv(x), t.sy.inv(y), -depth)]


def point(c, u, v):
    """Point du contour par ses parts de largeur et de hauteur, le long de ses vrais bords."""
    x0, x1 = min(p[0] for p in c), max(p[0] for p in c)
    x = x0 + (x1 - x0) * u
    ys = []
    for a, b in zip(c, c[1:] + c[:1]):
        if (a[0] - x) * (b[0] - x) <= 0 and abs(a[0] - b[0]) > 1e-9:
            ys.append(a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]))
    lo, hi = min(ys), max(ys)
    return x, lo + (hi - lo) * v


def ligne(c, u0, u1, v0, v1=None, n=8):
    v1 = v0 if v1 is None else v1
    return [point(c, u0 + (u1 - u0) * k / n, v0 + (v1 - v0) * k / n) for k in range(n + 1)]


def bande(t, part, c, u0, u1, v0, v1, depth, mat, thick=.008, n=8):
    """Bloc lumineux plein qui suit la tôle entre deux hauteurs du contour."""
    sections = []
    for k in range(n + 1):
        u = u0 + (u1 - u0) * k / n
        lo, hi = point(c, u, v0), point(c, u, v1)
        ring = []
        for v, d in ((0, thick), (0, .002), (.12, 0), (.88, 0), (1, .002), (1, thick)):
            x, y = lo[0], lo[1] + (hi[1] - lo[1]) * v
            ring.append(t.car.above(t.sx.inv(x), t.sy.inv(y), -depth - d))
        sections.append(ring)
    t.a.ajouter(part, loft(sections), mat)


def module(t, block, light, place, direction, rx, ry, power=2, sides=22, mat="lentille", deep=.05):
    """Projecteur : bague chromée, fût sombre et lentille bombée (la seule partie qui éclaire)."""
    m = repere(place, direction, (-1, 0, 0) if direction[1] > 0 else (1, 0, 0))

    def ring(k, z):
        e = (k - 1) * min(rx, ry)
        return [(x, y, z) for x, y in rond(rx + e, ry + e, sides, power)]

    t.a.ajouter(block, deplacer(loft([ring(1.0, -.002), ring(1.04, .003), ring(1.13, .003), ring(1.17, -.003), ring(1.13, -deep)], False), m),
                "reflecteur", orient=("vers", direction))
    t.a.ajouter(block, deplacer(([*ring(1.14, -.006), *ring(1.10, -deep)], loft([ring(1, 0), ring(1, 1)])[1]), m), "optique")
    dome = [ring(1.0, -.002), ring(.86, .004), ring(.55, .010), ring(.2, .013)]
    t.a.ajouter(light, deplacer(loft([*dome], True), m), mat, orient=("vers", direction))


def boitier(t, block, contour, depth, verre, axe=False):
    """Creux noir, liseré et verre affleurant d'un bloc optique."""
    t.puits(block, contour, depth, "optique", serre=.010, axe=axe)
    t.pose(block, dilater(contour, -.0022), verre, -.0015, .06)
    outer, inner = dilater(contour, -.0022), dilater(contour, -.0085)
    rings = [[t.car.above(t.sx.inv(x), t.sy.inv(y), d) for x, y in c] for c, d in ((outer, -.0030), (inner, -.0030), (inner, -.012))]
    mesh = loft(rings, False)
    t.a.ajouter(block, mesh, "laque", orient=_dehors(t, contour, mesh))


def _dehors(t, contour, mesh):
    x, y = np.mean(contour, 0)
    return "vers", t.car.normal(t.sx.inv(x), t.sy.inv(y))


def _regard(t, x, y, avant=.8):
    n = Vector(t.car.normal(t.sx.inv(x), t.sy.inv(y)))
    return (n + Vector((0, avant if n.y > 0 else -avant, 0))).normalized()


def phares(t):
    car, name, block = t.car, t.car.name, "headlight_*"
    c = t.trous["phare"]
    boitier(t, block, c, .070, "verre")

    def spot(u, v, depth):
        x, y = point(c, u, v)
        return Vector(car.above(t.sx.inv(x), t.sy.inv(y), -depth)), _regard(t, x, y)

    if name == "orvane":
        # Lame basse en virgule, deux lentilles, clignotant au fil du bord haut.
        path = [*ligne(c, .035, .95, .13, .20, 14)]
        t.a.ajouter(block + ".drl", tube(suivre(t, path, .013, 1), .0050, 8, up=(0, 0, 1)), "lamp")
        for u, light, r in ((.20, "low", .030), (.44, "high", .027)):
            p, d = spot(u, .56, .030)
            module(t, block, f"{block}.{light}", p, d, r, r)
        t.a.ajouter(block + ".indicator", tube(suivre(t, ligne(c, .55, .93, .82, .72, 10), .012, 1), .0036, 8), "ambre")
        for k in range(5):
            bande(t, block, c, .60 + .065 * k, .64 + .065 * k, .32, .66, .034, "reflecteur", .012, 2)
    elif name == "molosse":
        # Deux optiques rondes cerclées de lumière.
        for u, light in ((.70, "low"), (.27, "high")):
            p, d = spot(u, .56, .034)
            d = Vector((d.x * .4, 1, 0)).normalized()
            module(t, block, f"{block}.{light}", p, d, .050, .050, sides=26, deep=.045)
            m = repere(p, d, (-1, 0, 0))
            halo = tour([(.062, .004), (.0635, .0075), (.0675, .0075), (.069, .004), (.0655, .001), (.062, .004)], 32)
            t.a.ajouter(block + ".drl", deplacer(halo, m), "lamp")
        bande(t, block + ".indicator", c, .08, .92, .05, .125, .016, "ambre", .010, 12)
    else:
        # Trois cellules, sourcil lumineux et clignotant dessous.
        t.a.ajouter(block + ".drl", tube(suivre(t, ligne(c, .03, .955, .875, .84, 14), .012, 1), .0048, 8), "lamp")
        for k, u in enumerate((.15, .345, .54)):
            p, d = spot(u, .50, .032)
            module(t, block, f"{block}.{'low' if k < 2 else 'high'}", p, d, .030, .022, 5, 20)
        bande(t, block + ".indicator", c, .05, .90, .10, .19, .014, "ambre", .010, 14)
        for k in range(3):
            bande(t, block, c, .68 + .07 * k, .73 + .07 * k, .34, .66, .036, "reflecteur", .012, 2)


def feux_arriere(t):
    car, name, block = t.car, t.car.name, "taillight_*"
    c = t.trous["feu"]
    if name == "orvane":
        boitier(t, block, c, .055, "verre_fume")
        loop = [*ligne(c, .04, .965, .16, n=14), *ligne(c, .965, .04, .84, n=14)]
        t.a.ajouter(block + ".tail", tube(suivre(t, loop + loop[:1], .013, 1)[:-1], .0050, 8, closed=True), "tail")
        for k in range(3):
            bande(t, block + ".brake", c, .36, .90, .28 + .165 * k, .37 + .165 * k, .022, "tail", .010, 12)
        bande(t, block + ".indicator", c, .08, .31, .30, .46, .022, "ambre", .010, 6)
        bande(t, block + ".reverse", c, .08, .31, .54, .70, .022, "recul", .010, 6)
    elif name == "molosse":
        boitier(t, block, c, .055, "verre_rouge")
        for k in range(3):
            u0, u1 = .045 + .315 * k, .325 + .315 * k
            loop = [point(c, u, v) for u, v in ((u0, .1), (u1, .1), (u1, .9), (u0, .9))]
            loop = arrondir(loop, .012, 3)
            t.a.ajouter(block + ".tail", tube(suivre(t, loop + loop[:1], .013, 2)[:-1], .0048, 6, closed=True), "tail")
            a, b = u0 + .05, u1 - .05
            if k < 2:
                for j in range(4):
                    bande(t, block + ".brake", c, a, b, .22 + .15 * j, .32 + .15 * j, .020, "tail", .012, 3)
            else:
                bande(t, block + ".indicator", c, a, b, .54, .78, .020, "ambre", .012, 3)
                bande(t, block + ".reverse", c, a, b, .22, .46, .020, "recul", .012, 3)
    else:
        boitier(t, block, c, .055, "verre_rouge")
        t.a.ajouter(block + ".tail", tube(suivre(t, ligne(c, .03, .97, .80, .78, 16), .013, 1), .0062, 8), "tail")
        t.a.ajouter(block + ".tail", tube(suivre(t, ligne(c, .03, .30, .74, .20, 8), .013, 1), .0050, 8), "tail")
        bande(t, block + ".brake", c, .36, .95, .47, .64, .020, "tail", .010, 14)
        bande(t, block + ".indicator", c, .36, .64, .18, .36, .020, "ambre", .010, 8)
        bande(t, block + ".reverse", c, .68, .95, .18, .36, .020, "recul", .010, 8)
        # Fil de lumière qui rejoint l'autre côté.
        y = point(c, .97, .78)[1]
        path = [(t.sx(2.58) + .002 + (t.sx(3) - t.sx(2.58) - .002) * k / 10, y) for k in range(11)]
        t.a.ajouter(block + ".tail", tube(suivre(t, path, -.004, 1), .0045, 8), "tail")
    # Troisième feu stop, sur l'arête du coffre.
    u, h = car.trunk[1] - .006, .0
    p = Vector(car.surface(u, 8))
    wide = {"orvane": .20, "molosse": .16, "lisiere": .24}[name]
    t.a.ajouter("trunk", boite(p + Vector((0, .010, .004)), (wide * 2 + .02, .030, .018), .005), "laque")
    t.a.ajouter("trunk.brake", boite(p + Vector((0, -.0055, .0055 + h)), (wide * 2, .006, .009), .0015), "tail")
