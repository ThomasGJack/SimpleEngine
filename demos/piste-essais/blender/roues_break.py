"""Roues du break : pneu 235/35 R19 à vraies rainures, jante à cinq doubles branches usinées, disque strié.

Remplace `roue` de l'atelier (`roues.py`), qui pose les quatre roues et les étriers.
"""

import math

import cartes
import numpy as np
import roues
from maille import boite, deplacer, joindre, loft, plaque, repere, rond, sens, texte, tour
from mathutils import Vector

AXE, DEHORS = roues.AXE, roues.DEHORS
TALON = .768  # rayon de la jante en part de celui du pneu
TOUR, BANDE = .515, .425  # la carte couvre un quart de tour, et ces mètres d'un talon à l'autre
BRANCHES = 5


def carte_pneu():
    """Relief d'un quart de tour : pavés, lamelles, flancs striés et marquages. v de 0 (talon) à 1 (talon)."""
    h, w = 768, 1536
    y, x = np.mgrid[0:h, 0:w]
    v, u = 1 - (y + .5) / h, (x + .5) / w
    s = (v - .5) / .2  # −1 à 1 sur la bande de roulement
    m = np.abs(s)
    haut = np.ones((h, w))
    # Pavés d'épaule, nervures centrales entaillées, lamelles : dessin dissymétrique d'un pneu sport.
    haut[(np.abs((u * 20 + m * .35) % 1 - .5) < .070) & (m > .60) & (m < 1.16)] = 0
    haut[(np.abs((u * 40 + m * .35 + .25) % 1 - .5) < .030) & (m > .70) & (m < 1.02)] = .25
    haut[(np.abs((u * 20 + s * 1.1) % 1 - .5) < .040) & (m > .20) & (m < .48)] = .1
    haut[(np.abs((u * 20 - s * .8 + .3) % 1 - .5) < .028) & (m < .12)] = .3
    flanc = m > 1.18
    haut[flanc] = .30
    for r, wide in ((1.24, .012), (1.46, .010), (2.13, .010), (2.34, .022)):
        haut[np.abs(m - r) < wide] = .62
    stries = (m > 1.27) & (m < 1.43)
    haut[stries & (np.sin(u * 2 * np.pi * 120) > .1)] = .50
    for sign in (1, -1):
        bande = np.zeros((h, w))
        for mot, size, cx in (("CÉVENNE SPORT", .034, -.105), ("235/35 R19 91Y", .021, .135)):
            verts, faces = texte(mot, size, 0, None, 1.12, 5)
            pts = [((p[0] + cx) * sign, p[1] * sign) for p in verts]
            cartes.remplir(bande, pts, faces, 1.0, (TOUR, BANDE))
        haut = np.maximum(haut, np.roll(bande, int(round(-sign * 1.79 * .2 * h)), 0) * .72)
    return cartes.relief(cartes.flou(haut, 1), 2.6)


def pneu(r, width, sides=80):
    """Pneu et ses UV ; quatre rainures creusées dans la bande, flancs bombés, bourrelet de protection."""
    h, t = width / 2, r * TALON
    flanc = [(t - .004, .80 * h, 1.0), (t + .003, .905 * h, .985), (t + .010, .945 * h, .965), (t + .016, .925 * h, .950), (t + .030, .955 * h, .905),
             (r * .895, h * .985, .850), (r * .930, h * .975, .800), (r * .960, h * .935, .760), (r * .982, h * .875, .728), (r * .994, h * .80, .700)]
    bande = []
    for c, wide in ((.52, .0052), (.17, .0062), (-.17, .0062), (-.52, .0052)):  # rainures
        x, top = c * h, r * (1 - .0045 * c * c * 2)
        for dx, dr in ((wide, 0), (wide * .72, -.0068), (-wide * .72, -.0068), (-wide, 0)):
            bande.append((top + dr, x + dx, .5 + .2 * (x + dx) / (h * .80)))
    profil = flanc + bande + [(a, -x, 1 - v) for a, x, v in flanc[::-1]]
    verts, faces = deplacer(tour([(a, x) for a, x, _ in profil], sides), AXE)
    n, uv = len(profil), []
    for f in faces:
        row = f[0] // n
        for k in f:
            i, j = divmod(k, n)
            uv.append(((i if i >= row else i + sides) / sides * 4, profil[j][2]))
    return (verts, faces), uv


