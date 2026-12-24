"""Mobilier de la route et du parking : panneaux, balises, bornes, bancs, lampadaires, arche.

Les panneaux sont dessinés vus de face : u vers la droite, v vers le haut, face avant vers +Y.
Les teintes viennent d'une seule matière, « nuancier » : la case est choisie par les UV.
Poses : `python decors/modeles/mobilier.py` écrit `decors/poses/mobilier.json`.
"""
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "outils"))
from commun import *  # noqa: E402

CASES = list(matieres.NUANCIER)
R_MAT = 0.03                       # rayon d'un mât de panneau (60 mm)
Y_TOLE = 0.066                     # face avant d'une tôle, devant le mât et ses rails
AIR = 0.003                        # écart entre un pictogramme et sa tôle (évite le z-fighting)


# --- Aides ---
def nuancier(m):
    return m.matiere("nuancier", taille=128)


def teint(o, couleur):
    """Vise la case `couleur` du nuancier, avec un peu de salissure selon la position."""
    k = CASES.index(couleur)
    couche = o.data.uv_layers.get("UVMap") or o.data.uv_layers.new(name="UVMap")
    for b in o.data.loops:
        p = o.data.vertices[b.vertex_index].co
        du = 0.3 * max(-1, min(1, (p.x + 0.6 * p.y) * 0.8))
        dv = 0.3 * max(-1, min(1, p.z * 0.7 - 0.7))
        couche.data[b.index].uv = ((k % 4 + 0.5 + du) / 4, 1 - (k // 4 + 0.5 - dv) / 4)
    return o


def face(m, contour, y, couleur, rebours=False):
    """Polygone plat vu de face ; `rebours` : lisible depuis l'arrière."""
    s = 1 if rebours else -1
    aire = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(contour, contour[1:] + contour[:1]))
    pts = contour if aire > 0 else contour[::-1]
    return teint(m.maille([(s * u, y, v) for u, v in pts], [range(len(pts))], nuancier(m), lisse=False), couleur)


def bande(m, c1, c2, y, couleur):
    """Couronne plate entre deux contours de même nombre de points."""
    n = len(c1)
    return teint(m.maille([(-u, y, v) for u, v in c1 + c2],
                          [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)], nuancier(m), lisse=False), couleur)


def contour(points, rayon, retrait=0.0, n=4):
    """Contour convexe (sens direct) à coins arrondis, rentré de `retrait`."""
    d = max(rayon, retrait + 0.004)
    sortie = []
    for i, p in enumerate(points):
        a, p, b = Vector(points[i - 1]), Vector(p), Vector(points[(i + 1) % len(points)])
        e1, e2 = (p - a).normalized(), (b - p).normalized()
        n1, n2 = Vector((e1.y, -e1.x)), Vector((e2.y, -e2.x))
        c = p - (n1 + n2) * d / (1 + n1.dot(n2))
        a1 = math.atan2(n1.y, n1.x)
        tour = (math.atan2(n2.y, n2.x) - a1) % TAU
        sortie += [(c.x + (d - retrait) * math.cos(a1 + tour * k / n), c.y + (d - retrait) * math.sin(a1 + tour * k / n))
                   for k in range(n + 1)]
    return sortie


def disque(u, v, r, n=32):
    return [(u + r * math.cos(TAU * k / n), v + r * math.sin(TAU * k / n)) for k in range(n)]


def rect(u, v, l, h):
    return [(u - l / 2, v - h / 2), (u + l / 2, v - h / 2), (u + l / 2, v + h / 2), (u - l / 2, v + h / 2)]


def tole(m, forme, y=Y_TOLE):
    """Bord tombé de 25 mm et dos gris d'une tôle ; `forme(retrait)` donne son contour."""
    rangs = [(0, 0), (0, -0.025), (0.009, -0.025), (0.009, -0.023), (0.002, -0.023), (0.002, -0.002)]
    pts, n = [], len(forme(0))
    for r, dy in rangs:
        pts += [(-u, y + dy, v) for u, v in forme(r)]
    f = [(k * n + i, (k + 1) * n + i, (k + 1) * n + (i + 1) % n, k * n + (i + 1) % n) for k in range(len(rangs) - 1) for i in range(n)]
    f.append(tuple(reversed(range((len(rangs) - 1) * n, len(rangs) * n))))
    teint(m.maille(pts, f, nuancier(m)), "dos")


def mat_panneau(m, haut, x=0.0, rails=(), large=0.5):
    """Mât galvanisé scellé dans un plot, chapeau, et rails bridés derrière la tôle."""
    acier = m.matiere("galvanise", taille=128)
    m.cylindre((x, 0, haut / 2), R_MAT, haut, acier, 14)
    teint(m.cylindre((x, 0, haut + 0.006), R_MAT + 0.003, 0.018, nuancier(m), 14, biseau=0.005), "gris")
    teint(m.cylindre((x, 0, 0.0), 0.16, 0.05, nuancier(m), 14, haut=0.13), "beton")
    for z in rails:
        m.boite((x, 0.049, z), (large, 0.025, 0.04), acier, 0.003)
        m.cylindre((x, 0, z), R_MAT + 0.006, 0.035, acier, 14)
        for s in (-1, 1):  # oreilles et boulons de la bride
            m.boite((x + s * 0.047, 0.012, z), (0.026, 0.05, 0.032), acier, 0.002)
            m.cylindre((x + s * 0.048, -0.017, z), 0.009, 0.012, acier, 6, rot=(90, 0, 0))
    m.choc_cylindre((x, 0, haut / 2), R_MAT + 0.002, haut)


def texte(m, mot, hauteur, u, v, y, couleur, large=None, rebours=False, gras=0.0, cote="CENTER", finesse=2):
    """Mot en géométrie plate, centré en (u, v) ; `hauteur` des capitales, `large` au plus.
    `gras` épaissit les traits, mais le « 4 » se recoupe alors (taches noires) : le laisser à 0."""
    c = bpy.data.curves.new("texte", "FONT")
    c.body, c.resolution_u, c.offset, c.fill_mode = mot, finesse, gras, "FRONT"
    o = bpy.data.objects.new("texte", c)
    bpy.context.scene.collection.objects.link(o)
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    xs, ys = [p.co.x for p in me.vertices], [p.co.y for p in me.vertices]
    e = hauteur / 0.73  # capitales de la police de Blender : 0,73 du corps
    ex = min(e, large / (max(xs) - min(xs))) if large else e
    ancre = {"CENTER": (max(xs) + min(xs)) / 2, "LEFT": min(xs), "RIGHT": max(xs)}[cote]
    s = 1 if rebours else -1
    for p in me.vertices:
        p.co = (s * (u + (p.co.x - ancre) * ex), y, v + p.co.y * e - hauteur / 2)
    me.update()
    bm = bmesh.new()  # les lettres engraissées se recoupent : toutes les faces vers le lecteur
    bm.from_mesh(me)
    bmesh.ops.reverse_faces(bm, faces=[f for f in bm.faces if (f.normal.y > 0) == rebours])
    bm.to_mesh(me)
    bm.free()
    return teint(m.ajoute(me, nuancier(m), uv=None, lisse=False), couleur)


def planche(m, centre, taille, mat, biseau=0.005, rot=(0, 0, 0), fil="x"):
    """Planche au veinage propre : chaque pièce prend un autre endroit de la matière."""
    o = m.boite(centre, taille, mat, biseau, rot, uv=fil)
    du, dv = m.hasard.random(), m.hasard.random()
    for t in o.data.uv_layers["UVMap"].data:
        t.uv = (t.uv[0] + du, t.uv[1] + dv)
    return o


def rondin(m, centre, rayon, hauteur, mat, cotes=14, haut=None, biseau=0.0):
    """Cylindre de bois, fil dans la hauteur."""
    o = m.cylindre(centre, rayon, hauteur, mat, cotes, haut, biseau=biseau)
    for t in o.data.uv_layers["UVMap"].data:
        t.uv = (t.uv[1], t.uv[0])
    return o


def bois_gris(m):
    return m.matiere("bois_gris_massif", taille=256)


