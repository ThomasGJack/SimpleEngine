"""Atelier de maillage des voitures : solides simples, tôles découpées, puis pièces du .glb.

Un maillage est un couple (sommets, faces), en mètres, sol à z = 0. `Atelier` range chaque
morceau dans la pièce qui le porte ; `Nappe` découpe une surface W(u, t) selon des contours
quelconques, avec de vrais jours entre les panneaux.
"""

import math

import bpy  # avant bmesh, qu'il fournit
import bmesh
import numpy as np
from mathutils import Matrix, Vector
from mathutils.geometry import delaunay_2d_cdt

ANGLE = math.radians(40)


# --- Solides ---
def joindre(*meshes):
    verts, faces, n = [], [], 0
    for v, f in meshes:
        verts += [tuple(p) for p in v]
        faces += [tuple(k + n for k in q) for q in f]
        n += len(v)
    return verts, faces


def deplacer(mesh, matrix):
    if not isinstance(matrix, Matrix):
        matrix = Matrix.Translation(matrix)
    return [tuple(matrix @ Vector(p)) for p in mesh[0]], mesh[1]


def repere(origin, z, x=(1, 0, 0)):
    """Repère direct : Z suit `z`, X reste proche de `x`."""
    z = Vector(z).normalized()
    y = z.cross(Vector(x)).normalized()
    x = y.cross(z)
    m = Matrix((x, y, z)).transposed().to_4x4()
    m.translation = origin
    return m


def loft(sections, caps=True, closed=True, ring=False):
    """Relie des sections de même nombre de points ; `ring` referme la dernière sur la première."""
    n, count = len(sections[0]), len(sections)
    verts = [tuple(p) for s in sections for p in s]
    faces = []
    for i in range(count if ring else count - 1):
        a, b = i * n, (i + 1) % count * n
        for j in range(n if closed else n - 1):
            k = (j + 1) % n
            faces.append((a + j, a + k, b + k, b + j))
    if caps and closed and not ring:
        faces += [tuple(range(n))[::-1], tuple(range((count - 1) * n, count * n))]
    return verts, faces


def sens(mesh):
    """Tourne vers l'extérieur les faces d'un solide presque fermé."""
    p, c = np.array(mesh[0]), np.mean(mesh[0], 0)
    total = sum(np.cross(p[f[1]] - p[f[0]], p[f[2]] - p[f[0]]) @ (p[f[0]] - c) for f in mesh[1])
    return mesh if total >= 0 else (mesh[0], [f[::-1] for f in mesh[1]])


def coiffe(ring, lift, serre=.6):
    """Bouchon bombé d'un anneau : un anneau resserré, puis une pointe, décalés de `lift`."""
    p = [Vector(q) for q in ring]
    c = sum(p, Vector()) / len(p)
    up, n = Vector(lift), len(p)
    verts = [*p, *(c.lerp(q, serre) + up * .8 for q in p), c + up]
    faces = [(k, (k + 1) % n, n + (k + 1) % n, n + k) for k in range(n)] + [(n + k, n + (k + 1) % n, 2 * n) for k in range(n)]
    return verts, faces


def rond(rx, ry, n, power=2.0, start=0.0):
    """Superellipse : 2 = ellipse, 4 et plus = rectangle arrondi."""
    pts = []
    for k in range(n):
        a = start + 2 * math.pi * k / n
        c, s = math.cos(a), math.sin(a)
        pts.append((math.copysign(abs(c) ** (2 / power), c) * rx, math.copysign(abs(s) ** (2 / power), s) * ry))
    return pts


def lisse(points, per=6, closed=False):
    """Catmull-Rom 3D à travers des points."""
    p = [Vector(q) for q in points]
    n, out = len(p), []
    for i in range(n if closed else n - 1):
        q = [p[(i + d) % n] if closed else p[min(max(i + d, 0), n - 1)] for d in (-1, 0, 1, 2)]
        for j in range(per):
            k = j / per
            out.append(.5 * (2 * q[1] + (q[2] - q[0]) * k + (2 * q[0] - 5 * q[1] + 4 * q[2] - q[3]) * k * k
                             + (3 * q[1] - q[0] - 3 * q[2] + q[3]) * k**3))
    if not closed:
        out.append(p[-1])
    return out


