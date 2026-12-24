"""Formes communes aux modèles du port. Blender : Z en haut, l'avant regarde +Y ; l'export glTF
passe au repère du moteur (Y en haut, avant vers -Z). Mètres partout."""
import math

import bpy  # avant bmesh, qu’il installe
import bmesh  # noqa: I001
from mathutils import Matrix, Vector

MATIERES = {}


def vider():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    MATIERES.clear()


def matiere(nom, couleur, rugosite=0.5, metal=0.0, alpha=1.0, emission=0.0):
    if nom in MATIERES:
        return MATIERES[nom]
    m = bpy.data.materials.new(nom)
    m.use_nodes = True
    n = m.node_tree.nodes["Principled BSDF"]
    n.inputs["Base Color"].default_value = (*couleur, 1.0)
    n.inputs["Roughness"].default_value = rugosite
    n.inputs["Metallic"].default_value = metal
    n.inputs["Alpha"].default_value = alpha
    if emission:
        n.inputs["Emission Color"].default_value = (*couleur, 1.0)
        n.inputs["Emission Strength"].default_value = emission
    if alpha < 1.0:
        m.surface_render_method = "BLENDED"
    m.use_backface_culling = alpha >= 1.0
    MATIERES[nom] = m
    return m


def objet(nom, points, faces, mat, lisse=None, epaisseur=0.0, double=False, dehors=None):
    """Maillage ; `lisse` : angle (degrés) sous lequel une arête s'adoucit."""
    me = bpy.data.meshes.new(nom)
    me.from_pydata([tuple(p) for p in points], [], faces)
    ob = bpy.data.objects.new(nom, me)
    bpy.context.collection.objects.link(ob)
    ob.data.materials.append(mat)
    bm = bmesh.new()
    bm.from_mesh(me)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-4)
    bmesh.ops.dissolve_degenerate(bm, edges=bm.edges, dist=1e-4)
    if not double:
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        if dehors is not None:
            # Peau ouverte : la face peinte tourne le dos à l'axe (x, z) donné.
            sens = 0.0
            for face in bm.faces:
                c = face.calc_center_median()
                sens += face.calc_area() * face.normal.dot(Vector((c.x - dehors[0], 0, c.z - dehors[1])))
            if sens < 0:
                bmesh.ops.reverse_faces(bm, faces=bm.faces)
    bm.to_mesh(me)
    bm.free()
    if epaisseur:
        s = ob.modifiers.new("epaisseur", "SOLIDIFY")
        s.thickness = epaisseur
        s.offset = 0.0
    if lisse is not None:
        me.shade_smooth()
        me.set_sharp_from_angle(angle=math.radians(lisse))
    return ob


def biseau(ob, largeur, pas=2):
    b = ob.modifiers.new("biseau", "BEVEL")
    b.width = largeur
    b.segments = pas
    b.limit_method = "ANGLE"
    return ob


def boite(nom, centre, taille, mat, coin=0.0, tourne=(0, 0, 0), pas=2):
    x, y, z = (t / 2 for t in taille)
    p = [(sx * x, sy * y, sz * z) for sz in (-1, 1) for sy in (-1, 1) for sx in (-1, 1)]
    f = [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]
    r = Matrix.Rotation(math.radians(tourne[2]), 3, "Z") @ Matrix.Rotation(
        math.radians(tourne[1]), 3, "Y") @ Matrix.Rotation(math.radians(tourne[0]), 3, "X")
    ob = objet(nom, [r @ Vector(q) + Vector(centre) for q in p], f, mat)
    if coin:
        biseau(ob, coin, pas)
        ob.data.shade_smooth()
        ob.data.set_sharp_from_angle(angle=math.radians(50))
    return ob


def tube(nom, points, rayon, mat, cotes=10, ferme=False):
    """Tube de rayon constant (ou un rayon par point) le long de `points`."""
    pts = [Vector(p) for p in points]
    rayons = rayon if isinstance(rayon, (list, tuple)) else [rayon] * len(pts)
    verts, faces = [], []
    haut = Vector((0, 0, 1))
    n = len(pts)
    for i, p in enumerate(pts):
        a, b = (pts[(i - 1) % n], pts[(i + 1) % n]) if ferme else (pts[max(i - 1, 0)], pts[min(i + 1, n - 1)])
        d = (b - a).normalized()
        u = d.cross(haut if abs(d.z) < 0.95 else Vector((1, 0, 0))).normalized()
        v = d.cross(u)
        for k in range(cotes):
            t = 2 * math.pi * k / cotes
            verts.append(p + (u * math.cos(t) + v * math.sin(t)) * rayons[i])
    for i in range(n if ferme else n - 1):
        j = (i + 1) % n
        for k in range(cotes):
            l = (k + 1) % cotes
            faces.append((i * cotes + k, i * cotes + l, j * cotes + l, j * cotes + k))
    if not ferme:
        faces.append(tuple(range(cotes)))
        faces.append(tuple((n - 1) * cotes + k for k in range(cotes)))
    return objet(nom, verts, faces, mat, lisse=40)