def triangle(bas=1.55, cote=1.0):
    h = cote * math.sqrt(3) / 2
    pts = [(-cote / 2, bas), (cote / 2, bas), (0, bas + h)]
    return lambda d: contour(pts, 0.05, d, 5)


def panneau_triangle(m, bas=1.55):
    """Triangle de danger vierge : bord rouge, fond blanc. Rend le centre du pictogramme."""
    f = triangle(bas)
    tole(m, f)
    bande(m, f(0), f(0.012), Y_TOLE, "blanc")
    bande(m, f(0.012), f(0.085), Y_TOLE, "rouge")
    face(m, f(0.085), Y_TOLE, "blanc")
    mat_panneau(m, bas + 0.68, rails=(bas + 0.14, bas + 0.42), large=0.4)
    m.choc_convexe([(-u, y, v) for u, v in f(0) for y in (Y_TOLE, Y_TOLE - 0.025)])
    return bas + 0.29


def trait(chemin, large):
    """Ruban plat le long d'un chemin, terminé par une pointe de flèche."""
    p = [Vector(q) for q in chemin]
    g, d = [], []
    for i, q in enumerate(p):
        t = (p[min(i + 1, len(p) - 1)] - p[max(i - 1, 0)]).normalized()
        n = Vector((-t.y, t.x)) * large / 2
        g.append(q + n)
        d.append(q - n)
    n, t = n * 2.4, t * large * 1.9
    return [tuple(q) for q in d + [p[-1] - n, p[-1] + t, p[-1] + n] + g[::-1]]


# --- Route ---
@modele("balise_virage", "Balise de virage blanche d'un mètre, bande noire et réflecteurs")
def balise_virage(m):
    s = nuancier(m)
    profil = [(-0.06, 0.03), (-0.045, 0.05), (0.045, 0.05), (0.06, 0.03), (0.045, -0.035), (0.02, -0.055), (-0.02, -0.055), (-0.045, -0.035)]
    n = len(profil)

    def troncon(z0, z1, couleur, bas=0.35, haut=0.35, dessus=False):
        """Coupes inclinées : la bande noire descend vers la droite du conducteur."""
        pts = [(x, y, z0 + bas * x) for x, y in profil] + [(x, y, z1 + haut * x) for x, y in profil]
        f = [(n + i, n + (i + 1) % n, (i + 1) % n, i) for i in range(n)]
        if dessus:
            f.append(tuple(range(n, 2 * n)))
            pts[n:] = [(x, y, z1 + 0.35 * y) for x, y in profil]
        teint(m.maille(pts, f, s), couleur)
    troncon(-0.02, 0.62, "blanc", 0)
    troncon(0.62, 0.86, "noir")
    troncon(0.86, 1.0, "blanc", dessus=True)
    teint(m.boite((0, 0.0505, 0.745), (0.05, 0.006, 0.15), s, 0.002), "creme")
    teint(m.cylindre((0, -0.0545, 0.76), 0.017, 0.006, s, 12, rot=(90, 0, 0)), "orange")
    teint(m.boite((0, 0, 0.0), (0.2, 0.18, 0.04), s, 0.008), "gris")
    m.choc_boite((0, -0.002, 0.5), (0.105, 0.1, 1.0))


@modele("borne_km", "Borne de col en pierre peinte, tête jaune, « COL 1874 »")
def borne_km(m):
    pierre, s = m.matiere("beton", taille=128), nuancier(m)
    l, p, h, r = 0.42, 0.24, 0.5, 0.21

    def bloc(z0, z1, mat, couleur=None, arrondi=False):
        c = [(l / 2, z0), (l / 2, z1)] if arrondi else [(l / 2, z0), (l / 2, z1), (-l / 2, z1), (-l / 2, z0)]
        if arrondi:
            c += [(r * math.cos(math.pi * k / 12), z1 + r * 0.8 * math.sin(math.pi * k / 12)) for k in range(1, 12)]
            c += [(-l / 2, z1), (-l / 2, z0)]
        o = m.extrude(c, p, mat, "xz", (0, p / 2, 0))
        bm = bmesh.new()
        bm.from_mesh(o.data)
        aretes = [e for e in bm.edges if len(e.link_faces) == 2 and e.calc_face_angle(0) > 1.2
                  and min(v.co.z for v in e.verts) > (z0 + 0.001)]
        bmesh.ops.bevel(bm, geom=aretes, offset=0.014, segments=2, affect="EDGES", profile=0.5)
        bm.to_mesh(o.data)
        bm.free()
        uv_boite(o.data, mat.metres)
        return teint(o, couleur) if couleur else o
    bloc(0.0, h, pierre)
    bloc(h - 0.015, h + 0.03, s, "jaune", True)
    m.boite((0, 0, 0.03), (0.56, 0.38, 0.1), pierre, 0.015)
    y = p / 2 + AIR
    texte(m, "COL", 0.10, 0, h + 0.085, y, "noir", gras=0.008)
    texte(m, "1874", 0.105, 0, 0.33, y, "noir", 0.32)
    texte(m, "mètres", 0.05, 0, 0.215, y, "noir")
    m.choc_boite((0, 0, 0.24), (l, p, 0.48))
    m.choc_convexe([(x * r, y0, h + 0.02 + z * r * 0.8) for x, z in [(math.cos(math.pi * k / 8), math.sin(math.pi * k / 8)) for k in range(9)]
                    for y0 in (-p / 2, p / 2)])


@modele("balise_neige", "Jalon à neige de 2,5 m, bandes rouges et blanches")
def balise_neige(m):
    s = nuancier(m)
    for k in range(5):
        teint(m.cylindre((0, 0, 0.25 + 0.5 * k), 0.032, 0.5, s, 12), "rouge" if k % 2 == 0 else "blanc")
    teint(m.cylindre((0, 0, 2.512), 0.036, 0.03, s, 12, biseau=0.008), "noir")
    teint(m.cylindre((0, 0, 0.03), 0.055, 0.1, s, 12), "gris")
    m.choc_cylindre((0, 0, 1.26), 0.034, 2.52)


def _virage(m, sens):
    v = panneau_triangle(m)
    arc = [(0.06, -0.19), (0.06, -0.06)] + [(-0.04 + 0.1 * math.cos(a), -0.06 + 0.1 * math.sin(a))
                                           for a in [math.pi / 2 * k / 6 for k in range(1, 5)]]
    fin = Vector(arc[-1])
    arc.append(tuple(fin + (fin - Vector(arc[-2])).normalized() * 0.075))
    face(m, [(sens * (x + 0.012), v + y + 0.02) for x, y in trait(arc, 0.058)], Y_TOLE + AIR, "noir")


@modele("panneau_virage_g", "Triangle de danger : virage à gauche")
def panneau_virage_g(m):
    _virage(m, 1)


@modele("panneau_virage_d", "Triangle de danger : virage à droite")
def panneau_virage_d(m):
    _virage(m, -1)


def _chevrons(m, sens):
    """Bandes en V coplanaires : aucun recouvrement, donc aucun scintillement."""
    l, h, bas, w = 1.7, 0.5, 0.85, 0.212
    f = lambda d: contour(rect(0, bas + h / 2, l, h), 0.006, d, 1)  # noqa: E731
    tole(m, f)

    def coupe(poly, u0, signe):
        r = []
        for a, b in zip(poly, poly[1:] + poly[:1]):
            da, db = (a[0] - u0) * signe, (b[0] - u0) * signe
            if da >= 0:
                r.append(a)
            if da * db < 0:
                t = da / (da - db)
                r.append((a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t))
        return r
    c = 0.23  # avance de la pointe
    for k in range(-2, 10):
        u = -l / 2 + k * w - 0.06
        for t in (-1, 1):
            q = [(u, 0), (u + w, 0), (u + w + c, t * h / 2), (u + c, t * h / 2)]
            q = coupe(coupe(q, -l / 2, 1), l / 2, -1)
            if len(q) > 2:
                face(m, [(sens * a, bas + h / 2 + b) for a, b in q], Y_TOLE, "noir" if k % 2 else "blanc")
    for x in (-0.55, 0.55):
        mat_panneau(m, bas + h - 0.04, x, (bas + 0.1, bas + h - 0.1), 0.42)
    m.choc_boite((0, Y_TOLE - 0.0125, bas + h / 2), (l, 0.025, h))