def balayer(path, section, up=(0, 0, 1), closed=False, caps=True, scale=None):
    """Fait suivre un chemin à une section 2D (côté, haut)."""
    path = [Vector(p) for p in path]
    n, sections = len(path), []
    for i, p in enumerate(path):
        a = path[(i - 1) % n] if closed else path[max(i - 1, 0)]
        b = path[(i + 1) % n] if closed else path[min(i + 1, n - 1)]
        d = (b - a).normalized()
        ref = Vector(up(i / max(n - 1, 1)) if callable(up) else up)
        side = d.cross(ref).normalized()
        high = side.cross(d)
        k = scale(i / max(n - 1, 1)) if scale else 1
        sections.append([p + side * x * k + high * y * k for x, y in section])
    return loft(sections, caps, True, closed)


def tube(path, radius, sides=8, closed=False, up=(0, 0, 1), scale=None):
    return balayer(path, rond(radius, radius, sides), up, closed, True, scale)


def tour(profile, sides=32, arc=(0, 2 * math.pi)):
    """Révolution autour de Z d'un profil [(rayon, z), …]."""
    full = arc[1] - arc[0] > 6.28
    steps = sides if full else sides + 1
    sections = []
    for i in range(steps):
        a = arc[0] + (arc[1] - arc[0]) * i / sides
        sections.append([(r * math.cos(a), r * math.sin(a), z) for r, z in profile])
    return loft(sections, False, False, full)


def boite(center, size, bevel=.004, turn=(0, 0, 0), segments=2):
    """Boîte à arêtes arrondies."""
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1)
    for v in bm.verts:
        v.co = Vector(v.co[i] * size[i] for i in range(3))
    if bevel:
        bmesh.ops.bevel(bm, geom=list(bm.edges), offset=min(bevel, min(size) * .45), segments=segments,
                        profile=.5, affect="EDGES")
    from mathutils import Euler
    m = Matrix.Translation(center) @ Euler(turn).to_matrix().to_4x4()
    bm.verts.index_update()
    mesh = [tuple(m @ v.co) for v in bm.verts], [tuple(v.index for v in f.verts) for f in bm.faces]
    bm.free()
    return mesh


def plaque(points, thick, matrix=None, chamfer=0.0):
    """Contour 2D extrudé de `thick` vers +Z, arête du dessus adoucie."""
    n = len(points)
    cx, cy = (sum(p[i] for p in points) / n for i in (0, 1))

    def inset(p):
        d = math.hypot(p[0] - cx, p[1] - cy) or 1
        k = 1 - chamfer / d
        return cx + (p[0] - cx) * k, cy + (p[1] - cy) * k

    rings = [[(x, y, 0) for x, y in points], [(x, y, thick - chamfer) for x, y in points]]
    if chamfer:
        rings.append([(*inset(p), thick) for p in points])
    mesh = loft(rings)
    return deplacer(mesh, matrix) if matrix else mesh


_texts = {}


def texte(body, size, depth=0.0, matrix=None, spacing=1.0, res=3):
    """Texte centré dans le plan XY, tourné vers +Z ; `depth` lui donne une épaisseur."""
    key = (body, size, depth, spacing, res)
    if key not in _texts:
        curve = bpy.data.curves.new("texte", "FONT")
        curve.body, curve.size, curve.resolution_u = body, size, res
        curve.align_x, curve.align_y, curve.space_character = "CENTER", "CENTER", spacing
        curve.extrude = depth / 2
        o = bpy.data.objects.new("texte", curve)
        bpy.context.scene.collection.objects.link(o)
        bpy.context.view_layer.update()
        m = bpy.data.meshes.new_from_object(o)
        verts = [(v.co.x, v.co.y, v.co.z + depth / 2) for v in m.vertices]
        lo, hi = min(v[1] for v in verts), max(v[1] for v in verts)
        left, right = min(v[0] for v in verts), max(v[0] for v in verts)
        verts = [(x - (left + right) / 2, y - (lo + hi) / 2, z) for x, y, z in verts]
        _texts[key] = verts, [tuple(p.vertices) for p in m.polygons]
        bpy.data.objects.remove(o)
        bpy.data.meshes.remove(m)
    mesh = _texts[key]
    return deplacer(mesh, matrix) if matrix else mesh