def _branche(rim, h, angle, cote):
    """Une lame : face usinée plate, larges chanfreins noirs, dos creusé. Part du moyeu, s'écarte vers la jante."""
    faces, corps = ([], []), ([], [])
    # Rayon, recul du moyeu vers l'extérieur, écart angulaire, demi-largeur, épaisseur.
    stations = [(.17, .46, .110, .046, .036), (.28, .445, .118, .047, .036), (.42, .455, .142, .045, .034), (.58, .505, .172, .044, .032),
                (.74, .60, .200, .045, .029), (.88, .72, .222, .052, .026), (.985, .845, .236, .070, .022)]
    sections = []
    for r, x, e, w, thick in stations:
        a = angle + cote * e
        u, d = Vector((0, math.cos(a), math.sin(a))), Vector((0, -math.sin(a), math.cos(a))) * cote
        c, top, w = u * r * rim, x * h, w * rim
        # Côté intérieur du couple : chanfrein court ; côté extérieur : long, qui prend la lumière.
        ring = [(-1.02, thick), (-1.0, .0075), (-.74, 0), (.52, 0), (1.10, .0125), (1.14, thick), (.6, thick + .004), (-.6, thick + .004)]
        sections.append([Vector((top - z, 0, 0)) + c + d * w * k for k, z in ring])
    v, f = sens(loft(sections))
    m = len(sections[0])
    f, caps = f[:-2], f[-2:]
    clair = [q for k, q in enumerate(f) if k % m == 2]
    noir = [q for k, q in enumerate(f) if k % m != 2]
    return joindre(faces, (v, clair)), joindre(corps, (v, noir + caps))