@modele("panneau_chevrons", "Chevrons d'épingle noirs et blancs vers la gauche, 1,7 m")
def panneau_chevrons(m):
    _chevrons(m, 1)


@modele("panneau_chevrons_d", "Chevrons d'épingle noirs et blancs vers la droite, 1,7 m")
def panneau_chevrons_d(m):
    _chevrons(m, -1)


@modele("panneau_vitesse_50", "Disque de limitation à 50, diamètre 85 cm")
def panneau_vitesse_50(m):
    v, r = 2.0, 0.425
    f = lambda d: disque(0, v, r - d)  # noqa: E731
    tole(m, f)
    bande(m, f(0), f(0.01), Y_TOLE, "blanc")
    bande(m, f(0.01), f(0.085), Y_TOLE, "rouge")
    face(m, f(0.085), Y_TOLE, "blanc")
    texte(m, "50", 0.32, 0, v, Y_TOLE + AIR, "noir", 0.47, gras=0.022, finesse=4)
    mat_panneau(m, v + r - 0.1, rails=(v - 0.2, v + 0.2), large=0.5)
    m.choc_convexe([(-a, y, b) for a, b in f(0) for y in (Y_TOLE, Y_TOLE - 0.025)])


@modele("panneau_chute_pierres", "Triangle de danger : chutes de pierres")
def panneau_chute_pierres(m):
    v, y = panneau_triangle(m), Y_TOLE + AIR
    falaise = [(-0.27, -0.19), (0.02, -0.19), (-0.035, -0.13), (-0.03, -0.06), (-0.075, -0.02), (-0.07, 0.05),
               (-0.105, 0.09), (-0.115, 0.12)]
    face(m, [(a, v + b) for a, b in falaise], y, "noir")
    for u, w, r, a in ((-0.01, 0.06, 0.034, 0.3), (0.055, -0.03, 0.045, 1.0), (0.10, -0.15, 0.04, 0.1), (0.185, -0.165, 0.026, 0.7)):
        coins = [1.0, 0.8, 1.05, 0.85, 1.0, 0.78]
        face(m, [(u + r * c * math.cos(a + TAU * k / 6), v + w + r * c * math.sin(a + TAU * k / 6)) for k, c in enumerate(coins)], y, "noir")


@modele("panneau_direction", "Poteau de bois à trois flèches : Col, Station, Parking")
def panneau_direction(m):
    bois, acier = bois_gris(m), m.matiere("galvanise", taille=128)
    planche(m, (0, 0, 1.3), (0.12, 0.12, 2.6), bois, 0.008, fil="z")
    m.cylindre((0, 0, 2.63), 0.115, 0.06, acier, 4, haut=0.02, rot=(0, 0, 45))
    teint(m.cylindre((0, 0, 0.0), 0.2, 0.06, nuancier(m), 14, haut=0.17), "beton")
    m.choc_boite((0, 0, 1.3), (0.12, 0.12, 2.6))
    for mot, v, sens in (("Col", 2.36, 1), ("Station", 2.08, 1), ("Parking", 1.80, -1)):
        l, h = 1.05, 0.21
        # `sens` 1 : la flèche pointe à droite du lecteur (−X).
        c = [(-0.22, -h / 2), (l - 0.36, -h / 2), (l - 0.24, 0), (l - 0.36, h / 2), (-0.22, h / 2)]
        c = [(-sens * a, v + b) for a, b in c]
        if sens > 0:
            c.reverse()
        o = m.extrude(c, 0.035, bois, "xz", (0, 0.0965, 0))
        dec = m.hasard.random()
        for t in o.data.uv_layers["UVMap"].data:
            t.uv = (t.uv[0] + dec, t.uv[1] + dec * 0.7)
        m.choc_convexe([(a, y, b) for a, b in c for y in (0.0615, 0.0965)])
        texte(m, mot, 0.105, sens * 0.36, v + 0.004, 0.0965 + AIR, "creme", 0.6, gras=0.008)
        for z in (-0.06, 0.06):  # tire-fonds
            m.cylindre((0, 0.0985, v + z), 0.01, 0.008, acier, 6, rot=(90, 0, 0))


@modele("panneau_col", "Grand panneau de bois du col : « DERNIER VIRAGE, 1874 m »")
def panneau_col(m):
    bois, fonce = bois_gris(m), m.matiere("poutre", teinte=(0.62, 0.68, 0.75), taille=256)
    for x in (-1.45, 1.45):
        rondin(m, (x, 0, 1.4), 0.10, 2.8, fonce, haut=0.085)
        m.choc_cylindre((x, 0, 1.4), 0.095, 2.8)
        teint(m.cylindre((x, 0, 0.0), 0.24, 0.12, nuancier(m), 12, haut=0.2), "beton")
    for k in range(4):
        planche(m, (0, 0.12, 1.24 + 0.27 * k), (3.3, 0.05, 0.262), bois, 0.008)
    for x in (-1.45, 1.45):  # traverses qui tiennent les planches, et leurs boulons
        for z in (1.24, 2.05):
            teint(m.cylindre((x, 0.149, z), 0.02, 0.012, nuancier(m), 8, rot=(90, 0, 0)), "gris")
    # Petit toit à deux pans
    for s in (-1, 1):
        planche(m, (0, 0.05 + s * 0.17, 2.82), (3.7, 0.42, 0.035), fonce, 0.006, (-s * 28, 0, 0))
    y = 0.145 + AIR
    texte(m, "DERNIER VIRAGE", 0.27, 0, 1.955, y, "creme", 2.95, gras=0.008, finesse=3)
    texte(m, "COL  ·  1874 m", 0.17, 0, 1.50, y, "creme", finesse=3)
    for u in (-1.12, 1.12):  # deux sommets de part et d'autre
        face(m, [(u - 0.22, 1.40), (u + 0.22, 1.40), (u + 0.08, 1.60), (u + 0.02, 1.54), (u - 0.06, 1.68)], y, "creme")
    face(m, rect(0, 1.735, 2.9, 0.018), y, "creme")
    m.choc_boite((0, 0.12, 1.645), (3.3, 0.05, 1.07))


# --- Parking ---
def _mat_lampe(m, cotes_tetes):
    """Mât conique de 6 m, crosses de 1,2 m, luminaires LED plats."""
    acier = m.matiere("acier_peint", teinte=(0.10, 0.11, 0.12), taille=128)
    led = m.matiere("plastique", emission=(1.0, 0.86, 0.66), taille=128)
    m.cylindre((0, 0, 0.02), 0.2, 0.04, acier, 4, rot=(0, 0, 45), biseau=0.004)
    for x in (-0.105, 0.105):
        for y in (-0.105, 0.105):
            m.cylindre((x, y, 0.055), 0.013, 0.035, acier, 6)
    m.cylindre((0, 0, 3.0), 0.085, 5.94, acier, 16, haut=0.045)
    m.cylindre((0, 0, 0.09), 0.105, 0.12, acier, 16, haut=0.09)
    m.boite((0, 0.079, 0.75), (0.085, 0.012, 0.34), acier, 0.004)  # trappe de visite
    m.choc_cylindre((0, 0, 1.5), 0.08, 3.0)
    m.choc_cylindre((0, 0, 4.45), 0.058, 2.9)
    for s in cotes_tetes:
        arc = [(0, s * d, 5.7 + 0.34 * math.sin(math.pi / 2 * min(d / 0.9, 1))) for d in (0, 0.15, 0.35, 0.6, 0.9, 1.0)]
        m.tube(arc, 0.026, acier, 10)
        m.boite((0, s * 1.24, 6.05), (0.27, 0.56, 0.05), acier, 0.014)
        m.boite((0, s * 1.02, 6.05), (0.12, 0.16, 0.075), acier, 0.012)
        for k in range(5):  # ailettes de refroidissement
            m.boite((0, s * (1.2 + 0.055 * k), 6.082), (0.2, 0.012, 0.022), acier)
        m.boite((0, s * 1.27, 6.022), (0.21, 0.42, 0.012), led, 0.002)
        m.lumiere(f"tete_{len(m.lumieres) + 1}", (0, s * 1.27, 5.99), kind="spot", lumens=6500, color=[1.0, 0.83, 0.62],
                  angle=130, blend=0.5, size=[0.21, 0.42], direction=[0, -1, 0])
    m.cylindre((0, 0, 5.985), 0.05, 0.05, acier, 12, biseau=0.01)