# --- Contours 2D ---
def arrondir(points, radius, steps=5):
    """Coins arrondis d'un contour fermé (rayon commun, ou un par coin)."""
    out, n = [], len(points)
    for i, p in enumerate(points):
        r = radius[i] if isinstance(radius, (list, tuple)) else radius
        p = Vector(p)
        a, b = Vector(points[i - 1]) - p, Vector(points[(i + 1) % n]) - p
        if r <= 0:
            out.append(tuple(p))
            continue
        half = a.angle(b) / 2
        cut = min(r / math.tan(half), a.length * .48, b.length * .48)
        p0, p1 = p + a.normalized() * cut, p + b.normalized() * cut
        for k in range(steps + 1):
            t = k / steps
            out.append(tuple(p0 * (1 - t) ** 2 + p * 2 * t * (1 - t) + p1 * t * t))
    return out


def dilater(points, d):
    """Écarte un contour fermé de `d` (négatif : le rétrécit)."""
    n = len(points)
    area = sum(points[i - 1][0] * points[i][1] - points[i][0] * points[i - 1][1] for i in range(n))
    sign, out = math.copysign(1, area), []
    for i, p in enumerate(points):
        a = Vector(p) - Vector(points[i - 1])
        b = Vector(points[(i + 1) % n]) - Vector(p)
        na, nb = (Vector((e.y, -e.x)).normalized() * sign for e in (a, b))
        m = na + nb
        k = d * 2 / max(m.dot(m), .6)
        out.append((p[0] + m.x * k, p[1] + m.y * k))
    return out


def dedans(points, x, y):
    inside, n = False, len(points)
    for i in range(n):
        (x0, y0), (x1, y1) = points[i - 1], points[i]
        if (y0 > y) != (y1 > y) and x < (x1 - x0) * (y - y0) / (y1 - y0) + x0:
            inside = not inside
    return inside


# --- Surfaces découpées ---
class Echelle:
    """Change un paramètre en mètres, par points, et inversement."""

    def __init__(self, params, metres):
        self.p, self.m = params, metres

    def __call__(self, p):
        return float(np.interp(p, self.p, self.m))

    def inv(self, m):
        return float(np.interp(m, self.m, self.p))


def morceau(point, normal, sx, sy, contour, lift=0.0, pas=.05, sens=1):
    """Maille l'intérieur d'un contour (x, y) d'une surface, à `lift` d'elle ; rend maillage et normales."""
    dense = []
    for a, b in zip(contour, contour[1:] + contour[:1]):
        n = max(1, math.ceil(math.dist(a, b) / pas))
        dense += [(a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n) for k in range(n)]
    n = len(dense)
    xs, ys = [p[0] for p in dense], [p[1] for p in dense]
    pts = list(dense)
    inner = dilater(contour, -pas * .45)
    for i in range(1, int((max(xs) - min(xs)) / pas) + 1):
        for j in range(1, int((max(ys) - min(ys)) / pas) + 1):
            p = min(xs) + i * pas, min(ys) + j * pas
            if dedans(inner, *p) and dedans(dense, *p):
                pts.append(p)
    verts, _, faces, _, _, _ = delaunay_2d_cdt([Vector(p) for p in pts], [(k, (k + 1) % n) for k in range(n)],
                                               [], 0, 1e-6)
    par = [(sx.inv(v.x), sy.inv(v.y)) for v in verts]
    nor = [np.array(normal(*p)) for p in par]
    pos = [np.array(point(*p)) + m * (lift(*p) if callable(lift) else lift) for p, m in zip(par, nor)]
    out = []
    for f in faces:
        if not dedans(dense, sum(verts[k].x for k in f) / 3, sum(verts[k].y for k in f) / 3):
            continue
        a, b, c = (pos[k] for k in f)
        d = np.cross(b - a, c - a) @ sum(nor[k] for k in f) * sens
        if abs(d) > 1e-10:
            out.append(tuple(f) if d > 0 else (f[0], f[2], f[1]))
    return ([tuple(p) for p in pos], out), [tuple(m * sens) for m in nor]