def roue(ajouter, name, s):
    """Roue droite, centre à l'origine, face visible vers +X."""
    radius, width = s["wheel"], s["tyre"]
    rim, h = radius * TALON, width / 2
    mesh, uv = pneu(radius, width)
    ajouter(mesh, "tyre", None, uv)
    # Jante : rebord, marche, gorge et fût, d'un seul profil.
    fut = [(rim * .995, -h * .86), (rim * .955, -h * .80), (rim * .945, -h * .55), (rim * .915, -h * .40), (rim * .915, h * .25), (rim * .940, h * .55), (rim * .945, h * .77)]
    ajouter(deplacer(tour(fut, 64), AXE), "rim", "dedans")
    bord = [(rim * .945, h * .77), (rim * .950, h * .845), (rim * .962, h * .862), (rim * .966, h * .895), (rim * .985, h * .925)]
    ajouter(deplacer(tour(bord, 72), AXE), "rim", "dehors")
    levre = [(rim * .985, h * .925), (rim * .998, h * .945), (rim * 1.012, h * .945), (rim * 1.022, h * .925), (rim * 1.024, h * .87)]
    ajouter(deplacer(tour(levre, 72), AXE), "rim_clair", "dehors")
    clairs, noirs = ([], []), ([], [])
    for i in range(BRANCHES):
        a = 2 * math.pi * i / BRANCHES + math.pi / 2
        for cote in (-1, 1):
            f, n = _branche(rim, h, a, cote)
            clairs, noirs = joindre(clairs, f), joindre(noirs, n)
    ajouter(clairs, "rim_clair", None)
    ajouter(noirs, "rim", None)
    # Moyeu : voile creusé, cinq vis au fond de leur puits, cabochon à l'écu.
    top = .46 * h
    voile = [(rim * .125, top + .001), (rim * .150, top - .002), (rim * .235, top - .002), (rim * .262, top - .010), (rim * .275, h * .08)]
    ajouter(deplacer(tour(voile, 60), AXE), "rim", DEHORS)
    for i in range(BRANCHES):
        a = 2 * math.pi * (i + .5) / BRANCHES + math.pi / 2
        m = repere((top - .001, rim * .192 * math.cos(a), rim * .192 * math.sin(a)), (1, 0, 0), (0, 1, 0))
        ajouter(deplacer(tour([(.0132, -.0008), (.0126, .0006), (.0118, .0002), (.0112, -.012), (0, -.012)], 24), m), "sombre", DEHORS)
        ajouter(deplacer(tour([(0, .0052), (.0066, .0048), (.0082, .0032), (.0082, -.002)], 6), m), "chrome", DEHORS)
    r = rim * .120
    cab = [(0, top + .0075), (r * .80, top + .0068), (r * .86, top + .0060), (r, top + .0040), (r * 1.03, top - .002)]
    ajouter(deplacer(tour(cab, 48), AXE), "laque", DEHORS)
    anneau = [(r * .84, top + .0062), (r * .88, top + .0082), (r * .95, top + .0074), (r * .98, top + .0040)]
    ajouter(deplacer(tour(anneau, 48), AXE), "chrome", DEHORS)
    m = repere((top + .0070, 0, 0), (1, 0, 0), (0, 1, 0))
    for x0, haut, wide in ((-.30, .16, .40), (.32, .06, .36), (0, .52, .52)):
        for sign in (-1, 1):
            quad = [((x0 + sign * wide) * r, -.42 * r), ((x0 + sign * (wide - .16)) * r, -.42 * r), (x0 * r, (haut - .18) * r), (x0 * r, haut * r)]
            quad = [(max(min(px, .72 * r), -.72 * r), py) for px, py in quad]
            ajouter(sens(deplacer(plaque(quad if sign < 0 else quad[::-1], .0012), m)), "chrome", None)
    # Valve.
    a = math.pi / 2 + math.pi / BRANCHES
    p = Vector((h * .70, rim * .90 * math.cos(a), rim * .90 * math.sin(a)))
    ajouter(deplacer(tour([(0, .024), (.0042, .023), (.0042, .010), (.0032, .009), (.0032, 0)], 12), repere(p, (.75, -.66 * math.cos(a), -.66 * math.sin(a)), (0, 1, 0))), "caoutchouc", DEHORS)
    _disque(ajouter, rim * .73 / TALON, h)


def _disque(ajouter, rim, h):
    """Disque ventilé : deux pistes striées, ailettes, perçages en quinconce, cloche en alu."""
    r0, r1 = rim * .44, rim * .86
    for x0, x1 in ((h * .01, h * .075), (h * .155, h * .22)):
        ajouter(deplacer(tour([(r0, x0), (r1 - .001, x0), (r1, x0 + .001), (r1, x1 - .001), (r1 - .001, x1), (r0, x1), (r0, x0)], 64), AXE), "disc", "auto")
    vanes, trous, rainures = ([], []), ([], []), ([], [])
    for i in range(40):
        a = 2 * math.pi * i / 40
        c, z = math.cos(a), math.sin(a)
        p = [(x, r * c, r * z) for x, r in ((h * .075, r0), (h * .155, r0), (h * .155, r1 - .003), (h * .075, r1 - .003))]
        vanes = joindre(vanes, (p, [(0, 1, 2, 3)]))
        r = r0 + (r1 - r0) * (.22 + .28 * (i % 3))
        trou = [(h * .22 + .0004, r * c + .0033 * math.cos(k * math.pi / 5), r * z + .0033 * math.sin(k * math.pi / 5)) for k in range(10)]
        trous = joindre(trous, (trou, [tuple(range(10))]))
    for i in range(8):
        quads = []
        for k in range(7):
            q, a = k / 6, 2 * math.pi * i / 8 + .34 * (k / 6) ** 1.3
            r = r0 + (r1 - r0) * (.06 + .88 * q)
            quads.append([(h * .22 + .0005, r * math.cos(a + e), r * math.sin(a + e)) for e in (-.0009 / r, .0009 / r)])
        rainures = joindre(rainures, loft(quads, False, False))
    ajouter(vanes, "sombre", None)
    ajouter(trous, "well", DEHORS)
    ajouter(rainures, "well", DEHORS)
    ajouter(deplacer(tour([(r0 + .002, h * .19), (r0 - .004, h * .235), (rim * .355, h * .27), (rim * .34, h * .36), (rim * .2, h * .37)], 48), AXE), "metal", DEHORS)