@modele("lampadaire_parking", "Lampadaire LED de 6 m à une crosse (6 500 lm, 3 000 K)")
def lampadaire_parking(m):
    _mat_lampe(m, (1,))


@modele("lampadaire_double", "Lampadaire LED de 6 m à deux crosses (2 × 6 500 lm)")
def lampadaire_double(m):
    _mat_lampe(m, (1, -1))


@modele("projecteur_chantier", "Projecteur de chantier double sur trépied, 1,95 m")
def projecteur_chantier(m):
    s, acier = nuancier(m), m.matiere("galvanise", taille=128)
    led = m.matiere("plastique", emission=(1.0, 0.95, 0.85), taille=128)
    m.cylindre((0, 0, 1.05), 0.018, 1.4, acier, 10)
    teint(m.cylindre((0, 0, 0.75), 0.024, 0.9, s, 10), "jaune")
    for z in (1.18, 0.62):
        teint(m.cylindre((0, 0, z), 0.036, 0.07, s, 10, biseau=0.006), "noir")
    for k in range(3):
        a = TAU * k / 3 + math.pi / 2
        c, n = math.cos(a), math.sin(a)
        teint(m.tube([(0.03 * c, 0.03 * n, 1.16), (0.52 * c, 0.52 * n, 0.03)], 0.014, s, 8), "jaune")
        teint(m.tube([(0.03 * c, 0.03 * n, 0.62), (0.285 * c, 0.285 * n, 0.583)], 0.009, s, 6), "jaune")
        teint(m.cylindre((0.525 * c, 0.525 * n, 0.018), 0.024, 0.036, s, 10), "noir")
        m.choc_poutre((0, 0, 1.18), (0.52 * c, 0.52 * n, 0.015), 0.03, 0.03)
    m.choc_cylindre((0, 0, 1.2), 0.026, 1.1)
    teint(m.boite((0, 0, 1.75), (0.72, 0.04, 0.03), s, 0.003), "jaune")
    for x in (-0.2, 0.2):
        r = (-15, 0, 0)
        teint(m.boite((x, 0.06, 1.88), (0.3, 0.055, 0.22), s, 0.012, r), "noir")
        for k in range(6):
            teint(m.boite((x - 0.11 + 0.044 * k, 0.018, 1.87), (0.008, 0.04, 0.19), s, rot=r), "noir")
        m.boite((x, 0.091, 1.872), (0.25, 0.006, 0.17), led, 0.001, r)
        for t in (-1, 1):
            teint(m.boite((x + t * 0.158, 0.045, 1.81), (0.006, 0.03, 0.15), s), "jaune")
            teint(m.cylindre((x + t * 0.168, 0.055, 1.87), 0.018, 0.018, s, 8, rot=(0, 90, 0)), "noir")
        m.choc_boite((x, 0.055, 1.88), (0.32, 0.08, 0.22), r)
        m.lumiere(f"projecteur_{len(m.lumieres) + 1}", (x, 0.11, 1.865), kind="spot", lumens=4500, color=[1.0, 0.93, 0.82],
                  angle=95, blend=0.35, size=[0.25, 0.17], direction=[0, -0.26, -0.97])
    m.choc_boite((0, 0, 1.75), (0.72, 0.04, 0.03))


FLECHE, HAUT_GUIRLANDE = 0.55, 3.9


@modele("guirlande_10m", "Guirlande de 10 m, 20 ampoules chaudes, bouts à 3,9 m de haut")
def guirlande_10m(m):
    cable = m.matiere("nuancier", taille=128, traversable=True)
    lampe = m.matiere("plastique", teinte=(1.0, 0.72, 0.42), emission=(1.0, 0.68, 0.34), taille=128, traversable=True)
    z = lambda x: HAUT_GUIRLANDE - FLECHE * (1 - (x / 5) ** 2)  # noqa: E731
    teint(m.tube([(-5 + 0.5 * k, 0, z(-5 + 0.5 * k)) for k in range(21)], 0.006, cable, 5), "noir")
    for k in range(20):
        x = -4.75 + 0.5 * k
        teint(m.cylindre((x, 0, z(x) - 0.03), 0.016, 0.06, cable, 8), "noir")
        prof = [(0.014, 0.055), (0.024, 0.075), (0.032, 0.10), (0.027, 0.122), (0.012, 0.136)]
        m.nappe([[((x + r * math.cos(TAU * j / 8), r * math.sin(TAU * j / 8), z(x) - h), (j * 0.02, h)) for j in range(9)] for r, h in reversed(prof)],
                lampe, bouts=True)
    for x in (-2.5, 2.5):  # deux lampes pour vingt ampoules de 45 lm
        m.lumiere(f"ampoules_{'g' if x < 0 else 'd'}", (x, 0, z(x) - 0.16), kind="point", lumens=450, color=[1.0, 0.70, 0.42])
    m.point("bout_a", (-5, 0, HAUT_GUIRLANDE))
    m.point("bout_b", (5, 0, HAUT_GUIRLANDE))


@modele("poteau_guirlande", "Poteau de bois de 4 m dans un tonneau lesté, crochet à 3,9 m")
def poteau_guirlande(m):
    bois, acier = bois_gris(m), m.matiere("galvanise", taille=128)
    rondin(m, (0, 0, 2.0), 0.055, 4.0, bois, 12, 0.045)
    prof = [(0.23, 0.0), (0.265, 0.12), (0.28, 0.27), (0.265, 0.42), (0.23, 0.54), (0.205, 0.54), (0.205, 0.49)]
    m.nappe([[((r * math.cos(TAU * j / 20), r * math.sin(TAU * j / 20), z), (z, r * TAU * j / 20)) for j in range(21)] for r, z in prof], bois)
    for z, r in ((0.09, 0.262), (0.45, 0.264)):
        m.cylindre((0, 0, z), r, 0.035, acier, 20)
    m.cylindre((0, 0, 0.47), 0.21, 0.04, m.matiere("gravier", taille=128), 20)
    for x in (-1, 1):
        m.tube([(x * 0.04, 0, 3.9), (x * 0.075, 0, 3.9), (x * 0.08, 0, 3.92)], 0.005, acier, 5)
    m.choc_cylindre((0, 0, 0.27), 0.262, 0.54)
    m.choc_cylindre((0, 0, 2.25), 0.05, 3.5)


@modele("arret_roue", "Butée de roue en béton de 1,8 m, bandes jaunes")
def arret_roue(m):
    c = [(-0.08, 0), (0.08, 0), (0.075, 0.05), (0.05, 0.1), (-0.05, 0.1), (-0.075, 0.05)]
    m.extrude(c, 1.8, m.matiere("beton", taille=128), "yz", (-0.9, 0, 0))
    for x in (-0.6, 0.0, 0.6):
        teint(m.maille([(x + t, y * 1.03, z + (0.003 if z else 0)) for t in (-0.11, 0.11) for y, z in c[1:]],
                       [(i, 5 + i, 6 + i, i + 1) for i in range(4)], nuancier(m)), "jaune")
    for x in (-0.75, 0.75):
        m.cylindre((x, 0, 0.102), 0.017, 0.008, m.matiere("galvanise", taille=128), 8)
    m.choc_convexe([(x, y, z) for x in (-0.9, 0.9) for y, z in c])


@modele("borne_bois", "Borne de bois de 90 cm, tête chanfreinée, bague blanche")
def borne_bois(m):
    bois = bois_gris(m)
    rondin(m, (0, 0, 0.45), 0.085, 0.9, bois, 16, biseau=0.018)
    teint(m.cylindre((0, 0, 0.74), 0.0875, 0.07, nuancier(m), 16), "blanc")
    m.choc_cylindre((0, 0, 0.45), 0.085, 0.9)


