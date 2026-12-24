#!/usr/bin/env python3
"""Modèles de l'aérodrome, faits par script. usage : modeles.py DOSSIER_GLB DOSSIER_TEXTURES
Repère de Blender : z en haut, l'avant regarde +Y ; l'export le ramène à celui du moteur (avant −Z)."""
import json
import struct
import math
import sys

import bpy  # avant bmesh, que ce paquet apporte
import bmesh  # noqa: I001
from mathutils import Matrix, Vector

OUT, TEX = sys.argv[-2], sys.argv[-1]
MATS = {}


def mat(name, color, rough=0.5, metal=0.0, glow=0.0, alpha=1.0, image=None):
    if name in MATS:
        return MATS[name]
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    b.inputs["Alpha"].default_value = alpha
    if alpha < 1:
        m.surface_render_method = "BLENDED"
    if glow:
        b.inputs["Emission Color"].default_value = (*color, 1)
        b.inputs["Emission Strength"].default_value = glow
    if image:
        n = m.node_tree.nodes.new("ShaderNodeTexImage")
        n.image = bpy.data.images.load(image)
        m.node_tree.links.new(n.outputs["Color"], b.inputs["Base Color"])
    MATS[name] = m
    return m


def clear():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    MATS.clear()


def obj(name, bm, material, smooth=None):
    me = bpy.data.meshes.new(name)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(me)
    bm.free()
    me.materials.append(material)
    o = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(o)
    if smooth:
        for p in me.polygons:
            p.use_smooth = True
        me.set_sharp_from_angle(angle=math.radians(smooth))
    return o


def box(at, size, material, turn=(0, 0, 0), bevel=0.0):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1)
    bmesh.ops.scale(bm, vec=size, verts=bm.verts)
    if bevel:
        bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=2, affect="EDGES", profile=0.7)
    m = Matrix.Translation(at) @ (Matrix.Rotation(turn[2], 4, "Z") @ Matrix.Rotation(turn[1], 4, "Y") @ Matrix.Rotation(turn[0], 4, "X"))
    bmesh.ops.transform(bm, matrix=m, verts=bm.verts)
    return obj("boite", bm, material, 35 if bevel else None)


def rod(a, b, r, material, r2=None, seg=16):
    a, b = Vector(a), Vector(b)
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=seg, radius1=r, radius2=r if r2 is None else r2, depth=(b - a).length)
    q = (b - a).to_track_quat("Z", "Y").to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=Matrix.Translation((a + b) / 2) @ q, verts=bm.verts)
    return obj("tube", bm, material, 40)


def ball(at, size, material, seg=24):
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=seg, v_segments=seg // 2, radius=1)
    bmesh.ops.transform(bm, matrix=Matrix.Translation(at) @ Matrix.Diagonal((*size, 1)), verts=bm.verts)
    return obj("boule", bm, material, 80)


def ring(at, axis, big, small, material, seg=48, sub=12):
    """Tore d'axe `axis`."""
    bm = bmesh.new()
    rows = []
    for i in range(seg):
        a = math.tau * i / seg
        rows.append([bm.verts.new(((big + small * math.cos(b)) * math.cos(a), (big + small * math.cos(b)) * math.sin(a), small * math.sin(b)))
                     for b in (math.tau * k / sub for k in range(sub))])
    for i in range(seg):
        for k in range(sub):
            bm.faces.new((rows[i][k], rows[(i + 1) % seg][k], rows[(i + 1) % seg][(k + 1) % sub], rows[i][(k + 1) % sub]))
    q = Vector(axis).to_track_quat("Z", "Y").to_matrix().to_4x4()
    bmesh.ops.transform(bm, matrix=Matrix.Translation(at) @ q, verts=bm.verts)
    return obj("tore", bm, material, 80)


def loft(sections, material, seg=36, power=2.4, mirror=1):
    """Coque : sections (y, demi-largeur, demi-hauteur, z), en superellipse."""
    bm = bmesh.new()
    rows = []
    for y, w, h, z in sections:
        row = []
        for i in range(seg):
            a = math.tau * i / seg
            c, s = math.cos(a), math.sin(a)
            k = 2 / power
            row.append(bm.verts.new((w * math.copysign(abs(c) ** k, c), y, z + h * math.copysign(abs(s) ** k, s))))
        rows.append(row)
    for a, b in zip(rows, rows[1:]):
        for i in range(seg):
            bm.faces.new((a[i], a[(i + 1) % seg], b[(i + 1) % seg], b[i]))
    bm.faces.new(rows[0])
    bm.faces.new(rows[-1])
    return obj("coque", bm, material, 50)


def wing(root, tip, chord_r, chord_t, thick, material, sweep=0.0, camber=0.02):
    """Aile de `root` à `tip` ; la corde suit −Y, bord d'attaque vers +Y."""
    prof = [(0.5, 0.0), (0.46, 0.45), (0.36, 0.8), (0.18, 1.0), (-0.1, 0.85), (-0.35, 0.4), (-0.5, 0.03),
            (-0.35, -0.12), (-0.1, -0.3), (0.18, -0.42), (0.36, -0.4), (0.46, -0.25)]
    root, tip = Vector(root), Vector(tip)
    side = (tip - root).normalized()
    up = Vector((0, 1, 0)).cross(side)
    if up.z < 0 or (abs(up.z) < 1e-3 and up.x < 0):
        up = -up
    bm = bmesh.new()
    rows = []
    for t in (0, 0.5, 0.93, 0.985, 1.0):
        c = (chord_r + (chord_t - chord_r) * t) * (1 if t < 0.95 else (0.9 if t < 0.99 else 0.7))
        k = thick * (1 if t < 0.95 else (0.7 if t < 0.99 else 0.25)) * (c / chord_r)
        p = root.lerp(tip, t) + Vector((0, -sweep * t, 0))
        rows.append([bm.verts.new(p + Vector((0, y * c, 0)) + up * (z * k * 0.62)) for y, z in prof])
    for a, b in zip(rows, rows[1:]):
        for i in range(len(prof)):
            j = (i + 1) % len(prof)
            bm.faces.new((a[i], a[j], b[j], b[i]))
    bm.faces.new(rows[0])
    bm.faces.new(rows[-1])
    return obj("aile", bm, material, 40)