class Nappe:
    """Surface W(u, t) maillée une fois, contours compris.

    `sx` et `sy` (`Echelle`) changent u et t en mètres de tôle dépliée : les contours s'écrivent
    dans ce plan (x, y), les lignes en (u, t). `cle(u, t, x, y)` donne la région d'un point
    (None : trou).
    """

    def __init__(self, point, normal, us, ts, sx, sy, contours, lignes, cle):
        self.point, self.normal, self.sx, self.sy, self.cle = point, normal, sx, sy, cle
        xs, ys = [sx(u) for u in us], [sy(t) for t in ts]
        pts, edges, index = [], [], {}

        def node(p):
            key = (round(p[0], 6), round(p[1], 6))
            if key not in index:
                index[key] = len(pts)
                pts.append(key)
            return index[key]

        segments = []

        def trace(a, b):
            """Un segment, recoupé à chaque ligne de la grille qu'il traverse."""
            marks = {0.0, 1.0}
            dx, dy = b[0] - a[0], b[1] - a[1]
            if abs(dx) > 1e-9:
                marks |= {(x - a[0]) / dx for x in xs}
            if abs(dy) > abs(dx) * .5:
                marks |= {(y - a[1]) / dy for y in ys}
            size = math.hypot(dx, dy)
            keep = [0.0]
            for m in sorted(m for m in marks if 0 < m < 1):
                gap = min(.012, size * .2)
                if (m - keep[-1]) * size > gap and (1 - m) * size > gap:
                    keep.append(m)
            keep.append(1.0)
            chain = [node((a[0] + dx * m, a[1] + dy * m)) for m in keep]
            edges.extend((p, q) for p, q in zip(chain, chain[1:]) if p != q)
            segments.append((*a, *b))

        for c in contours:
            for a, b in zip(c, c[1:] + c[:1]):
                if math.dist(a, b) > 1e-6:
                    trace(a, b)
        for line in lignes:
            line = [(sx(u), sy(t)) for u, t in line]
            for a, b in zip(line, line[1:]):
                trace(a, b)
        seg = np.array(segments) if segments else np.zeros((0, 4))
        self.grid = {}
        for i, x in enumerate(xs):
            du = min(xs[min(i + 1, len(xs) - 1)] - x or 9, x - xs[max(i - 1, 0)] or 9)
            for j, y in enumerate(ys):
                border = i in (0, len(xs) - 1) or j in (0, len(ys) - 1)
                if len(seg):
                    a, d = seg[:, :2], seg[:, 2:] - seg[:, :2]
                    k = np.clip(((x - a[:, 0]) * d[:, 0] + (y - a[:, 1]) * d[:, 1]) / (d**2).sum(1), 0, 1)
                    near = np.hypot(a[:, 0] + k * d[:, 0] - x, a[:, 1] + k * d[:, 1] - y).min()
                    if near < min(.014, du * .4) and not (border and near > .004):
                        continue
                self.grid[node((x, y))] = (i, j)
        self._mailler(pts, edges)

    def _mailler(self, pts, edges):
        verts, _, faces, orig, _, _ = delaunay_2d_cdt([Vector(p) for p in pts], edges, [], 0, 1e-6)
        self.dom = [(v.x, v.y) for v in verts]
        self.par = [(self.sx.inv(x), self.sy.inv(y)) for x, y in self.dom]
        self.index = [next((self.grid[k] for k in o if k in self.grid), None) for o in orig]
        self.pos = np.array([self.point(*p) for p in self.par])
        self.nor = np.array([self.normal(*p) for p in self.par])
        self.regions = {}
        for f in faces:
            a, b, c = f
            area = np.cross(self.pos[b] - self.pos[a], self.pos[c] - self.pos[a])
            if np.linalg.norm(area) < 1e-9:
                continue
            if area @ (self.nor[a] + self.nor[b] + self.nor[c]) < 0:
                f = (a, c, b)
            key = self._key(f)
            if key is not None:
                self.regions.setdefault(key, []).append(tuple(f))

    def _key(self, f):
        x, y = (sum(self.dom[k][i] for k in f) / 3 for i in (0, 1))
        return self.cle(self.sx.inv(x), self.sy.inv(y), x, y)

    def bord(self, faces):
        """Arêtes libres d'une région, dans le sens de ses faces ; l'axe de symétrie n'en est pas un."""
        count = {}
        for f in faces:
            for a, b in zip(f, f[1:] + f[:1]):
                count[(a, b)] = 1
        return [(a, b) for a, b in count if (b, a) not in count
                and not (abs(self.pos[a][0]) < 1e-5 and abs(self.pos[b][0]) < 1e-5)]

    def retrait(self, faces, edges):
        """Direction, dans la tôle, qui éloigne chaque sommet du bord."""
        inward = {}
        for a, b in edges:
            d = self.pos[b] - self.pos[a]
            n = self.nor[a] + self.nor[b]
            v = np.cross(n, d)
            v /= np.linalg.norm(v) or 1
            for k in (a, b):
                inward.setdefault(k, []).append(v)
        out = {}
        for k, vs in inward.items():
            m = sum(vs)
            m = m * len(vs) / max(m @ m, .5 * len(vs))
            if abs(self.pos[k][0]) < 1e-5:
                m[0] = 0
            out[k] = m
        return out

    def panneau(self, faces, jour=.0015, chant=.012, rond=.0012, libre=None):
        """Tôle d'une région : bord en retrait du jour, arête arrondie, chant rentrant.

        Rend (maillage, normales) et l'anneau du fond du chant. `libre(u, t)` vrai : bord sans jour.
        """
        edges = self.bord(faces)
        inward = self.retrait(faces, edges)
        verts, normals, index = [], [], {}

        def put(p, n):
            verts.append(tuple(p))
            normals.append(tuple(n / (np.linalg.norm(n) or 1)))
            return len(verts) - 1

        rings = {}
        for k in {k for f in faces for k in f}:
            p, n = self.pos[k], self.nor[k]
            if k in inward:
                v = inward[k]
                gap = 0 if libre and libre(*self.par[k]) else jour
                rings[k] = [put(p + v * (gap + rond), n), put(p + v * gap - n * rond, n - v / np.linalg.norm(v)),
                            put(p + v * gap - n * rond, -v), put(p + v * gap - n * chant, -v)]
                index[k] = rings[k][0]
            else:
                index[k] = put(p, n)
        out = [tuple(index[k] for k in f) for f in faces]
        for a, b in edges:
            ra, rb = rings[a], rings[b]
            out += [(rb[0], ra[0], ra[1], rb[1]), (rb[2], ra[2], ra[3], rb[3])]
        ring = {k: verts[r[3]] for k, r in rings.items()}
        return (verts, out), normals, ring

    def revers(self, faces, depth, ring, pas=2):
        """Envers d'une région, plus grossier, posé à `depth` sous la tôle et cousu au chant."""
        edges = self.bord(faces)
        keep, names = {}, []
        for f in faces:
            for k in f:
                ij = self.index[k]
                on_axis = abs(self.pos[k][0]) < 1e-5
                if k in ring or on_axis or (ij and ij[0] % pas == 0 and ij[1] % pas == 0):
                    if k not in keep:
                        keep[k] = len(names)
                        names.append(k)
        axis = {}
        for f in faces:
            for a, b in zip(f, f[1:] + f[:1]):
                if abs(self.pos[a][0]) < 1e-5 and abs(self.pos[b][0]) < 1e-5:
                    axis[(a, b)] = 1
        lines = [(keep[a], keep[b]) for a, b in list(edges) + list(axis)]
        key = self._key(faces[0])
        _, _, tris, orig, _, _ = delaunay_2d_cdt([Vector(self.dom[k]) for k in names], lines, [], 0, 1e-7)
        verts, normals, out = [], [], []
        for o in orig:
            k = names[o[0]] if o else names[0]
            p = ring[k] if k in ring else self.pos[k] - self.nor[k] * depth
            verts.append(tuple(p))
            normals.append(tuple(-self.nor[k]))
        for f in tris:
            back = [names[orig[k][0]] for k in f]
            if self._key(back) != key:
                continue
            a, b, c = (np.array(verts[k]) for k in f)
            n = np.cross(b - a, c - a)
            if np.linalg.norm(n) < 1e-10:
                continue
            out.append(tuple(f) if n @ sum(self.nor[k] for k in back) < 0 else (f[0], f[2], f[1]))
        return (verts, out), normals

    def decalee(self, faces, lift, sens=1):
        """Copie d'une région, décalée le long des normales ; `sens` = -1 la retourne."""
        used = sorted({k for f in faces for k in f})
        index = {k: i for i, k in enumerate(used)}
        verts = [tuple(self.pos[k] + self.nor[k] * lift) for k in used]
        normals = [tuple(self.nor[k] * sens) for k in used]
        tris = [tuple(index[k] for k in f)[::sens] for f in faces]
        return (verts, tris), normals