@modele("barriere_metal", "Barrière de police galvanisée de 2,5 m, 1,1 m de haut", hauteur_joueur=1.2)
def barriere_metal(m):
    acier = m.matiere("galvanise", taille=256)
    l, b, h, r = 1.22, 0.17, 1.1, 0.12
    coin = lambda x, z, a0: [(x + r * math.cos(a0 + k * math.pi / 8), 0, z + r * math.sin(a0 + k * math.pi / 8)) for k in range(5)]  # noqa: E731
    cadre = coin(l - r, h - r, 0) + coin(-l + r, h - r, math.pi / 2) + coin(-l + r, b + r, math.pi) + coin(l - r, b + r, 1.5 * math.pi)
    m.tube(cadre, 0.019, acier, 10, ferme=True)
    for k in range(1, 20):
        x = -l + 2 * l * k / 20
        m.tube([(x, 0, b), (x, 0, h)], 0.007, acier, 6, bouts=False)
    for x in (-0.85, 0.85):  # pieds plats cintrés
        m.tube([(x, -0.3, 0.014), (x, -0.26, 0.018), (x, -0.05, b - 0.01), (x, 0.05, b - 0.01), (x, 0.26, 0.018), (x, 0.3, 0.014)], 0.014, acier, 8)
        m.choc_poutre((x, -0.29, 0.016), (x, -0.04, b), 0.028, 0.028)
        m.choc_poutre((x, 0.29, 0.016), (x, 0.04, b), 0.028, 0.028)
    for z in (0.45, 0.85):  # crochet et anneau d'attache
        m.tube([(l, 0, z), (l + 0.045, 0, z), (l + 0.045, 0, z - 0.06)], 0.007, acier, 6)
        m.tube([(-l, 0, z), (-l - 0.03, 0.018, z), (-l - 0.045, 0, z), (-l - 0.03, -0.018, z), (-l, 0, z)], 0.006, acier, 6)
    m.choc_boite((0, 0, (b + h) / 2), (2 * l + 0.038, 0.038, h - b + 0.038))


@modele("cone", "Cône de chantier orange de 75 cm, deux bandes blanches")
def cone(m):
    s = nuancier(m)
    teint(m.boite((0, 0, 0.0175), (0.4, 0.4, 0.035), s, 0.01), "gris")
    r = lambda z: 0.145 - (0.145 - 0.03) * (z - 0.035) / 0.715  # noqa: E731
    for a, b, c in ((0.035, 0.27, "orange"), (0.27, 0.40, "blanc"), (0.40, 0.50, "orange"), (0.50, 0.60, "blanc"), (0.60, 0.75, "orange")):
        teint(m.cylindre((0, 0, (a + b) / 2), r(a), b - a, s, 20, haut=r(b)), c)
    teint(m.cylindre((0, 0, 0.045), 0.165, 0.025, s, 20, haut=0.15), "orange")
    teint(m.cylindre((0, 0, 0.7515), 0.02, 0.004, s, 12), "noir")
    m.choc_boite((0, 0, 0.0175), (0.4, 0.4, 0.035))
    m.choc_convexe([(q * math.cos(TAU * k / 12), q * math.sin(TAU * k / 12), z) for q, z in ((0.145, 0.03), (0.03, 0.75)) for k in range(12)])


@modele("poubelle_bois", "Corbeille de tri habillée de lattes, toit de tôle, 1,15 m")
def poubelle_bois(m):
    bois = bois_gris(m)
    acier = m.matiere("acier_peint", teinte=(0.09, 0.10, 0.10), taille=128)
    c = 0.27
    for x in (-c, c):
        for y in (-c, c):
            m.boite((x, y, 0.53), (0.045, 0.045, 1.06), acier, 0.004)
    for z in (0.14, 0.76):
        for t in (-1, 1):
            m.boite((0, t * c, z), (0.52, 0.03, 0.035), acier, 0.002)
            m.boite((t * c, 0, z), (0.03, 0.52, 0.035), acier, 0.002)
    for k in range(5):
        d = -0.196 + 0.098 * k
        for t in (-1, 1):
            planche(m, (d, t * 0.296, 0.45), (0.086, 0.022, 0.72), bois, 0.004, fil="z")
            planche(m, (t * 0.296, d, 0.45), (0.022, 0.086, 0.72), bois, 0.004, fil="z")
    m.boite((0, 0, 0.44), (0.48, 0.48, 0.64), acier, 0.01)
    m.boite((0, 0, 0.7605), (0.42, 0.42, 0.004), m.matiere("caoutchouc", taille=128))  # sac, dans l'ombre
    m.boite((0, 0, 1.075), (0.7, 0.7, 0.03), acier, 0.008)
    m.boite((0, 0, 1.10), (0.5, 0.5, 0.03), acier, 0.012)
    m.choc_boite((0, 0, 0.44), (0.614, 0.614, 0.74))
    m.choc_boite((0, 0, 1.085), (0.7, 0.7, 0.05))
    for x in (-c, c):
        for y in (-c, c):
            m.choc_boite((x, y, 0.53), (0.045, 0.045, 1.06))


@modele("table_pique_nique", "Table de pique-nique en bois, bancs intégrés, 1,8 m")
def table_pique_nique(m):
    bois, acier = bois_gris(m), m.matiere("galvanise", taille=128)
    for k in range(5):
        planche(m, (0, -0.3 + 0.15 * k, 0.735), (1.8, 0.14, 0.042), bois, 0.006)
    for t in (-1, 1):
        for d in (0.62, 0.765):
            planche(m, (0, t * d, 0.435), (1.8, 0.135, 0.042), bois, 0.006)
        m.choc_boite((0, t * 0.6925, 0.435), (1.8, 0.28, 0.042))
    for x in (-0.62, 0.62):
        e = 0.045 if x > 0 else -0.045
        for t in (-1, 1):
            m.poutre((x, t * 0.62, 0.0), (x, t * 0.24, 0.715), 0.045, 0.095, bois, 0.005)
            m.choc_poutre((x, t * 0.61, 0.02), (x, t * 0.24, 0.715), 0.045, 0.095)
            for yy, zz in ((t * 0.29, 0.66), (t * 0.43, 0.37)):
                m.cylindre((x + e * 1.55, yy, zz), 0.012, 0.012, acier, 6, rot=(0, 90, 0))
        planche(m, (x + e, 0, 0.665), (0.045, 0.7, 0.095), bois, 0.005, fil="y")
        planche(m, (x + e, 0, 0.365), (0.045, 1.62, 0.095), bois, 0.005, fil="y")
        m.choc_boite((x + e, 0, 0.365), (0.045, 1.62, 0.095))
        m.poutre((x + e * 0.5, 0, 0.37), (x * 0.25, 0, 0.71), 0.07, 0.04, bois, 0.004)
    m.choc_boite((0, 0, 0.735), (1.8, 0.74, 0.042))


@modele("banc", "Banc de bois gris à pieds de béton, assise à 45 cm")
def banc(m):
    bois, beton, acier = bois_gris(m), m.matiere("beton", taille=128), m.matiere("galvanise", taille=128)
    r = (8, 0, 0)  # dossier incliné vers l'arrière (−Y)
    for k in range(3):
        planche(m, (0, -0.15 + 0.15 * k, 0.4275), (1.8, 0.138, 0.045), bois, 0.006)
    for z, y in ((0.60, -0.238), (0.76, -0.2605)):
        planche(m, (0, y, z), (1.8, 0.035, 0.135), bois, 0.006, r)
    for x in (-0.62, 0.62):
        m.boite((x, 0, 0.2025), (0.12, 0.4, 0.405), beton, 0.012)
        m.boite((x, -0.2745, 0.61), (0.06, 0.012, 0.5), acier, 0.002, r)  # fers plats du dossier
        m.boite((x, -0.222, 0.385), (0.06, 0.07, 0.012), acier, 0.002)
        for k in range(3):
            m.cylindre((x, -0.15 + 0.15 * k, 0.4515), 0.011, 0.005, acier, 8)
        for z, y in ((0.60, -0.219), (0.76, -0.2415)):
            m.cylindre((x, y, z), 0.011, 0.006, acier, 8, rot=(98, 0, 0))
        m.choc_boite((x, 0, 0.2), (0.12, 0.4, 0.4))
    m.choc_boite((0, 0, 0.4275), (1.8, 0.438, 0.045))
    m.choc_boite((0, -0.2535, 0.68), (1.8, 0.045, 0.295), r)