def plate(corners, material, uv=None):
    bm = bmesh.new()
    f = bm.faces.new([bm.verts.new(c) for c in corners])
    layer = bm.loops.layers.uv.new("UVMap")
    for loop, w in zip(f.loops, uv or [(0, 0), (1, 0), (1, 1), (0, 1)]):
        loop[layer].uv = w
    me = bpy.data.meshes.new("plaque")
    bm.to_mesh(me)
    bm.free()
    me.materials.append(material)
    o = bpy.data.objects.new("plaque", me)
    bpy.context.collection.objects.link(o)
    return o


def words(s, at, size, material, turn=(math.pi / 2, 0, 0), depth=0.02, align="CENTER"):
    """Texte en relief ; sans rotation il se lit d'au-dessus, `turn` par défaut le dresse face au sud (−Y)."""
    c = bpy.data.curves.new("texte", "FONT")
    c.body, c.size, c.extrude, c.align_x, c.align_y = s, size, depth, align, "CENTER"
    c.resolution_u = 3
    c.font = bpy.data.fonts.load("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", check_existing=True)
    o = bpy.data.objects.new("texte", c)
    bpy.context.collection.objects.link(o)
    o.location, o.rotation_euler = at, turn
    bpy.context.view_layer.update()
    me = bpy.data.meshes.new_from_object(o.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    me.transform(o.matrix_world)
    bpy.data.objects.remove(o)
    me.materials.clear()
    me.materials.append(material)
    o = bpy.data.objects.new("texte", me)
    bpy.context.collection.objects.link(o)
    return o


def join(objs, name):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    objs[0].name = name
    return objs[0]


def no_crowd(name):
    """Modèle animé dessiné normalement. Sans cela, le moteur traite tout modèle animé comme un piéton
    de foule : simplifié à 15 m, image plate à 70 m, effacé à 400 m. Un niveau 1 sans les mêmes os
    (un seul triangle, jamais affiché) lui fait garder le chemin normal."""
    data = struct.pack("<9f3H2x", 0, 0, 0, 0.01, 0, 0, 0, 0.01, 0, 0, 1, 2)
    head = json.dumps({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": 44}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 6}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [0.01, 0.01, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}]}).encode()
    head += b" " * (-len(head) % 4)
    with open(f"{OUT}/{name}_lod1.glb", "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(head) + 8 + len(data)))
        f.write(struct.pack("<I4s", len(head), b"JSON") + head + struct.pack("<I4s", len(data), b"BIN\0") + data)


def export(name):
    bpy.ops.export_scene.gltf(filepath=f"{OUT}/{name}.glb", export_format="GLB", export_yup=True, export_animations=True, export_apply=False,
                              export_animation_mode="ACTIONS", export_force_sampling=True, export_optimize_animation_size=False)
    print("fait :", name)


def everything():
    return [o for o in bpy.context.collection.objects if o.type == "MESH"]


def spinning(parts):
    """Corps rigide et pièces tournantes : `parts` = {os: (pivot, axe, tours par seconde, objets)}. Clips « vol » et « repos »."""
    arm = bpy.data.armatures.new("squelette")
    rig = bpy.data.objects.new("squelette", arm)
    bpy.context.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    b = arm.edit_bones.new("corps")
    b.head, b.tail = (0, 0, 0), (0, 0.5, 0)
    for bone, (pivot, axis, _, _) in parts.items():
        e = arm.edit_bones.new(bone)
        e.head, e.tail = pivot, Vector(pivot) + Vector(axis) * 0.4
        e.parent = arm.edit_bones["corps"]
    bpy.ops.object.mode_set(mode="OBJECT")
    moving = {o.name: bone for bone, (_, _, _, objs) in parts.items() for o in objs}
    for o in everything():
        g = o.vertex_groups.new(name=moving.get(o.name, "corps"))
        g.add(range(len(o.data.vertices)), 1.0, "REPLACE")
    body = join(everything(), "appareil")
    body.parent = rig
    body.modifiers.new("squelette", "ARMATURE").object = rig
    rig.animation_data_create()
    bpy.context.scene.render.fps = 24
    for clip, frames in (("repos", 24), ("vol", 24)):
        act = bpy.data.actions.new(clip)
        rig.animation_data.action = act
        for bone, (_, _, speed, _) in parts.items():
            pb = rig.pose.bones[bone]
            pb.rotation_mode = "XYZ"
            for f in range(frames + 1):
                pb.rotation_euler = (0, math.tau * speed * f / 24 if clip == "vol" else 0, 0)
                pb.keyframe_insert("rotation_euler", frame=f)
        for pb in rig.pose.bones:
            if pb.name == "corps":
                pb.rotation_mode = "XYZ"
                pb.keyframe_insert("rotation_euler", frame=0)
                pb.keyframe_insert("rotation_euler", frame=frames)
        act.use_fake_user = True
        track = rig.animation_data.nla_tracks.new()
        track.name = clip
        track.strips.new(clip, 0, act)
        rig.animation_data.action = None


def paints(main, second):
    return dict(
        main=mat("peinture", main, 0.28, 0.1),
        white=mat("blanc", second, 0.3, 0.05),
        glass=mat("verre", (0.05, 0.09, 0.12), 0.05, 0.6),
        dark=mat("sombre", (0.03, 0.03, 0.035), 0.55),
        metal=mat("metal", (0.55, 0.56, 0.58), 0.3, 0.9),
        rubber=mat("gomme", (0.02, 0.02, 0.02), 0.85),
        blur=mat("disque", (0.25, 0.25, 0.27), 0.4, 0.0, 0.0, 0.12),
        tip=mat("bout", (0.95, 0.65, 0.05), 0.4),
        red=mat("feu_rouge", (1.0, 0.05, 0.03), 0.3, 0, 6),
        green=mat("feu_vert", (0.05, 1.0, 0.2), 0.3, 0, 6),
        lamp=mat("phare", (1.0, 0.95, 0.8), 0.3, 0, 8),
        skin=mat("peau", (0.6, 0.38, 0.27), 0.6),
        suit=mat("combinaison", (0.12, 0.16, 0.24), 0.8),
    )


def pilot(at, m):
    x, y, z = at
    return [ball((x, y, z + 0.62), (0.115, 0.13, 0.15), m["skin"], 16), ball((x, y - 0.01, z + 0.67), (0.135, 0.15, 0.13), m["white"], 16),
            loft([(y - 0.14, 0.1, 0.2, z + 0.25), (y - 0.08, 0.21, 0.26, z + 0.25), (y + 0.08, 0.2, 0.25, z + 0.25), (y + 0.13, 0.1, 0.2, z + 0.25)], m["suit"], 16)]


def plane(name, main, second, code):
    clear()
    m = paints(main, second)
    # Fuselage : moteur, cabine, queue effilée.
    loft([(2.98, 0.30, 0.34, 0.02), (2.93, 0.40, 0.43, 0.02), (2.6, 0.49, 0.50, 0.0), (1.9, 0.53, 0.54, 0.0), (1.35, 0.55, 0.56, 0.0),
          (0.4, 0.57, 0.60, -0.02), (-0.9, 0.53, 0.56, 0.0), (-2.0, 0.36, 0.42, 0.08), (-3.2, 0.20, 0.27, 0.16), (-4.2, 0.08, 0.16, 0.2)], m["main"])
    loft([(1.36, 0.558, 0.10, -0.12), (0.4, 0.578, 0.11, -0.12), (-0.9, 0.538, 0.11, -0.08), (-2.0, 0.368, 0.09, 0.03), (-3.2, 0.206, 0.06, 0.12), (-4.1, 0.09, 0.03, 0.17)], m["white"], 24, 4)
    # Cabine vitrée sous l'aile haute, avec montants.
    loft([(1.38, 0.36, 0.05, 0.50), (0.78, 0.47, 0.20, 0.52), (0.25, 0.49, 0.24, 0.50), (-0.7, 0.45, 0.22, 0.48), (-1.55, 0.26, 0.08, 0.42)], m["glass"], 28, 3)
    for y in (0.62, -0.25):
        ring_pts = [(-0.485, y, 0.34), (-0.44, y - 0.05, 0.70), (0.44, y - 0.05, 0.70), (0.485, y, 0.34)]
        for a, b in zip(ring_pts, ring_pts[1:]):
            rod(a, b, 0.03, m["main"], seg=8)
    # Voilure haute et haubans.
    for s in (1, -1):
        wing((0.0, 0, 0.77), (s * 5.3, 0, 0.90), 1.5, 1.32, 0.2, m["main"])
        wing((s * 4.35, 0.004, 0.878), (s * 4.95, 0.004, 0.893), 1.52, 1.5, 0.215, m["white"])
        box((s * 2.2, -0.66, 0.80), (2.2, 0.035, 0.03), m["dark"])
        box((s * 4.2, -0.62, 0.86), (1.6, 0.03, 0.03), m["dark"])
        rod((s * 0.52, 0.25, -0.30), (s * 2.7, 0.18, 0.76), 0.035, m["white"])
        rod((s * 0.52, -0.35, -0.28), (s * 2.7, -0.32, 0.76), 0.028, m["white"])
        ball((s * 5.3, 0.1, 0.90), (0.05, 0.12, 0.05), m["green"] if s > 0 else m["red"], 12)
        wing((0, -4.0, 0.22), (s * 1.6, -4.0, 0.24), 0.95, 0.68, 0.075, m["main"], 0.1)
        words(code, (s * 2.75, 0.1, 0.945), 0.62, m["dark"], (0, 0, 0 if s > 0 else 0), 0.01)
        words(code, (s * 0.50, -1.42, 0.14), 0.34, m["dark"], (math.pi / 2, 0, s * math.pi / 2 + s * 0.12), 0.012)
    wing((0, -3.75, 0.2), (0, -4.15, 1.62), 1.15, 0.62, 0.09, m["white"])
    wing((0, -4.27, 0.24), (0, -4.42, 1.55), 0.32, 0.26, 0.095, m["main"])
    ball((0, -4.3, 1.64), (0.05, 0.08, 0.05), m["red"], 12)
    # Moteur : prises d'air, échappement, phare.
    for s in (1, -1):
        ball((s * 0.24, 2.94, 0.10), (0.11, 0.05, 0.09), m["dark"], 16)
        rod((s * 0.3, 2.2, -0.48), (s * 0.33, 1.95, -0.62), 0.04, m["metal"])
    ball((0, 2.96, -0.22), (0.1, 0.05, 0.06), m["lamp"], 16)
    # Train tricycle caréné.
    def gear(x, y, top, z=-1.0):
        rod(top, (x, y, z), 0.045, m["white"])
        rod((x - 0.075, y, z), (x + 0.075, y, z), 0.225, m["rubber"], seg=28)
        rod((x - 0.08, y, z), (x + 0.08, y, z), 0.11, m["metal"], seg=20)
        loft([(y + 0.36, 0.02, 0.03, z + 0.05), (y + 0.2, 0.11, 0.15, z + 0.08), (y - 0.05, 0.115, 0.17, z + 0.1), (y - 0.35, 0.05, 0.07, z + 0.12), (y - 0.55, 0.01, 0.02, z + 0.13)], m["main"], 20)
    gear(0, 1.7, (0, 1.75, -0.45))
    for s in (1, -1):
        gear(s * 1.2, -0.55, (s * 0.42, -0.45, -0.48))
    pilot((-0.22, 0.35, -0.1), m)
    # Hélice bipale et cône.
    prop = [ball((0, 3.08, 0.02), (0.15, 0.24, 0.15), m["metal"], 24)]
    for s in (1, -1):
        p = wing((0, 0, 0), (0.92 * s, 0, 0), 0.16, 0.10, 0.03, m["dark"])
        p.data.transform(Matrix.Translation((0, 3.15, 0.02)) @ Matrix.Rotation(math.radians(62 * s), 4, "X"))
        t = box((s * 0.88, 3.15, 0.02), (0.1, 0.11, 0.05), m["tip"], (math.radians(62 * s), 0, 0))
        prop += [p, t]
    disc = rod((0, 3.14, 0.02), (0, 3.142, 0.02), 0.97, m["blur"], seg=40)
    prop.append(disc)
    spinning({"helice": ((0, 3.15, 0.02), (0, 1, 0), 4, prop)})
    export(f"{name}_lod0")
    no_crowd(name)


def helicopter(name, main, second, code):
    clear()
    m = paints(main, second)
    # Cabine : bulle vitrée devant, coque peinte derrière.
    loft([(1.92, 0.06, 0.06, -0.12), (1.82, 0.30, 0.32, -0.1), (1.55, 0.50, 0.56, -0.05), (1.1, 0.62, 0.72, 0.02), (0.5, 0.66, 0.78, 0.05)], m["glass"], 40, 2.3)
    loft([(1.80, 0.28, 0.10, -0.46), (1.5, 0.49, 0.18, -0.48), (1.0, 0.61, 0.24, -0.50), (0.45, 0.665, 0.28, -0.48)], m["main"], 32, 2.6)
    loft([(0.5, 0.67, 0.79, 0.05), (0.42, 0.68, 0.80, 0.05), (-0.4, 0.67, 0.78, 0.05), (-1.2, 0.50, 0.55, 0.16), (-1.75, 0.26, 0.30, 0.3), (-1.95, 0.17, 0.19, 0.35)], m["main"], 40, 2.5)
    loft([(0.44, 0.69, 0.07, -0.1), (-0.4, 0.68, 0.08, -0.08), (-1.2, 0.51, 0.07, 0.08), (-1.8, 0.24, 0.04, 0.27)], m["white"], 32, 5)
    for s in (1, -1):
        rod((s * 0.02, 1.86, 0.12), (s * 0.05, 0.5, 0.84), 0.022, m["main"], seg=8)
        rod((s * 0.52, 1.52, -0.22), (s * 0.66, 0.5, 0.28), 0.02, m["main"], seg=8)
        plate([(s * 0.683, 0.3, 0.05), (s * 0.683, -0.38, 0.05), (s * 0.60, -0.32, 0.52), (s * 0.62, 0.3, 0.52)], m["glass"])
        words(code, (s * 0.60, -0.85, 0.22), 0.26, m["white"], (math.pi / 2, 0, s * math.pi / 2 + s * 0.2), 0.03)
        # Patins et arceaux.
        rod((s * 0.95, 1.2, -1.02), (s * 0.95, -1.35, -1.02), 0.04, m["dark"])
        rod((s * 0.95, 1.2, -1.02), (s * 0.95, 1.5, -0.88), 0.04, m["dark"])
        for y in (0.75, -0.75):
            rod((s * 0.3, y, -0.6), (s * 0.95, y, -1.0), 0.032, m["metal"])
    # Capot moteur, mât, poutre.
    loft([(0.3, 0.25, 0.06, 0.86), (0.05, 0.36, 0.22, 0.92), (-0.9, 0.36, 0.24, 0.88), (-1.6, 0.16, 0.10, 0.72)], m["white"], 28, 3)
    for s in (1, -1):
        rod((s * 0.3, -1.0, 0.92), (s * 0.4, -1.35, 0.96), 0.08, m["metal"])
        ball((s * 0.33, 0.02, 0.95), (0.06, 0.05, 0.10), m["dark"], 12)
    rod((0, -0.1, 0.9), (0, -0.1, 1.72), 0.07, m["metal"])
    rod((0, -1.7, 0.33), (0, -6.5, 0.45), 0.19, m["main"], 0.09, 24)
    ring((0, -4.6, 0.40), (0, 1, 0), 0.145, 0.02, m["white"], 24, 8)
    for s in (1, -1):
        wing((0, -5.8, 0.43), (s * 0.75, -5.8, 0.43), 0.42, 0.36, 0.05, m["white"])
        wing((s * 0.75, -5.85, 0.25), (s * 0.75, -5.95, 0.70), 0.42, 0.34, 0.04, m["main"])
    wing((0, -6.25, 0.45), (0, -6.75, 1.35), 0.75, 0.42, 0.07, m["main"])
    wing((0, -6.25, 0.45), (0, -6.55, -0.25), 0.6, 0.35, 0.06, m["white"])
    ball((0, -6.75, 1.38), (0.05, 0.06, 0.05), m["red"], 12)
    ball((0, 1.35, -0.72), (0.09, 0.09, 0.06), m["lamp"], 16)
    ball((0.69, -0.2, -0.3), (0.03, 0.06, 0.04), m["green"], 12)
    ball((-0.69, -0.2, -0.3), (0.03, 0.06, 0.04), m["red"], 12)
    pilot((-0.3, 0.85, -0.45), m)
    for s in (1, -1):
        box((s * 0.3, 0.68, -0.35), (0.42, 0.1, 0.7), m["dark"], (-0.12, 0, 0), 0.03)
    # Rotor principal à trois pales.
    main_rotor = [rod((0, -0.1, 1.66), (0, -0.1, 1.80), 0.16, m["metal"])]
    for i in range(3):
        a = math.tau * i / 3
        t = Matrix.Translation((0, -0.1, 1.74)) @ Matrix.Rotation(a, 4, "Z")
        for o in (wing((0.35, 0, 0), (4.95, 0, 0.05), 0.30, 0.28, 0.05, m["dark"]), box((4.6, 0, 0.048), (0.32, 0.29, 0.035), m["tip"]), box((0.28, 0, 0), (0.4, 0.12, 0.07), m["metal"])):
            o.data.transform(t)
            main_rotor.append(o)
    main_rotor.append(rod((0, -0.1, 1.765), (0, -0.1, 1.767), 5.0, m["blur"], seg=56))
    tail = [rod((0.05, -6.4, 0.6), (0.24, -6.4, 0.6), 0.05, m["metal"])]
    for i in range(2):
        o = wing((0, 0.05, 0), (0, 0, 0), 0.1, 0.1, 0.02, m["dark"]) if False else box((0.2, -6.4, 0.6 + (0.38 if i else -0.38)), (0.03, 0.13, 0.72), m["white"])
        tail.append(o)
    tail.append(rod((0.2, -6.4, 0.6), (0.202, -6.4, 0.6), 0.75, m["blur"], seg=32))
    spinning({"rotor": ((0, -0.1, 1.74), (0, 0, 1), 3, main_rotor), "queue": ((0.2, -6.4, 0.6), (1, 0, 0), 5, tail)})
    export(f"{name}_lod0")
    no_crowd(name)


def sky_ring():
    """Anneau du ciel : 1 m de rayon, mis à l'échelle par le jeu."""
    clear()
    ring((0, 0, 0), (0, 1, 0), 1.0, 0.045, mat("anneau", (1, 1, 1), 0.4, 0, 1), 72, 12)
    for i in range(12):
        a = math.tau * i / 12
        box((1.0 * math.cos(a), 0, 1.0 * math.sin(a)), (0.17, 0.12, 0.05), mat("anneau", (1, 1, 1)), (0, -a, 0))
    join(everything(), "anneau")
    export("anneau")
    clear()
    # Flèche au sol ou dans le ciel : pointe vers l'avant.
    w = mat("fleche", (1, 1, 1), 0.4, 0, 1)
    bm = bmesh.new()
    pts = [(0, 1), (0.8, 0), (0.35, 0), (0.35, -1), (-0.35, -1), (-0.35, 0), (-0.8, 0)]
    f = bm.faces.new([bm.verts.new((x, y, -0.1)) for x, y in pts])
    r = bmesh.ops.extrude_face_region(bm, geom=[f])
    bmesh.ops.translate(bm, vec=(0, 0, 0.2), verts=[v for v in r["geom"] if isinstance(v, bmesh.types.BMVert)])
    obj("fleche", bm, w)
    export("fleche")


def painted():
    """Piste, aire et cible : plaques à 3 cm du sol, bords biseautés."""
    for name, tex, w, h in (("piste", "piste", 400, 40), ("aire", "aire", 200, 34), ("cible", "cible", 16, 16)):
        clear()
        m = mat(name, (1, 1, 1), 0.82, 0, 0, 1, f"{TEX}/{tex}.png")
        n = max(1, int(w // 20))
        side = mat("bord", (0.16, 0.16, 0.16), 0.9)
        for i in range(n):
            a, b = -w / 2 + w * i / n, -w / 2 + w * (i + 1) / n
            plate([(a, -h / 2, 0.04), (b, -h / 2, 0.04), (b, h / 2, 0.04), (a, h / 2, 0.04)], m, [(i / n, 0), ((i + 1) / n, 0), ((i + 1) / n, 1), (i / n, 1)])
        e = 0.35
        for s in (1, -1):
            plate([(-w / 2, s * h / 2, 0.04), (w / 2, s * h / 2, 0.04), (w / 2 + e, s * (h / 2 + e), -0.02), (-w / 2 - e, s * (h / 2 + e), -0.02)][::s], side)
            plate([(s * w / 2, h / 2, 0.04), (s * w / 2, -h / 2, 0.04), (s * (w / 2 + e), -h / 2 - e, -0.02), (s * (w / 2 + e), h / 2 + e, -0.02)][::s], side)
        join(everything(), name)
        export(name)


def runway_lights():
    clear()
    base = mat("socle", (0.12, 0.12, 0.13), 0.6)
    white, green, red, blue = (mat(n, c, 0.3, 0, 14) for n, c in (("blanche", (1, 0.9, 0.7)), ("verte", (0.1, 1, 0.3)), ("rouge", (1, 0.08, 0.04)), ("bleue", (0.1, 0.35, 1))))

    def lamp(x, y, m, r=0.13):
        rod((x, y, 0), (x, y, 0.22), 0.09, base, 0.07, 10)
        ball((x, y, 0.27), (r, r, r * 0.9), m, 10)
    for i in range(21):
        for s in (1, -1):
            lamp(-200 + 20 * i, s * 20.8, white)
    for i in range(13):
        lamp(-201.2, -18 + 3 * i, green)
        lamp(201.2, -18 + 3 * i, red)
    for i in range(14):
        lamp(-98 + 15 * i, 21.6 + 34.6, blue, 0.1)
    # Rampe d'approche à l'ouest, dans l'axe.
    for k in range(1, 7):
        for j in range(-2, 3):
            lamp(-202 - 14 * k, j * 1.6, white, 0.11)
    # Rampe d'angle d'approche (deux blanches, deux rouges).
    for i in range(4):
        box((-140, -24 - 2.2 * i, 0.45), (0.5, 1.1, 0.4), base, bevel=0.04)
        box((-140.27, -24 - 2.2 * i, 0.47), (0.04, 0.8, 0.22), red if i < 2 else white)
    join(everything(), "balises")
    export("balises")


def tower():
    clear()
    wall = mat("enduit", (0.74, 0.72, 0.66), 0.85)
    band = mat("bandeau", (0.62, 0.09, 0.05), 0.5)
    dark = mat("sombre", (0.07, 0.075, 0.085), 0.5, 0.3)
    glass = mat("vitre", (0.10, 0.20, 0.24), 0.05, 0.5)
    glow = mat("neon", (1.0, 0.78, 0.45), 0.5, 0, 3)
    red = mat("feu", (1, 0.05, 0.03), 0.4, 0, 14)
    concrete = mat("beton", (0.42, 0.42, 0.41), 0.9)

    def prism(z0, z1, r0, r1, m, seg=8, turn=math.pi / 8):
        bm = bmesh.new()
        bmesh.ops.create_cone(bm, cap_ends=True, segments=seg, radius1=r0, radius2=r1, depth=z1 - z0)
        bmesh.ops.transform(bm, matrix=Matrix.Translation((0, 0, (z0 + z1) / 2)) @ Matrix.Rotation(turn, 4, "Z"), verts=bm.verts)
        return obj("prisme", bm, m)
    prism(-0.3, 0.35, 4.6, 4.5, concrete)
    prism(0.3, 11.2, 3.0, 2.6, wall)
    prism(9.4, 10.1, 2.69, 2.67, band)
    prism(2.9, 3.1, 2.95, 2.95, dark)
    prism(11.2, 11.9, 2.6, 4.3, concrete)
    prism(11.9, 12.1, 4.5, 4.5, dark)
    prism(12.1, 12.9, 3.5, 3.5, wall)
    prism(12.9, 15.0, 3.45, 3.95, glass)
    prism(12.85, 13.0, 3.6, 3.6, dark)
    prism(15.0, 15.45, 4.5, 4.4, dark)
    prism(15.45, 15.8, 4.0, 3.6, concrete)
    prism(14.92, 15.0, 3.9, 3.9, glow)
    for i in range(8):
        a = math.pi / 8 + math.tau * i / 8
        c, s = math.cos(a), math.sin(a)
        rod((3.5 * c, 3.5 * s, 12.9), (4.0 * c, 4.0 * s, 15.02), 0.07, dark, seg=8)
        a2 = a + math.tau / 8
        for z in (12.55, 13.0):
            rod((4.35 * c, 4.35 * s, z), (4.35 * math.cos(a2), 4.35 * math.sin(a2), z), 0.03, dark, seg=8)
        rod((4.35 * c, 4.35 * s, 12.1), (4.35 * c, 4.35 * s, 13.0), 0.035, dark, seg=8)
    for z in (4.2, 6.2, 8.2):  # fenêtres de l'escalier, côtés sud et est
        for a in (-math.pi / 2, 0):
            r = 2.72 - (z - 0.3) * 0.034 + 0.02
            box((r * math.cos(a), r * math.sin(a), z), (0.7, 0.12, 1.1), glow, (0, 0, a + math.pi / 2))
            box((r * math.cos(a), r * math.sin(a), z), (0.86, 0.09, 1.26), dark, (0, 0, a + math.pi / 2))
    box((0, -2.86, 1.45), (1.3, 0.16, 2.3), dark)
    box((0, -2.9, 1.45), (1.05, 0.16, 2.1), band)
    box((0, -3.3, 2.85), (2.2, 1.3, 0.14), dark)
    rod((0, 0, 15.8), (0, 0, 19.5), 0.07, dark, 0.03, 10)
    for z, l in ((17.2, 1.4), (18.0, 1.0), (18.7, 0.6)):
        rod((-l / 2, 0, z), (l / 2, 0, z), 0.025, dark, seg=8)
    ball((0, 0, 19.6), (0.16, 0.16, 0.2), red, 16)
    rod((1.8, 1.2, 15.7), (1.8, 1.2, 16.6), 0.06, dark)
    box((1.8, 1.2, 16.8), (1.9, 0.16, 0.45), wall, (0, 0, 0.5), 0.05)
    join(everything(), "tour")
    export("tour")


def hangar():
    clear()
    skin = mat("tole", (0.36, 0.42, 0.45), 0.42, 0.55)
    rib = mat("nervure", (0.24, 0.29, 0.31), 0.5, 0.5)
    red = mat("porte", (0.56, 0.10, 0.06), 0.5, 0.2)
    white = mat("lettres", (0.92, 0.9, 0.84), 0.5, 0, 0.6)
    floor = mat("dalle", (0.35, 0.35, 0.34), 0.75)
    lamp = mat("neon", (1.0, 0.92, 0.78), 0.5, 0, 9)
    wood = mat("bois", (0.33, 0.2, 0.1), 0.8)
    R, L, N = 11.0, 18.0, 20

    def arc(r, y0, y1, m, inner=0.12):
        """Voûte ouverte aux deux bouts, épaisse de `inner`."""
        bm = bmesh.new()
        def row(rad, y):
            return [bm.verts.new((rad * math.cos(math.pi * i / N), y, 0.72 * rad * math.sin(math.pi * i / N))) for i in range(N + 1)]
        a, b, c, d = row(r, y0), row(r, y1), row(r - inner, y1), row(r - inner, y0)
        for p, q in ((a, b), (b, c), (c, d), (d, a)):
            for i in range(N):
                bm.faces.new((p[i], p[i + 1], q[i + 1], q[i]))
        return obj("voute", bm, m, 30)
    arc(R, -L / 2, L / 2, skin)
    for i in range(10):
        y = -L / 2 + L * i / 9
        arc(R + 0.13, y - 0.12, y + 0.12, rib, 0.36)
    # Fond, au nord.
    bm = bmesh.new()
    bm.faces.new([bm.verts.new((R * math.cos(math.pi * i / N), L / 2 - 0.05, 0.72 * R * math.sin(math.pi * i / N))) for i in range(N + 1)])
    r = bmesh.ops.extrude_face_region(bm, geom=bm.faces[:])
    bmesh.ops.translate(bm, vec=(0, -0.15, 0), verts=[v for v in r["geom"] if isinstance(v, bmesh.types.BMVert)])
    obj("fond", bm, skin)
    box((0, 0, 0.03), (2 * R - 0.3, L, 0.06), floor)
    # Fronton et portes coulissantes ouvertes, au sud.
    bm = bmesh.new()
    top = [(R * math.cos(math.pi * i / N), 0.72 * R * math.sin(math.pi * i / N)) for i in range(N + 1)]
    top = [p for p in top if p[1] > 5.4]
    f = bm.faces.new([bm.verts.new((x, -L / 2 + 0.1, z)) for x, z in [(top[0][0] + 0.9, 5.4), *top, (top[-1][0] - 0.9, 5.4)]])
    r = bmesh.ops.extrude_face_region(bm, geom=[f])
    bmesh.ops.translate(bm, vec=(0, 0.15, 0), verts=[v for v in r["geom"] if isinstance(v, bmesh.types.BMVert)])
    obj("fronton", bm, red)
    words("HANGAR", (0, -L / 2 + 0.06, 6.45), 1.1, white)
    for s in (1, -1):
        for k in range(2):
            box((s * (8.2 + 0.35 * k), -L / 2 - 0.12 - 0.14 * k, 2.6 - 0.3 * k), (2.6, 0.1, 5.2 - 0.6 * k), red)
            for j in range(5):
                box((s * (8.2 + 0.35 * k) - 1.0 + 0.5 * j, -L / 2 - 0.18 - 0.14 * k, 2.6 - 0.3 * k), (0.06, 0.06, 5.1 - 0.6 * k), rib)
    box((0, -L / 2 - 0.2, 5.45), (19, 0.16, 0.16), rib)
    for x in (-4, 0, 4):
        for y in (-5, 0, 5):
            z = 0.72 * math.sqrt(R * R - x * x) - 0.55
            box((x, y, z), (0.25, 2.2, 0.08), lamp)
            rod((x, y, z), (x, y, z + 0.4), 0.02, rib, seg=6)
    # Établi, caisses et bidons.
    box((-7.6, 6.8, 0.95), (4.5, 1.0, 0.1), wood)
    for x in (-9.6, -5.6):
        for y in (6.4, 7.2):
            rod((x, y, 0), (x, y, 0.95), 0.05, rib, seg=8)
    for i, (x, y, z, k) in enumerate(((6.5, 6.6, 0.5, 1.0), (7.6, 6.7, 0.45, 0.9), (6.9, 6.7, 1.4, 0.8), (8.6, 5.2, 0.4, 0.8))):
        box((x, y, z), (k, k, k), wood, (0, 0, 0.2 * i), 0.02)
    for x, y in ((-9.0, 3.0), (-8.3, 3.2), (-8.8, 2.3)):
        rod((x, y, 0.06), (x, y, 0.96), 0.3, red, seg=20)
    join(everything(), "hangar")
    export("hangar")


def club():
    """Aéroclub, avec terrasse, et portique d'entrée."""
    clear()
    wall = mat("enduit", (0.76, 0.73, 0.65), 0.85)
    roof = mat("toit", (0.17, 0.19, 0.21), 0.5, 0.4)
    glass = mat("vitre", (0.10, 0.20, 0.24), 0.05, 0.5)
    glow = mat("interieur", (1.0, 0.72, 0.38), 0.6, 0, 1.6)
    red = mat("rouge", (0.56, 0.10, 0.06), 0.5)
    wood = mat("bois", (0.36, 0.21, 0.11), 0.75)
    dark = mat("sombre", (0.07, 0.075, 0.085), 0.5, 0.3)
    white = mat("lettres", (1.0, 0.94, 0.82), 0.5, 0, 2.5)
    box((0, 0, 1.75), (15, 6.5, 3.5), wall)
    box((0, -0.8, 3.65), (17, 9.0, 0.28), roof, (0.03, 0, 0))
    for i in range(5):
        x = -5.6 + 2.8 * i
        if i == 2:
            box((x, -3.27, 1.25), (1.5, 0.1, 2.5), red)
            box((x, -3.33, 1.55), (1.0, 0.06, 1.4), glass)
        else:
            box((x, -3.27, 1.75), (2.2, 0.08, 1.7), dark)
            box((x, -3.31, 1.75), (2.0, 0.06, 1.5), glow if i % 2 else glass)
            box((x, -3.35, 1.75), (0.06, 0.06, 1.5), dark)
        box((x, 3.27, 1.9), (1.8, 0.08, 1.2), glow if i % 2 == 0 else glass)
    for x in (-8, 0, 8):
        rod((x, -5.0, 0), (x, -5.0, 3.5), 0.09, dark)
    box((0, -4.6, 0.06), (17, 4.0, 0.12), wood)
    words("AÉROCLUB", (0, -5.22, 3.66), 0.62, white)
    for x in (-5.5, 5.5):
        rod((x, -4.4, 0.12), (x, -4.4, 0.85), 0.05, dark)
        rod((x, -4.4, 0.83), (x, -4.4, 0.88), 0.55, wood, seg=24)
        for s in (1, -1):
            box((x + s * 0.95, -4.4, 0.35), (0.42, 0.42, 0.5), red, bevel=0.04)
    join(everything(), "club")
    export("club")
    clear()
    red, dark = mat("rouge", (0.56, 0.10, 0.06), 0.5), mat("sombre", (0.07, 0.075, 0.085), 0.5, 0.3)
    white = mat("lettres", (1.0, 0.94, 0.82), 0.5, 0, 3.0)
    metal = mat("acier", (0.45, 0.46, 0.48), 0.4, 0.8)
    for s in (1, -1):
        for y in (-0.5, 0.5):
            rod((s * 7, y, 0), (s * 7, y, 5.4), 0.12, metal)
        for k in range(5):
            rod((s * 7, -0.5, k * 1.05 + 0.2), (s * 7, 0.5, k * 1.05 + 1.2), 0.05, metal, seg=8)
        box((s * 7, 0, 0.2), (1.2, 1.8, 0.4), dark, bevel=0.05)
    box((0, 0, 5.6), (15.2, 1.1, 1.5), red, bevel=0.05)
    box((0, 0, 6.45), (15.6, 1.3, 0.14), dark)
    box((0, 0, 4.78), (15.6, 1.3, 0.14), dark)
    for s in (1, -1):  # lisible des deux côtés ; la caméra à pied regarde vers le nord
        words("AÉRODROME DU COL", (0, s * -0.57, 5.6), 0.95, white, (math.pi / 2, 0, 0 if s > 0 else math.pi), 0.03)
    join(everything(), "portique")
    export("portique")


def signs():
    """Panneaux de guidage : une seule pièce par panneau, lisible des deux côtés (sud, puis nord)."""
    for name, s, back, w in (("panneau_avions", "◄ AVIONS", "AVIONS ►", 5.0), ("panneau_helicos", "HÉLICOPTÈRES ►", "◄ HÉLICOPTÈRES", 7.6),
                             ("panneau_piste", "PISTE 09 ►", "◄ PISTE 09", 5.4), ("panneau_cibles", "▼ CIBLES HÉLICO", "▲ CIBLES HÉLICO", 7.6)):
        clear()
        black, yellow = mat("noir", (0.02, 0.02, 0.022), 0.5), mat("jaune", (1.0, 0.66, 0.05), 0.5, 0, 1.6)
        steel = mat("acier", (0.4, 0.4, 0.42), 0.4, 0.8)
        box((0, 0, 1.15), (w, 0.22, 1.1), yellow, bevel=0.03)
        box((0, 0, 1.15), (w - 0.14, 0.26, 0.96), black)
        words(s, (0, -0.14, 1.13), 0.62, yellow, (math.pi / 2, 0, 0), 0.015)
        words(back, (0, 0.14, 1.13), 0.62, yellow, (math.pi / 2, 0, math.pi), 0.015)
        for x in (-w / 2 + 0.5, w / 2 - 0.5):
            rod((x, 0, 0), (x, 0, 0.7), 0.05, steel, seg=10)
        join(everything(), name)
        export(name)
    # Mât de manche à air et lampadaire.
    clear()
    white, red = mat("blanc", (0.8, 0.8, 0.78), 0.5), mat("rouge", (0.7, 0.08, 0.04), 0.5)
    for k in range(6):
        rod((0, 0, k), (0, 0, k + 1), 0.08 - 0.005 * k, red if k % 2 else white, 0.075 - 0.005 * k)
    ball((0, 0, 6.05), (0.09, 0.09, 0.09), red, 12)
    box((0, 0, 0.08), (0.8, 0.8, 0.16), mat("beton", (0.42, 0.42, 0.41), 0.9), bevel=0.03)
    join(everything(), "mat")
    export("mat")
    clear()
    dark, lamp = mat("sombre", (0.07, 0.075, 0.085), 0.5, 0.3), mat("ampoule", (1.0, 0.86, 0.62), 0.4, 0, 8)
    rod((0, 0, 0), (0, 0, 5.6), 0.09, dark, 0.06)
    rod((0, 0, 5.5), (0, -1.1, 5.9), 0.045, dark)
    box((0, -1.35, 5.9), (0.32, 0.8, 0.12), dark, bevel=0.03)
    box((0, -1.35, 5.83), (0.24, 0.66, 0.03), lamp)
    join(everything(), "lampadaire")
    export("lampadaire")


def countryside():
    """Campagne et arbres de l'essai, retirés à l'assemblage."""
    import random
    clear()
    m = mat("campagne", (1, 1, 1), 0.95, 0, 0, 1, f"{TEX}/campagne.png")
    n, w = 16, 4096
    for i in range(n):
        for j in range(n):
            a, b, c, d = (-w / 2 + w * i / n, -w / 2 + w * j / n, -w / 2 + w * (i + 1) / n, -w / 2 + w * (j + 1) / n)
            plate([(a, b, 0), (c, b, 0), (c, d, 0), (a, d, 0)], m, [(i / n, j / n), ((i + 1) / n, j / n), ((i + 1) / n, (j + 1) / n), (i / n, (j + 1) / n)])
    join(everything(), "campagne")
    export("essai_campagne")
    clear()
    rnd = random.Random(4)
    leaf = [mat(f"feuilles{k}", c, 0.9) for k, c in enumerate(((0.05, 0.11, 0.035), (0.08, 0.15, 0.04), (0.11, 0.15, 0.045)))]
    trunk = mat("tronc", (0.12, 0.08, 0.05), 0.9)
    groups = [bmesh.new() for _ in range(4)]
    for _ in range(150):
        cx, cy = rnd.uniform(-1100, 1300), rnd.uniform(-1100, 420)
        for _ in range(rnd.randint(2, 7)):
            x, y, s = cx + rnd.gauss(0, 16), cy + rnd.gauss(0, 16), rnd.uniform(0.8, 1.5)
            if -560 < x < 420 and -190 < y < 120:
                continue
            for z, r in ((3.2, 2.2), (4.9, 1.9), (6.2, 1.2)):
                k = rnd.randrange(3)
                bmesh.ops.create_icosphere(groups[k], subdivisions=1, radius=r * s, matrix=Matrix.Translation((x + rnd.gauss(0, 0.5), y + rnd.gauss(0, 0.5), z * s)))
            bmesh.ops.create_cone(groups[3], segments=5, radius1=0.28 * s, radius2=0.2 * s, depth=3 * s, matrix=Matrix.Translation((x, y, 1.4 * s)))
    for g, k in zip(groups, (*leaf, trunk)):
        obj("arbres", g, k)
    join(everything(), "arbres")
    export("essai_arbres")


plane("avion_rouge", (0.62, 0.035, 0.025), (0.86, 0.84, 0.78), "DV-01")
plane("avion_bleu", (0.025, 0.12, 0.45), (0.88, 0.86, 0.80), "DV-02")
plane("avion_jaune", (0.90, 0.50, 0.02), (0.10, 0.11, 0.13), "DV-03")
helicopter("helico_vert", (0.03, 0.24, 0.16), (0.88, 0.86, 0.78), "DV-H1")
helicopter("helico_orange", (0.85, 0.22, 0.02), (0.12, 0.13, 0.15), "DV-H2")
sky_ring()
painted()
runway_lights()
tower()
hangar()
club()
signs()
countryside()