def tour(nom, profil, mat, axe="Z", centre=(0, 0, 0), cotes=32, lisse=35, arc=(0, 360)):
    """Révolution de `profil` [(rayon, hauteur)] autour de `axe`."""
    verts, faces = [], []
    plein = arc[1] - arc[0] >= 360
    pas = cotes if plein else cotes + 1
    for r, h in profil:
        for k in range(pas):
            t = math.radians(arc[0] + (arc[1] - arc[0]) * k / cotes)
            c, s = r * math.cos(t), r * math.sin(t)
            p = {"Z": (c, s, h), "Y": (c, h, s), "X": (h, c, s)}[axe]
            verts.append(Vector(p) + Vector(centre))
    for i in range(len(profil) - 1):
        for k in range(cotes):
            l = (k + 1) % pas
            faces.append((i * pas + k, i * pas + l, (i + 1) * pas + l, (i + 1) * pas + k))
    return objet(nom, verts, faces, mat, lisse=lisse)


def tranches(nom, lignes, mat, lisse=30, bouts=(True, True), epaisseur=0.0, boucle=False, dehors=None):
    """Peau tendue sur des sections qui ont le même nombre de points."""
    n = len(lignes[0])
    verts = [p for ligne in lignes for p in ligne]
    faces = []
    for i in range(len(lignes) - 1):
        for k in range(n if boucle else n - 1):
            l = (k + 1) % n
            faces.append((i * n + k, i * n + l, (i + 1) * n + l, (i + 1) * n + k))
    if bouts[0]:
        faces.append(tuple(range(n)))
    if bouts[1]:
        faces.append(tuple((len(lignes) - 1) * n + k for k in range(n)))
    return objet(nom, verts, faces, mat, lisse=lisse, epaisseur=epaisseur, dehors=dehors)


def interp(table, t):
    """Valeur en `t` d'une table [(t, v…)] par courbe de Catmull-Rom."""
    if t <= table[0][0]:
        return table[0][1:]
    if t >= table[-1][0]:
        return table[-1][1:]
    i = max(k for k in range(len(table) - 1) if table[k][0] <= t)
    p1, p2 = table[i], table[i + 1]
    p0, p3 = table[max(i - 1, 0)], table[min(i + 2, len(table) - 1)]
    u = (t - p1[0]) / (p2[0] - p1[0])
    out = []
    for k in range(1, len(p1)):
        m1 = (p2[k] - p0[k]) / max(p2[0] - p0[0], 1e-6) * (p2[0] - p1[0])
        m2 = (p3[k] - p1[k]) / max(p3[0] - p1[0], 1e-6) * (p2[0] - p1[0])
        out.append((2 * u**3 - 3 * u**2 + 1) * p1[k] + (u**3 - 2 * u**2 + u) * m1
                   + (-2 * u**3 + 3 * u**2) * p2[k] + (u**3 - u**2) * m2)
    return out


def helice(centre, rayon, mat, pales=3, moyeu=0.05):
    tour("moyeu", [(0.0, moyeu * 1.6), (moyeu * 0.7, moyeu * 1.2), (moyeu, 0), (moyeu, -moyeu * 2), (0.0, -moyeu * 2)],
         mat, "Y", centre, 16)
    for i in range(pales):
        a = 2 * math.pi * i / pales
        verts, faces = [], []
        for j in range(7):
            r = moyeu * 0.8 + (rayon - moyeu * 0.8) * j / 6
            corde = rayon * 0.62 * math.sin(math.pi * (0.18 + 0.78 * j / 6)) ** 0.7
            vrille = math.radians(62 - 38 * j / 6)
            for k in range(5):
                c = corde * (k / 4 - 0.5)
                y, w = c * math.sin(vrille), c * math.cos(vrille)
                t = a + w / max(r, 0.02) * 0.9
                verts.append((centre[0] + r * math.cos(t), centre[1] + y, centre[2] + r * math.sin(t)))
        for j in range(6):
            for k in range(4):
                faces.append((j * 5 + k, j * 5 + k + 1, j * 5 + k + 6, j * 5 + k + 5))
        objet(f"pale_{i}", verts, faces, mat, lisse=60, epaisseur=0.012 * rayon / 0.2)


def exporter(chemin):
    """Un seul maillage par matière : le moteur dessine moins de paquets."""
    bpy.ops.object.select_all(action="SELECT")
    for ob in bpy.context.scene.objects:
        if ob.type == "MESH":
            bpy.context.view_layer.objects.active = ob
            break
    bpy.ops.object.convert(target="MESH")
    par = {}
    for ob in list(bpy.context.scene.objects):
        if ob.type == "MESH":
            par.setdefault(ob.data.materials[0].name, []).append(ob)
    for nom, obs in par.items():
        bpy.ops.object.select_all(action="DESELECT")
        for ob in obs:
            ob.select_set(True)
        bpy.context.view_layer.objects.active = obs[0]
        if len(obs) > 1:
            bpy.ops.object.join()
        obs[0].name = nom
    tris = sum(len(p.vertices) - 2 for o in bpy.context.scene.objects if o.type == "MESH" for p in o.data.polygons)
    bpy.ops.export_scene.gltf(filepath=str(chemin), export_format="GLB", export_yup=True, export_apply=True)
    print(f"{chemin} : {tris} triangles, {len(par)} matières")