@modele("bac_fleurs", "Bac à fleurs en bois de 1,2 m, géraniums et feuillage")
def bac_fleurs(m):
    bois, s = bois_gris(m), nuancier(m)
    plante = m.matiere("nuancier", taille=128, traversable=True)
    for z in (0.12, 0.262, 0.404):
        for t in (-1, 1):
            planche(m, (0, t * 0.215, z), (1.2, 0.03, 0.136), bois, 0.005)
            planche(m, (t * 0.585, 0, z), (0.03, 0.4, 0.136), bois, 0.005, fil="y")
    for t in (-1, 1):
        planche(m, (0, t * 0.215, 0.486), (1.26, 0.075, 0.028), bois, 0.005)
        planche(m, (t * 0.5925, 0, 0.486), (0.075, 0.355, 0.028), bois, 0.005, fil="y")
        for x in (-0.5, 0.5):
            planche(m, (x, t * 0.236, 0.25), (0.07, 0.025, 0.44), bois, 0.004, fil="z")
            planche(m, (x, t * 0.15, 0.027), (0.09, 0.09, 0.055), bois, 0.004)
    teint(m.boite((0, 0, 0.42), (1.15, 0.4, 0.05), s), "terre")
    h = m.hasard
    feuilles, fleurs = ([], []), {"rouge": ([], []), "rose": ([], [])}

    def losange(sac, p, dirige, long, large):
        som, fa = sac
        d = Vector(dirige).normalized()
        c = d.cross(Vector((h.uniform(-.3, .3), h.uniform(-.3, .3), 1))).normalized() * large / 2
        n = len(som)
        q = Vector(p)
        plie = Vector((0, 0, -long * 0.22))
        som += [q, q + d * long * 0.5 + c, q + d * long + plie, q + d * long * 0.5 - c]
        fa += [(n, n + 1, n + 2), (n, n + 2, n + 3)]
    for i in range(9):
        cx, cy = -0.5 + 0.125 * i, h.uniform(-0.07, 0.07)
        haut = h.uniform(0.14, 0.24)
        for _ in range(34):
            a, e = h.uniform(0, TAU), h.uniform(0.0, 1.0)
            r = 0.12 * math.sqrt(1 - e * e * 0.7) * h.uniform(0.35, 1)
            losange(feuilles, (cx + r * math.cos(a) * 0.8, cy + r * math.sin(a), 0.44 + haut * e),
                    (math.cos(a), math.sin(a), h.uniform(-0.1, 0.7)), h.uniform(0.06, 0.1), h.uniform(0.045, 0.07))
        for _ in range(4):
            fx, fy = cx + h.uniform(-0.09, 0.09), cy + h.uniform(-0.12, 0.12)
            fz = 0.47 + haut + h.uniform(-0.03, 0.06)
            sac = fleurs["rose" if i % 3 == 1 else "rouge"]
            for k in range(9):
                a = TAU * k / 9 + h.random()
                losange(sac, (fx, fy, fz + 0.008 * (k % 3)), (math.cos(a), math.sin(a), 0.25 + 0.4 * (k % 3)), 0.05, 0.042)
    for sac, c in ((feuilles, "feuille"), (fleurs["rouge"], "rouge"), (fleurs["rose"], "rose")):
        teint(m.maille(*sac, plante, lisse=False), c)
    m.choc_boite((0, 0, 0.25), (1.2, 0.48, 0.5))


@modele("panneau_info", "Table d'orientation inclinée : panorama des sommets")
def panneau_info(m):
    bois, s, acier = bois_gris(m), nuancier(m), m.matiere("galvanise", taille=128)
    debut = len(m.objets)
    # Le plateau est dessiné debout, face au lecteur, puis couché de 50° vers l'arrière.
    f = lambda d: contour(rect(0, 0, 1.3, 0.62), 0.03, d, 3)  # noqa: E731
    tole(m, f, 0.0)
    bande(m, f(0), f(0.03), 0.0, "brun")
    face(m, f(0.03), 0.0, "creme")
    y = 0.002
    loin = [(-0.6, -0.02), (-0.5, 0.06), (-0.42, 0.03), (-0.3, 0.15), (-0.2, 0.07), (-0.1, 0.11), (0.03, 0.2), (0.14, 0.09),
            (0.25, 0.14), (0.36, 0.05), (0.47, 0.12), (0.6, 0.0)]
    pres = [(-0.6, -0.06), (-0.44, 0.0), (-0.25, -0.04), (-0.08, 0.02), (0.1, -0.05), (0.3, 0.02), (0.45, -0.03), (0.6, 0.01)]
    face(m, [(-0.6, -0.19), (0.6, -0.19)] + loin[::-1], y, "pierre")
    face(m, [(-0.6, -0.19), (0.6, -0.19)] + pres[::-1], 2 * y, "vert")
    for u, v in ((-0.3, 0.15), (0.03, 0.2), (0.25, 0.14)):  # neige des trois sommets
        face(m, [(u - 0.03, v - 0.032), (u - 0.008, v - 0.024), (u + 0.012, v - 0.036), (u + 0.026, v - 0.026), (u, v)], 2 * y, "blanc")
    for u, v, nom in ((-0.3, 0.178, "Dent Grise 3120"), (0.03, 0.222, "Grand Cairn 3385"), (0.36, 0.178, "Aiguille du Sel 2968")):
        texte(m, nom, 0.02, u, v, y, "brun", finesse=1)
    texte(m, "TABLE D'ORIENTATION", 0.036, 0, 0.255, y, "brun", gras=0.006)
    texte(m, "Col du Dernier Virage  ·  1874 m", 0.03, 0, -0.232, y, "brun")
    pose = Matrix.Translation((0, 0.0, 0.98)) @ rotation((50, 0, 0))
    for o in m.objets[debut:]:
        o.data.transform(pose)
    m.choc_convexe([pose @ Vector((-u, d, v)) for u, v in f(0) for d in (0, -0.025)])
    for x in (-0.45, 0.45):
        planche(m, (x, -0.02, 0.46), (0.1, 0.1, 0.92), bois, 0.006, fil="z")
        m.choc_boite((x, -0.02, 0.46), (0.1, 0.1, 0.92))
        o = m.boite((x, -0.043, 0), (0.05, 0.035, 0.46), acier, 0.003)
        o.data.transform(pose)
        teint(m.cylindre((x, -0.02, 0.0), 0.15, 0.05, s, 12, haut=0.13), "beton")


@modele("arche_depart", "Arche de départ en treillis : 12 m libres, 5,5 m sous poutre, bandeau et feux",
        tolerance=0.16)  # treillis : la boîte de collision passe entre les barres (mailles de 40 cm)