# --- Pièces ---
class Atelier:
    """Range les morceaux par pièce, puis fabrique un objet Blender par pièce."""

    def __init__(self, materials, ride):
        self.mats, self.ride = materials, ride
        self.parts, self.frames = {}, {}

    def poser(self, part, pivot=(0, 0, 0), matrix=None):
        """Origine d'une pièce (repère du sol) ; `matrix` y ajoute une rotation."""
        self.frames[part] = matrix.copy() if matrix else Matrix.Translation(pivot)

    def ajouter(self, part, mesh, mat, orient="auto", normals=None, uv=None, miroir=False, angle=ANGLE):
        """Ajoute un maillage.

        `part` finissant par `*` (ou contenant `*`) : côté droit, et son reflet à gauche.
        `miroir` : ajoute aussi le reflet à la même pièce. `orient` : « auto » (solides fermés),
        un point intérieur, ("dedans", point) pour un creux, ou ("vers", direction).
        """
        verts, faces = mesh
        verts = [tuple(v) for v in verts]
        if not faces:
            return
        uv = None if uv is None else np.array(uv, np.float32).reshape(-1, 2)
        m = bpy.data.meshes.new("provisoire")
        m.from_pydata(verts, [], faces)
        if normals is None:
            if orient == "auto":
                bm = bmesh.new()
                bm.from_mesh(m)
                bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
                bm.to_mesh(m)
                bm.free()
            elif orient is not None:
                if orient[0] == "vers":
                    d = Vector(orient[1])
                    facing = sum(d.dot(p.normal) * p.area for p in m.polygons)
                elif orient[0] == "dedans":
                    c = Vector(orient[1])
                    facing = sum((c - p.center).dot(p.normal) * p.area for p in m.polygons)
                else:
                    c = Vector(orient)
                    facing = sum((p.center - c).dot(p.normal) * p.area for p in m.polygons)
                if facing < 0:
                    if uv is not None:
                        ends = np.cumsum([len(f) for f in faces])
                        uv = np.concatenate([uv[e - len(f):e][::-1] for f, e in zip(faces, ends)])
                    faces = [tuple(f)[::-1] for f in faces]
                    m.clear_geometry()
                    m.from_pydata(verts, [], faces)
            m.shade_smooth()
            m.set_sharp_from_angle(angle=angle)
            loops = np.zeros(len(m.loops) * 3, np.float32)
            m.corner_normals.foreach_get("vector", loops)
            loops = loops.reshape(-1, 3)
            faces = [tuple(p.vertices) for p in m.polygons]
        else:
            normals = np.array(normals, np.float32)
            loops = np.array([normals[k] for f in faces for k in f], np.float32)
        bpy.data.meshes.remove(m)
        v = np.array(verts, np.float64)
        right = part.replace("*", "r")
        self.parts.setdefault(right, []).append((v, faces, loops, uv, mat))
        if "*" in part or miroir:
            left = part.replace("*", "l")
            flip = v * (-1, 1, 1)
            order, n = [], 0
            for f in faces:
                order += list(range(n + len(f) - 1, n - 1, -1))
                n += len(f)
            self.parts.setdefault(left, []).append(
                (flip, [f[::-1] for f in faces], loops[order] * (-1, 1, 1), None if uv is None else uv[order], mat))

    def fabriquer(self, collection, choix=None):
        """Crée les objets ; rend le nombre de triangles par pièce."""
        count = {}
        for label, items in self.parts.items():
            if choix and not choix(label):
                continue
            matrix = self._matrice(label)
            inverse = np.array(matrix.inverted())
            mats = list(dict.fromkeys(i[4] for i in items))
            verts, faces, loops, uvs, slots, n = [], [], [], [], [], 0
            for v, f, l, uv, mat in items:
                key = np.round(v / 2e-5).astype(np.int64)
                _, first, back = np.unique(key, axis=0, return_index=True, return_inverse=True)
                back = back.reshape(-1)
                verts.append(v[first])
                tile = self.mats[mat].get("tuile", 0)
                k = 0
                for q in f:
                    ids = [int(back[i]) for i in q]
                    size = len(q)
                    keep = [i for i in range(size) if ids[i] != ids[i - 1]]  # pointe : le quad devient triangle
                    if len(keep) >= 3 and len({ids[i] for i in keep}) == len(keep):
                        own = l[k:k + size]
                        faces.append(tuple(ids[i] + n for i in keep))
                        loops.append(own[keep])
                        slots.append(mats.index(mat))
                        uvs.append((uv[k:k + size] if uv is not None else self._uv(v[list(q)], own, tile))[keep])
                    k += size
                n += len(first)
            v = np.concatenate(verts) @ inverse[:3, :3].T + inverse[:3, 3]
            normals = np.concatenate(loops) @ inverse[:3, :3].T
            m = bpy.data.meshes.new(label)
            m.from_pydata(v.tolist(), [], faces)
            for name in mats:
                m.materials.append(self.mats[name])
            m.polygons.foreach_set("material_index", slots)
            m.uv_layers.new(name="UVMap").data.foreach_set("uv", np.concatenate(uvs).astype(np.float32).ravel())
            m.shade_smooth()
            normals /= np.maximum(np.linalg.norm(normals, axis=1, keepdims=True), 1e-9)
            m.normals_split_custom_set(normals.tolist())
            m.update()
            o = bpy.data.objects.new(label, m)
            o.matrix_world = Matrix.Translation((0, 0, -self.ride)) @ matrix
            collection.objects.link(o)
            m.calc_loop_triangles()
            count[label] = len(m.loop_triangles)
        return count

    def _matrice(self, label):
        if label in self.frames:
            return self.frames[label]
        head, _, tail = label.partition(".")
        for right in (head[:-1] + "r" + ("." + tail if tail else ""), label[:-1] + "r"):
            if right in self.frames and right != label:
                m = self.frames[right].copy()
                m.translation.x *= -1
                return m
        owner = label.split(".")[0]
        if owner != label:
            return self._matrice(owner)
        items = np.concatenate([i[0] for i in self.parts[label]])
        self.frames[label] = Matrix.Translation(((items.min(0) + items.max(0)) / 2).tolist())
        return self.frames[label]

    @staticmethod
    def _uv(p, n, tile):
        if not tile:
            return np.zeros((len(p), 2))
        n = n.sum(0)
        axis = int(np.argmax(np.abs(n)))
        s = 1 if n[axis] >= 0 else -1
        a, b = ((1, 2), (0, 2), (0, 1))[axis]
        u = p[:, a] * (s if axis != 1 else -s)
        return np.stack([u, p[:, b]], 1) / tile
