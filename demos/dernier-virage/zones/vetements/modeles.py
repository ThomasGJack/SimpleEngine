"""Modèles de la soufflerie, faits dans Blender (bpy), sans fenêtre.

usage : python3 modeles.py DOSSIER_ASSETS_DU_MOTEUR DOSSIER_DE_SORTIE
Repère Blender : Z en haut. Le +Z du moteur (sens du souffle) est le -Y de Blender.
"""
import math
import os
import sys

import bpy
from mathutils import Matrix, Vector

ENGINE, OUT = sys.argv[-2], sys.argv[-1]
os.makedirs(OUT, exist_ok=True)

RED = (0.72, 0.045, 0.03)
BLUE = (0.02, 0.13, 0.62)
CREAM = (0.85, 0.78, 0.62)
STEEL = (0.35, 0.36, 0.38)
DARK = (0.03, 0.032, 0.038)
GOLD = (0.95, 0.55, 0.05)


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def material(label, color, rough=0.5, metal=0.0, glow=None, alpha=1.0):
    m = bpy.data.materials.new(label)
    m.use_nodes = True
    n = m.node_tree.nodes["Principled BSDF"]
    n.inputs["Base Color"].default_value = (*color, 1)
    n.inputs["Roughness"].default_value = rough
    n.inputs["Metallic"].default_value = metal
    n.inputs["Alpha"].default_value = alpha
    if glow:
        n.inputs["Emission Color"].default_value = (*glow, 1)
        n.inputs["Emission Strength"].default_value = 1
    if alpha < 1:
        m.surface_render_method = "BLENDED"
    return m


def mesh(name, verts, faces, mats, face_mats=None, smooth=False):
    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    for m in mats:
        me.materials.append(m)
    for i, p in enumerate(me.polygons):
        p.use_smooth = smooth
        if face_mats:
            p.material_index = face_mats[i]
    me.update()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    return o


def lathe(name, profile, steps, mats, pick=None, smooth=True):
    """Surface de révolution autour de Y ; profil fermé de points (rayon, y)."""
    n = len(profile)
    verts, faces, fm = [], [], []
    for i in range(steps):
        a = math.tau * i / steps
        verts += [(r * math.cos(a), y, r * math.sin(a)) for r, y in profile]
    for i in range(steps):
        for j in range(n):
            a, b = i * n + j, i * n + (j + 1) % n
            c, d = ((i + 1) % steps) * n + (j + 1) % n, ((i + 1) % steps) * n + j
            faces.append((a, b, c, d))
            fm.append(pick(i, j) if pick else 0)
    o = mesh(name, verts, faces, mats, fm, smooth)
    fix_normals(o)
    return o


def fix_normals(o):
    import bmesh
    b = bmesh.new()
    b.from_mesh(o.data)
    bmesh.ops.recalc_face_normals(b, faces=b.faces)
    b.to_mesh(o.data)
    b.free()