def arche_depart(m):
    acier, s = m.matiere("galvanise", taille=256), nuancier(m)
    c = 0.2  # demi-côté du treillis

    def treillis(a, b, travees, x, y):
        """Poutre à quatre membrures de `a` à `b` ; `x`, `y` : axes de sa section."""
        a, b, x, y = Vector(a), Vector(b), Vector(x) * c, Vector(y) * c
        coins = [x + y, y - x, -x - y, x - y]
        for k in coins:
            m.tube([a + k, b + k], 0.025, acier, 8)
        for i in range(travees + 1):
            p, q = a.lerp(b, i / travees), a.lerp(b, min(i + 1, travees) / travees)
            for j in range(4):
                u, v = coins[j], coins[(j + 1) % 4]
                if i in (0, travees) or i % 4 == 0:
                    m.tube([p + u, p + v], 0.012, acier, 5, bouts=False)
                if i < travees:
                    m.tube([p + u, q + v] if (i + j) % 2 else [p + v, q + u], 0.012, acier, 5, bouts=False)
    ax, bas = 6.2 + c, 5.7
    for t in (-1, 1):
        treillis((t * ax, 0, 0.32), (t * ax, 0, bas + 2 * c), 12, (1, 0, 0), (0, 1, 0))
        m.boite((t * ax, 0, 0.31), (0.6, 0.6, 0.02), acier, 0.004)
        o = m.boite((t * ax, 0, 0.15), (0.75, 1.3, 0.3), m.matiere("beton", taille=128), 0.02)
        m.choc_objet(o)
        m.choc_boite((t * ax, 0, (0.3 + bas + 0.42) / 2), (0.45, 0.45, bas + 0.12))
        for y in (-0.655, 0.655):  # bandes de visibilité sur le lest
            for k in range(3):
                teint(m.boite((t * ax - 0.22 + 0.22 * k, y, 0.15), (0.11, 0.006, 0.24), s), "rouge" if k % 2 == 0 else "blanc")
    treillis((-ax + c, 0, bas + c), (ax - c, 0, bas + c), 30, (0, 1, 0), (0, 0, 1))
    m.choc_boite((0, 0, bas + c), (2 * ax - 2 * c, 0.45, 0.45))
    # Bandeau des deux côtés : toile tendue dans un cadre, damiers aux bouts.
    l, h, v = 11.6, 1.0, bas + 0.32
    for av in (True, False):
        t = 1 if av else -1
        y = t * 0.27
        teint(m.boite((0, y - t * 0.008, v), (l, 0.016, h), s), "bleu")
        for z in (v - h / 2, v + h / 2):
            m.boite((0, y, z), (l + 0.06, 0.04, 0.04), acier, 0.004)
        for x in (-l / 2, l / 2):
            m.boite((x, y, v), (0.04, 0.04, h), acier, 0.004)
        y += t * AIR
        for cote in (-1, 1):
            for i in range(4):
                for j in range(4):
                    if (i + j) % 2:
                        face(m, rect(cote * (l / 2 - 0.14 - 0.235 * i), v - 0.353 + 0.235 * j, 0.235, 0.235), y, "blanc", not av)
        texte(m, "DÉPART" if av else "DERNIER VIRAGE", 0.56, 0, v - (0.04 if av else 0), y, "blanc", 6.8, not av, 0.02, finesse=4)
        m.choc_boite((0, t * 0.27, v), (l, 0.04, h))
    # Rampe de cinq feux au-dessus du bandeau, tournée vers les voitures.
    feu = m.matiere("plastique", teinte=(0.85, 0.03, 0.02), emission=(1.0, 0.03, 0.02), taille=128)
    teint(m.boite((0, 0.12, 6.75), (2.1, 0.12, 0.36), s, 0.015), "noir")
    for x in (-0.8, 0.8):
        m.boite((x, 0.1, 6.4), (0.05, 0.05, 0.5), acier)
    for k in range(5):
        x = -0.8 + 0.4 * k
        m.cylindre((x, 0.184, 6.75), 0.115, 0.012, feu, 20, rot=(90, 0, 0))
        arc = [(x + 0.135 * math.cos(math.pi * i / 10), 6.75 + 0.135 * math.sin(math.pi * i / 10)) for i in range(11)]
        teint(m.maille([(a, y, b) for y in (0.18, 0.30) for a, b in arc], [(i, i + 1, 12 + i, 11 + i) for i in range(10)], s), "noir")
    m.choc_boite((0, 0.12, 6.75), (2.1, 0.12, 0.36))
    m.lumiere("feux", (0, 0.45, 6.75), kind="point", lumens=250, color=[1.0, 0.08, 0.05])
    for t in (-1, 1):  # deux projecteurs sous la poutre éclairent la ligne
        teint(m.boite((t * 3.2, 0, bas - 0.06), (0.32, 0.22, 0.09), s, 0.012), "noir")
        m.boite((t * 3.2, 0, bas - 0.108), (0.27, 0.17, 0.006), m.matiere("plastique", emission=(1.0, 0.95, 0.85), taille=128))
        m.choc_boite((t * 3.2, 0, bas - 0.06), (0.32, 0.22, 0.09))
        m.lumiere(f"ligne_{'g' if t < 0 else 'd'}", (t * 3.2, 0, bas - 0.14), kind="spot", lumens=8000, color=[1.0, 0.93, 0.82],
                  angle=115, blend=0.5, size=[0.27, 0.17], direction=[0, -1, 0])


@modele("barriere_levante", "Barrière levante du parking, lisse de 4 m relevée à 82°")
def barriere_levante(m):
    s, acier = nuancier(m), m.matiere("galvanise", taille=128)
    teint(m.boite((0, 0, 0.05), (0.5, 0.45, 0.1), s, 0.012), "beton")
    teint(m.boite((0, 0, 0.58), (0.36, 0.3, 0.98), s, 0.02), "orange")
    teint(m.boite((0, 0, 1.085), (0.39, 0.33, 0.035), s, 0.01), "gris")
    teint(m.boite((0, -0.152, 0.55), (0.28, 0.008, 0.66), s, 0.002), "gris")
    m.choc_boite((0, 0, 0.05), (0.5, 0.45, 0.1))
    m.choc_boite((0, 0, 0.6), (0.37, 0.31, 1.0))
    a = math.radians(82)
    d, y, z = Vector((math.cos(a), 0, math.sin(a))), 0.2, 0.92
    m.cylindre((0, 0.17, z), 0.05, 0.09, acier, 12, rot=(90, 0, 0))
    p = lambda t: Vector((0, y, z)) + d * t  # noqa: E731
    for k in range(8):
        teint(m.poutre(p(-0.1 + 0.5 * k), p(0.4 + 0.5 * k), 0.045, 0.1, s, 0.0), "rouge" if k % 2 else "blanc")
    teint(m.poutre(p(-0.55), p(-0.1), 0.07, 0.15, s, 0.01), "gris")  # contrepoids
    m.choc_poutre(p(-0.55), p(3.9), 0.05, 0.1)


@modele("panneau_solaire_lampe", "Borne lumineuse solaire de 3,2 m")
def panneau_solaire_lampe(m):
    acier, s = m.matiere("acier_peint", teinte=(0.10, 0.11, 0.12), taille=128), nuancier(m)
    led = m.matiere("plastique", emission=(1.0, 0.86, 0.66), taille=128)
    m.cylindre((0, 0, 1.6), 0.045, 3.2, acier, 14, haut=0.038)
    m.cylindre((0, 0, 0.015), 0.13, 0.03, acier, 14, biseau=0.005)
    m.choc_cylindre((0, 0, 1.6), 0.042, 3.2)
    r = (30, 0, 0)
    m.cylindre((0, 0, 3.22), 0.03, 0.1, acier, 10)
    m.boite((0, 0, 3.28), (0.62, 0.42, 0.03), acier, 0.004, r)
    n = rotation(r) @ Vector((0, 0, 1))
    for i in range(4):
        for j in range(3):
            q = rotation(r) @ Vector((-0.216 + 0.144 * i, -0.126 + 0.126 * j, 0)) + n * 0.017
            teint(m.boite((q.x, q.y, 3.28 + q.z), (0.138, 0.12, 0.004), s, 0, r), "bleu")
    m.choc_boite((0, 0, 3.28), (0.62, 0.42, 0.03), r)
    m.tube([(0, 0.02, 2.86), (0, 0.4, 2.92)], 0.018, acier, 8)
    m.boite((0, 0.5, 2.92), (0.14, 0.34, 0.035), acier, 0.01)
    m.boite((0, 0.52, 2.902), (0.1, 0.24, 0.008), led)
    m.boite((0, 0.02, 2.55), (0.11, 0.12, 0.26), acier, 0.01)
    m.lumiere("tete", (0, 0.52, 2.88), kind="spot", lumens=1800, color=[1.0, 0.83, 0.62], angle=120, blend=0.5,
              size=[0.1, 0.24], direction=[0, -1, 0])