def etrier(a, part, m, s, sy):
    """Étrier monobloc : corps sculpté, pont ajouré, nom en relief, purgeur."""
    rim, h = s["wheel"] * .73, s["tyre"] / 2
    r0, r1, x0, x1 = rim * .53, rim * .925, -h * .24, h * .37
    wide = .62 if sy > 0 else .47
    sections = []
    for k in range(17):
        t = -1 + 2 * k / 16
        ang, thin = t * wide, 1 - .22 * abs(t) ** 5
        creux = .030 * math.exp(-(t / .30) ** 2)  # fenêtre au milieu
        inner = r0 + (r1 - r0) * .28 * abs(t) ** 3
        mid, tall = (inner + r1) / 2, (r1 - inner) / 2
        sections.append([((x0 + x1) / 2 + p * (x1 - x0) / 2 * thin - creux * .12 * (p > .5), (mid + q * tall) * math.cos(ang), (mid + q * tall) * math.sin(ang))
                         for p, q in rond(1, 1, 20, 6)])
    a.ajouter(part, deplacer(loft(sections), m), "caliper")
    face = x1 + .0004
    for k in (-1, 1):
        for j in (0, 1) if sy > 0 else (0,):
            ang, c = k * wide * (.40 + .34 * j), rim * .75
            dome = tour([(0, .0022), (.0105 - .002 * j, .0020), (.0125 - .002 * j, .0004), (.0140 - .002 * j, -.001)], 24)
            place = repere((face - .0010, c * math.cos(ang), c * math.sin(ang)), (1, 0, 0), (0, 1, 0))
            a.ajouter(part, deplacer(dome, m @ place), "caliper", orient=("vers", (1, 0, 0)))
    # Le nom suit l'arc de l'étrier et se lit de l'extérieur, à droite comme à gauche.
    for cote in ("r", "l"):
        verts, faces = texte("CÉVENNE", .0165, .0008, None, 1.2, 3)
        own = part.replace("*", cote)
        pts = []
        for x, y, z in verts:
            ang, c = -x / (rim * .875), rim * .875 + y
            if cote == "l":
                ang = -ang
            p = m @ Vector((face - .0008 + z, c * math.cos(ang), c * math.sin(ang)))
            pts.append((p.x if cote == "r" else -p.x, p.y, p.z))
        a.ajouter(own, (pts, faces), "chiffre_mat")
    a.ajouter(part, deplacer(tour([(0, .016), (.0035, .015), (.0035, .006), (.0055, .005), (.0055, -.004)], 10),
                             m @ repere((0, r1 * math.cos(wide * .8), r1 * math.sin(wide * .8)), (0, math.cos(wide * .8), math.sin(wide * .8)), (1, 0, 0))), "metal", orient="auto")
    hub = tour([(0, -h * .05), (rim * .24, -h * .05), (rim * .24, -h * .5), (rim * .12, -h * .9), (0, -h * .9)], 24)
    a.ajouter(part, deplacer(hub, m @ AXE), "sombre")
    a.ajouter(part, deplacer(boite((-h * .5, 0, 0), (.03, rim * 1.1, .05), .008), m), "sombre")


roues.roue, roues.etrier = roue, etrier