def tube(name, points, radius, mat, sides=8, closed=False):
    c = bpy.data.curves.new(name, "CURVE")
    c.dimensions = "3D"
    c.bevel_depth = radius
    c.bevel_resolution = max(1, sides // 4)
    s = c.splines.new("POLY")
    s.points.add(len(points) - 1)
    for p, q in zip(s.points, points):
        p.co = (*q, 1)
    s.use_cyclic_u = closed
    o = bpy.data.objects.new(name, c)
    o.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(o)
    return to_mesh(o)


def to_mesh(o):
    bpy.ops.object.select_all(action="DESELECT")
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.convert(target="MESH")
    return bpy.context.view_layer.objects.active


def box(name, size, at, mat, bevel=0.02):
    bpy.ops.mesh.primitive_cube_add(size=1, location=at)
    o = bpy.context.active_object
    o.name = name
    o.scale = size
    bpy.ops.object.transform_apply(scale=True)
    o.data.materials.append(mat)
    if bevel:
        m = o.modifiers.new("biseau", "BEVEL")
        m.width, m.segments = bevel, 2
        bpy.ops.object.modifier_apply(modifier="biseau")
    return o


def join(name):
    objs = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    if len(objs) > 1:
        bpy.ops.object.join()
    o = bpy.context.active_object
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    o.name = o.data.name = name
    return o


def export(name, anim=False):
    path = os.path.join(OUT, name + ".glb")
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(filepath=path, export_format="GLB", use_selection=True, export_yup=True,
                              export_apply=not anim, export_animations=anim, export_skins=anim,
                              export_animation_mode="ACTIONS", export_force_sampling=True)
    print("exporté :", path, os.path.getsize(path))


def spin_rig(obj, axis, turns_frames, clip):
    """Un seul os, qui tourne sans fin autour de `axis`."""
    arm = bpy.data.armatures.new("os")
    rig = bpy.data.objects.new("rig", arm)
    bpy.context.scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    b = arm.edit_bones.new("axe")
    b.head, b.tail = (0, 0, 0), Vector(axis)
    bpy.ops.object.mode_set(mode="OBJECT")
    g = obj.vertex_groups.new(name="axe")
    g.add(range(len(obj.data.vertices)), 1.0, "REPLACE")
    obj.parent = rig
    obj.modifiers.new("rig", "ARMATURE").object = rig
    bpy.context.scene.render.fps = 24
    pose = rig.pose.bones["axe"]
    pose.rotation_mode = "QUATERNION"
    rig.animation_data_create()
    act = bpy.data.actions.new(clip)
    rig.animation_data.action = act
    bpy.context.scene.frame_start, bpy.context.scene.frame_end = 0, turns_frames
    for k in range(9):
        q = Matrix.Rotation(math.tau * k / 8, 4, "Y").to_quaternion()
        if k > 4:
            q.negate()
        pose.rotation_quaternion = q
        pose.keyframe_insert("rotation_quaternion", frame=round(turns_frames * k / 8))


# Ventilateur : anneau de 1,3 m de rayon, grille avant, moteur derrière. Origine au moyeu.
def fan(name, color):
    reset()
    paint, dark, steel = material("peinture", color, 0.35), material("noir", DARK, 0.6), material("acier", STEEL, 0.35, 0.9)
    cream = material("creme", CREAM, 0.45)
    ring = [(1.30, -0.36), (1.42, -0.42), (1.5, -0.3), (1.5, 0.3), (1.42, 0.42), (1.30, 0.36)]
    lathe("anneau", ring, 48, [paint, cream], lambda i, j: 1 if j == 2 and (i // 4) % 3 == 0 else 0)
    for r in (0.45, 0.8, 1.12):
        pts = [(r * math.cos(math.tau * i / 40), -0.36, r * math.sin(math.tau * i / 40)) for i in range(40)]
        tube("grille", pts, 0.012, steel, 4, True)
    for i in range(12):
        a = math.tau * i / 12
        tube("rayon", [(0.18 * math.cos(a), -0.38, 0.18 * math.sin(a)), (1.38 * math.cos(a), -0.36, 1.38 * math.sin(a))], 0.012, steel, 4)
    lathe("nez", [(0.001, -0.42), (0.14, -0.41), (0.2, -0.36), (0.001, -0.34)], 24, [paint])
    lathe("moteur", [(0.001, 0.12), (0.26, 0.12), (0.3, 0.2), (0.3, 0.62), (0.2, 0.75), (0.001, 0.75)], 28, [dark])
    for i in range(4):
        a = math.tau * (i + 0.5) / 4
        tube("bras", [(0.2 * math.cos(a), 0.34, 0.2 * math.sin(a)), (1.4 * math.cos(a), 0.3, 1.4 * math.sin(a))], 0.035, steel, 8)
    join(name)
    export(name)


# Hélice : quatre pales vrillées, un tour en une demi-seconde, clip « tourne ».
def blades():
    reset()
    mat, tip, dark = material("pale", CREAM, 0.4), material("bout", (0.9, 0.35, 0.03), 0.4), material("moyeu", DARK, 0.5)
    for k in range(4):
        verts, faces, fm = [], [], []
        n = 9
        for i in range(n):
            t = i / (n - 1)
            r = 0.14 + 1.1 * t
            pitch = math.radians(52 - 30 * t)
            w = 0.13 + 0.16 * math.sin(math.pi * min(1, 0.25 + t * 0.75))
            for s, h in ((-1, 0), (-0.3, 0.035), (0.4, 0.03), (1, 0), (0.4, -0.012), (-0.3, -0.012)):
                u, v = s * w, h
                verts.append((u * math.cos(pitch) - v * math.sin(pitch), u * math.sin(pitch) + v * math.cos(pitch), r))
        for i in range(n - 1):
            for j in range(6):
                a, b = i * 6 + j, i * 6 + (j + 1) % 6
                faces.append((a, b, b + 6, a + 6))
                fm.append(1 if i == n - 2 else 0)
        faces.append(tuple(range((n - 1) * 6, n * 6)))
        fm.append(1)
        o = mesh("pale", verts, faces, [mat, tip], fm, True)
        o.rotation_euler = (0, math.tau * k / 4, 0)
        fix_normals(o)
    lathe("moyeu", [(0.001, -0.14), (0.12, -0.12), (0.17, -0.02), (0.17, 0.12), (0.001, 0.14)], 24, [dark])
    o = join("helice")
    spin_rig(o, (0, 1, 0), 12, "tourne")
    export("helice", True)


# Pied : socle rond lesté et fourche. Origine au sol.
def stand():
    reset()
    steel, dark, hazard = material("acier", STEEL, 0.4, 0.8), material("fonte", DARK, 0.7), material("jaune", GOLD, 0.5)
    o = lathe("socle", [(0.001, 0), (0.95, 0), (0.95, 0.12), (0.85, 0.2), (0.001, 0.2)], 40, [dark, hazard],
              lambda i, j: 1 if j == 2 and (i // 2) % 2 == 0 else 0)
    o.data.transform(Matrix.Rotation(math.pi / 2, 4, "X"))
    fix_normals(o)
    tube("mat", [(0, 0.35, 0.15), (0, 0.35, 1.55)], 0.11, steel, 16)
    tube("bras", [(0, 0.35, 0.9), (0, 0.62, 1.2), (0, 0.55, 1.8)], 0.06, steel, 12)
    join("pied")
    export("pied")


# Ballon de plage de 1 m de diamètre, huit quartiers.
def ball(name, a, b):
    reset()
    ma, mb, cap = material("a", a, 0.28), material("b", b, 0.28), material("cap", CREAM, 0.3)
    n, m = 32, 16
    verts, faces, fm = [], [], []
    for j in range(m + 1):
        p = math.pi * j / m
        for i in range(n):
            t = math.tau * i / n
            verts.append((0.5 * math.sin(p) * math.cos(t), 0.5 * math.sin(p) * math.sin(t), 0.5 * math.cos(p)))
    for j in range(m):
        for i in range(n):
            q = [j * n + i, (j + 1) * n + i, (j + 1) * n + (i + 1) % n, j * n + (i + 1) % n]
            faces.append(tuple(q))
            fm.append(2 if j in (0, m - 1) else (i // 4) % 2)
    o = mesh(name, verts, faces, [ma, mb, cap], fm, True)
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(o.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-4)
    bm.to_mesh(o.data)
    bm.free()
    export(name)


# But gonflable : arche rayée de 5 m d'ouverture. Origine au sol, au centre. Vu de face le long de Y.
def goal(name, color):
    reset()
    paint, cream = material("toile", color, 0.45), material("blanc", CREAM, 0.5)
    path = [(-2.85, 0)]
    path += [(-2.85, z) for z in (0.6, 1.2, 1.8, 2.3)]
    path += [(-2.85 + 0.75 * (1 - math.cos(a)), 2.3 + 0.75 * math.sin(a)) for a in (math.radians(d) for d in (22, 45, 68, 90))]
    path += [(x, 3.05) for x in (-1.4, -0.7, 0, 0.7, 1.4)]
    path += [(-x, z) for x, z in reversed(path[:9])]
    sides, r = 16, 0.34
    verts, faces, fm = [], [], []
    for k, (x, z) in enumerate(path):
        p, q = path[max(0, k - 1)], path[min(len(path) - 1, k + 1)]
        d = Vector((q[0] - p[0], 0, q[1] - p[1])).normalized()
        side = Vector((d.z, 0, -d.x))
        for i in range(sides):
            a = math.tau * i / sides
            v = Vector((x, 0, z)) + side * (r * math.cos(a)) + Vector((0, r * math.sin(a), 0))
            verts.append(tuple(v))
    for k in range(len(path) - 1):
        for i in range(sides):
            a, b = k * sides + i, k * sides + (i + 1) % sides
            faces.append((a, b, b + sides, a + sides))
            fm.append((k // 2) % 2)
    o = mesh("arche", verts, faces, [paint, cream], fm, True)
    fix_normals(o)
    join(name)
    export(name)


# Enseigne : lettres en relief sur un bandeau. Origine au centre, lue depuis +Z du moteur (-Y).
def sign(name, lines, width, height):
    reset()
    board, frame = material("fond", (0.025, 0.05, 0.09), 0.6), material("cadre", GOLD, 0.35, 0.6)
    glow = material("lettres", (1, 0.85, 0.55), 0.4, 0, (1.0, 0.72, 0.35))
    box("fond", (width, 0.12, height), (0, 0, 0), board)
    for z in (-height / 2, height / 2):
        box("cadre", (width + 0.12, 0.2, 0.08), (0, 0, z), frame, 0.015)
    for x in (-width / 2, width / 2):
        box("cadre", (0.08, 0.2, height), (x, 0, 0), frame, 0.015)
    for text, size, z in lines:
        c = bpy.data.curves.new("texte", "FONT")
        c.body, c.size, c.extrude, c.resolution_u = text, size, 0.02, 3
        c.align_x, c.align_y = "CENTER", "CENTER"
        o = bpy.data.objects.new("texte", c)
        o.data.materials.append(glow)
        bpy.context.scene.collection.objects.link(o)
        o.rotation_euler = (math.pi / 2, 0, 0)
        o.location = (0, -0.09, z)
        to_mesh(o)
    join(name)
    export(name)


# Tornade : rubans clairs en spirale, qui tournent sans fin. 6 m de haut.
def twister():
    reset()
    dust = material("air", (0.75, 0.72, 0.66), 0.9, 0, None, 0.45)
    pale = material("air_clair", (0.9, 0.92, 0.95), 0.9, 0, None, 0.3)
    for k in range(5):
        verts, faces = [], []
        n = 60
        for i in range(n + 1):
            t = i / n
            a = math.tau * (k / 5 + 1.6 * t)
            r = 0.25 + 1.5 * t ** 1.4 + 0.12 * math.sin(9 * t + k)
            w = 0.18 + 0.4 * math.sin(math.pi * t)
            z = 6 * t
            verts += [(r * math.cos(a), r * math.sin(a), z - w), (1.06 * r * math.cos(a), 1.06 * r * math.sin(a), z + w)]
        for i in range(n):
            a = 2 * i
            faces.append((a, a + 1, a + 3, a + 2))
        o = mesh("ruban", verts, faces, [dust if k % 2 else pale], None, True)
        d = o.copy()
        d.data = o.data.copy()
        bpy.context.scene.collection.objects.link(d)
        d.data.flip_normals()
    o = join("tornade")
    spin_rig(o, (0, 0, 1), 20, "tourne")
    export("tornade", True)


# Rambarde : panneau plein de 4 m × 1,3 m, bandes obliques. Origine au sol.
def barrier(name, color):
    reset()
    paint, cream, foot = material("panneau", color, 0.5), material("bande", CREAM, 0.5), material("pied", DARK, 0.7)
    box("panneau", (3.96, 0.12, 1.1), (0, 0, 0.72), paint, 0.03)
    box("bande", (3.97, 0.14, 0.16), (0, 0, 1.0), cream, 0.01)
    box("lisse", (3.98, 0.2, 0.1), (0, 0, 1.28), foot, 0.03)
    for x in (-1.6, 0, 1.6):
        box("pied", (0.14, 0.5, 0.18), (x, 0, 0.09), foot, 0.02)
    join(name)
    export(name)


fan("ventilateur_rouge", RED)
fan("ventilateur_bleu", BLUE)
fan("ventilateur_or", (0.5, 0.36, 0.12))
blades()
stand()
ball("ballon_plage", (0.8, 0.1, 0.05), (0.05, 0.35, 0.75))
ball("ballon_or", (0.98, 0.6, 0.05), (0.95, 0.85, 0.6))
goal("but_rouge", RED)
goal("but_bleu", BLUE)
sign("enseigne", [("LA SOUFFLERIE", 0.95, 0.12), ("ballons, voiles et défilé", 0.36, -0.55)], 9.0, 1.9)
sign("panneau_defile", [("LE DÉFILÉ", 0.6, 0.17), ("levier : force du vent", 0.27, -0.3)], 4.4, 1.15)
twister()
barrier("rambarde_rouge", RED)
barrier("rambarde_bleue", BLUE)


# Mannequins : les pièces de personnage du moteur, réunies en un seul modèle animé. Le serveur ne
# connaît pas le composant « Character » : un modèle simple, lui, voyage jusqu'aux joueurs. Les
# tissus (cape, jupe, cheveux longs) sont ajoutés dans la scène, pour que le vent les porte.
def clasp():
    """Barre dorée qui tient la cape d'un joueur (origine : coin haut gauche de la cape)."""
    reset()
    gold = material("dorure", (0.85, 0.55, 0.12), 0.3, 0.9)
    tube("barre", [(0, 0, 0), (0.09, 0.012, 0.02), (0.45, 0.012, 0.02), (0.54, 0, 0)], 0.018, gold)
    join("agrafe")
    export("agrafe")


clasp()


def rgb(h):
    c = [int(h[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return tuple(x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c)


def steady(o, lower):
    """Le catalogue attache des sommets de la taille aux bras : ils étirent le pantalon à chaque pas."""
    arms = {g.index for g in o.vertex_groups if g.name.startswith("bras")}
    if not arms:
        return
    for v in o.data.vertices:
        if any(g.group in arms for g in v.groups) and (lower or abs(v.co.x) < 0.185):
            for i in arms:
                o.vertex_groups[i].remove([v.index])
            o.vertex_groups["torse" if v.co.z > 1.05 else "bassin"].add([v.index], 1.0, "REPLACE")


def mannequin(name, pieces, colors):
    reset()
    rig, parts = None, []
    for piece in pieces:
        before = set(bpy.data.objects)
        bpy.ops.import_scene.gltf(filepath=os.path.join(ENGINE, "characters", piece.split("_")[0], piece + ".glb"))
        for o in set(bpy.data.objects) - before:
            if o.type == "ARMATURE":
                rig = rig or o
            elif o.parent is None:
                bpy.data.objects.remove(o)
            else:
                parts.append(o)
    for o in parts:
        if o.data.shape_keys:
            o.shape_key_clear()
        for mod in o.modifiers:
            if mod.type == "ARMATURE":
                mod.object = rig
        steady(o, o.name.startswith("bas_"))
        o.parent = rig
        for m in o.data.materials:
            key = m.name.split(".")[0]
            if key in colors:
                n = m.node_tree.nodes["Principled BSDF"]
                for link in list(n.inputs["Base Color"].links):
                    m.node_tree.links.remove(link)
                n.inputs["Base Color"].default_value = (*rgb(colors[key]), 1)
                n.inputs["Roughness"].default_value = 0.55 if key in ("peau", "cheveux", "chaussures") else 0.8
    for o in [o for o in bpy.data.objects if o.type == "ARMATURE" and o != rig]:
        bpy.data.objects.remove(o)
    for a in list(bpy.data.actions):
        if "." in a.name:
            bpy.data.actions.remove(a)
    export(name, True)


BODY = ["yeux_ronds", "chaussures_bottes"]
mannequin("mannequin_1", ["corps_mince", "tete_ovale", "cheveux_courts", "haut_tshirt", "bas_pantalon", *BODY],
          dict(peau="#e2b08c", iris="#4a6b2f", cheveux="#6b2f12", haut="#e4d5b2", bas="#33302c", chaussures="#3a2417"))
mannequin("mannequin_2", ["corps_moyen", "tete_ovale", "cheveux_courts", "haut_pull", "bas_pantalon", *BODY],
          dict(peau="#c98d64", iris="#4b2f1c", cheveux="#20160f", haut="#2c3a55", bas="#23252c", chaussures="#1c1510"))
mannequin("mannequin_3", ["corps_moyen", "tete_ronde", "cheveux_courts", "haut_debardeur", "bas_pantalon", *BODY],
          dict(peau="#f0c6a4", iris="#2f5d8a", cheveux="#d9a53a", haut="#f2ece0", bas="#4a1f4d", chaussures="#59351d"))
mannequin("mannequin_4", ["corps_costaud", "tete_ronde", "cheveux_courts", "haut_pull", "bas_pantalon", *BODY],
          dict(peau="#8a5a3c", iris="#22150d", cheveux="#0f0d0c", haut="#1a1d22", bas="#5b4632", chaussures="#2b1c12"))
mannequin("mannequin_5", ["corps_mince", "tete_ronde", "cheveux_chignon", "haut_tshirt", "bas_short", *BODY],
          dict(peau="#e8b995", iris="#3a6d6a", cheveux="#8d1f12", haut="#163a5c", bas="#d98b1c", chaussures="#6b4a2c"))
