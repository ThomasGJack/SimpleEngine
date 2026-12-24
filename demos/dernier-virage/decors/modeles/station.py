"""Station-service « LE COL » et garage de montagne, avec leur équipement.

Repère Blender : l'avant de chaque modèle est +Y. Les bâtiments portent des points d'accroche
(`m.point`) pour les meubles, qui restent des fichiers séparés et partagés.
`python decors/modeles/station.py` réécrit `decors/poses/station.json`.
"""
import contextlib
import sys

if __name__ == "__main__":
    import pathlib
    sys.path[:0] = [str(pathlib.Path(__file__).resolve().parents[1] / d) for d in ("outils", "modeles")]
from commun import *

SOL = 0.03  # dessus des dalles : un seuil de 3 cm
RZ = lambda degres: Matrix.Rotation(math.radians(degres), 4, "Z")
AU = lambda x, y, z, lacet=0: Matrix.Translation((x, y, z)) @ RZ(lacet)


# --- Aides de la famille ---
@contextlib.contextmanager
def repere(m, matrice):
    """Tout ce qui est créé dans ce bloc est déplacé par `matrice` (une boîte penchée devient un convexe)."""
    no, nc = len(m.objets), len(m.chocs)
    yield
    for o in m.objets[no:]:
        o.data.transform(matrice)
    faits, m.chocs = m.chocs[nc:], m.chocs[:nc]
    for forme, _, pts in faits:
        p = [matrice @ q for q in pts]
        droit = all(min(abs(v), abs(abs(v) - 1)) < 1e-4 for r in matrice.to_3x3() for v in r)
        if "box" in forme and droit:
            bas, haut = (Vector(f(q[i] for q in p) for i in range(3)) for f in (min, max))
            m.choc_boite((bas + haut) / 2, haut - bas)
        elif "cylinder" in forme:
            bas, haut = (Vector(f(q[i] for q in p) for i in range(3)) for f in (min, max))
            m.choc_cylindre((bas + haut) / 2, forme["cylinder"]["radius"], haut.z - bas.z)
        else:
            m.choc_convexe(p)