# --- Poses ---
def poses():
    """Pose tout le mobilier, en repère moteur. Renvoie la liste écrite dans `poses/mobilier.json`."""
    import col
    route, acces = col.Route(), [col.Route(k) for k in (1, 2, 3)]
    pas_libre = [(455, 499), (535, 615)]  # pont et tunnel de `ouvrages.py`
    long, liste, rang, occupe = route.longueur, [], {}, []

    def pose(modele, x, z, lacet=0.0, y=None, zone="mobilier"):
        rang[modele] = rang.get(modele, 0) + 1
        y = float(col.sol(x, z)) if y is None else y
        liste.append({"nom": f"{zone}/{modele}_{rang[modele]}", "modele": modele,
                      "position": [round(float(x), 2), round(float(y), 2), round(float(z), 2)], "lacet": round(float(lacet) % 360, 1)})

    def bord(modele, s, ecart, vers=0.0, jeu=1.6, tourne=0.0):
        """Au bord de la route, face au conducteur qui arrive ; `vers` : à voir depuis `vers` m plus tôt ;
        `tourne` : degrés en plus.
        `jeu` : écart avec les autres panneaux. Refuse un pont, un tunnel, un accès, un talus trop
        raide ou une place déjà prise."""
        s %= long
        if 798 <= s <= 854 and 5 < ecart < 5.9:  # devant le parapet de pierre de `route.py`
            ecart = 5.24
        p, d = route.a(s, ecart), route.a(s - vers).direction
        x, z = p.centre[0], p.centre[2]
        if any(a <= s <= b for a, b in pas_libre):
            return False
        if any(np.linalg.norm(r.xz - (x, z), axis=1).min() < r.largeur / 2 + 1.5 for r in acces):
            return False
        axe = route.a(s).centre[1]
        if abs(p.centre[1] - axe) > 0.9 or any(math.hypot(x - a, z - b) < (jeu if grand else 1.6) for a, b, grand in occupe):
            return False
        occupe.append((x, z, jeu > 1.6))
        pose(modele, x, z, math.degrees(math.atan2(d[0], d[2])) + tourne, zone="route")
        return True

    def au_plus_pres(modele, s, ecart, **k):
        """Recule de 4 m en 4 m jusqu'à une place libre."""
        return any(bord(modele, s - 4 * i, ecart, **k) for i in range(12))

    # Départ : arche sur la porte 0 du chrono (20, −60).
    s0 = float(np.linalg.norm(route.xz - (20, -60), axis=1).argmin() * route.pas)
    p = route.a(s0)
    pieds = [route.a(s0, e).centre for e in (-6.4, 6.4)]
    pose("arche_depart", p.centre[0], p.centre[2], math.degrees(math.atan2(p.direction[0], p.direction[2])),
         min(q[1] for q in pieds), "route")
    occupe += [(q[0], q[2], True) for q in pieds]

    # Virages : morceaux où le rayon, lissé sur 20 m, passe sous 110 m.
    c = np.array([route.a(s).courbure for s in range(int(long))])
    c = np.convolve(np.r_[c[-10:], c, c[:10]], np.ones(21) / 21, "valid")
    virages = []
    for s in range(100, int(long) - 15):  # la couture de la boucle, sur la ligne droite, a une fausse cassure
        if abs(c[s]) > 1 / 110:
            if virages and virages[-1][2] == np.sign(c[s]) and s - virages[-1][1] < 30:
                virages[-1][1] = s
            else:
                virages.append([s, s, np.sign(c[s])])
    virages = [v for v in virages if v[1] - v[0] > 12]
    for a, b, sens in virages:
        serre = a + int(np.abs(c[a:b + 1]).argmax())
        rayon, dehors = 1 / abs(c[serre]), -sens  # virage à droite (+1) : l'extérieur est à gauche
        if rayon < 90:
            au_plus_pres("panneau_virage_d" if sens > 0 else "panneau_virage_g", a - 60, 5.7, jeu=12)
        if rayon < 70:
            for k in (-1, 0, 1):
                # Contre le mur de l'épingle, le panneau s'avance et se met de biais, face au virage.
                mur = dehors < 0 and 1254 < serre + 9 * k < 1294
                bord("panneau_chevrons_d" if sens > 0 else "panneau_chevrons", serre + 9 * k, dehors * (5.4 if mur else 6.4),
                     vers=14, jeu=3, tourne=36 if mur else 0)
        for s in np.arange(a - 8, b + 9, 10 if rayon < 70 else 16):
            bord("balise_virage", s, dehors * 5.6, vers=4)
    au_plus_pres("panneau_vitesse_50", virages[0][0] - 90, 5.7, jeu=12)
    for s in (515, 1130):  # tranchées au-dessus de la route
        au_plus_pres("panneau_chute_pierres", s, 5.7, jeu=12)
    for s in range(200, int(long), 200):
        au_plus_pres("borne_km", s, 5.7, vers=0)
    for s in range(150, int(long) - 20, 50):
        bord("balise_neige", s + 7, 5.6)
        bord("balise_neige", s + 7, -5.6)
    s_col = 775
    p = route.a(s_col, 8.5)
    pose("panneau_col", p.centre[0], p.centre[2], math.degrees(math.atan2(p.direction[0], p.direction[2])), zone="route")

    # Sortie du parking : flèches le long de la route, face au sud (Col à l'est, Parking à l'ouest).
    pose("panneau_direction", 11.5, -67.2, 180, zone="route")
    pose("panneau_vitesse_50", 5.9, -47, 180, zone="route")
    for x in (-5.9, 5.9):
        pose("panneau_solaire_lampe", x, -41, 90 if x > 0 else -90, zone="route")

    # Parking : place des voitures à z = −15, l'avant vers −Z. Butées derrière les roues arrière.
    for i in range(11):
        pose("arret_roue", -30 + 6 * i, -12.75, y=0)
    pose("barriere_levante", -5.7, -30.6, y=0)
    for s in (-1, 1):
        for x in (6.6, 8.6):
            pose("borne_bois", s * x, -29.4, y=0)
        for k in range(5):
            pose("barriere_metal", s * (11 + 2.56 * k), -29.5, 0, 0)
        for k in range(8):
            pose("borne_bois", s * (24.5 + 2.6 * k), -29.4, y=0)
    for x in (-33, -11, 11, 33):
        pose("lampadaire_double", x, -1.5, y=0)
    for x in (-39, -15, 15, 39):
        pose("lampadaire_parking", x, 29.2, 0, 0)
        pose("lampadaire_parking", x, -28.4, 180, 0)
    for x in (-33, -11, 11, 33):
        for s in (-1, 1):
            pose("borne_bois", x + 1.2 * s, -1.5, y=0)
    # Coin pique-nique au sud-ouest, sous quatre guirlandes.
    for z in (19.5, 27.5):
        for x in (-36, -26, -16):
            pose("poteau_guirlande", x, z, y=0)
        for x in (-31, -21):
            pose("guirlande_10m", x, z, y=0)
    for x, z, l in ((-32, 23.4, 90), (-26.5, 23.8, 84), (-20.5, 23.2, 95)):
        pose("table_pique_nique", x, z, l, 0)
    pose("poubelle_bois", -17.2, 25.8, 0, 0)
    pose("bac_fleurs", -34.2, 19.6, 0, 0)
    pose("bac_fleurs", -18.2, 19.6, 0, 0)
    # Bancs et fleurs au bord sud, face à la montagne.
    for x in (-7, 3, 7):
        pose("banc", x, 28.6, 0, 0)
    for x in (-4.6, 5.0):
        pose("bac_fleurs", x, 28.7, 0, 0)
    pose("poubelle_bois", 9.3, 28.7, 0, 0)
    pose("panneau_info", 0, 24.5, 180, 0)
    # Coin d'exposition à l'est : cônes et projecteurs.
    for x, z in ((25, 8), (31, 8), (37, 8), (25, 18), (31, 18), (37, 18), (25, 13), (37, 13)):
        pose("cone", x, z, 7 * x + 13 * z, 0)
    pose("projecteur_chantier", 24, 20, 315, 0)
    pose("projecteur_chantier", 38.2, 20, 45, 0)
    return liste, virages


if __name__ == "__main__":
    liste, virages = poses()
    (DECORS / "poses").mkdir(exist_ok=True)
    (DECORS / "poses/mobilier.json").write_text("[\n" + ",\n".join(json.dumps(p, ensure_ascii=False) for p in liste) + "\n]\n", encoding="utf8")
    print(len(liste), "poses ; virages (début, fin, sens) :", [(a, b, "droite" if c > 0 else "gauche") for a, b, c in virages])