def teint(o, couleur):
    """Place un objet de matière `teintes` sur la case voulue, le bas de la case au bas de l'objet."""
    k = list(matieres.TEINTES).index(couleur)
    z = [v.co.z for v in o.data.vertices]
    bas, h = min(z), max(max(z) - min(z), 1e-6)
    x = [v.co.x + v.co.y for v in o.data.vertices]
    gauche, larg = min(x), max(max(x) - min(x), 1e-6)
    uv = (o.data.uv_layers.get("UVMap") or o.data.uv_layers.new(name="UVMap")).data
    for b in o.data.loops:
        p = o.data.vertices[b.vertex_index].co
        uv[b.index].uv = ((k % 8 + 0.2 + 0.6 * (p.x + p.y - gauche) / larg) / 8, (k // 8 + 0.15 + 0.7 * (p.z - bas) / h) / 8)
    return o


class Peint:
    """Petites pièces peintes : toutes partagent la matière `teintes`, donc un seul appel de dessin."""

    def __init__(self, m):
        self.m, self.mat = m, m.matiere("teintes")

    def boite(self, centre, taille, couleur, biseau=0.0, rot=(0, 0, 0)):
        return teint(self.m.boite(centre, taille, self.mat, biseau, rot), couleur)

    def cylindre(self, centre, rayon, hauteur, couleur, cotes=12, rot=(0, 0, 0), haut=None, biseau=0.0):
        return teint(self.m.cylindre(centre, rayon, hauteur, self.mat, cotes, haut, rot, biseau), couleur)

    def poutre(self, a, b, largeur, epaisseur, couleur, biseau=0.0):
        return teint(self.m.poutre(a, b, largeur, epaisseur, self.mat, biseau), couleur)

    def tube(self, chemin, rayon, couleur, cotes=6, ferme=False):
        return teint(self.m.tube(chemin, rayon, self.mat, cotes, ferme), couleur)

    def tour(self, profil, centre, couleur, cotes=16, rot=(0, 0, 0)):
        return teint(tour(self.m, profil, centre, self.mat, cotes, rot), couleur)

    def extrude(self, contour, hauteur, couleur, plan="xy", centre=(0, 0, 0), rot=(0, 0, 0)):
        return teint(self.m.extrude(contour, hauteur, self.mat, plan, centre, rot), couleur)


def tour(m, profil, centre, mat, cotes=16, rot=(0, 0, 0)):
    """Solide de révolution d'axe Z : `profil` = (rayon, z) du bas vers le haut."""
    rangs, v = [], 0.0
    for i, (r, z) in enumerate(profil):
        if i:
            v += math.hypot(r - profil[i - 1][0], z - profil[i - 1][1])
        rangs.append([(Vector((r * math.cos(TAU * k / cotes), r * math.sin(TAU * k / cotes), z)),
                       (TAU * k / cotes * max(p[0] for p in profil), v)) for k in range(cotes + 1)])
    o = m.nappe(rangs, mat)
    o.data.transform(Matrix.Translation(centre) @ rotation(rot))
    return o


def pave(m, a, b, mat, uv="boite", choc=False):
    """Boîte de coin à coin ; ses UV suivent la place dans le modèle : le motif continue d'une boîte à l'autre."""
    a, b = Vector(a), Vector(b)
    o = m.boite((a + b) / 2, b - a, mat)
    uv_boite(o.data, mat.metres, uv)
    if choc:
        m.choc_boite((a + b) / 2, b - a)
    return o


def bois(m, a, b, mat, axe, lame=0):
    """Pièce de charpente taillée dans une lame de `bardage` : le joint des lames n'y paraît jamais."""
    a, b = Vector(a), Vector(b)
    return fil(m.boite((a + b) / 2, b - a, mat, 0.006, uv=axe), lame)


def fil(o, lame=0):
    uv = o.data.uv_layers["UVMap"].data
    for f in o.data.polygons:
        vs = [uv[i].uv.y for i in f.loop_indices]
        c, h = (min(vs) + max(vs)) / 2, max((max(vs) - min(vs)) / 2, 1e-6)
        for i in f.loop_indices:
            uv[i].uv.y = (lame % 8 + 0.5) / 8 + (uv[i].uv.y - c) * min(1, 0.052 / h)
    return o


def mur(m, x0, x1, z0, z1, y0, y1, mat=None, trous=(), choc=True, deborde=0.0):
    """Mur plein percé de `trous` (x0, x1, z0, z1) : une seule peau, collision en boîtes autour des trous.
    `deborde` : la collision entre d'autant dans les murs voisins."""
    xs = sorted({x0, x1, *(min(max(x, x0), x1) for t in trous for x in t[:2])})
    zs = sorted({z0, z1, *(min(max(z, z0), z1) for t in trous for z in t[2:])})
    libre = lambda x, z: any(a < x < b and c < z < d for a, b, c, d in trous)
    plein = {(i, k) for i in range(len(xs) - 1) for k in range(len(zs) - 1)
             if not libre((xs[i] + xs[i + 1]) / 2, (zs[k] + zs[k + 1]) / 2)}
    if mat:
        n, som, faces = {}, [], []

        def s(i, k, y):
            if (i, k, y) not in n:
                n[i, k, y] = len(som)
                som.append((xs[i], y, zs[k]))
            return n[i, k, y]

        for i, k in sorted(plein):
            faces.append((s(i, k, y1), s(i, k + 1, y1), s(i + 1, k + 1, y1), s(i + 1, k, y1)))
            faces.append((s(i, k, y0), s(i + 1, k, y0), s(i + 1, k + 1, y0), s(i, k + 1, y0)))
            for di, dk, a, b in ((-1, 0, (i, k), (i, k + 1)), (1, 0, (i + 1, k + 1), (i + 1, k)),
                                 (0, -1, (i + 1, k), (i, k)), (0, 1, (i, k + 1), (i + 1, k + 1))):
                if (i + di, k + dk) not in plein:
                    faces.append((s(*a, y0), s(*a, y1), s(*b, y1), s(*b, y0)))
        m.maille(som, faces, mat, lisse=False)
    if choc:  # rectangles les plus grands, qui se chevauchent : aucune face de contact ne reste ouverte
        tous = lambda a, b, c, d: all((i, k) in plein for i in range(a, b) for k in range(c, d))
        rects = set()
        for i, k in plein:
            for ordre in ((0, 1), (1, 0)):
                a = [i, i + 1, k, k + 1]
                for axe in ordre:
                    for cote, pas in ((2 * axe, -1), (2 * axe + 1, 1)):
                        while True:
                            essai = list(a)
                            essai[cote] += pas
                            if essai[0] < 0 or essai[2] < 0 or not tous(*essai):
                                break
                            a = essai
                rects.add(tuple(a))
        for a, b, c, d in sorted(rects):
            g, h = xs[a] - (deborde if a == 0 else 0), xs[b] + (deborde if b == len(xs) - 1 else 0)
            m.choc_boite(((g + h) / 2, (y0 + y1) / 2, (zs[c] + zs[d]) / 2), (h - g, y1 - y0, zs[d] - zs[c]))


def bac(m, x0, x1, bas, haut, y, mat, pas=0.25, creux=0.035, coupes=()):
    """Bac acier nervuré, nervures selon Z, creux vers +Y. `bas` et `haut` : nombre ou fonction de x."""
    f = lambda v, x: v(x) if callable(v) else v
    prof = [(0, 0), (0.42, 0), (0.54, 1), (0.88, 1), (1, 0)]
    xs = {x0, x1, *coupes}
    for k in range(math.floor(x0 / pas) - 1, math.ceil(x1 / pas) + 1):
        xs |= {pas * (k + t) for t, _ in prof[:-1] if x0 + 0.02 < pas * (k + t) < x1 - 0.02}   # pas de lamelle au raccord : elle brillerait
    ligne = [(x, y + creux * float(np.interp(x / pas % 1, *zip(*prof)))) for x in sorted(xs, reverse=True)]
    long = [0.0]
    for a, b in zip(ligne, ligne[1:]):
        long.append(long[-1] + math.dist(a, b))
    return m.nappe([[(Vector((x, yy, f(h, x))), (u, f(h, x))) for (x, yy), u in zip(ligne, long)] for h in (bas, haut)], mat)


def versant(origine, montee):
    """Repère d'un pan de toit : Z monte dans la pente, Y sort du toit, X suit l'égout."""
    s = Vector(montee).normalized()
    x = Vector((-s.y, s.x, 0)).normalized()
    return Matrix.Translation(origine) @ Matrix((x, s.cross(x), s)).transposed().to_4x4()


def gouttiere(m, a, b, rayon, mat, couleur="zinc"):
    """Gouttière demi-ronde de `a` à `b`, ourlet et crochets compris."""
    a, b = Vector(a), Vector(b)
    d = (b - a).normalized()
    c = d.cross(Vector((0, 0, 1)))
    demi = [(c * math.cos(t) * rayon + Vector((0, 0, 1)) * math.sin(t) * rayon) for t in (math.pi * (1 + k / 7) for k in range(8))]
    teint(m.nappe([[(p + q, (0, 0)) for q in demi] for p in (a, b)], mat), couleur)
    for p in (a, b):
        teint(m.maille([p + q for q in demi], [tuple(range(8))], mat), couleur)
    for s in (-1, 1):
        teint(m.tube([a + c * rayon * s, b + c * rayon * s], 0.008, mat, 5), couleur)
    for k in range(int((b - a).length / 1.2) + 1):
        p = a + d * (0.3 + 1.2 * k)
        if (p - a).length < (b - a).length:
            teint(m.tube([p + q * 1.05 for q in demi], 0.007, mat, 4), couleur)


def descente(p, chemin, rayon=0.045, couleur="zinc"):
    """Descente d'eau ; collier tous les 1,5 m sur la partie droite."""
    p.tube(chemin, rayon, couleur, 10)
    a, b = Vector(chemin[-3]), Vector(chemin[-2])
    for k in range(int((b - a).length / 1.5) + 1):
        q = a + (b - a).normalized() * (0.2 + 1.5 * k)
        p.cylindre(q, rayon + 0.008, 0.035, couleur, 10)


def chassis(p, x0, x1, z0, z1, y, couleur, verre, montants=1, traverses=(), cadre=0.06, ep=0.07, fin=0.045, plein=0.0):
    """Huisserie vitrée face à ±Y : dormant, `montants` travées, `traverses` (hauteurs), vitrage solide.
    `plein` : hauteur du panneau plein en bas."""
    m = p.m
    for x in (x0 + cadre / 2, x1 - cadre / 2):
        p.boite((x, y, (z0 + z1) / 2), (cadre, ep, z1 - z0), couleur, 0.005)
    for z in (z0 + cadre / 2, z1 - cadre / 2):
        p.boite(((x0 + x1) / 2, y, z), (x1 - x0 - 2 * cadre, ep, cadre), couleur, 0.005)
    for k in range(1, montants):
        p.boite((x0 + (x1 - x0) * k / montants, y, (z0 + z1) / 2), (fin, ep * 0.85, z1 - z0 - 2 * cadre), couleur)
    for z in traverses:
        p.boite(((x0 + x1) / 2, y, z), (x1 - x0 - 2 * cadre, ep * 0.8, fin), couleur)
    if plein:
        p.boite(((x0 + x1) / 2, y, z0 + cadre + plein / 2), (x1 - x0 - 2 * cadre, 0.03, plein), couleur)
    a, b, c, d = x0 + cadre, x1 - cadre, z0 + cadre + plein, z1 - cadre
    m.maille([(a, y, c), (a, y, d), (b, y, d), (b, y, c)], [(0, 1, 2, 3)], verre)
    m.choc_boite(((x0 + x1) / 2, y, (z0 + z1) / 2), (x1 - x0, 0.05, z1 - z0))


def lettres(m, texte, hauteur, centre, mat, couleur=None, relief=0.02, finesse=2, gras=0.022, cale="centre", etroit=1.0):
    """Lettres en volume, lues depuis +Y, posées sur le plan y de `centre`. Police libre incluse dans Blender.
    `gras` épaissit le trait (part du corps) ; `cale` : « centre », ou « gauche » / « droite » du lecteur ; `etroit` < 1 resserre."""
    c = bpy.data.curves.new("texte", "FONT")
    c.body, c.size, c.extrude, c.resolution_u = texte, 1.0, 0.5 if relief else 0.0, finesse
    c.align_x, c.offset, c.space_character = "CENTER", gras, 1.0 + 1.6 * gras
    o = bpy.data.objects.new("texte", c)
    bpy.context.scene.collection.objects.link(o)
    bpy.context.view_layer.update()
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(o)
    xs, ys = [v.co.x for v in me.vertices], [v.co.y for v in me.vertices]
    e = hauteur / (max(ys) - min(ys))
    dx, dy = {"centre": (max(xs) + min(xs)) / 2, "gauche": min(xs), "droite": max(xs)}[cale], (max(ys) + min(ys)) / 2
    for v in me.vertices:
        x, y, z = v.co
        v.co = (centre[0] - (x - dx) * e * etroit, centre[1] + (z + 0.5) * relief, centre[2] + (y - dy) * e)
    me.update()
    me.uv_layers.new(name="UVMap") if not me.uv_layers else None
    me.uv_layers[0].name = "UVMap"
    o = m.ajoute(me, mat, lisse=False)
    return teint(o, couleur) if couleur else o


SEGMENTS = {"0": "abcdef", "1": "bc", "2": "abged", "3": "abgcd", "4": "fgbc", "5": "afgcd", "6": "afgedc", "7": "abc",
            "8": "abcdefg", "9": "abcdfg", "-": "g"}


def chiffres(m, texte, hauteur, centre, mat, trait=0.15):
    """Afficheur à sept segments (biseautés, à plat), lu depuis +Y. `trait` : épaisseur, en part de la hauteur."""
    h, l, e = hauteur, hauteur * 0.56, hauteur * trait
    pas = l * 1.36
    som, faces = [], []

    def quad(x0, x1, z0, z1):
        n, b = len(som), min(x1 - x0, z1 - z0) * 0.32
        pts = ((x0 + b, z0), (x1 - b, z0), (x1, z0 + b), (x1, z1 - b), (x1 - b, z1), (x0 + b, z1), (x0, z1 - b), (x0, z0 + b))
        som.extend((centre[0] - x - 0.09 * z, centre[1], centre[2] + z) for x, z in pts)     # chiffres penchés
        faces.append(tuple(range(n, n + 8)))

    x = -pas * sum(1 if c != "." else 0.35 for c in texte) / 2 + (pas - l) / 2
    j = e * 0.1
    for c in texte:
        if c == ".":
            quad(x, x + e, -h / 2, -h / 2 + e)
            x += pas * 0.35
            continue
        for s in SEGMENTS[c]:
            if s in "agd":
                z = {"a": h / 2 - e, "g": -e / 2, "d": -h / 2}[s]
                quad(x + e * 0.35, x + l - e * 0.35, z, z + e)
            else:
                g = x if s in "ef" else x + l - e
                quad(g, g + e, *((j, h / 2 - e * 0.45) if s in "bf" else (-h / 2 + e * 0.45, -j)))
        x += pas
    return m.maille(som, faces, mat, lisse=False)


class Produits:
    """Boîtes et bouteilles inventées, toutes dans un seul maillage à matière `emballages`."""

    def __init__(self, m):
        self.m, self.som, self.faces, self.uvs, self.h = m, [], [], [], m.hasard

    def _face(self, pts, uvs, i, j):
        n = len(self.som)
        self.som += pts
        self.uvs += [((i + 0.04 + 0.92 * u) / 8, (j + 0.04 + 0.92 * v) / 8) for u, v in uvs]
        self.faces.append(tuple(range(n, n + len(pts))))

    def boite(self, x, y, z, l, p, h, case=None, lacet=0.0):
        """Posée sur z ; quatre côtés et le dessus."""
        i, j = case or (self.h.randrange(8), self.h.randrange(6))
        c, s = math.cos(math.radians(lacet)), math.sin(math.radians(lacet))
        q = lambda a, b, k: (x + a * c - b * s, y + a * s + b * c, z + k * h)
        carre = ((0, 0), (1, 0), (1, 1), (0, 1))
        for (a, b), (d, e) in ((((l / 2, p / 2)), (-l / 2, p / 2)), ((-l / 2, -p / 2), (l / 2, -p / 2)),
                               ((l / 2, -p / 2), (l / 2, p / 2)), ((-l / 2, p / 2), (-l / 2, -p / 2))):
            self._face([q(a, b, 0), q(d, e, 0), q(d, e, 1), q(a, b, 1)], carre, i, j)
        self._face([q(-l / 2, -p / 2, 1), q(l / 2, -p / 2, 1), q(l / 2, p / 2, 1), q(-l / 2, p / 2, 1)],
                   [(0.02, 0.96), (0.1, 0.96), (0.1, 0.99), (0.02, 0.99)], i, j)

    def bouteille(self, x, y, z, r, h, case=None, cotes=6):
        i, j = case or (self.h.randrange(8), 6 + self.h.randrange(2))
        prof = [(r, 0), (r, 0.62), (r * 0.36, 0.82), (r * 0.36, 1)]
        for (r0, t0), (r1, t1) in zip(prof, prof[1:]):
            for k in range(cotes):
                a, b = TAU * k / cotes, TAU * (k + 1) / cotes
                self._face([(x + r_ * math.cos(t), y + r_ * math.sin(t), z + h * v) for r_, t, v in ((r0, a, t0), (r0, b, t0), (r1, b, t1), (r1, a, t1))],
                           [(k / cotes, t0), ((k + 1) / cotes, t0), ((k + 1) / cotes, t1), (k / cotes, t1)], i, j)
        self._face([(x + r * 0.36 * math.cos(TAU * k / cotes), y + r * 0.36 * math.sin(TAU * k / cotes), z + h) for k in range(cotes)],
                   [(0.5, 0.97)] * cotes, i, j)

    def rangee(self, x0, x1, y, z, haut, profond):
        """Une étagère garnie : groupes de produits identiques, comme dans un vrai rayon."""
        x = x0
        while True:
            genre, case = self.h.random(), None
            h = haut * self.h.uniform(0.72, 0.95)
            l = self.h.uniform(0.09, 0.17) if genre < 0.72 else 0.085
            n = self.h.choice((2, 3))
            if x + l > x1:
                break
            case = (self.h.randrange(8), self.h.randrange(6) if genre < 0.72 else 6 + self.h.randrange(2))
            for _ in range(n):
                if x + l > x1:
                    break
                if genre < 0.72:
                    self.boite(x + l / 2, y, z, l * 0.95, profond, h, case, self.h.uniform(-2, 2))
                else:
                    self.bouteille(x + l / 2, y + profond / 2 - 0.045, z, 0.039, min(h, 0.3), case)
                x += l
            x += 0.012

    def fini(self):
        mat = self.m.matiere("emballages")
        return self.m.maille(self.som, self.faces, mat, uvs=self.uvs)


def montagne(p, x, y, z, e, couleur, neige, eclaire=False):
    """Emblème inventé de la station : deux sommets enneigés, lu depuis +Y. `eclaire` : caisson lumineux."""
    if eclaire:
        roc, blanc = (p.m.matiere("plastique", c, emission=c) for c in ((0.42, 0.40, 0.33), (1.0, 0.97, 0.90)))
        f = lambda contour, dy, c: p.m.extrude(contour, 0.012, blanc if c is neige else roc, "xz", (0, y + dy, 0))
    else:
        f = lambda contour, dy, c: p.extrude(contour, 0.012, c, "xz", (0, y + dy, 0))
    for dx, h, dy in ((-0.28, 0.72, 0.0), (0.18, 1.0, 0.004)):
        X = x - dx * e
        f([(X - 0.55 * h * e, z), (X + 0.55 * h * e, z), (X, z + h * e)], 0.012 + dy, couleur)
        k = 0.36
        f([(X - 0.55 * h * e * k, z + h * e * (1 - k)), (X - 0.08 * e, z + h * e * (1 - k * 0.8)), (X, z + h * e * (1 - k * 1.25)),
           (X + 0.08 * e, z + h * e * (1 - k * 0.8)), (X + 0.55 * h * e * k, z + h * e * (1 - k)), (X, z + h * e)], 0.018 + dy, neige)


def affiche(m, nom, centre, taille, lacet=0.0, cadre=None, finesse=None):
    """Affiche ou autocollant de la planche `affiches` : plaque de 4 mm face à +Y, tournée de `lacet`.
    `finesse` : côté de la planche en pixels (1536 par défaut), à réduire pour un seul autocollant."""
    from matieres_station import AFFICHES
    i, j = AFFICHES[nom]
    l, h = taille if isinstance(taille, (tuple, list)) else (taille, taille)
    a = math.radians(lacet)
    q = lambda x, y, z: (centre[0] + x * math.cos(a) - y * math.sin(a), centre[1] + x * math.sin(a) + y * math.cos(a), centre[2] + z)
    mat = m.matiere("affiches", taille=finesse, traversable=True)
    b = 0.006
    m.maille([q(-l / 2, 0.004, -h / 2), q(-l / 2, 0.004, h / 2), q(l / 2, 0.004, h / 2), q(l / 2, 0.004, -h / 2)], [(0, 1, 2, 3)], mat, lisse=False,
             uvs=[((i + u) / 4, (j + v) / 4) for u, v in ((1 - b, b), (1 - b, 1 - b), (b, 1 - b), (b, b))])
    if cadre:
        with repere(m, Matrix.Translation(centre) @ RZ(lacet)):
            for s in (-1, 1):
                Peint(m).boite((s * (l / 2 + 0.012), 0.004, 0), (0.028, 0.022, h + 0.05), cadre, 0.003)
                Peint(m).boite((0, 0.004, s * (h / 2 + 0.012)), (l, 0.022, 0.028), cadre, 0.003)


def salir(m, centre, taille, lacet=0.0, quoi="coulure", force=1.0):
    """Voile de saleté transparent, 3 mm devant une face tournée vers +Y (avant `lacet`)."""
    mat = m.matiere("salissures", traversable=True)
    l, h = taille
    a, u0 = math.radians(lacet), 0.0 if quoi == "coulure" else 0.5
    n = max(1, round(l / 1.1))
    for k in range(n):
        x0, x1 = -l / 2 + l * k / n, -l / 2 + l * (k + 1) / n
        us = (u0 + 0.01, u0 + 0.49) if k % 2 else (u0 + 0.49, u0 + 0.01)
        pts = [(centre[0] + x * math.cos(a) - 0.003 * math.sin(a), centre[1] + x * math.sin(a) + 0.003 * math.cos(a), centre[2] + z)
               for x, z in ((x0, -h / 2), (x0, h / 2), (x1, h / 2), (x1, -h / 2))]
        o = m.maille(pts, [(0, 1, 2, 3)], mat, lisse=False, uvs=[(us[0], 0.01), (us[0], 0.99), (us[1], 0.99), (us[1], 0.01)])
        if force < 1:
            m.teinter(o, lambda *_: (1, 1, 1, force))


def ardoises_col(m, longueur, x0, x1, y, mat):
    """Pan de toit : une nappe lisse que l'image de `ardoises_col` couvre rang par rang (aucun gradin fin, donc aucun
    moiré au loin), et les reliefs qui comptent : deux rangs d'égout, couleurs qui varient du bas au faîte."""
    n = 6
    xs = [x1 + (x0 - x1) * k / 8 for k in range(9)]
    o = m.nappe([[(Vector((x, y, longueur * i / n)), (x, longueur * i / n)) for x in xs] for i in range(n + 1)], mat)
    m.teinter(o, lambda x, _, z: (lambda k: (k, k, k * 1.01))(0.80 + 0.20 * min(1, z / 1.2) - 0.05 * math.sin(x * 1.7) * math.sin(z * 1.3)))
    for k, e in ((0, 0.018), (1, 0.010)):
        o = m.nappe([[(Vector((x, y + yy, z)), (x, z)) for x in xs] for yy, z in ((-0.01, 0.2 * k), (e, 0.2 * k), (0.002, 0.2 * k + 0.2))], mat)
        m.teinter(o, lambda *_: (0.86, 0.86, 0.87))


def lumineuse(m, couleur=(1.0, 0.95, 0.85)):
    return m.matiere("plastique", emission=couleur)


# --- Boutique ---
@modele("station_boutique", "Boutique de la station « LE COL » : 12 × 7 m, pierre, crépi, bardage et ardoise ; porte ouverte")
def station_boutique(m):
    pierre, crepi, lames = m.matiere("moellons"), m.matiere("crepi"), m.matiere("bardage")
    ardoise, carreaux, verre = m.matiere("ardoises_col"), m.matiere("carrelage", emission=(0.05, 0.042, 0.03)), m.matiere("verre", (0.62, 0.78, 0.80), opacite=0.13)
    lampe, p = lumineuse(m), Peint(m)
    # Doublage intérieur : enduit crème lisse, à peine émissif (lumière rebondie par les murs clairs).
    doublage = m.matiere("laque", (0.90, 0.80, 0.62), rugosite=0.85, emission=(0.27, 0.185, 0.095))
    plafond = m.matiere("laque", (0.95, 0.92, 0.85), rugosite=0.85, emission=(0.30, 0.23, 0.14))
    H, t = 3.25, math.tan(math.radians(28))
    toit = lambda y: H + (3.5 - abs(y)) * t

    pave(m, (-5.72, -3.22, -0.3), (5.72, 3.22, SOL), carreaux)
    m.choc_boite((0, 0, SOL - 0.1), (12, 7, 0.2))
    p.boite((-0.75, 3.37, SOL - 0.012), (1.2, 0.36, 0.03), "gris_fonce")

    # Murs : pierre jusqu'à 70 cm, crépi au-dessus. Façade avant, arrière, puis pignons.
    v1, porte, v2 = (-5.2, -1.95, 0.7, 2.5), (-1.35, -0.15, -1, 2.22), (0.5, 5.2, 0.7, 2.5)
    faces = [(AU(0, 0, 0), 6, 3.5, [v1, porte, v2]), (AU(0, 0, 0, 180), 6, 3.5, [(2.6, 3.6, -1, 2.15), (-3.6, -2.4, 1.5, 2.2)]),
             (AU(0, 0, 0, -90), 3.2, 6.0, [(-1.6, 0.4, 0.95, 2.2)]), (AU(0, 0, 0, 90), 3.2, 6.0, [])]
    for M, demi, y, trous in faces:
        with repere(m, M):
            d = demi + (0.045 if demi == 6 else 0)
            mur(m, -d, d, -0.35, 0.7, y - 0.3, y + 0.045, pierre, trous, deborde=0 if demi == 6 else 0.05)
            mur(m, -demi, demi, 0.7, H, y - 0.3, y, crepi, trous, deborde=0 if demi == 6 else 0.05)
            creux = 5.7 if demi == 6 else 3.2
            mur(m, -creux, creux, SOL, 2.95, y - 0.325, y - 0.3, doublage, trous, choc=False)
            for a, b, z0, z1 in trous:
                bois(m, (a - 0.2, y - 0.1, z1), (b + 0.2, y + 0.035, z1 + 0.17), lames, "x", int(a * 7))
                if z0 > 0:
                    p.boite(((a + b) / 2, y - 0.11, z0 - 0.015), (b - a + 0.1, 0.38, 0.05), "gris_clair", 0.006)
            # Rive de pierre : une arase en pente douce qui éloigne l'eau, coupée aux portes et baies.
            coupes = sorted([(a, b) for a, b, z0, _ in trous if z0 < 0.75] + [(-d, -d), (d, d)])
            for (_, a), (b, _) in zip(coupes, coupes[1:]):
                if b - a > 0.05:
                    p.extrude([(y - 0.01, 0.7), (y + 0.06, 0.7), (y + 0.06, 0.72), (y - 0.01, 0.745)], b - a, "gris_clair", "yz", (a, 0, 0))

    # Vitrines et portes.
    chassis(p, *v1, 3.33, "anthracite", verre, 2, (2.12,))
    chassis(p, *v2, 3.33, "anthracite", verre, 3, (2.12,))
    for x in (-1.32, -0.18):
        p.boite((x, 3.33, 1.12), (0.06, 0.12, 2.18), "anthracite", 0.005)
    p.boite((-0.75, 3.33, 2.19), (1.08, 0.12, 0.06), "anthracite", 0.005)
    with repere(m, AU(-1.26, 2.75, 0, 90)):  # battant ouvert à 90° vers l'intérieur
        chassis(p, -0.53, 0.53, SOL + 0.01, 2.15, 0, "anthracite", verre, 1, (), 0.09, 0.05, plein=0.22)
        for s in (-1, 1):
            p.tube([(-0.44, 0.02 * s, 0.75), (-0.44, 0.07 * s, 0.8), (-0.44, 0.07 * s, 1.3), (-0.44, 0.02 * s, 1.35)], 0.012, "acier", 6)
    with repere(m, AU(0, 0, 0, 180)):
        chassis(p, -3.6, -2.4, 1.5, 2.2, 3.33, "anthracite", verre, 2)
        p.boite((3.1, 3.3, 1.09), (1.0, 0.06, 2.12), "brun", 0.006)
        m.choc_boite((3.1, 3.3, 1.09), (1.0, 0.06, 2.12))
        for s in (-1, 1):
            p.boite((2.75, 3.3 + 0.06 * s, 1.05), (0.13, 0.025, 0.025), "acier", 0.004)
            p.boite((2.7, 3.3 + 0.037 * s, 1.02), (0.045, 0.015, 0.2), "acier")
    with repere(m, AU(0, 0, 0, -90)):
        chassis(p, -1.6, 0.4, 0.95, 2.2, 5.83, "anthracite", verre, 2)

    # Plafond et plinthes, dalles lumineuses.
    pave(m, (-5.7, -3.2, 2.92), (5.7, 3.2, 3.0), plafond, choc=True)
    for x in (-3.9, -1.3, 1.3, 3.9):
        for y in (-1.5, 1.5):
            p.boite((x, y, 2.912), (1.28, 0.38, 0.03), "blanc")
            m.boite((x, y, 2.898), (1.2, 0.3, 0.012), lampe)
        m.lumiere(f"plafond_{x}", (x, 0, 2.86), kind="panel", lumens=7000, color=[1.0, 0.86, 0.66], size=[1.2, 0.6], direction=[0, -1, 0],
                  visible=False, shadows=x in (-1.3, 1.3))
    for a, b, c, d in ((-5.7, 5.7, -3.2, -3.185), (-5.7, -5.685, -3.2, 3.2), (5.685, 5.7, -3.2, 3.2), (0.0, 5.7, 3.185, 3.2), (-5.7, -1.4, 3.185, 3.2)):
        p.boite(((a + b) / 2, (c + d) / 2, SOL + 0.05), (b - a, d - c, 0.1), "gris")

    # Pignons bardés : lames verticales.
    for x in (-6.0, 5.88):
        o = m.extrude([(-3.5, H), (3.5, H), (0, toit(0) + 0.02)], 0.12, lames, "yz", (x, 0, 0))
        uv_boite(o.data, lames.metres, "z")
        m.choc_objet(o)

    # Toit : pannes, chevrons, voliges, ardoises, rives, faîtage.
    for y, z in ((0, toit(0) - 0.13), (3.4, H - 0.1), (-3.4, H - 0.1)):
        for s in (-1, 1):
            bois(m, (min(5.8 * s, 6.46 * s), y - 0.07, z - 0.09), (max(5.8 * s, 6.46 * s), y + 0.07, z + 0.09), lames, "x", 2)
    long = 4.4 / math.cos(math.radians(28))
    for s in (1, -1):
        M = versant((0, 4.4 * s, toit(4.4)), (0, -4.4 * s, 4.4 * t))
        with repere(m, M):
            m.nappe([[(Vector((x, 0, z)), (z, x)) for x in (-6.5, 6.5)] for z in (0, long)], lames)
            ardoises_col(m, long, -6.5, 6.5, 0.062, ardoise)
            for z in (0.62, 0.70):  # barre à neige à deux tubes, sur ses étriers
                p.tube([(-6.3, 0.10 + (z - 0.62) * 0.4, z), (6.3, 0.10 + (z - 0.62) * 0.4, z)], 0.012, "zinc", 6)
            for k in range(10):
                p.boite((-6.1 + 12.2 * k / 9, 0.09, 0.67), (0.02, 0.06, 0.17), "zinc")
            for x in (-6.5, 6.5):
                bois(m, (x - 0.018, -0.1, 0), (x + 0.018, 0.075, long), lames, "z", 5)
            for k in range(18):
                x = -6.38 + 12.76 * k / 17
                bois(m, (x - 0.04, -0.13, 0.03), (x + 0.04, 0, 1.35 if abs(x) < 6 else long - 0.05), lames, "z", k)
            bois(m, (-6.5, -0.09, -0.025), (6.5, 0.062, 0.0), lames, "x", 1)
            m.choc_boite((0, 0.02, long / 2), (13, 0.12, long))
        o = p.m.nappe([[(Vector((x, y * s, toit(0) + z)), (0, 0)) for x in (-6.52, 6.52)][::s] for y, z in ((0.17, 0.01), (0.16, 0.035), (0.05, 0.1), (0, 0.105))], p.mat)
        teint(o, "zinc")
        gouttiere(m, (-6.5, 4.49 * s, toit(4.4) - 0.0), (6.5, 4.49 * s, toit(4.4) - 0.03), 0.07, p.mat)
        x = 5.9 * s
        descente(p, [(x, 4.49 * s, toit(4.4) - 0.09), (x, 4.49 * s, toit(4.4) - 0.2), (x, 3.6 * s, toit(4.4) - 0.62),
                     (x, 3.6 * s, 0.2), (x, 3.72 * s, 0.06)])
        m.choc_boite((x, 3.6 * s, 1.1), (0.09, 0.09, 2.1))
    # Souche de cheminée.
    pave(m, (-3.85, -1.55, 4.0), (-3.15, -0.95, 5.55), pierre, choc=True)
    p.boite((-3.5, -1.25, 5.58), (0.84, 0.74, 0.07), "gris_clair", 0.01)
    p.cylindre((-3.5, -1.25, 5.74), 0.12, 0.28, "rouge_sombre", 12, haut=0.1)

    # Enseigne sur l'égout, au-dessus de la porte : caisson vert, lettres lumineuses de 56 cm.
    x, y, z = -0.75, 4.66, 3.42
    vert = m.matiere("laque", (0.028, 0.125, 0.075), emission=(0.006, 0.03, 0.018))
    m.boite((x, y, z), (4.5, 0.14, 1.0), vert, 0.012)
    for s in (-1, 1):
        p.boite((x, y, z + 0.505 * s), (4.56, 0.2, 0.035), "anthracite", 0.004)
        p.boite((x + 2.265 * s, y, z), (0.035, 0.2, 1.0), "anthracite", 0.004)
    m.boite((x, y + 0.075, z - 0.42), (4.4, 0.02, 0.06), m.matiere("plastique", (1.0, 0.62, 0.08), emission=(1.0, 0.55, 0.06)))
    m.choc_boite((x, y, z), (4.56, 0.2, 1.04))
    lettres(m, "LE COL", 0.56, (x - 0.55, y + 0.07, z + 0.05), lampe, relief=0.05, finesse=3, gras=0.03)
    montagne(p, x + 1.55, y + 0.066, z - 0.27, 0.72, "creme", "blanc", True)
    for dx in (-1.9, 0, 1.9):
        p.poutre((x + dx, y - 0.04, z - 0.4), (x + dx, 4.25, toit(4.25) + 0.05), 0.04, 0.04, "anthracite")
        p.poutre((x + dx, y - 0.04, z + 0.4), (x + dx, 3.6, toit(3.6) + 0.05), 0.04, 0.04, "anthracite")
    m.lumiere("enseigne", (x, y + 1.6, z - 0.2), kind="point", lumens=500, color=[1.0, 0.93, 0.78], range=7, shadows=False)
    # Appliques de part et d'autre de la porte.
    for dx in (-0.9, 0.87):
        p.boite((x + dx, 3.53, 2.06), (0.12, 0.06, 0.26), "anthracite", 0.008)
        m.boite((x + dx, 3.585, 2.06), (0.085, 0.05, 0.18), lampe, 0.01)
    m.lumiere("entree", (x, 3.95, 2.1), kind="point", lumens=900, color=[1.0, 0.80, 0.55], range=8, shadows=False)
    # Enseigne « OUVERT » suspendue derrière la vitre : lettres et liseré rouge chaud.
    neon, rouge = m.matiere("plastique", emission=(1.0, 0.95, 0.85)), m.matiere("plastique", (1.0, 0.20, 0.08), emission=(1.0, 0.16, 0.05))
    X, Z = 1.28, 1.84
    p.boite((X, 3.24, Z), (1.02, 0.03, 0.34), "ecran", 0.004)
    for a in (-1, 1):
        m.boite((X, 3.258, Z + 0.145 * a), (0.98, 0.014, 0.018), rouge)
        m.boite((X + 0.481 * a, 3.258, Z), (0.018, 0.014, 0.29), rouge)
        p.boite((X + 0.4 * a, 3.24, Z + 0.55), (0.006, 0.006, 0.76), "acier")
    lettres(m, "OUVERT", 0.17, (X, 3.257, Z), neon, relief=0.012, gras=0.035)

    # Affiches et autocollants : derrière les vitres, sur les trumeaux et le battant.
    for nom, X, Z, c in (("cafe", 4.86, 1.06, 0.5), ("tarte", 4.32, 1.06, 0.5), ("pain", 0.84, 1.06, 0.5), ("boissons", -2.28, 1.06, 0.5), ("fromage", -4.86, 1.06, 0.5)):
        affiche(m, nom, (X, 3.345, Z), c)
        affiche(m, nom, (X, 3.318, Z), c, 180)
    affiche(m, "horaires", (-1.65, 3.5, 1.52), 0.46, cadre="anthracite")
    affiche(m, "cartes", (0.17, 3.5, 1.68), 0.26)
    affiche(m, "camera", (0.17, 3.5, 1.38), 0.26)
    affiche(m, "chien", (0.17, 3.5, 1.08), 0.26)
    affiche(m, "tirez", (-1.253, 2.85, 1.62), 0.34, -90)
    affiche(m, "cartes", (-1.253, 2.85, 1.28), 0.2, -90)
    # Murs du fond et de côté, côté boutique.
    for nom, X, Z, c in (("menu", -4.35, 1.75, 0.8), ("carte", -5.2, 1.75, 0.62), ("calendrier", 0.47, 1.75, 0.46)):
        affiche(m, nom, (X, -3.17, Z), c, cadre="brun")
    affiche(m, "chaines", (5.675, 0.25, 1.8), 0.7, 90, "brun")
    p.boite((-3.1, -3.16, 2.28), (0.62, 0.02, 0.17), "vert_sombre", 0.004)
    lettres(m, "PRIVÉ", 0.09, (-3.1, -3.148, 2.28), p.mat, "blanc", 0.004)
    # Suspensions chaudes au-dessus du comptoir et des deux vitrines.
    for X, Y in ((-3.95, -0.35), (-3.95, 0.5), (-3.95, 1.35), (-4.1, 2.72), (-2.6, 2.72), (2.3, 2.72), (3.7, 2.72)):
        p.boite((X, Y, 2.62), (0.008, 0.008, 0.6), "noir")
        p.tour([(0.16, 0.0), (0.15, 0.03), (0.09, 0.13), (0.035, 0.18), (0.025, 0.24)], (X, Y, 2.14), "vert_sombre", 14)
        m.cylindre((X, Y, 2.165), 0.075, 0.05, m.matiere("plastique", emission=(1.0, 0.78, 0.45)), 10)
    # La boutique éclaire son trottoir par les vitrines.
    m.lumiere("vitrine_1", (-3.57, 3.62, 1.65), kind="panel", lumens=2600, color=[1.0, 0.80, 0.55], size=[3.0, 1.6], direction=[0, -0.35, -1],
              visible=False, shadows=False)
    m.lumiere("vitrine_2", (2.85, 3.62, 1.65), kind="panel", lumens=3600, color=[1.0, 0.80, 0.55], size=[4.4, 1.6], direction=[0, -0.35, -1],
              visible=False, shadows=False)

    # Caméra d'angle, compteur, climatiseur et sa condensation, câbles agrafés.
    p.boite((-5.8, 3.6, 2.62), (0.07, 0.2, 0.05), "blanc", 0.01)
    p.cylindre((-5.8, 3.74, 2.56), 0.045, 0.19, "blanc", 12, (76, 0, 0))
    p.cylindre((-5.8, 3.837, 2.536), 0.036, 0.008, "noir", 12, (76, 0, 0))
    with repere(m, AU(0, 0, 0, 90)):         # pignon du côté de l'air et de l'eau (Y du repère sort du mur)
        for a in (-0.32, 0.32):
            p.boite((-1.3 + a, 6.17, 2.0), (0.04, 0.34, 0.04), "gris")
        p.boite((-1.3, 6.19, 2.33), (0.84, 0.32, 0.6), "blanc", 0.02)
        p.cylindre((-1.42, 6.353, 2.33), 0.23, 0.012, "gris_fonce", 20, (90, 0, 0))
        for k in range(6):
            p.boite((-1.42, 6.362, 2.33), (0.44, 0.006, 0.01), "gris_clair", 0, (0, 30 * k, 0))
        p.boite((-1.0, 6.352, 2.33), (0.12, 0.006, 0.4), "gris_clair")
        p.tube([(-0.95, 6.1, 2.1), (-0.95, 6.03, 1.9), (-0.95, 6.03, 0.5)], 0.02, "blanc", 8)
        m.choc_boite((-1.3, 6.19, 2.33), (0.84, 0.32, 0.6))
        p.boite((2.2, 6.08, 1.45), (0.5, 0.17, 0.7), "gris_clair", 0.012)
        p.boite((2.2, 6.168, 1.56), (0.22, 0.008, 0.16), "ecran")
        p.boite((2.2, 6.05, 0.86), (0.07, 0.05, 0.5), "gris")
        m.choc_boite((2.2, 6.08, 1.45), (0.5, 0.17, 0.7))
        p.tube([(2.2, 6.03, 1.8), (2.2, 6.03, 2.7), (-0.4, 6.03, 2.76), (-0.4, 6.03, 2.4), (-0.88, 6.05, 2.36)], 0.012, "noir", 6)
        for X in (1.9, 1.0, 0.1):
            p.boite((X, 6.03, 2.715 + 0.023 * (2.2 - X) / 2.6), (0.02, 0.04, 0.035), "gris")
        affiche(m, "consignes", (0.55, 6.0, 1.75), 0.72, cadre="anthracite")
        salir(m, (-0.95, 6.0, 1.0), (0.7, 1.1), force=0.7)
        salir(m, (0, 6.0, 2.3), (6.2, 1.2), force=0.35)
        salir(m, (0, 6.045, 0.33), (6.3, 0.66), quoi="pied", force=0.8)
    with repere(m, AU(0, 0, 0, -90)):
        salir(m, (0, 6.0, 2.3), (6.2, 1.2), force=0.35)
        salir(m, (0, 6.045, 0.33), (6.3, 0.66), quoi="pied", force=0.8)
    # Coulures sous les appuis, éclaboussures au pied des murs de façade.
    for a, b in ((-5.98, -1.45), (-0.05, 5.98)):
        salir(m, ((a + b) / 2, 3.545, 0.28), (b - a, 0.5), quoi="pied", force=0.8)
        salir(m, ((a + b) / 2, 3.545, 0.48), (b - a, 0.42), force=0.45)
    for a, b in ((-5.98, -5.3), (5.3, 5.98)):
        salir(m, ((a + b) / 2, 3.5, 2.2), (b - a, 1.6), force=0.5)

    for nom, q in {"porte": (-0.75, 3.35, SOL), "comptoir": (-4.05, 0.5, SOL), "rayon_1": (2.0, 0.35, SOL), "rayon_2": (3.27, 0.35, SOL),
                   "frigo_1": (1.4, -2.82, SOL), "frigo_2": (2.7, -2.82, SOL), "frigo_3": (4.0, -2.82, SOL), "mural_1": (5.47, 1.9, SOL),
                   "mural_2": (-5.47, 0.0, SOL), "mural_3": (-5.47, 1.27, SOL), "mural_4": (-1.7, -2.97, SOL), "mural_5": (-0.43, -2.97, SOL),
                   "gaz": (5.3, 4.0, 0), "glace": (-5.3, 3.95, 0), "etal_1": (-3.45, 2.72, SOL), "etal_2": (3.0, 2.72, SOL)}.items():
        m.point(nom, q)


def _etageres(m, p, prod, l, h, prof, niveaux, y0, sens):
    """Une face de rayonnage : tablettes, chants porte-prix et produits ; `sens` = ±1 vers ±Y."""
    pas = (h - 0.16) / niveaux
    for k in range(niveaux):
        z = 0.14 + pas * k
        p.boite((0, y0 + sens * prof / 2, z), (l - 0.04, prof, 0.02), "blanc")
        p.boite((0, y0 + sens * (prof + 0.006), z + 0.008), (l - 0.04, 0.012, 0.04), "vert_sombre")
        for e in range(5):
            p.boite((-l * 0.4 + l * 0.2 * e, y0 + sens * (prof + 0.0135), z + 0.008), (0.06, 0.003, 0.028), "blanc")
        q = Produits(m)
        q.h = prod.h
        q.rangee(-l / 2 + 0.05, l / 2 - 0.05, prof / 2 + 0.02, z + 0.01, pas - 0.05, prof - 0.07)
        a, b = (1, y0) if sens > 0 else (-1, y0)
        n = len(prod.som)
        prod.som += [(x * a, b + yy * sens, zz) for x, yy, zz in q.som]
        prod.uvs += q.uvs
        prod.faces += [tuple(n + i for i in f) for f in q.faces]


@modele("rayon_boutique", "Gondole de boutique à deux faces, 1,25 m, garnie de boîtes et bouteilles sans marque",
        tolerance=0.08)  # le jour entre deux tablettes n'est pas creusé
def rayon_boutique(m):
    p, prod = Peint(m), Produits(m)
    l, h = 1.25, 1.42
    p.boite((0, 0, h / 2), (l - 0.02, 0.03, h), "gris_clair")
    p.boite((0, 0, 0.07), (l, 0.78, 0.12), "gris_fonce", 0.006)
    for x in (-l / 2 + 0.015, l / 2 - 0.015):
        p.boite((x, 0, h / 2 + 0.02), (0.03, 0.09, h), "gris_fonce", 0.005)
        for s in (-1, 1):
            p.extrude([(s * 0.03, 0.13), (s * 0.38, 0.13), (s * 0.38, 1.1), (s * 0.2, h - 0.04), (s * 0.03, h - 0.04)][::s], 0.012, "gris_clair", "yz", (x - 0.006, 0, 0))
    for s in (-1, 1):
        _etageres(m, p, prod, l, h, 0.36, 4, 0.015 * s, s)
    prod.fini()
    m.choc_convexe([(x, y, z) for x in (-l / 2, l / 2) for y, z in ((-0.39, 0), (0.39, 0), (-0.39, 1.12), (0.39, 1.12), (-0.2, 1.35), (0.2, 1.35))])


@modele("mural_boutique", "Rayonnage mural de boutique, 1,25 × 0,42 × 2 m, garni",
        tolerance=0.13)  # le jour au-dessus des produits n'est pas creusé
def mural_boutique(m):
    p, prod = Peint(m), Produits(m)
    l, h = 1.25, 2.0
    p.boite((0, -0.2, h / 2), (l - 0.02, 0.03, h), "gris_clair")
    p.boite((0, 0, 0.07), (l, 0.42, 0.12), "gris_fonce", 0.006)
    for x in (-l / 2 + 0.012, l / 2 - 0.012):
        p.boite((x, 0, h / 2), (0.022, 0.42, h), "gris_fonce", 0.004)
    p.boite((0, 0.0, h - 0.01), (l, 0.42, 0.03), "gris_fonce", 0.004)
    _etageres(m, p, prod, l, h - 0.1, 0.36, 5, -0.185, 1)
    prod.fini()
    m.choc_boite((0, 0, h / 2), (l, 0.42, h))


@modele("frigo_boutique", "Armoire réfrigérée vitrée à deux portes, éclairée, garnie de bouteilles")
def frigo_boutique(m):
    p, prod, lampe = Peint(m), Produits(m), lumineuse(m, (0.86, 0.95, 1.0))
    verre = m.matiere("verre", (0.72, 0.85, 0.88), opacite=0.18)
    l, d, h = 1.28, 0.72, 2.08
    p.boite((0, -d / 2 + 0.02, h / 2), (l, 0.04, h), "blanc")
    for x in (-l / 2 + 0.03, l / 2 - 0.03):
        p.boite((x, 0, h / 2), (0.06, d, h), "gris_fonce", 0.008)
    p.boite((0, 0, 0.13), (l - 0.12, d - 0.02, 0.24), "gris_fonce")
    for k in range(5):
        p.boite((0, d / 2 - 0.006, 0.06 + 0.035 * k), (l - 0.2, 0.012, 0.014), "noir")
    p.boite((0, 0, h - 0.13), (l - 0.12, d - 0.01, 0.25), "bleu_sombre", 0.006)
    lettres(m, "BOISSONS", 0.125, (0, d / 2 - 0.004, h - 0.13), lampe, relief=0.006)
    m.boite((0, d / 2 - 0.1, h - 0.265), (l - 0.2, 0.05, 0.02), lampe)
    for x in (-l / 2 + 0.075, l / 2 - 0.075):
        m.boite((x, d / 2 - 0.09, 1.03), (0.018, 0.018, 1.5), lampe)
    for k in range(5):
        z = 0.27 + 0.31 * k
        p.boite((0, -0.03, z), (l - 0.13, d - 0.16, 0.015), "gris_clair")
        x = -l / 2 + 0.13
        while x < l / 2 - 0.1:
            case = (m.hasard.randrange(8), 6 + m.hasard.randrange(2))
            for _ in range(m.hasard.choice((2, 3, 4))):
                if x < l / 2 - 0.1:
                    prod.bouteille(x, 0.17, z + 0.01, 0.036, 0.25, case)
                    x += 0.088
    for s in (-1, 1):
        x0, x1 = sorted((0.006 * s, (l / 2 - 0.01) * s))
        n = len(m.chocs)
        chassis(p, x0, x1, 0.27, h - 0.27, d / 2 + 0.012, "anthracite", verre, 1, (), 0.045, 0.035)
        del m.chocs[n:]
        p.boite((0.075 * s, d / 2 + 0.05, 1.1), (0.022, 0.03, 0.42), "acier", 0.006)
    prod.fini()
    m.choc_boite((0, 0.01, h / 2), (l, d + 0.04, h))
    m.lumiere("interieur", (0, d / 2 + 0.25, 1.3), kind="point", lumens=350, color=[0.85, 0.94, 1.0], range=3, shadows=False)


@modele("comptoir_boutique", "Comptoir de caisse en bois, caisse, présentoir et machine à café ; client du côté +Y")
def comptoir_boutique(m):
    lames, p, prod = m.matiere("bardage"), Peint(m), Produits(m)
    l, d = 2.5, 0.68
    pave(m, (-l / 2 + 0.03, -d / 2 + 0.06, 0.1), (l / 2 - 0.03, d / 2 - 0.05, 1.0), lames, "z")
    p.boite((0, 0, 0.05), (l - 0.16, d - 0.2, 0.1), "noir")
    p.boite((0, 0, 1.02), (l, d, 0.045), "gris_fonce", 0.008)
    m.choc_boite((0, 0, 0.55), (l - 0.05, d - 0.1, 0.9))
    m.choc_boite((0, 0, 1.02), (l, d, 0.045))
    m.choc_boite((-0.62, 0.17, 1.11), (0.5, 0.2, 0.14))
    m.choc_boite((-0.62, 0.02, 1.16), (0.5, 0.1, 0.24))
    # Caisse : écran incliné, terminal, tiroir.
    p.boite((0.35, -0.08, 1.09), (0.42, 0.42, 0.1), "anthracite", 0.008)
    p.boite((0.35, -0.02, 1.2), (0.06, 0.06, 0.16), "anthracite")
    p.boite((0.35, -0.04, 1.36), (0.38, 0.03, 0.26), "noir", 0.006, (12, 0, 0))
    m.boite((0.35, -0.0595, 1.363), (0.34, 0.004, 0.22), lumineuse(m, (0.55, 0.75, 0.9)), rot=(12, 0, 0))
    p.boite((-0.05, 0.16, 1.075), (0.09, 0.18, 0.05), "noir", 0.01, (14, 0, 0))
    # Présentoir de friandises en gradins, côté client.
    for k in range(3):
        p.boite((-0.62, 0.22 - 0.1 * k, 1.07 + 0.035 * k), (0.5, 0.1, 0.06 + 0.07 * k), "creme")
        for i in range(5):
            prod.boite(-0.82 + 0.1 * i, 0.22 - 0.1 * k, 1.1 + 0.07 * k, 0.085, 0.07, 0.085)
    # Machine à café et gobelets.
    p.boite((0.95, -0.02, 1.25), (0.36, 0.42, 0.42), "rouge_sombre", 0.02)
    p.boite((0.95, 0.2, 1.33), (0.26, 0.02, 0.18), "noir", 0.004)
    p.boite((0.95, 0.24, 1.07), (0.3, 0.14, 0.05), "acier", 0.006)
    for x in (0.88, 1.02):
        p.cylindre((x, 0.235, 1.2), 0.014, 0.08, "acier", 8)
        p.cylindre((x, 0.24, 1.135), 0.03, 0.08, "blanc", 10, haut=0.038)
    for x in (0.83, 0.95, 1.07):
        p.cylindre((x, -0.05, 1.52), 0.038, 0.13, "blanc", 10, haut=0.044)
    m.choc_boite((0.95, -0.02, 1.27), (0.36, 0.42, 0.45))
    m.choc_boite((0.35, -0.04, 1.36), (0.38, 0.08, 0.26))
    m.choc_boite((0.35, -0.08, 1.09), (0.42, 0.42, 0.1))
    prod.fini()


# --- Piste ---
@modele("station_auvent", "Auvent de piste 10 × 7 m, 4,6 m de passage libre, deux poteaux, huit luminaires encastrés, bandeau lumineux")
def station_auvent(m):
    laque, p = m.matiere("laque"), Peint(m)
    bandeau = m.matiere("laque", (0.94, 0.93, 0.89), emission=(0.17, 0.165, 0.145))       # caisson rétroéclairé
    dessous = m.matiere("sous_face", (0.95, 0.95, 0.93), emission=(0.085, 0.082, 0.072))   # rebond du sol éclairé
    lampe = lumineuse(m, (1.0, 0.97, 0.9))
    beton = m.matiere("beton", taille=256)
    filet = m.matiere("plastique", (1.0, 0.62, 0.08), emission=(1.0, 0.55, 0.06))  # ligne lumineuse du bandeau
    vert = m.matiere("laque", (0.022, 0.105, 0.062), emission=(0.004, 0.022, 0.013))
    b, h = 4.65, 5.65
    # Bandeau en trois bandes et couvertine ; il cache la charpente.
    for s in (-1, 1):
        for cx, cy, lx, ly in ((0, 3.47 * s, 10, 0.06), (4.97 * s, 0, 0.06, 6.88)):
            m.boite((cx, cy, (b + h) / 2 + 0.06), (lx, ly, h - b - 0.12), bandeau, 0.004)
            for z, e, c in ((b + 0.06, 0.21, vert), (b + 0.20, 0.07, filet)):
                place = (cx + (0.012 * s if lx < 1 else 0), cy + (0.012 * s if ly < 1 else 0), z)
                m.boite(place, (lx + 0.024 if lx > 1 else 0.07, ly + 0.024 if ly > 1 else 0.07, e), c, 0.004)
            p.boite((cx, cy, h + 0.02), (lx + 0.07 if lx > 1 else 0.16, ly + 0.07 if ly > 1 else 0.16, 0.045), "anthracite", 0.006)
            # Joints verticaux des cassettes du bandeau.
            for k in range(1, 4 if lx > 1 else 3):
                n = 4 if lx > 1 else 3
                q = (-lx / 2 + lx * k / n, cy + 0.0305 * s) if lx > 1 else (cx + 0.0305 * s, -ly / 2 + ly * k / n)
                p.boite((*q, (b + h) / 2 + 0.12), (0.008, 0.002, h - b - 0.26) if lx > 1 else (0.002, 0.008, h - b - 0.26), "gris")
    m.choc_convexe([(x, y, z) for x in (-4.98, 4.98) for y, z in ((-3.48, b), (3.48, b), (-3.1, h - 0.26), (3.4, h - 0.1), (-3.48, h - 0.26), (3.48, h - 0.1))])
    for s in (-1, 1):
        m.choc_boite((0, 3.48 * s, (b + h) / 2), (10.03, 0.08, h - b))
        m.choc_boite((4.98 * s, 0, (b + h) / 2), (0.08, 7.03, h - b))
    # Sous-face : cassettes planes à joint creux (l'image porte les joints), cornière de rive.
    x, y = 4.94, 3.44
    m.maille([(-x, -y, b), (-x, y, b), (x, y, b), (x, -y, b)], [(0, 1, 2, 3)], dessous, lisse=False,
             uvs=[(-5, -3.4375), (-5, 3.4375), (5, 3.4375), (5, -3.4375)])
    for s in (-1, 1):
        p.boite((0, s * (y - 0.03), b - 0.008), (2 * x, 0.06, 0.02), "gris_clair", 0.004)
        p.boite((s * (x - 0.03), 0, b - 0.008), (0.06, 2 * y - 0.12, 0.02), "gris_clair", 0.004)
    # Huit luminaires à LED centrés sur les cassettes : cadre, cuvette en retrait, diffuseur, deux nervures.
    for i in range(4):
        for j in (-1, 1):
            x, y = -3.75 + 2.5 * i, 1.875 * j
            for s in (-1, 1):
                m.boite((x + 0.575 * s, y, b - 0.012), (0.03, 0.62, 0.03), dessous)
                m.boite((x, y + 0.295 * s, b - 0.012), (1.12, 0.03, 0.03), dessous)
            m.boite((x, y, b - 0.014), (1.12, 0.56, 0.02), lampe)
        if i % 2 == 0:
            for j in (-1, 1):       # une lampe de 2 × 9 000 lm pour deux luminaires voisins ; seules deux projettent des ombres
                m.lumiere(f"dalle_{i // 2}_{(j + 1) // 2}", (-3.75 + 2.5 * i + 1.25, 1.875 * j, b - 0.09), kind="panel", lumens=18000,
                          color=[1.0, 0.94, 0.84], size=[3.0, 0.5], direction=[0, -1, 0], visible=False, shadows=j == 1)
    # Détecteur, dôme de surveillance, chemin de câble.
    p.tour([(0.001, -0.075), (0.05, -0.06), (0.075, -0.02), (0.08, 0.0)], (0, 0, b - 0.03), "noir", 16)
    p.cylindre((0, 0, b - 0.018), 0.1, 0.035, "blanc", 18)
    p.boite((0, 0, b - 0.016), (5.5, 0.05, 0.03), "gris_clair")
    # Couverture nervurée en légère pente vers le chéneau arrière.
    with repere(m, versant((0, -3.1, h - 0.28), (0, 6.5, 0.16))):
        bac(m, -4.9, 4.9, 0, 6.5, 0, laque, 0.33, 0.04)
    p.boite((0, -3.27, h - 0.3), (9.88, 0.3, 0.02), "zinc")
    # Poteaux habillés, sur socle de béton, à travers l'îlot.
    for k, x in enumerate((-2.9, 2.9)):
        m.boite((x, 0, b / 2 + 0.14), (0.3, 0.3, b - 0.27), laque, 0.02)
        m.boite((x, 0, 0.14), (0.42, 0.42, 0.5), beton, 0.015)
        m.boite((x, 0, 1.62), (0.312, 0.312, 0.7), vert, 0.02)
        m.boite((x, 0, 2.0), (0.314, 0.314, 0.05), filet, 0.02)
        p.boite((x, 0, 0.62), (0.316, 0.316, 0.5), "jaune", 0.02)
        for z in (0.5, 0.74):
            p.boite((x, 0, z), (0.32, 0.32, 0.12), "noir", 0.02)
        p.boite((x, 0, b - 0.06), (0.5, 0.5, 0.12), "gris_clair", 0.01)
        for M in (AU(x, 0, 0), AU(x, 0, 0, 180)):      # numéro de piste en grand sur les quatre faces utiles
            with repere(m, M):
                lettres(m, "12"[k], 0.36, (0, 0.157, 1.62), lampe, relief=0.006, gras=0.05)
        for s in (-1, 1):
            for t in (-1, 1):
                p.cylindre((x + 0.18 * s, 0.18 * t, 0.4), 0.012, 0.03, "acier", 6)
        m.choc_boite((x, 0, 0.19), (0.42, 0.42, 0.4))
        m.choc_boite((x, 0, b / 2 + 0.2), (0.3, 0.3, b - 0.4))
        m.point(f"poteau_{'gauche' if x < 0 else 'droit'}", (x, 0, 0))
        with repere(m, AU(x, 0, 0, 90 if x < 0 else -90)):     # vers le dehors de la piste
            affiche(m, "consignes", (0, 0.158, 2.5), 0.29, finesse=768)
            salir(m, (0, 0.1505, 3.9), (0.28, 1.1), force=0.5)
        for a in (0, 180):
            salir(m, (x, 0.1505 if a == 0 else -0.1505, 3.9), (0.28, 1.1), a, force=0.5)
    descente(p, [(2.9, -0.19, b - 0.1), (2.9, -0.19, b - 0.2), (2.9, -0.19, 0.5), (2.9, -0.24, 0.42)], 0.035)
    # Enseignes : grandes sur les longs côtés, moyennes sur les petits ; hauteur libre sous le bandeau.
    for M, demi, y in ((AU(0, 0, 0), 5, 3.5), (AU(0, 0, 0, 180), 5, 3.5), (AU(0, 0, 0, 90), 3.5, 5.0), (AU(0, 0, 0, -90), 3.5, 5.0)):
        with repere(m, M):
            x = -demi + 1.75
            lettres(m, "LE COL", 0.46, (x, y, 5.265), vert, relief=0.04, finesse=3, gras=0.035)
            montagne(p, x + 1.62, y - 0.002, 5.03, 0.44, "vert_sombre", "jaune")
            lettres(m, "4,60 m", 0.12, (demi - 0.7, y + 0.022, b + 0.062), p.mat, "blanc", 0, gras=0.03)
            lettres(m, "STATION DU COL · 24 h / 24", 0.12, (0 if demi == 5 else 0.6, y + 0.022, b + 0.062), p.mat, "creme", 0, gras=0.03)
            salir(m, (0, y - 0.0005, 5.42), (2 * demi - 0.4, 0.38), force=0.3)
    m.point("ilot", (0, 0, 0))


@modele("ilot_pompes", "Îlot de béton 7,2 × 1,2 m à bordure peinte, avec deux arceaux ; places pour deux pompes et les poteaux de l'auvent")
def ilot_pompes(m):
    beton, p = m.matiere("beton"), Peint(m)
    H, R, L = 0.15, 0.6, 3.6

    def contour(r, cotes=8):
        return [(sx * (L - R) + r * math.cos(a), r * math.sin(a)) for sx, a0 in ((1, -90), (-1, 90))
                for a in (math.radians(a0 + 180 * k / cotes) for k in range(cotes + 1))]

    haut, chanfrein, bas = contour(0.42), contour(0.575), contour(0.6)
    o = m.extrude(haut, 0.35, beton, "xy", (0, 0, H - 0.35 + 0.004))
    uv_boite(o.data, beton.metres)
    # Bordure en éléments de 60 cm peints en jaune et noir : le contour est coupé tous les 60 cm.
    pts = [(Vector((*a, 0)), Vector((*b, 0)), Vector((*c, 0))) for a, b, c in zip(haut, chanfrein, bas)]
    fins = []
    for i, q in enumerate(pts):
        s = pts[(i + 1) % len(pts)]
        n = 10 if (s[2] - q[2]).length > 2 else 1
        fins += [tuple(a.lerp(b, k / n) for a, b in zip(q, s)) for k in range(n)]
    Z = Vector((0, 0, 1))
    compte = 0.0
    for i, q in enumerate(fins):
        s = fins[(i + 1) % len(fins)]
        prof = [(0, H), (1, H), (2, H - 0.025), (2, -0.2)]
        noir = int(compte / 0.6 + 0.01) % 2
        compte += (s[2] - q[2]).length
        teint(m.nappe([[(c[k] + Z * z, (0, 0)) for k, z in prof] for c in (q, s)][::-1], p.mat), "noir" if noir else "jaune")
    m.choc_boite((0, 0, H / 2 - 0.05), (2 * (L - R), 1.2, H + 0.1))
    for s in (-1, 1):
        m.choc_cylindre((s * (L - R), 0, H / 2 - 0.05), R, H + 0.1)
        # Arceau de protection en tube de 9 cm, en travers du bout.
        x = s * 3.33
        arc = [(x, -0.28, H - 0.02), (x, -0.28, 0.72)] + [(x, -0.18 - 0.1 * math.cos(a), 0.72 + 0.1 * math.sin(a)) for a in (math.pi / 6, math.pi / 3, math.pi / 2)]
        arc += [(a, -b, c) for a, b, c in arc[::-1]]
        p.tube(arc, 0.045, "jaune", 10)
        for y in (-0.28, 0.28):
            p.cylindre((x, y, H + 0.012), 0.085, 0.02, "jaune", 12)
            p.cylindre((x, y, 0.45), 0.047, 0.1, "noir", 10)
            m.choc_boite((x, y, 0.47), (0.08, 0.08, 0.66))
        m.choc_boite((x, 0, 0.82), (0.08, 0.56, 0.08))
        m.point(f"pompe_{'gauche' if s < 0 else 'droite'}", (1.25 * s, 0, H + 0.004))
        m.point(f"poteau_{'gauche' if s < 0 else 'droit'}", (2.9 * s, 0, 0))


@modele("pompe_essence", "Pompe à deux faces : écrans, quatre pistolets et flexibles")
def pompe_essence(m):
    p, lampe = Peint(m), lumineuse(m, (0.95, 1.0, 0.9))
    prix_ = m.matiere("plastique", (1.0, 0.80, 0.42), emission=(1.0, 0.74, 0.30))
    gomme = m.matiere("caoutchouc", traversable=True)  # flexibles : souples, on passe au travers
    p.boite((0, 0, 0.06), (1.12, 0.52, 0.12), "anthracite", 0.01)
    p.boite((0, 0, 0.8), (0.72, 0.42, 1.38), "blanc", 0.02)
    for x in (-0.46, 0.46):
        p.boite((x, 0, 0.92), (0.18, 0.4, 1.62), "vert_sombre", 0.02)
        p.boite((x, 0, 1.78), (0.1, 0.1, 0.12), "gris")
    p.boite((0, 0, 1.92), (1.14, 0.46, 0.3), "vert_sombre", 0.03)
    p.boite((0, 0, 1.6), (0.7, 0.36, 0.36), "gris_fonce")
    p.boite((0, 0, 1.775), (1.15, 0.47, 0.03), "jaune", 0.005)
    for M in (AU(0, 0, 0), AU(0, 0, 0, 180)):
        with repere(m, M):
            lettres(m, "LE COL", 0.16, (-0.16, 0.23, 1.925), lampe, relief=0.008, gras=0.035)
            montagne(p, 0.41, 0.229, 1.85, 0.15, "creme", "blanc", True)
            # Tête : afficheur incliné, clavier, fente de carte, reçu.
            p.boite((0, 0.2, 1.28), (0.64, 0.06, 0.38), "noir", 0.012)
            for z, t in ((1.39, "42.50"), (1.28, "24.02"), (1.17, "1.769")):
                p.boite((-0.02 + 0.02, 0.231, z), (0.4, 0.004, 0.085), "ecran")
                chiffres(m, t, 0.068, (0, 0.2355, z), prix_)
            for i in range(3):
                for j in range(4):
                    p.boite((-0.235 - 0.028 * i, 0.234, 1.16 + 0.03 * j), (0.021, 0.01, 0.022), "gris_clair")
            p.boite((-0.263, 0.232, 1.37), (0.08, 0.008, 0.06), "bleu_clair")
            p.boite((0.263, 0.232, 1.34), (0.09, 0.012, 0.1), "gris")
            p.boite((0.263, 0.239, 1.34), (0.065, 0.004, 0.008), "noir")
            p.boite((0.263, 0.232, 1.19), (0.09, 0.012, 0.04), "noir", 0.003)
            # Portillon bas : joints, serrure, aération, consignes.
            p.boite((0, 0.211, 0.58), (0.64, 0.012, 0.82), "creme", 0.004)
            for k in range(6):
                p.boite((0, 0.219, 0.26 + 0.03 * k), (0.46, 0.006, 0.011), "gris_fonce")
            p.cylindre((-0.27, 0.219, 0.6), 0.014, 0.01, "acier", 10, (90, 0, 0))
            for i, c in enumerate(("vert", "jaune")):
                p.boite((0.14 - 0.28 * i, 0.219, 0.82), (0.24, 0.006, 0.16), c)
                lettres(m, ("SP95", "DIESEL")[i], (0.07, 0.056)[i], (0.14 - 0.28 * i, 0.2265, 0.82), p.mat, "blanc" if i == 0 else "noir", 0)
            for s, c in ((-1, "jaune"), (1, "vert")):
                x = 0.46 * s
                # Berceau, pistolet pendu bec en bas, flexible du haut de la pompe au pistolet.
                p.boite((x, 0.2, 1.02), (0.13, 0.02, 0.5), "noir", 0.006)
                p.boite((x, 0.225, 0.86), (0.1, 0.05, 0.05), "gris_fonce", 0.006)
                p.boite((x, 0.255, 1.08), (0.045, 0.06, 0.2), c, 0.012, (12, 0, 0))
                p.tube([(x, 0.27, 1.17), (x, 0.275, 1.23), (x, 0.3, 1.28)], [0.02, 0.022, 0.018], "noir", 8)
                p.tube([(x, 0.24, 1.0), (x, 0.235, 0.92), (x, 0.225, 0.8), (x, 0.205, 0.72)], [0.016, 0.013, 0.012, 0.012], "acier", 8)
                p.tube([(x, 0.28, 1.17), (x, 0.325, 1.13), (x, 0.32, 1.03), (x, 0.265, 0.99)], 0.007, "noir", 5)
                pts = [(0.3, 1.28), (0.36, 1.31), (0.42, 1.24), (0.445, 1.05), (0.44, 0.78), (0.41, 0.52), (0.37, 0.4), (0.33, 0.42),
                       (0.31, 0.6), (0.305, 0.9), (0.3, 1.25), (0.29, 1.6), (0.27, 1.76), (0.21, 1.83)]
                m.tube([(x + s * (0.0 if i < 4 else min(0.1, 0.025 * (i - 3)) if i < 9 else 0.1 - 0.02 * max(0, i - 11)), y, z) for i, (y, z) in enumerate(pts)], 0.0125, gomme, 8)
                p.cylindre((x + s * 0.045, 0.22, 1.83), 0.022, 0.05, "acier", 8, (90, 0, 0))
            m.boite((0, 0.236, 1.752), (1.1, 0.006, 0.016), lampe)      # réglette sous la casquette
            salir(m, (0, 0.218, 0.45), (0.62, 0.52), quoi="pied", force=0.55)
    m.choc_boite((0, 0, 0.06), (1.12, 0.52, 0.12))
    m.choc_boite((0, 0, 0.8), (1.1, 0.44, 1.38))
    m.choc_boite((0, 0, 1.6), (1.1, 0.38, 0.34))
    m.choc_boite((0, 0, 1.91), (1.14, 0.46, 0.31))
    for x in (-0.46, 0.46):
        for s in (-1, 1):
            m.choc_boite((x, 0.24 * s, 1.03), (0.07, 0.1, 0.34))


@modele("totem_prix", "Totem de prix de 6,6 m, lisible des deux côtés à 40 m, afficheurs lumineux de 46 cm")
def totem_prix(m):
    p, beton = Peint(m), m.matiere("beton", taille=256)
    lampe, prix_ = lumineuse(m, (1.0, 0.95, 0.85)), m.matiere("plastique", (1.0, 0.80, 0.42), emission=(1.0, 0.74, 0.30))
    vert = m.matiere("laque", (0.028, 0.125, 0.075), emission=(0.008, 0.045, 0.027))
    noir = m.matiere("laque", (0.035, 0.037, 0.042), rugosite=0.3)
    L, H = 2.72, 6.55
    m.boite((0, 0, 0.0), (3.26, 0.9, 0.5), beton, 0.02)
    m.choc_boite((0, 0, 0.0), (3.26, 0.9, 0.5))
    for x in (-1.43, 1.43):
        p.boite((x, 0, H / 2 + 0.12), (0.14, 0.34, H - 0.24), "anthracite", 0.012)
        m.boite((x + math.copysign(0.0725, x), 0, H / 2 + 0.5), (0.006, 0.05, H - 1.4), lampe)     # liseré lumineux de chant
        for s in (-1, 1):
            for dx in (-0.07, 0.07):
                p.cylindre((x + dx, 0.25 * s, 0.262), 0.016, 0.03, "acier", 6)
        p.boite((x, 0, 0.262), (0.24, 0.62, 0.02), "anthracite")
    m.boite((0, 0, 5.72), (L, 0.3, 1.6), vert, 0.01)
    m.boite((0, 0, 4.89), (L, 0.31, 0.06), m.matiere("plastique", (1.0, 0.62, 0.08), emission=(1.0, 0.55, 0.06)))
    m.boite((0, 0, 3.0), (L, 0.24, 3.7), noir, 0.008)
    p.boite((0, 0, H + 0.0), (3.12, 0.42, 0.05), "anthracite", 0.008)
    p.boite((0, 0, 1.12), (L, 0.27, 0.05), "anthracite", 0.005)
    m.choc_boite((0, 0, 3.83), (3.0, 0.32, 5.4))
    for x in (-1.43, 1.43):
        m.choc_boite((x, 0, 0.72), (0.14, 0.34, 0.95))
    carbu = {"vert": (0.02, 0.24, 0.07), "bleu": (0.02, 0.10, 0.42), "jaune": (0.90, 0.46, 0.02), "bleu_clair": (0.05, 0.50, 0.62)}
    carbu = {k: m.matiere("laque", c, emission=tuple(v * 0.55 for v in c)) for k, c in carbu.items()}
    for M in (AU(0, 0, 0), AU(0, 0, 0, 180)):
        with repere(m, M):
            montagne(p, 0.05, 0.148, 5.62, 0.82, "creme", "blanc", True)
            lettres(m, "LE COL", 0.46, (0, 0.15, 5.27), lampe, relief=0.03, finesse=3, gras=0.035)
            for k, (nom, prix, c) in enumerate((("SP95", "1.769", "vert"), ("SP98", "1.849", "bleu"), ("DIESEL", "1.679", "jaune"), ("ÉLEC", "0.390", "bleu_clair"))):
                z = 4.42 - 0.86 * k
                m.boite((0.85, 0.124, z), (0.96, 0.016, 0.74), carbu[c], 0.004)      # pastille du carburant, à gauche du lecteur
                lettres(m, nom, 0.30, (0.85, 0.137, z + 0.05), lampe if c != "jaune" else p.mat,
                        None if c != "jaune" else "noir", 0.004 if c != "jaune" else 0, gras=0.05, etroit=0.92 if len(nom) < 6 else 0.66)
                lettres(m, "€ / L" if k < 3 else "€ / kWh", 0.095, (0.85, 0.137, z - 0.26), p.mat, "noir" if c == "jaune" else "blanc", 0, gras=0.03)
                chiffres(m, prix, 0.5, (-0.51, 0.1235, z), prix_, 0.16)
            salir(m, (0, 0.1505, 6.1), (2.2, 0.8), force=0.35)


@modele("gonfleur", "Borne de gonflage : manomètre, flexible enroulé et bac à eau")
def gonfleur(m):
    p, gomme, lampe = Peint(m), m.matiere("caoutchouc"), lumineuse(m, (0.6, 0.9, 1.0))
    m.boite((0, 0, 0.0), (0.7, 0.6, 0.2), m.matiere("beton", taille=256), 0.015)
    p.boite((0, 0, 0.75), (0.42, 0.32, 1.32), "bleu", 0.025)
    p.boite((0, 0, 1.5), (0.44, 0.34, 0.2), "blanc", 0.03)
    for s in (-1, 1):
        with repere(m, AU(0, 0, 0, 0 if s > 0 else 180)):
            lettres(m, "AIR", 0.145, (0, 0.17, 1.5), p.mat, "bleu", 0.006, gras=0.05)
    p.tour([(0.105, 0), (0.115, 0.02), (0.115, 0.035), (0.1, 0.045), (0.098, 0.036), (0.001, 0.036)], (0, 0.15, 1.22), "acier", 20, (-90, 0, 0))
    p.cylindre((0, 0.188, 1.22), 0.097, 0.002, "blanc", 20, (90, 0, 0))
    for k in range(9):
        a = math.radians(-120 + 30 * k)
        p.boite((0.078 * math.sin(a), 0.1905, 1.22 + 0.078 * math.cos(a)), (0.005, 0.002, 0.022), "noir", 0, (0, math.degrees(a), 0))
    p.boite((0.02, 0.192, 1.235), (0.007, 0.002, 0.075), "rouge", 0, (0, 35, 0))
    p.boite((0, 0.163, 1.01), (0.24, 0.012, 0.09), "ecran", 0.003)
    chiffres(m, "2.4", 0.065, (0, 0.1705, 1.01), lampe)
    for x, c in ((-0.07, "vert"), (0.0, "rouge"), (0.07, "gris_clair")):
        p.cylindre((x, 0.165, 0.9), 0.018, 0.016, c, 10, (90, 0, 0))
    # Flexible lové sur son support.
    p.cylindre((0, 0.2, 0.58), 0.09, 0.1, "gris_fonce", 14, (90, 0, 0))
    boucle = [((0.13 + 0.012 * math.sin(k * 1.3)) * math.cos(TAU * k / 14), 0.185 + 0.0045 * k * 0.4, 0.55 + (0.15 + 0.01 * math.sin(k)) * math.sin(TAU * k / 14)) for k in range(43)]
    m.tube(boucle + [(0.17, 0.27, 0.62), (0.2, 0.24, 0.72), (0.235, 0.1, 0.84)], 0.011, gomme, 6)
    p.boite((0.235, 0.06, 0.9), (0.035, 0.05, 0.16), "noir", 0.008)
    p.tube([(0.235, 0.06, 0.98), (0.235, 0.07, 1.05), (0.235, 0.1, 1.08)], 0.008, "laiton", 6)
    m.choc_boite((0, 0, 0.0), (0.7, 0.6, 0.2))
    m.choc_boite((0, 0, 0.85), (0.44, 0.34, 1.5))
    m.choc_boite((0, 0.2, 0.55), (0.24, 0.08, 0.28))


@modele("bouteilles_gaz", "Casier grillagé de bouteilles de gaz")
def bouteilles_gaz(m):
    p = Peint(m)
    l, d, h = 1.6, 0.62, 1.75
    p.boite((0, 0, 0.06), (l, d, 0.05), "gris", 0.006)
    p.boite((0, 0, 0.89), (l - 0.06, d - 0.06, 0.03), "gris")
    p.boite((0, 0, h), (l + 0.1, d + 0.1, 0.035), "vert_sombre", 0.006, (-3, 0, 0))
    p.boite((0, -d / 2 + 0.015, h / 2), (l, 0.012, h - 0.1), "vert_sombre")
    for x in (-l / 2 + 0.025, 0, l / 2 - 0.025):
        for y in (-d / 2 + 0.025, d / 2 - 0.025):
            p.boite((x, y, h / 2), (0.05, 0.05, h), "vert_sombre", 0.004)
    for z in (0.12, 0.87, h - 0.08):
        p.boite((0, d / 2 - 0.025, z), (l - 0.05, 0.035, 0.035), "vert_sombre")
        for s in (-1, 1):
            p.boite((s * (l / 2 - 0.025), 0, z), (0.035, d - 0.05, 0.035), "vert_sombre")
    for k in range(1, 13):
        p.boite((-l / 2 + l * k / 13, d / 2 - 0.02, h / 2 + 0.02), (0.009, 0.009, h - 0.2), "gris_clair")
    for s in (-1, 1):
        for k in range(1, 5):
            p.boite((s * (l / 2 - 0.02), -d / 2 + d * k / 5, h / 2 + 0.02), (0.009, 0.009, h - 0.2), "gris_clair")
    p.boite((0.06, d / 2 + 0.012, 0.95), (0.05, 0.03, 0.07), "laiton", 0.004)
    for j, z in enumerate((0.085, 0.905)):
        for i in range(4):
            x = -0.585 + 0.39 * i
            if (i, j) == (2, 1):
                continue
            c = ("orange", "bleu", "orange", "gris_clair")[(i + j) % 4]
            p.tour([(0.12, 0), (0.15, 0.03), (0.152, 0.4), (0.13, 0.49), (0.06, 0.54)], (x, 0.02, z), c, 12)
            p.tour([(0.1, 0.5), (0.1, 0.62), (0.092, 0.62), (0.092, 0.5)], (x, 0.02, z), c, 10)
            p.cylindre((x, 0.02, z + 0.56), 0.018, 0.07, "laiton", 6)
    p.boite((-0.4, d / 2 + 0.004, 1.35), (0.55, 0.012, 0.22), "blanc", 0.003)
    lettres(m, "GAZ", 0.17, (-0.4, d / 2 + 0.01, 1.35), p.mat, "rouge", 0.004, gras=0.05)
    m.choc_boite((0, 0, h / 2 + 0.01), (l, d, h))


@modele("distributeur_glace", "Bac à glaçons réfrigéré à deux portes, enseigne « GLACE »")
def distributeur_glace(m):
    p, lampe = Peint(m), lumineuse(m, (0.8, 0.93, 1.0))
    l, d, h = 1.5, 0.78, 1.98
    p.boite((0, 0, 0.07), (l - 0.08, d - 0.1, 0.14), "noir")
    p.boite((0, 0, 0.8), (l, d, 1.36), "blanc", 0.02)
    p.boite((0, -0.02, h - 0.25), (l, d - 0.04, 0.5), "bleu", 0.02)
    p.boite((0, d / 2 - 0.035, h - 0.25), (l - 0.12, 0.012, 0.38), "bleu_sombre", 0.004)
    lettres(m, "GLACE", 0.26, (-0.15, d / 2 - 0.03, h - 0.25), lampe, relief=0.01, finesse=3, gras=0.035)
    for k in range(3):  # flocon
        p.boite((0.54, d / 2 - 0.025, h - 0.25), (0.022, 0.012 + 0.002 * k, 0.27), "blanc", 0, (0, 60 * k, 0))
    for k in range(6):
        a = math.radians(60 * k)
        for s in (-1, 1):
            q = Vector((0.54 + 0.085 * math.sin(a), 0, h - 0.25 + 0.085 * math.cos(a)))
            b = a + s * 0.8
            p.poutre((q.x, d / 2 - 0.02, q.z), (q.x + 0.05 * math.sin(b), d / 2 - 0.02, q.z + 0.05 * math.cos(b)), 0.014, 0.014, "blanc")
    for s in (-1, 1):
        p.boite((0.37 * s, d / 2 + 0.018, 0.82), (0.7, 0.035, 1.22), "blanc", 0.012)
        p.boite((0.07 * s, d / 2 + 0.055, 0.95), (0.03, 0.045, 0.3), "acier", 0.008)
        for z in (0.4, 1.25):
            p.boite((0.71 * s, d / 2 + 0.03, z), (0.05, 0.03, 0.09), "gris", 0.004)
        p.boite((0.37 * s, d / 2 + 0.037, 1.1), (0.4, 0.004, 0.34), "bleu_clair")
        for i, (x, z) in enumerate(((-0.08, 1.03), (0.05, 1.04), (-0.01, 1.14), (0.1, 1.13), (-0.12, 1.13))):  # glaçons
            p.boite((0.37 * s + x, d / 2 + 0.04, z), (0.085, 0.006, 0.085), "blanc", 0, (0, 20 * i - 30, 0))
    for k in range(5):
        p.boite((0, d / 2 - 0.045, 0.035 + 0.02 * k), (l - 0.3, 0.02, 0.008), "gris")
    m.choc_boite((0, 0.01, 0.81), (l, d + 0.03, 1.34))
    m.choc_boite((0, -0.02, h - 0.26), (l, d - 0.04, 0.52))
    m.choc_boite((0, 0, 0.1), (l - 0.08, d - 0.1, 0.2))


# --- Garage ---
@modele("garage", "Atelier de montagne 14 × 10 m : une porte sectionnelle ouverte, une fermée, charpente métallique visible")
def garage(m):
    enduit, beton, bardage = m.matiere("enduit_use"), m.matiere("beton"), m.matiere("laque", (0.10, 0.21, 0.19), rugosite=0.8)
    toiture = m.matiere("laque", (0.20, 0.21, 0.225), rugosite=0.75)
    verre, lampe, p = m.matiere("verre", (0.72, 0.85, 0.88), opacite=0.25), lumineuse(m, (1.0, 0.98, 0.92)), Peint(m)
    E, F, S, t = 4.25, 5.79, 0.02, 0.22  # égout, faîte, sol, pente
    toit = lambda x: E + (7 - abs(x)) * t

    # Dalle, petites rampes devant les portes, bandes jaunes.
    pave(m, (-6.82, -4.82, -0.3), (6.82, 4.82, S), beton)
    m.choc_boite((0, 0, S - 0.15), (14, 10, 0.3))
    for a, b in ((-6.1, -2.5), (-1.5, 2.1), (3.5, 4.5)):
        o = m.extrude([(4.8, -0.2), (5.35, -0.2), (5.35, 0.0), (5.0, S), (4.8, S)], b - a, beton, "yz", (a, 0, 0))
        uv_boite(o.data, beton.metres)
    for x in (-5.95, -2.65):
        p.boite((x, 0.2, S + 0.002), (0.08, 8.6, 0.004), "jaune")
    p.boite((-4.3, -4.06, S + 0.002), (3.22, 0.08, 0.004), "jaune")

    # Murs : maçonnerie enduite sur 1,2 m, bardage nervuré au-dessus. X court le long du mur.
    ouverte, fermee, service = (-6.1, -2.5, -1, 3.22), (-1.5, 2.1, -1, 3.22), (3.5, 4.5, -1, 2.15)
    baie = (5.15, 6.55, 1.2, 2.3)
    pans = [(AU(0, 0, 0), 7, 5.0, [ouverte, fermee, service, baie]), (AU(0, 0, 0, 180), 7, 5.0, [(-4.7, -3.7, -1, 2.15), (-1.6, 1.4, 1.2, 2.3)]),
            (AU(0, 0, 0, -90), 4.8, 7.0, [(-3.6, -1.0, 1.2, 2.3), (1.0, 3.6, 1.2, 2.3)]),
            (AU(0, 0, 0, 90), 4.8, 7.0, [(-3.6, -1.0, 1.2, 2.3), (1.0, 3.6, 1.2, 2.3)])]
    for M, demi, y, trous in pans:
        with repere(m, M):
            large = demi == 7
            mur(m, -demi, demi, -0.35, 1.2, y - 0.2, y, enduit, trous)
            mur(m, -demi, demi, 1.2, E, y - 0.1, y - 0.03, None, trous)
            no = len(m.objets)  # doublage clair à l'intérieur
            mur(m, -demi, demi, 1.21, E - 0.04, y - 0.115, y - 0.1, p.mat, trous, choc=False)
            teint(m.objets[no], "gris_clair")
            fini = y - 0.09
            dessus = toit if large else E - 0.02
            # Bardage entre les baies, puis au-dessus de chacune.
            d = 6.96 if large else 4.96
            bords = sorted(trous)
            x = -d
            for a, b, _, z1 in bords + [(d, d, 0, 0)]:
                if a - x > 0.02:
                    bac(m, x, a, 1.2, dessus, fini, bardage, coupes=(0.0,) if x < 0 < a else ())
                if b > a:
                    bac(m, a, b, z1, dessus, fini, bardage, coupes=(0.0,) if a < 0 < b else ())
                    # Encadrement en tôle pliée.
                    bas = 1.2 if z1 == 2.3 else 0.03
                    for q in (a, b):
                        p.boite((q, y - 0.05, (bas + z1) / 2), (0.09, 0.16, z1 - bas), "anthracite")
                    p.boite(((a + b) / 2, y - 0.05, z1 + 0.04), (b - a + 0.18, 0.18, 0.09), "anthracite")
                    if z1 == 2.3:
                        p.boite(((a + b) / 2, y - 0.07, 1.215), (b - a + 0.2, 0.3, 0.035), "gris_clair")
                        chassis(p, a + 0.04, b - 0.04, 1.23, 2.29, y - 0.09, "gris_fonce", verre, 4 if b - a > 2 else 2, (1.94,), 0.045, 0.05, 0.03)
                x = b
            # Bavette entre maçonnerie et bardage.
            q = -demi
            for a, b in [(a, b) for a, b, z0, _ in bords if z0 < 1.2] + [(demi, demi)]:
                if a - q > 0.02:
                    p.extrude([(y - 0.09, 1.2), (y + 0.025, 1.18), (y + 0.025, 1.195), (y - 0.09, 1.235)], a - q, "gris_clair", "yz", (q, 0, 0))
                q = b
            for s in (-1, 1):  # cornières d'angle
                if large:
                    p.boite((s * 6.975, y - 0.05, (1.2 + E) / 2), (0.1, 0.13, E - 1.2), "anthracite")
    # Triangles des pignons.
    for y in (4.935, -4.935):
        m.choc_convexe([(x, y + e, z) for e in (-0.03, 0.03) for x, z in ((-7, E), (7, E), (0, F))])
    # Lisses intérieures qui portent le bardage.
    for z in (2.42, 3.4):
        for s in (-1, 1):
            p.boite((s * 6.84, 0, z), (0.07, 9.6, 0.1), "gris")
        p.boite((0, -4.84, z), (13.6, 0.07, 0.1), "gris")

    # Portes de service fermées (avant et arrière).
    for M, a in ((AU(0, 0, 0), 3.5), (AU(0, 0, 0, 180), -4.7)):
        with repere(m, M):
            p.boite((a + 0.5, 4.88, 1.09), (0.94, 0.05, 2.12), "gris_clair", 0.005)
            m.choc_boite((a + 0.5, 4.88, 1.09), (0.94, 0.05, 2.12))
            m.maille([(a + 0.3, 4.908, 1.3), (a + 0.3, 4.908, 1.9), (a + 0.7, 4.908, 1.9), (a + 0.7, 4.908, 1.3)], [(0, 1, 2, 3)], verre)
            p.boite((a + 0.5, 4.906, 1.6), (0.46, 0.012, 0.66), "gris_fonce")
            for s in (-1, 1):
                p.boite((a + 0.14, 4.88 + s * 0.06, 1.05), (0.13, 0.025, 0.025), "acier", 0.004)

    # Porte fermée : cinq panneaux rainurés, hublots, joint bas.
    for k in range(5):
        z = S + 0.01 + 0.64 * k
        p.boite((0.3, 4.76, z + 0.318), (3.64, 0.045, 0.632), "blanc", 0.008)
        if k == 3:
            for i in range(4):
                x = -1.05 + 0.9 * i
                p.boite((x, 4.784, z + 0.32), (0.66, 0.02, 0.36), "gris_fonce", 0.006)
                p.boite((x, 4.794, z + 0.32), (0.58, 0.008, 0.28), "ecran")
        else:
            p.boite((0.3, 4.783, z + 0.32), (3.6, 0.01, 0.02), "gris_clair")
    p.boite((0.3, 4.76, S + 0.02), (3.64, 0.05, 0.04), "noir")
    p.boite((0.3, 4.735, 1.61), (3.6, 0.012, 3.18), "gris_clair")  # ferme les joints à la lumière
    p.boite((0.3, 4.8, 0.75), (0.16, 0.03, 0.03), "noir")
    m.choc_boite((0.3, 4.76, 1.62), (3.64, 0.05, 3.2))
    # Porte ouverte : ses panneaux dorment à plat sous la charpente.
    for k in range(5):
        p.boite((-4.3, 4.3 - 0.64 * k, 3.42), (3.6, 0.632, 0.045), "blanc", 0.008)
    m.choc_boite((-4.3, 3.02, 3.42), (3.6, 3.19, 0.05))
    for cx in (-4.3, 0.3):
        for s in (-1, 1):
            x = cx + 1.86 * s
            m.choc_boite((x, 4.735, 1.56), (0.06, 0.07, 3.08))
            p.tube([(x, 4.72, S), (x, 4.72, 3.1), (x, 4.66, 3.27), (x, 4.52, 3.38), (x, 4.36, 3.42), (x, 1.3, 3.42)], 0.028, "zinc", 4)
            for y in (1.5, 3.2):
                p.boite((x, y, 3.72), (0.03, 0.03, 0.6), "zinc")
        p.cylindre((cx, 4.7, 3.62), 0.018, 3.8, "acier", 8, (0, 90, 0))
        for s in (-1, 1):
            p.cylindre((cx + s * 0.6, 4.7, 3.62), 0.045, 0.8, "gris_fonce", 10, (0, 90, 0))
            p.cylindre((cx + s * 1.82, 4.7, 3.62), 0.09, 0.05, "zinc", 12, (0, 90, 0))
        p.boite((cx, 2.2, 3.72), (0.22, 0.36, 0.16), "anthracite", 0.01)

    # Charpente : quatre portiques, fermes en treillis, pannes.
    i_prof = [(-0.05, -0.1), (0.05, -0.1), (0.05, -0.088), (0.006, -0.088), (0.006, 0.088), (0.05, 0.088), (0.05, 0.1), (-0.05, 0.1),
              (-0.05, 0.088), (-0.006, 0.088), (-0.006, -0.088), (-0.05, -0.088)]
    couleur, bas = "rouge_sombre", 4.06
    haut = lambda x: toit(x) - 0.17
    for y in (-4.66, -1.55, 1.55, 4.55):
        for s in (-1, 1):
            p.extrude([(b, a) for a, b in i_prof], 4.05, couleur, "xy", (s * 6.68, y, S))
            p.boite((s * 6.68, y, S + 0.01), (0.3, 0.2, 0.02), couleur)
            m.choc_boite((s * 6.68, y, 2.03), (0.2, 0.1, 4.05))
            p.poutre((s * 6.8, y, haut(6.8)), (0, y, haut(0)), 0.1, 0.1, couleur)
            noeuds = [6.6, 4.4, 2.2, 0.0]
            for a, b in zip(noeuds, noeuds[1:]):
                p.poutre((s * a, y, bas), (s * b, y, haut(b)), 0.05, 0.05, couleur)
                if b:
                    p.poutre((s * b, y, bas), (s * b, y, haut(b)), 0.05, 0.05, couleur)
        p.boite((0, y, bas), (13.4, 0.09, 0.09), couleur)
        p.boite((0, y, (bas + haut(0)) / 2), (0.05, 0.05, haut(0) - bas), couleur)
        m.choc_boite((0, y, bas), (13.4, 0.09, 0.09))
    for s in (-1, 1):
        for k in range(6):
            x = 6.75 - 1.32 * k
            p.boite((s * x, 0, toit(x) - 0.065), (0.06, 9.8, 0.12), "gris")

    # Toit nervuré, rives, faîtière, gouttières.
    pente = Vector((7, 0, 7 * t)).length / 7
    for s in (-1, 1):
        with repere(m, versant((7.45 * s, 0, toit(7.45)), (-7.45 * s, 0, 7.45 * t))):
            bac(m, -5.35, 5.35, 0, 7.45 * pente, 0, toiture, 0.25, 0.04)
            m.choc_boite((0, 0.02, 7.45 * pente / 2), (10.7, 0.05, 7.45 * pente))
            for x in (-5.35, 5.35):
                p.boite((x, -0.03, 7.45 * pente / 2), (0.03, 0.2, 7.45 * pente), "anthracite")
        gouttiere(m, (7.53 * s, -5.35, toit(7.45) - 0.01), (7.53 * s, 5.35, toit(7.45) - 0.03), 0.075, p.mat)
        y = 4.72
        descente(p, [(7.53 * s, y, toit(7.45) - 0.09), (7.53 * s, y, 3.95), (7.09 * s, y, 3.7), (7.09 * s, y, 0.2), (7.2 * s, y, 0.07)], 0.045)
        m.choc_boite((7.09 * s, y, 1.9), (0.09, 0.09, 3.6))
    teint(m.nappe([[(Vector((x, y, F + z)), (0, 0)) for y in (5.37, -5.37)] for x, z in ((-0.25, 0.0), (-0.06, 0.085), (0.06, 0.085), (0.25, 0.0))], p.mat), "anthracite")
    p.cylindre((3.2, -2.0, toit(3.2) + 0.2), 0.16, 0.5, "zinc", 14)  # extraction
    p.cylindre((3.2, -2.0, toit(3.2) + 0.5), 0.26, 0.1, "zinc", 14, haut=0.05)

    # Enseigne sur la façade.
    m.boite((-2.0, 5.0, 3.86), (6.0, 0.05, 0.78), m.matiere("laque", (0.92, 0.87, 0.74), emission=(0.07, 0.062, 0.045)), 0.006)
    p.boite((-2.0, 5.02, 3.51), (6.0, 0.02, 0.06), "rouge")
    for s in (-1, 1):
        p.boite((-2.0, 5.005, 3.86 + 0.395 * s), (6.06, 0.08, 0.03), "anthracite", 0.004)
    lettres(m, "GARAGE DU COL", 0.43, (-2.36, 5.025, 3.89), p.mat, "vert_sombre", 0.035, 3, gras=0.035)
    montagne(p, 0.5, 5.022, 3.66, 0.48, "vert_sombre", "creme")
    m.choc_boite((-2.0, 5.0, 3.86), (6.06, 0.08, 0.82))
    for x in (-4.3, 0.3):  # lampes d'enseigne en col de cygne
        p.tube([(x, 4.97, 4.35), (x, 5.2, 4.5), (x, 5.42, 4.46), (x, 5.48, 4.36)], 0.014, "anthracite", 6)
        p.cylindre((x, 5.5, 4.3), 0.13, 0.12, "vert_sombre", 14, (-20, 0, 0), haut=0.04)
        m.cylindre((x, 5.48, 4.245), 0.07, 0.03, lampe, 10, rot=(-20, 0, 0))
        m.lumiere(f"facade_{x}", (x, 5.55, 4.12), kind="spot", lumens=1300, angle=120, blend=0.6, color=[1.0, 0.86, 0.66], range=12,
                  direction=[0, -1, 0.5], shadows=False)

    # Tubes fluorescents doubles, suspendus aux fermes.
    for x in (-4.3, 0.3, 4.6):
        for y in (-3.1, 0.0, 3.0):
            if x == -4.3 and y == 3.0:
                continue
            p.boite((x, y, 3.93), (0.2, 1.56, 0.05), "blanc", 0.006)
            for d in (-0.055, 0.055):
                m.cylindre((x + d, y, 3.885), 0.016, 1.5, lampe, 6, rot=(90, 0, 0))
            for d in (-0.6, 0.6):
                p.boite((x, y + d, 4.1), (0.008, 0.008, 0.3), "acier")
            if y != 0.0 or x == -4.3:
                m.lumiere(f"tube_{x}_{y}", (x, y, 3.86), kind="tube", lumens=5200, color=[1.0, 0.97, 0.9], size=[1.5, 0.05],
                          direction=[0, 0, 1], visible=False, shadows=False)

    # Armoire électrique, gaine, aérotherme, extincteur.
    p.boite((2.8, 4.7, 1.55), (0.42, 0.18, 0.62), "gris_clair", 0.008)
    p.boite((2.8, 4.6, 1.55), (0.36, 0.012, 0.5), "gris")
    p.boite((2.8, 4.75, 2.9), (0.06, 0.06, 2.1), "gris_clair")
    m.choc_boite((2.8, 4.7, 1.55), (0.42, 0.2, 0.62))
    p.boite((5.9, -4.2, 3.45), (0.7, 0.45, 0.62), "gris_clair", 0.015)
    p.cylindre((5.9, -3.965, 3.45), 0.24, 0.03, "noir", 18, (90, 0, 0))
    for k in range(5):
        p.boite((5.9, -3.945, 3.25 + 0.1 * k), (0.6, 0.02, 0.012), "gris")
    for x in (5.62, 6.18):
        p.boite((x, -4.2, 3.9), (0.025, 0.025, 0.35), "acier")
    p.tour([(0.07, 0), (0.075, 0.02), (0.075, 0.42), (0.03, 0.5), (0.02, 0.56)], (3.2, 4.7, 0.95), "rouge", 12)
    p.tube([(3.2, 4.65, 1.48), (3.12, 4.62, 1.42), (3.11, 4.62, 1.1)], 0.01, "noir", 5)
    m.choc_cylindre((3.2, 4.7, 1.2), 0.075, 0.5)

    m.point("porte_ouverte", (-4.3, 5.0, S))
    m.point("place_voiture", (-4.3, 0.3, S))
    for nom, q in {"pont": (0.3, -0.6, S), "etabli": (-4.3, -4.42, S), "servante": (-1.95, -3.2, S), "compresseur": (2.7, -4.3, S), "fut_1": (5.35, -4.35, S),
                   "fut_2": (6.1, -4.2, S), "rayonnage_1": (6.28, -2.6, S), "rayonnage_2": (6.28, 0.0, S), "pneus_1": (6.1, 2.6, S),
                   "pneus_2": (5.35, 3.6, S), "cric": (3.3, 1.2, S), "caisse_1": (4.4, -1.2, S)}.items():
        m.point(nom, q)


@modele("pont_elevateur", "Pont élévateur à deux colonnes, bras levés à 1,55 m ; point « voiture » au-dessus des tampons",
        tolerance=0.12)  # l'intérieur du U des colonnes n'est pas creusé
def pont_elevateur(m):
    p = Peint(m)
    h, x0, zb = 2.85, 1.5, 1.48
    p.boite((0, 0, 0.012), (3.0, 0.3, 0.024), "gris_fonce")
    for s in (-1, 1):
        x = x0 * s
        # Colonne en U ouverte vers l'intérieur, chariot et vis.
        p.extrude([(0.13 * s, -0.17), (0.13 * s, 0.17), (-0.13 * s, 0.17), (-0.13 * s, 0.11), (-0.115 * s, 0.11), (-0.115 * s, 0.155), (0.115 * s, 0.155),
                   (0.115 * s, -0.155), (-0.115 * s, -0.155), (-0.115 * s, -0.11), (-0.13 * s, -0.11), (-0.13 * s, -0.17)], h, "bleu", "xy", (x, 0, 0.02))
        p.boite((x + 0.03 * s, 0, 0.016), (0.5, 0.6, 0.032), "bleu", 0.004)
        for a in (-0.2, 0.2):
            for b in (-0.24, 0.24):
                p.cylindre((x + 0.03 * s + a, b, 0.045), 0.016, 0.03, "acier", 6)
        for y in (-0.23, 0.23):
            p.extrude([(0.0, 0.03), (0.09, 0.03), (0.0, 0.3)], 0.012, "bleu", "yz", (x - 0.006, 0.17 if y > 0 else -0.17, 0), (0, 0, 0 if y > 0 else 180))
        p.boite((x, 0, h + 0.03), (0.32, 0.4, 0.03), "bleu", 0.005)
        p.cylindre((x + 0.03 * s, 0, h / 2), 0.025, h - 0.1, "acier", 8)
        p.boite((x - 0.03 * s, 0, zb + 0.12), (0.2, 0.28, 0.75), "jaune", 0.01)
        p.boite((x - 0.17 * s, 0, zb), (0.14, 0.42, 0.13), "jaune", 0.008)
        m.choc_boite((x, 0, h / 2 + 0.03), (0.28, 0.36, h))
        m.choc_boite((x - 0.17 * s, 0, zb), (0.14, 0.42, 0.13))
        for y, l in ((0.95, 0.95), (-0.95, 0.95)):
            a, b = Vector((x - 0.17 * s, math.copysign(0.15, y), zb)), Vector((0.62 * s, y, zb))
            c = a.lerp(b, 0.55)
            p.poutre(a, c, 0.12, 0.1, "jaune", 0.004)
            p.poutre(a.lerp(b, 0.45), b, 0.08, 0.07, "jaune", 0.004)
            p.cylindre(a, 0.075, 0.15, "gris_fonce", 12)
            p.cylindre(b + Vector((0, 0, 0.05)), 0.035, 0.1, "acier", 10)
            p.cylindre(b + Vector((0, 0, 0.11)), 0.065, 0.035, "noir", 14, biseau=0.006)
            m.choc_poutre(a, b, 0.11, 0.1)
            m.choc_cylindre(b + Vector((0, 0, 0.06)), 0.06, 0.13)
    # Moteur et boîtier de commande sur une colonne.
    p.boite((x0 + 0.03, 0.24, 1.45), (0.24, 0.14, 0.36), "gris_clair", 0.01)
    for z, c in ((1.55, "vert"), (1.45, "noir"), (1.35, "rouge")):
        p.cylindre((x0 + 0.03, 0.318, z), 0.022, 0.02, c, 10, (90, 0, 0))
    p.cylindre((x0 + 0.24, 0, 2.45), 0.095, 0.38, "gris_fonce", 14, biseau=0.01)
    p.boite((x0 + 0.18, 0, 2.18), (0.16, 0.2, 0.2), "gris", 0.01)
    p.tube([(x0 + 0.2, 0.1, 2.15), (x0 + 0.2, 0.2, 2.0), (x0 + 0.12, 0.24, 1.75), (x0 + 0.05, 0.24, 1.62)], 0.012, "noir", 6)
    m.choc_boite((x0 + 0.03, 0.24, 1.45), (0.24, 0.16, 0.36))
    m.choc_boite((x0 + 0.22, 0, 2.37), (0.22, 0.19, 0.54))
    m.point("voiture", (0, 0, zb + 0.13))


def _cle(p, x, z, l, y, couleur="acier"):
    """Clé plate pendue au panneau, tête en haut."""
    e = l * 0.09
    q = [(-0.4 * e, 0.0), (0.4 * e, 0.0), (0.4 * e, l * 0.82), (1.05 * e, l * 0.88), (1.0 * e, l), (0.42 * e, l), (0.42 * e, l * 0.92), (-0.42 * e, l * 0.92),
         (-0.42 * e, l), (-1.0 * e, l), (-1.05 * e, l * 0.88), (-0.4 * e, l * 0.82)]
    p.extrude([(x + a, z + b) for a, b in q], 0.008, couleur, "xz", (0, y + 0.008, 0))


@modele("etabli", "Établi d'atelier 2 m : étau, boîte à outils et panneau d'outils")
def etabli(m):
    bois_, p = m.matiere("poutre"), Peint(m)
    l, d, h = 2.0, 0.7, 0.9
    m.boite((0, 0, h - 0.03), (l, d, 0.06), bois_, 0.006, uv="x")
    for x in (-l / 2 + 0.06, l / 2 - 0.06):
        for y in (-d / 2 + 0.06, d / 2 - 0.06):
            p.boite((x, y, (h - 0.06) / 2), (0.06, 0.06, h - 0.06), "bleu_gris", 0.004)
        p.boite((x, 0, 0.18), (0.04, d - 0.18, 0.05), "bleu_gris")
    p.boite((0, -d / 2 + 0.06, h - 0.1), (l - 0.18, 0.04, 0.08), "bleu_gris")
    p.boite((0, d / 2 - 0.06, h - 0.1), (l - 0.18, 0.04, 0.08), "bleu_gris")
    m.boite((-0.2, 0, 0.215), (l - 0.6, d - 0.14, 0.025), bois_, 0, uv="x")
    # Caisson à tiroirs à droite.
    p.boite((-0.68, 0.0, 0.56), (0.42, d - 0.12, 0.54), "bleu_gris", 0.006)
    for k in range(3):
        p.boite((-0.68, d / 2 - 0.055, 0.4 + 0.165 * k), (0.38, 0.02, 0.15), "gris_clair", 0.005)
        p.boite((-0.68, d / 2 - 0.035, 0.44 + 0.165 * k), (0.16, 0.022, 0.02), "gris_fonce", 0.004)
    m.choc_boite((-0.68, 0, 0.56), (0.42, d - 0.1, 0.54))
    m.choc_boite((0, 0, h - 0.03), (l, d, 0.06))
    for x in (-l / 2 + 0.06, l / 2 - 0.06):
        for y in (-d / 2 + 0.06, d / 2 - 0.06):
            m.choc_boite((x, y, 0.42), (0.07, 0.07, 0.84))
    m.choc_boite((-0.2, 0, 0.215), (l - 0.6, d - 0.14, 0.03))
    p.boite((0.1, 0.02, 0.32), (0.42, 0.3, 0.18), "rouge", 0.012)
    p.cylindre((0.5, 0, 0.35), 0.1, 0.24, "gris_fonce", 14)
    # Panneau perforé et ses outils.
    y = -d / 2 + 0.03
    p.boite((0, y, 1.45), (l, 0.025, 1.0), "gris_clair", 0.004)
    for z in (0.96, 1.94):
        p.boite((0, y + 0.004, z), (l + 0.02, 0.045, 0.03), "bleu_gris")
    m.choc_boite((0, y + 0.01, 1.44), (l, 0.05, 1.02))
    y += 0.014
    for k in range(8):
        _cle(p, 0.86 - 0.075 * k, 1.5, 0.32 - 0.022 * k, y)
        p.boite((0.86 - 0.075 * k, y + 0.012, 1.5 + (0.32 - 0.022 * k) * 0.8), (0.02, 0.025, 0.008), "gris_fonce")
    for k, c in enumerate(("rouge", "jaune", "rouge", "bleu", "bleu", "vert")):
        x = 0.84 - 0.07 * k
        p.cylindre((x, y + 0.02, 1.36), 0.015, 0.1, c, 8)
        p.cylindre((x, y + 0.02, 1.25), 0.005, 0.13, "acier", 6)
    for k in range(2):  # marteaux
        x = 0.08 - 0.17 * k
        p.boite((x, y + 0.02, 1.62), (0.022, 0.03, 0.3), "ocre", 0.006)
        p.boite((x, y + 0.022, 1.78), (0.11 + 0.03 * k, 0.034, 0.036), "gris_fonce", 0.006)
    p.extrude([(-0.35, 1.72), (-0.86, 1.78), (-0.86, 1.80), (-0.35, 1.86)], 0.004, "acier", "xz", (0, y + 0.012, 0))  # scie
    p.boite((-0.31, y + 0.015, 1.79), (0.1, 0.024, 0.13), "ocre", 0.01)
    for k in range(3):  # pinces
        x = -0.4 - 0.15 * k
        for s in (-1, 1):
            p.poutre((x + 0.03 * s, y + 0.015, 1.3), (x - 0.004 * s, y + 0.015, 1.44), 0.014, 0.016, ("rouge", "bleu", "jaune")[k])
            p.poutre((x - 0.004 * s, y + 0.015, 1.44), (x + 0.008 * s, y + 0.015, 1.51), 0.012, 0.016, "gris_fonce")
    p.tube([(-0.6 + 0.12 * math.cos(TAU * k / 16), y + 0.02, 1.13 + 0.09 * math.sin(TAU * k / 16)) for k in range(16)], 0.012, "orange", 5, True)
    # Étau.
    x, y, z = 0.62, 0.2, h
    p.cylindre((x, y, z + 0.025), 0.09, 0.05, "bleu_sombre", 14, biseau=0.008)
    p.boite((x, y - 0.02, z + 0.1), (0.09, 0.2, 0.11), "bleu_sombre", 0.012)
    p.boite((x, y + 0.03, z + 0.17), (0.15, 0.05, 0.06), "bleu_sombre", 0.008)
    p.boite((x, y + 0.13, z + 0.13), (0.13, 0.055, 0.14), "bleu_sombre", 0.01)
    for a in (0.057, 0.1):
        p.boite((x, y + a, z + 0.185), (0.15, 0.012, 0.035), "acier")
    p.cylindre((x, y + 0.2, z + 0.09), 0.014, 0.14, "acier", 8, (90, 0, 0))
    p.cylindre((x, y + 0.26, z + 0.09), 0.007, 0.22, "acier", 6, (0, 70, 0))
    m.choc_boite((x, y + 0.03, z + 0.06), (0.13, 0.24, 0.12))
    m.choc_boite((x, y + 0.08, z + 0.15), (0.15, 0.15, 0.1))
    m.choc_boite((0.1, 0.02, 0.32), (0.42, 0.3, 0.18))
    m.choc_cylindre((0.5, 0, 0.35), 0.1, 0.24)
    # Boîte à outils et chiffon.
    p.boite((-0.35, -0.02, h + 0.09), (0.46, 0.2, 0.18), "rouge", 0.012)
    p.boite((-0.35, -0.02, h + 0.185), (0.48, 0.215, 0.03), "noir", 0.006)
    p.tube([(-0.47, -0.02, h + 0.19), (-0.46, -0.02, h + 0.25), (-0.24, -0.02, h + 0.25), (-0.23, -0.02, h + 0.19)], 0.011, "noir", 6)
    m.choc_boite((-0.35, -0.02, h + 0.1), (0.48, 0.21, 0.2))


@modele("servante_outils", "Servante d'atelier rouge à six tiroirs, sur roulettes")
def servante_outils(m):
    p = Peint(m)
    l, d = 0.7, 0.46
    p.boite((0, 0, 0.54), (l, d, 0.78), "rouge", 0.01)
    p.boite((0, 0, 0.945), (l + 0.02, d + 0.02, 0.035), "noir", 0.01)
    z = 0.17
    for k, h in enumerate((0.19, 0.14, 0.14, 0.09, 0.09, 0.07)):
        p.boite((0, d / 2 + 0.004, z + h / 2), (l - 0.05, 0.022, h - 0.008), "rouge", 0.005)
        p.boite((0, d / 2 + 0.02, z + h - 0.025), (l - 0.1, 0.018, 0.018), "acier", 0.004)
        z += h
    for x in (-0.28, 0.28):
        for y in (-0.17, 0.17):
            p.boite((x, y, 0.125), (0.05, 0.07, 0.05), "gris")
            p.cylindre((x, y, 0.06), 0.06, 0.035, "noir", 14, (0, 90, 0), biseau=0.008)
    p.tube([(-0.36, -0.16, 0.86), (-0.43, -0.15, 0.88), (-0.43, 0.15, 0.88), (-0.36, 0.16, 0.86)], 0.014, "acier", 8)
    p.boite((0.12, -0.02, 0.985), (0.2, 0.14, 0.045), "bleu", 0.006)
    p.cylindre((-0.16, 0.06, 0.975), 0.012, 0.26, "acier", 8, (0, 90, 20))
    p.cylindre((-0.2, -0.12, 1.03), 0.035, 0.13, "jaune", 10)
    p.cylindre((-0.2, -0.12, 1.11), 0.012, 0.04, "rouge", 8)
    m.choc_boite((0, 0.005, 0.55), (l, d + 0.02, 0.83))
    m.choc_cylindre((-0.2, -0.12, 1.03), 0.035, 0.18)
    m.choc_boite((-0.43, 0, 0.88), (0.03, 0.3, 0.03))


def pneu(m, gomme, centre, r=0.33, larg=0.215, rot=(0, 0, 0), cotes=18):
    """Pneu seul, axe Z : flancs bombés, deux rainures sur la bande."""
    a, h = r * 0.63, larg / 2
    prof = [(a, -h * 0.72), (a + 0.01, -h * 0.9), (r * 0.82, -h), (r * 0.95, -h * 0.86), (r, -h * 0.66), (r, -h * 0.3), (r - 0.009, -h * 0.27), (r - 0.009, -h * 0.15),
            (r, -h * 0.12), (r, h * 0.12), (r - 0.009, h * 0.15), (r - 0.009, h * 0.27), (r, h * 0.3), (r, h * 0.66), (r * 0.95, h * 0.86),
            (r * 0.82, h), (a + 0.01, h * 0.9), (a, h * 0.72), (a, -h * 0.72)]
    return tour(m, prof, centre, gomme, cotes, rot)


@modele("pile_pneus", "Pile de trois pneus, un quatrième appuyé contre", lisser=50,
        tolerance=0.2)  # le trou central d'un pneu n'est pas creusé
def pile_pneus(m):
    gomme = m.matiere("caoutchouc")
    for k, (x, y) in enumerate(((0, 0), (0.025, -0.02), (-0.015, 0.02))):
        pneu(m, gomme, (x, y, 0.1085 + 0.216 * k), rot=(0, 0, 37 * k))
        m.choc_cylindre((x, y, 0.1085 + 0.216 * k), 0.325, 0.21)
    # Appuyé : bande de roulement au sol, haut du flanc contre la pile.
    a = math.radians(14)
    c = (0, 0.325 + 0.11 / math.cos(a) + 0.33 * math.sin(a) - 0.02, 0.33 * math.cos(a) + 0.075 * math.sin(a))
    o = pneu(m, gomme, c, rot=(-76, 0, 0))
    bas = min(v.co.z for v in o.data.vertices)
    o.data.transform(Matrix.Translation((0, 0, -bas)))
    m.choc_objet(o, 60)


@modele("fut_huile", "Fût d'acier de 200 litres")
def fut_huile(m):
    p = Peint(m)
    r = 0.29
    prof = [(0.27, 0.012), (0.283, 0.0), (r + 0.006, 0.004), (r + 0.006, 0.02), (r - 0.004, 0.028)]
    for z in (0.29, 0.585):
        prof += [(r - 0.004, z - 0.022), (r + 0.008, z - 0.007), (r + 0.008, z + 0.007), (r - 0.004, z + 0.022)]
    p.tour(prof + [(r - 0.004, 0.85), (r + 0.006, 0.858), (r + 0.006, 0.876), (r - 0.006, 0.88), (r - 0.012, 0.862)], (0, 0, 0), "bleu", 28)
    p.cylindre((0, 0, 0.859), r - 0.011, 0.006, "bleu", 28)
    teint(tour(m, [(r - 0.0025, 0.33), (r - 0.0025, 0.545)], (0, 0, 0), p.mat, 28), "creme")
    p.cylindre((0.19, 0.03, 0.87), 0.036, 0.022, "acier", 12)
    p.cylindre((-0.2, -0.05, 0.868), 0.02, 0.016, "acier", 10)
    m.choc_cylindre((0, 0, 0.44), r, 0.876)


@modele("compresseur", "Compresseur d'atelier de 100 litres, sur roues")
def compresseur(m):
    p = Peint(m)
    z = 0.38
    p.tour([(0.02, -0.54), (0.1, -0.53), (0.165, -0.49), (0.185, -0.43), (0.185, 0.43), (0.165, 0.49), (0.1, 0.53), (0.02, 0.54)], (0, 0, z), "rouge", 20, (0, 90, 0))
    for x in (-0.3, 0.3):
        p.cylindre((x, 0, z), 0.188, 0.02, "rouge_sombre", 20, (0, 90, 0))
    p.boite((0, 0, 0.575), (0.72, 0.26, 0.02), "gris_fonce", 0.004)
    # Moteur, groupe à ailettes, volant et carter grillagé.
    p.cylindre((0.2, -0.02, 0.69), 0.09, 0.28, "gris", 16, (0, 90, 0), biseau=0.012)
    p.boite((0.2, 0.08, 0.72), (0.12, 0.05, 0.09), "gris_fonce", 0.006)
    p.boite((-0.18, -0.02, 0.65), (0.18, 0.16, 0.13), "gris_fonce", 0.01)
    for k in range(7):
        p.boite((-0.18, -0.02, 0.73 + 0.022 * k), (0.17, 0.17, 0.01), "gris")
    p.boite((-0.18, -0.02, 0.79), (0.11, 0.11, 0.16), "gris_fonce")
    p.boite((-0.18, -0.02, 0.895), (0.17, 0.17, 0.035), "gris_fonce", 0.01)
    p.cylindre((-0.18, 0.11, 0.84), 0.045, 0.08, "noir", 12, (90, 0, 0))
    p.cylindre((-0.18, -0.13, 0.67), 0.13, 0.03, "noir", 18, (90, 0, 0))
    p.cylindre((0.2, -0.13, 0.69), 0.06, 0.03, "noir", 14, (90, 0, 0))
    p.boite((0.01, -0.16, 0.69), (0.62, 0.012, 0.3), "rouge", 0.005)
    for k in range(6):
        p.boite((0.01, -0.168, 0.59 + 0.04 * k), (0.52, 0.006, 0.014), "noir")
    p.tube([(-0.1, 0.02, 0.88), (0.0, 0.05, 0.88), (0.02, 0.08, 0.7), (0.02, 0.1, 0.55)], 0.011, "laiton", 6)
    p.boite((0.42, 0.06, 0.64), (0.1, 0.08, 0.12), "noir", 0.01)
    for x, r in ((0.36, 0.03), (0.47, 0.025)):
        p.cylindre((x, 0.115, 0.62), r, 0.03, "blanc", 12, (90, 0, 0))
    for s in (-1, 1):
        p.cylindre((-0.36, 0.2 * s, 0.11), 0.11, 0.05, "noir", 16, (90, 0, 0), biseau=0.012)
        p.cylindre((-0.36, 0.228 * s, 0.11), 0.05, 0.01, "gris_clair", 12, (90, 0, 0))
        p.poutre((0.36, 0.1 * s, 0.23), (0.36, 0.14 * s, 0.02), 0.035, 0.035, "rouge_sombre")
        p.boite((0.36, 0.145 * s, 0.012), (0.06, 0.06, 0.024), "noir")
        p.poutre((-0.36, 0.1 * s, 0.24), (-0.36, 0.17 * s, 0.11), 0.03, 0.03, "rouge_sombre")
    p.tube([(0.5, -0.13, 0.42), (0.62, -0.13, 0.62), (0.66, -0.13, 0.78), (0.66, 0.13, 0.78), (0.62, 0.13, 0.62), (0.5, 0.13, 0.42)], 0.014, "noir", 6)
    m.choc_convexe([(x, 0.18 * math.cos(a), z + 0.18 * math.sin(a)) for x in (-0.44, 0.44) for a in (TAU * k / 12 for k in range(12))]
                   + [(x, 0.09 * math.cos(a), z + 0.09 * math.sin(a)) for x in (-0.53, 0.53) for a in (TAU * k / 8 for k in range(8))])
    m.choc_boite((0.2, 0, 0.68), (0.28, 0.2, 0.2))
    m.choc_boite((0.01, -0.145, 0.69), (0.62, 0.05, 0.3))
    m.choc_boite((-0.18, -0.02, 0.67), (0.18, 0.18, 0.2))
    m.choc_boite((-0.18, -0.02, 0.86), (0.18, 0.18, 0.1))
    m.choc_boite((0.42, 0.08, 0.64), (0.13, 0.1, 0.12))
    for y in (-0.2, 0.2):
        m.choc_boite((-0.36, y, 0.11), (0.18, 0.06, 0.2))
        m.choc_boite((0.36, y * 0.65, 0.1), (0.05, 0.05, 0.2))
    m.choc_boite((0.66, 0, 0.78), (0.03, 0.28, 0.03))
    for y in (-0.13, 0.13):
        m.choc_poutre((0.5, y, 0.42), (0.63, y, 0.65), 0.03, 0.03)


@modele("cric_rouleur", "Cric rouleur bas de 2 tonnes, manche incliné")
def cric_rouleur(m):
    p = Peint(m)
    for s in (-1, 1):
        p.extrude([(-0.33, 0.05), (0.33, 0.045), (0.34, 0.09), (0.05, 0.125), (-0.2, 0.17), (-0.33, 0.15)], 0.012, "rouge", "yz", (0.115 * s - 0.006, 0, 0))
        p.cylindre((0.14 * s, 0.28, 0.04), 0.04, 0.035, "acier", 14, (0, 90, 0), biseau=0.004)
        p.cylindre((0.15 * s, -0.27, 0.035), 0.035, 0.03, "acier", 12, (0, 90, 0))
    p.boite((0, -0.02, 0.07), (0.22, 0.56, 0.02), "rouge")
    p.poutre((0, -0.13, 0.12), (0, 0.27, 0.115), 0.085, 0.05, "rouge", 0.008)
    p.cylindre((0, 0.27, 0.125), 0.055, 0.04, "gris_fonce", 14, haut=0.065)
    p.cylindre((0, 0.27, 0.15), 0.062, 0.016, "noir", 14)
    p.cylindre((0, -0.21, 0.12), 0.05, 0.2, "gris", 12, (0, 90, 0))
    p.cylindre((0, -0.12, 0.12), 0.03, 0.16, "acier", 10, (90, 0, 0))
    a, b = (0, -0.24, 0.13), (0, -0.78, 0.98)
    p.tube([a, b], 0.017, "gris_clair", 8)
    p.tube([tuple(u + (v - u) * k for u, v in zip(a, b)) for k in (0.84, 1.0)], 0.022, "noir", 8)
    m.choc_boite((0, 0, 0.09), (0.28, 0.64, 0.1))
    m.choc_boite((0, -0.22, 0.12), (0.24, 0.2, 0.09))
    m.choc_poutre(a, b, 0.05, 0.05)


@modele("rayonnage_garage", "Rayonnage métallique 1,8 × 0,5 × 2 m garni de bacs, bidons et pièces",
        tolerance=0.13)  # le trou des pneus et le jour entre les tablettes ne sont pas creusés
def rayonnage_garage(m):
    p, gomme = Peint(m), m.matiere("caoutchouc")
    l, d, h = 1.8, 0.5, 2.0
    for x in (-l / 2 + 0.02, l / 2 - 0.02):
        for y in (-d / 2 + 0.02, d / 2 - 0.02):
            p.boite((x, y, h / 2), (0.04, 0.04, h), "bleu_gris", 0.003)
            m.choc_boite((x, y, h / 2), (0.05, 0.05, h))
        for z in (0.35, 1.0, 1.6):
            p.poutre((x, -d / 2 + 0.03, z), (x, d / 2 - 0.03, z + 0.22), 0.004, 0.025, "bleu_gris")
    niveaux = (0.12, 0.62, 1.12, 1.62)
    for z in niveaux:
        p.boite((0, 0, z), (l - 0.02, d - 0.01, 0.03), "gris_clair", 0.004)
        for y in (-d / 2 + 0.01, d / 2 - 0.01):
            p.boite((0, y, z - 0.01), (l - 0.08, 0.02, 0.06), "orange")
    m.choc_boite((0, 0, 0.13), (l, d, 0.07))
    # Bas : batteries et jerricans ; milieu : bacs ; haut : cartons ; deux pneus debout.
    z = niveaux[0] + 0.015
    for x, c in ((-0.65, "rouge"), (-0.42, "vert"), (-0.19, "noir")):
        p.boite((x, 0.02, z + 0.15), (0.2, 0.3, 0.3), c, 0.02)
        p.boite((x, 0.02, z + 0.33), (0.04, 0.16, 0.025), c, 0.006)
        p.cylindre((x + 0.05, 0.13, z + 0.32), 0.022, 0.04, "noir", 8)
    for x in (0.2, 0.5):
        p.boite((x, 0.03, z + 0.09), (0.24, 0.17, 0.18), "noir", 0.008)
        for s, c in ((-1, "rouge"), (1, "gris_clair")):
            p.cylindre((x + 0.08 * s, 0.03, z + 0.19), 0.013, 0.03, c, 8)
    z = niveaux[1] + 0.015
    for k in range(6):
        x, c = -0.72 + 0.288 * k, ("bleu", "bleu", "jaune", "rouge", "rouge", "jaune")[k]
        q = [(-0.2, 0), (0.18, 0), (0.22, 0.07), (0.17, 0.09), (0.12, 0.18), (-0.2, 0.18)]
        p.extrude(q, 0.25, c, "yz", (x - 0.125, 0, z))
        p.boite((x, 0.2, z + 0.045), (0.12, 0.006, 0.035), "blanc", 0, (-28, 0, 0))
    z = niveaux[2] + 0.015
    for x in (-0.66, -0.43, -0.2, 0.03):
        pneu(m, gomme, (x, 0, z + 0.225), 0.225, 0.17, (0, 90, 0), 12) if x < -0.3 else p.tour(
            [(0.09, 0), (0.1, 0.01), (0.1, 0.22), (0.09, 0.23), (0.09, 0.225), (0.001, 0.225)], (x, 0.03, z), "zinc" if x < 0 else "jaune", 14)
    p.boite((0.5, 0.0, z + 0.12), (0.5, 0.34, 0.24), "carton", 0.004)
    p.boite((0.5, 0.0, z + 0.241), (0.06, 0.345, 0.004), "creme")
    z = niveaux[3] + 0.015
    for x, ll, hh in ((-0.6, 0.46, 0.28), (-0.12, 0.38, 0.22), (0.45, 0.6, 0.3)):
        p.boite((x, 0, z + hh / 2), (ll, 0.38, hh), "carton", 0.004, (0, 0, x * 5))
        p.boite((x, 0, z + hh + 0.001), (0.05, 0.38, 0.004), "creme", 0, (0, 0, x * 5))
    for k in range(3):
        m.choc_boite((-0.02, 0, niveaux[k + 1]), (l - 0.05, d - 0.02, 0.05))
    m.choc_boite((-0.42, 0.02, 0.29), (0.68, 0.3, 0.32))
    m.choc_boite((0.35, 0.03, 0.225), (0.54, 0.17, 0.18))
    m.choc_boite((0, -0.01, 0.725), (1.7, 0.39, 0.17))
    m.choc_boite((-0.545, 0, 1.36), (0.4, 0.4, 0.42))
    m.choc_boite((-0.085, 0.03, 1.25), (0.4, 0.2, 0.22))
    m.choc_boite((0.5, 0, 1.255), (0.5, 0.34, 0.24))
    for x, ll, hh in ((-0.6, 0.46, 0.28), (-0.12, 0.38, 0.22), (0.45, 0.6, 0.3)):
        m.choc_boite((x, 0, 1.635 + hh / 2), (ll, 0.38, hh))


@modele("caisse_bois", "Caisse de transport en planches, 80 × 60 × 62 cm")
def caisse_bois(m):
    bois_, p = m.matiere("poutre"), Peint(m)
    l, d, h, e = 0.8, 0.6, 0.62, 0.022
    n = 4
    pas = (h - 0.06) / n
    for k in range(n):
        z = 0.06 + pas * (k + 0.5)
        for s in (-1, 1):
            m.boite((0, s * (d / 2 - e * 1.5), z), (l - 2 * e, e, pas - 0.008), bois_, 0.003, uv="x")
            m.boite((s * (l / 2 - e * 1.5), 0, z), (e, d - 4 * e, pas - 0.008), bois_, 0.003, uv="y")
    for k in range(5):
        m.boite((-l / 2 + e + (l - 2 * e) * (k + 0.5) / 5, 0, h + e / 2), ((l - 2 * e) / 5 - 0.008, d, e), bois_, 0.003, uv="y")
    m.boite((0, 0, 0.07), (l - 3 * e, d - 3 * e, 0.02), bois_, uv="x")
    for s in (-1, 1):
        for x in (-l / 2 + 0.06, l / 2 - 0.06):
            m.boite((x, s * (d / 2 - e / 2), 0.06 + (h - 0.06) / 2), (0.075, e, h - 0.06), bois_, 0.003, uv="z")
            for z in (0.12, h - 0.06):
                p.cylindre((x, s * (d / 2 + 0.001), z), 0.007, 0.006, "gris_fonce", 6, (90, 0, 0))
        m.poutre((-l / 2 + 0.11, s * (d / 2 - e / 2), 0.1), (l / 2 - 0.11, s * (d / 2 - e / 2), h - 0.03), e * 0.98, 0.075, bois_, 0.003)
        m.boite((0, s * (d / 2 - 0.05), 0.03), (l, 0.08, 0.06), bois_, 0.004, uv="x")
        for x in (-l / 2 + 0.06, l / 2 - 0.06):
            p.boite((x * 1.0, s * (d / 2 - 0.05), h + e + 0.002), (0.05, 0.05, 0.005), "gris_fonce")
    m.choc_boite((0, 0, (h + e) / 2), (l - 0.02, d, h + e))


# --- Poses ---
def poses():
    """Un bâtiment, puis ses meubles sur ses points d'accroche (lus dans les fiches)."""
    faits, compte = [], {}

    def pose(mod, x, y, z, lacet, nom=None):
        compte[mod] = compte.get(mod, 0) + 1
        faits.append({"nom": f"decors/{nom or mod + '_' + str(compte[mod])}", "modele": mod,
                      "position": [round(x, 3), round(y, 3), round(z, 3)], "lacet": round(lacet % 360, 1), "echelle": 1})
        return faits[-1]

    def sur(parent, point, mod, lacet=0):
        px, py, pz = json.loads((FICHES / f"{parent['modele']}.json").read_text(encoding="utf8"))["points"][point]
        a = math.radians(parent["lacet"])
        x, y, z = parent["position"]
        return pose(mod, x + px * math.cos(a) + pz * math.sin(a), y + py, z - px * math.sin(a) + pz * math.cos(a), parent["lacet"] + lacet)

    b = pose("station_boutique", 62.5, 0, 0, 90)
    sur(b, "comptoir", "comptoir_boutique", -90)
    for k in (1, 2):
        sur(b, f"rayon_{k}", "rayon_boutique")
    for k in (1, 2, 3):
        sur(b, f"frigo_{k}", "frigo_boutique")
    sur(b, "mural_1", "mural_boutique", 90)
    sur(b, "mural_2", "mural_boutique", -90)
    sur(b, "mural_3", "mural_boutique", -90)
    sur(b, "mural_4", "mural_boutique")
    sur(b, "mural_5", "mural_boutique")
    sur(b, "gaz", "bouteilles_gaz")
    sur(b, "glace", "distributeur_glace")
    a = pose("station_auvent", 50.5, 0, 0, 90)
    i = sur(a, "ilot", "ilot_pompes")
    sur(i, "pompe_gauche", "pompe_essence")
    sur(i, "pompe_droite", "pompe_essence")
    pose("totem_prix", 47, 0, -13.5, 0)
    pose("gonfleur", 57.5, 0, 10, 90)

    g = pose("garage", -60, 0, -5, -90)
    for point, mod, lacet in (("pont", "pont_elevateur", 0), ("etabli", "etabli", 0), ("servante", "servante_outils", 0), ("compresseur", "compresseur", 0),
                              ("fut_1", "fut_huile", 0), ("fut_2", "fut_huile", 70), ("rayonnage_1", "rayonnage_garage", 90), ("rayonnage_2", "rayonnage_garage", 90),
                              ("pneus_1", "pile_pneus", 100), ("pneus_2", "pile_pneus", 175), ("cric", "cric_rouleur", 200), ("caisse_1", "caisse_bois", 12)):
        sur(g, point, mod, lacet)
    # Dehors, contre le mur sud.
    pose("pile_pneus", -61.5, 0, 2.55, 0)
    pose("caisse_bois", -63.4, 0, 2.6, 175)
    pose("caisse_bois", -64.5, 0, 2.65, 5)
    pose("fut_huile", -65.6, 0, 2.6, 0)
    return faits


if __name__ == "__main__":
    lignes = ",\n".join("  " + json.dumps(q, ensure_ascii=False) for q in poses())
    (DECORS / "poses/station.json").write_text("[\n" + lignes + "\n]\n", encoding="utf8")
