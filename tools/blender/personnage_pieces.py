"""Phase 32 : pièces modulaires de personnage (corps, têtes, yeux, coiffures, habits, chapeaux,
cape) sur le squelette de `personnage.glb`, avec blend shapes (shape keys → morph targets glTF).

Chaque pièce est un `.glb` séparé qui contient la même armature (9 os, mêmes noms, même pose
de repos, mêmes clips « marche » et « repos ») : le moteur dessine toutes les pièces d'un
personnage avec une seule palette d'os. Écrit aussi `catalog.json` (liste des pièces).

Usage (module Python « bpy » ou Blender 4.2+) :
    python3 tools/blender/personnage_pieces.py assets/characters
    blender --background --python tools/blender/personnage_pieces.py -- assets/characters

Ne modifie pas `personnage.glb` / `personnage.py` (squelette recopié ici à l'identique).
"""

import json
import math
import os
import sys

import bpy  # isort: skip  (bpy doit être importé avant bmesh et mathutils)
import bmesh
from mathutils import Matrix, Vector

OUT = sys.argv[-1] if not sys.argv[-1].endswith(".py") else "assets/characters"
os.makedirs(OUT, exist_ok=True)

# --- Squelette identique à tools/blender/personnage.py (Blender : Z en haut, avant = -Y) ---
BONES = {
    "bassin": ((0, 0, 0.95), (0, 0, 1.1), None),
    "torse": ((0, 0, 1.1), (0, 0, 1.5), "bassin"),
    "tete": ((0, 0, 1.5), (0, 0, 1.8), "torse"),
    "bras.G": ((0.24, 0, 1.45), (0.24, 0, 1.0), "torse"),
    "bras.D": ((-0.24, 0, 1.45), (-0.24, 0, 1.0), "torse"),
    "cuisse.G": ((0.1, 0, 0.95), (0.1, 0, 0.5), "bassin"),
    "cuisse.D": ((-0.1, 0, 0.95), (-0.1, 0, 0.5), "bassin"),
    "tibia.G": ((0.1, 0, 0.5), (0.1, 0, 0.05), "cuisse.G"),
    "tibia.D": ((-0.1, 0, 0.5), (-0.1, 0, 0.05), "cuisse.D"),
}

HEAD_CENTER = Vector((0.0, 0.0, 1.65))
HEAD_RADII = Vector((0.11, 0.12, 0.13))

# Étiquettes de sommets (morphs ciblés).
T_BODY, T_HEAD, T_NOSE, T_MOUTH, T_RIGID, T_TRUNK, T_PELVIS, T_LEG = 0, 1, 2, 3, 4, 5, 6, 7

# Os qu'un morceau peut suivre : les flancs du torse ne partent pas avec les bras.
FOLLOWS = {
    T_TRUNK: ("bassin", "torse"),
    T_PELVIS: ("bassin",),
    T_LEG: ("cuisse.G", "cuisse.D", "tibia.G", "tibia.D"),
}


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = 24


def make_rig():
    arm_data = bpy.data.armatures.new("squelette")
    rig = bpy.data.objects.new("personnage", arm_data)
    bpy.context.scene.collection.objects.link(rig)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    for name, (head, tail, parent) in BONES.items():
        b = arm_data.edit_bones.new(name)
        b.head, b.tail = head, tail
        if parent:
            b.parent = arm_data.edit_bones[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    add_animations(rig)
    return rig


def add_animations(rig):
    """Mêmes clips que personnage.py (« marche » et « repos »)."""

    def key(action_name, poses):
        action = bpy.data.actions.new(action_name)
        rig.animation_data_create()
        rig.animation_data.action = action
        for frame, pose in poses:
            for name in BONES:
                pb = rig.pose.bones[name]
                pb.rotation_mode = "XYZ"
                rx, ry, rz = pose.get(name, (0, 0, 0))
                pb.rotation_euler = (math.radians(rx), math.radians(ry), math.radians(rz))
                pb.keyframe_insert("rotation_euler", frame=frame)
        track = rig.animation_data.nla_tracks.new()
        track.name = action_name
        track.strips.new(action_name, 1, action)
        rig.animation_data.action = None

    swing = 30
    walk = []
    for i, phase in enumerate([0, 1, 2, 3, 4]):
        s = math.sin(phase * math.pi / 2)
        walk.append((1 + i * 6, {
            "cuisse.G": (swing * s, 0, 0), "cuisse.D": (-swing * s, 0, 0),
            "tibia.G": (-25 * max(0.0, -s), 0, 0), "tibia.D": (-25 * max(0.0, s), 0, 0),
            "bras.G": (-swing * s, 0, 0), "bras.D": (swing * s, 0, 0),
            "torse": (0, 4 * s, 0),
        }))
    key("marche", walk)
    key("repos", [
        (1, {"torse": (0, 0, 0), "tete": (0, 0, 0)}),
        (25, {"torse": (3, 0, 0), "tete": (-4, 10, 0), "bras.G": (0, 0, 4), "bras.D": (0, 0, -4)}),
        (49, {"torse": (0, 0, 0), "tete": (0, 0, 0)}),
    ])


def material(name, color, roughness=0.75):
    mat = bpy.data.materials.get(name)
    if mat is None:
        mat = bpy.data.materials.new(name)
        mat.use_nodes = True
        bsdf = mat.node_tree.nodes["Principled BSDF"]
        bsdf.inputs["Base Color"].default_value = (*color, 1.0)
        bsdf.inputs["Roughness"].default_value = roughness
    return mat


class Builder:
    """Accumule des primitives dans un bmesh, avec une étiquette et un matériau par primitive."""

    def __init__(self):
        self.bm = bmesh.new()
        self.tag_layer = self.bm.verts.layers.int.new("tag")
        self.materials = []

    def _finish(self, verts, tag, mat):
        if mat not in self.materials:
            self.materials.append(mat)
        index = self.materials.index(mat)
        for v in verts:
            v[self.tag_layer] = tag
        for f in {f for v in verts for f in v.link_faces}:
            f.material_index = index
            f.smooth = True

    def sphere(self, center, radii, tag, mat, segments=20, rings=12):
        m = Matrix.Translation(Vector(center)) @ Matrix.Diagonal((*radii, 1.0))
        res = bmesh.ops.create_uvsphere(self.bm, u_segments=segments, v_segments=rings,
                                        radius=1.0, matrix=m)
        self._finish(res["verts"], tag, mat)
        return res["verts"]

    def tube(self, bottom, top, r_bottom, r_top, tag, mat, depth_ratio=1.0, segments=16,
             caps=True):
        """Cylindre (ou cône) vertical de `bottom` à `top` (z), section elliptique."""
        bottom, top = Vector(bottom), Vector(top)
        height = (top - bottom).length
        center = (bottom + top) / 2
        m = Matrix.Translation(center) @ Matrix.Diagonal((1.0, depth_ratio, 1.0, 1.0))
        res = bmesh.ops.create_cone(self.bm, cap_ends=caps, segments=segments,
                                    radius1=r_bottom, radius2=r_top, depth=height, matrix=m)
        self._finish(res["verts"], tag, mat)
        return res["verts"]

    def box(self, center, size, tag, mat):
        m = Matrix.Translation(Vector(center)) @ Matrix.Diagonal((*size, 1.0))
        res = bmesh.ops.create_cube(self.bm, size=1.0, matrix=m)
        self._finish(res["verts"], tag, mat)
        return res["verts"]

    def surface(self, nu, nv, fn, tag, mat, closed_u=False):
        """Grille paramétrique : fn(u, v) → Vector, u, v ∈ [0, 1]."""
        cols = nu if closed_u else nu + 1
        verts = [[self.bm.verts.new(fn(i / nu, j / nv)) for i in range(cols)]
                 for j in range(nv + 1)]
        for j in range(nv):
            for i in range(nu):
                a, b = verts[j][i], verts[j][(i + 1) % cols]
                c, d = verts[j + 1][(i + 1) % cols], verts[j + 1][i]
                self.bm.faces.new((a, b, c, d))
        flat = [v for row in verts for v in row]
        self._finish(flat, tag, mat)
        return flat

    def to_object(self, name):
        mesh = bpy.data.meshes.new(name)
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces)
        self.bm.to_mesh(mesh)
        self.bm.free()
        for mat in self.materials:
            mesh.materials.append(mat)
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        return obj


def closest_on_bone(p, bone):
    head, tail, _ = BONES[bone]
    a, b = Vector(head), Vector(tail)
    ab = b - a
    t = max(0.0, min(1.0, (p - a).dot(ab) / ab.dot(ab)))
    return a + ab * t


def nearest_bone(p, allowed=None):
    best, best_d = None, 1e9
    for bone in BONES:
        if allowed and bone not in allowed:
            continue
        d = (p - closest_on_bone(p, bone)).length
        if d < best_d:
            best, best_d = bone, d
    return best


def tags_of(obj):
    attr = obj.data.attributes.get("tag")
    return [d.value for d in attr.data] if attr else [0] * len(obj.data.vertices)


def bind(obj, rig, allowed=None, force=None):
    """Chaque sommet suit à 100 % l'os le plus proche (ou `force`)."""
    groups = {}
    tags = tags_of(obj)
    for v in obj.data.vertices:
        bone = force or nearest_bone(v.co, allowed or FOLLOWS.get(tags[v.index]))
        groups.setdefault(bone, []).append(v.index)
    for bone, ids in groups.items():
        obj.vertex_groups.new(name=bone).add(ids, 1.0, "REPLACE")
    obj.parent = rig
    mod = obj.modifiers.new("squelette", "ARMATURE")
    mod.object = rig


def shape_keys(obj, morphs):
    """morphs : {nom: fn(co, tag) → nouvelle position}."""
    if not morphs:
        return
    obj.shape_key_add(name="Base", from_mix=False)
    tags = tags_of(obj)
    for name, fn in morphs.items():
        key = obj.shape_key_add(name=name, from_mix=False)
        for i, v in enumerate(obj.data.vertices):
            key.data[i].co = fn(v.co.copy(), tags[i])


def corpulence(amount=0.28, allowed=None):
    """Gonfle radialement autour de l'os le plus proche (corps et vêtements)."""

    def fn(co, tag):
        if tag in (T_HEAD, T_NOSE, T_MOUTH, T_RIGID):
            return co
        bone = nearest_bone(co, allowed)
        p = closest_on_bone(co, bone)
        d = co - p
        d.z *= 0.2
        return co + d * amount

    return fn


def on_head(x, z, radii, lift=0.004):
    """Point de la surface avant de la tête (ellipsoïde), en x et z donnés."""
    rx, ry, rz = radii
    cx, cz = (x - HEAD_CENTER.x) / rx, (z - HEAD_CENTER.z) / rz
    s = max(0.0, 1.0 - cx * cx - cz * cz)
    y = -ry * math.sqrt(s)
    n = Vector((cx / rx, y / (ry * ry), cz / rz)).normalized()
    return Vector((x, y, z)) + n * lift


# ----------------------------------------------------------------------------------------
# Pièces
# ----------------------------------------------------------------------------------------

WHITE = (0.92, 0.92, 0.92)


def skin_mat():
    return material("peau", WHITE, 0.6)


def body_part(b, s, cloth=False, mat=None, regions=("torse", "bras", "jambes"), sleeve=1.0,
              leg=1.0, pad=0.0):
    """Corps (ou vêtement moulant si `pad` > 0) : bassin, torse, bras, jambes."""
    mat = mat or skin_mat()
    g = lambda r: r * s + pad  # noqa: E731
    if "torse" in regions:
        b.tube((0, 0, 1.08), (0, 0, 1.47 + pad * 0.5), g(0.155), g(0.19), T_TRUNK, mat,
               depth_ratio=0.66)
        b.sphere((0.0, 0.0, 1.43), (g(0.19), g(0.12), 0.07 + pad), T_TRUNK, mat, 16, 8)
    if "bassin" in regions or "torse" in regions and not cloth:
        b.tube((0, 0, 0.92), (0, 0, 1.12), g(0.15), g(0.155), T_PELVIS, mat, depth_ratio=0.7)
    if not cloth:
        b.tube((0, 0, 1.44), (0, 0, 1.56), 0.048, 0.045, T_BODY, mat, segments=12)
    if "bras" in regions:
        for side in (1, -1):
            x = 0.24 * side
            bottom = 1.45 - 0.45 * sleeve
            b.sphere((x, 0, 1.44), (g(0.058), g(0.058), g(0.058)), T_BODY, mat, 12, 8)
            b.tube((x, 0, bottom), (x, 0, 1.45), g(0.045), g(0.055), T_BODY, mat, segments=12)
            if not cloth:
                b.sphere((x, -0.01, 0.97), (0.04, 0.03, 0.055), T_BODY, mat, 12, 8)
    if "jambes" in regions:
        for side in (1, -1):
            x = 0.1 * side
            knee_bottom = 0.5 - 0.42 * max(0.0, (leg - 0.5) * 2)
            thigh_bottom = 0.95 - 0.45 * min(1.0, leg * 2)
            b.tube((x, 0, thigh_bottom), (x, 0, 0.96), g(0.06), g(0.08), T_LEG, mat,
                   segments=14)
            if leg > 0.5:
                b.tube((x, 0, knee_bottom), (x, 0, 0.5), g(0.045), g(0.058), T_LEG, mat,
                       segments=14)
            if not cloth:
                b.box((x, -0.035, 0.035), (0.085, 0.19, 0.07), T_LEG, mat)


def make_body(rig, name, s):
    b = Builder()
    body_part(b, s)
    obj = b.to_object(name)
    shape_keys(obj, {"corpulence": corpulence()})
    bind(obj, rig)
    return obj


def make_head(rig, name, radii, square=0.0):
    b = Builder()
    skin = skin_mat()
    lips = material("bouche", (0.45, 0.12, 0.12), 0.5)
    verts = b.sphere(HEAD_CENTER, radii, T_HEAD, skin, 24, 16)
    if square > 0:
        for v in verts:
            d = v.co - HEAD_CENTER
            cube = Vector((math.copysign(min(abs(d.x) * 1.3, radii.x), d.x),
                           math.copysign(min(abs(d.y) * 1.3, radii.y), d.y),
                           math.copysign(min(abs(d.z) * 1.2, radii.z), d.z)))
            v.co = HEAD_CENTER + d.lerp(cube, square)
    # Oreilles.
    for side in (1, -1):
        b.sphere((radii.x * side * 0.98, 0.0, 1.645), (0.018, 0.03, 0.04), T_RIGID, skin, 10, 6)
    # Nez : petit cône vers l'avant (-Y).
    tip_z = 1.635
    base = on_head(0.0, tip_z, radii, 0.0)
    nose = bmesh.ops.create_cone(b.bm, cap_ends=True, segments=10, radius1=0.022, radius2=0.004,
                                 depth=0.035,
                                 matrix=Matrix.Translation(base + Vector((0, -0.012, 0)))
                                 @ Matrix.Rotation(math.radians(90), 4, "X"))
    b._finish(nose["verts"], T_NOSE, skin)
    # Bouche : disque elliptique posé sur la surface du visage.
    mouth_z = 1.585
    rx_m, rz_m = 0.038, 0.01
    mouth = b.surface(16, 3, lambda u, v: on_head(
        rx_m * (v) * math.cos(2 * math.pi * u), mouth_z + rz_m * v * math.sin(2 * math.pi * u),
        radii, 0.003), T_MOUTH, lips, closed_u=True)
    del mouth
    obj = b.to_object(name)

    def mouth_shape(sx, sz, smile=0.0, dz=0.0):
        def fn(co, tag):
            if tag != T_MOUTH:
                return co
            x, z = co.x / sx * sx, co.z - mouth_z
            nx = co.x * sx
            nz = z * sz + dz + smile * (co.x / rx_m) ** 2 * 0.012
            return on_head(nx, mouth_z + nz, radii, 0.003 + 0.002 * abs(sz - 1.0))
        return fn

    def nose_shape(co, tag):
        if tag != T_NOSE:
            return co
        d = co - base
        return base + Vector((d.x * 1.5, d.y * 2.0, d.z * 1.3 - 0.004))

    def jaw(co, tag):
        if tag in (T_HEAD, T_MOUTH, T_RIGID) and co.z < 1.62:
            k = (1.62 - co.z) / 0.16
            return Vector((co.x * (1.0 + 0.3 * k), co.y * (1.0 + 0.08 * k), co.z - 0.01 * k))
        return co

    def jaw_open(co, tag):
        if tag == T_MOUTH:
            return mouth_shape(1.0, 3.2, 0.0, -0.008)(co, tag)
        if tag == T_HEAD and co.z < 1.575 and co.y < 0:
            return co + Vector((0, 0, -0.018 * min(1.0, (1.575 - co.z) / 0.04)))
        return co

    shape_keys(obj, {
        "nez": nose_shape,
        "machoire": jaw,
        "sourire": mouth_shape(1.12, 0.9, 1.0),
        # Visèmes (lip sync).
        "bouche_ouverte": jaw_open,
        "levres_rondes": mouth_shape(0.6, 2.6),
        "levres_etirees": mouth_shape(1.35, 0.8),
        "levres_fermees": mouth_shape(1.0, 0.2),
        "levres_dents": mouth_shape(1.05, 0.55, 0.0, 0.004),
    })
    bind(obj, rig, force="tete")
    return obj


def make_eyes(rig, name, radius, squash):
    b = Builder()
    iris = material("iris", WHITE, 0.2)
    pupil = material("pupille", (0.02, 0.02, 0.02), 0.2)
    for side in (1, -1):
        x = 0.042 * side
        c = on_head(x, 1.668, HEAD_RADII, -radius * 0.45)
        b.sphere(c, (radius, radius, radius * squash), T_RIGID, iris, 14, 8)
        b.sphere(c + Vector((0, -radius * 0.82, 0)), (radius * 0.45, radius * 0.3,
                 radius * 0.45 * squash), T_RIGID, pupil, 10, 6)
    obj = b.to_object(name)
    bind(obj, rig, force="tete")
    return obj


def hair_cap(b, mat, lower=1.6, scale=1.08):
    r = HEAD_RADII * scale
    return b.surface(24, 8, lambda u, v: HEAD_CENTER + Vector((
        r.x * math.cos(2 * math.pi * u) * math.sin(v * math.pi * 0.62),
        r.y * math.sin(2 * math.pi * u) * math.sin(v * math.pi * 0.62),
        max(lower - HEAD_CENTER.z, r.z * math.cos(v * math.pi * 0.62)) if v > 0.75 and
        math.sin(2 * math.pi * u) < -0.3 else r.z * math.cos(v * math.pi * 0.62),
    )), T_RIGID, mat, closed_u=True)


def make_hair(rig, name, style):
    b = Builder()
    mat = material("cheveux", WHITE, 0.85)
    hair_cap(b, mat)
    if style == "longs":
        b.surface(16, 6, lambda u, v: Vector((
            0.125 * math.cos(math.pi * (0.1 + 0.8 * u)) * (1 + 0.15 * v),
            0.10 + 0.04 * math.sin(math.pi * (0.1 + 0.8 * u)) + 0.02 * v,
            1.70 - 0.36 * v)), T_RIGID, mat)
    elif style == "herisses":
        for i in range(9):
            a = 2 * math.pi * i / 9
            base = HEAD_CENTER + Vector((0.07 * math.cos(a), 0.07 * math.sin(a), 0.1))
            res = bmesh.ops.create_cone(b.bm, cap_ends=True, segments=6, radius1=0.035,
                                        radius2=0.0, depth=0.12,
                                        matrix=Matrix.Translation(base + Vector((0, 0, 0.03)))
                                        @ Matrix.Rotation(0.35, 4, Vector((-math.sin(a),
                                                                         math.cos(a), 0))))
            b._finish(res["verts"], T_RIGID, mat)
    elif style == "chignon":
        b.sphere((0, 0.1, 1.76), (0.06, 0.06, 0.06), T_RIGID, mat, 14, 8)
    obj = b.to_object(name)
    bind(obj, rig, force="tete")
    return obj


def make_hat(rig, name, style):
    b = Builder()
    mat = material("chapeau", WHITE, 0.6)
    band = material("ruban", (0.08, 0.08, 0.08), 0.5)
    top = HEAD_CENTER.z + HEAD_RADII.z
    if style == "haut_de_forme":
        b.tube((0, 0, top - 0.04), (0, 0, top + 0.18), 0.1, 0.105, T_RIGID, mat, 0.95, 20)
        b.tube((0, 0, top - 0.05), (0, 0, top - 0.035), 0.19, 0.19, T_RIGID, mat, 0.95, 24)
        b.tube((0, 0, top - 0.035), (0, 0, top), 0.103, 0.103, T_RIGID, band, 0.95, 20)
    elif style == "casquette":
        hair_cap(b, mat, scale=1.12)
        b.surface(10, 3, lambda u, v: Vector((
            0.1 * math.cos(math.pi * u), -0.11 - 0.09 * v * math.sin(math.pi * u) - 0.02,
            top - 0.07 + 0.01 * v)), T_RIGID, mat)
    else:  # bonnet
        r = HEAD_RADII * 1.14
        b.surface(20, 8, lambda u, v: HEAD_CENTER + Vector((
            r.x * math.cos(2 * math.pi * u) * math.sin(v * math.pi * 0.55),
            r.y * math.sin(2 * math.pi * u) * math.sin(v * math.pi * 0.55),
            r.z * math.cos(v * math.pi * 0.55) * 1.25)), T_RIGID, mat, closed_u=True)
        b.sphere((0, 0, top + 0.07), (0.035, 0.035, 0.035), T_RIGID, band, 10, 6)
    obj = b.to_object(name)
    bind(obj, rig, force="tete")
    return obj


def make_top(rig, name, style):
    b = Builder()
    mat = material("haut", WHITE, 0.8)
    if style == "tshirt":
        body_part(b, 1.0, True, mat, ("torse", "bras"), sleeve=0.4, pad=0.014)
    elif style == "pull":
        body_part(b, 1.0, True, mat, ("torse", "bras"), sleeve=0.95, pad=0.018)
    else:  # debardeur
        body_part(b, 1.0, True, mat, ("torse",), pad=0.012)
    obj = b.to_object(name)
    shape_keys(obj, {"corpulence": corpulence()})
    bind(obj, rig)
    return obj


def make_bottom(rig, name, style):
    b = Builder()
    mat = material("bas", WHITE, 0.85)
    if style == "jupe":
        b.tube((0, 0, 1.0), (0, 0, 1.12), 0.165, 0.16, T_BODY, mat, 0.72)
        b.surface(24, 8, lambda u, v: Vector((
            (0.17 + 0.15 * v) * math.cos(2 * math.pi * u),
            (0.12 + 0.13 * v) * math.sin(2 * math.pi * u),
            1.06 - 0.46 * v)), T_BODY, mat, closed_u=True)
        obj = b.to_object(name)
        shape_keys(obj, {"corpulence": corpulence()})
        bind(obj, rig, allowed=("bassin",))
        return obj
    leg = 1.0 if style == "pantalon" else 0.35
    body_part(b, 1.0, True, mat, ("bassin", "jambes"), leg=leg, pad=0.014)
    obj = b.to_object(name)
    shape_keys(obj, {"corpulence": corpulence()})
    bind(obj, rig)
    return obj


def make_shoes(rig, name, style):
    b = Builder()
    mat = material("chaussures", WHITE, 0.5)
    sole = material("semelle", (0.9, 0.9, 0.88), 0.9)
    for side in (1, -1):
        x = 0.1 * side
        b.box((x, -0.04, 0.045), (0.105, 0.225, 0.08), T_BODY, mat)
        b.box((x, -0.04, 0.006), (0.11, 0.23, 0.012), T_BODY, sole)
        if style == "bottes":
            b.tube((x, 0, 0.06), (x, 0, 0.42), 0.062, 0.068, T_BODY, mat, segments=14)
    obj = b.to_object(name)
    bind(obj, rig, allowed=("tibia.G", "tibia.D"))
    return obj


def make_cape(rig, name):
    """Cape : grille 12 × 18 attachée aux épaules (rangée du haut), pour le tissu simulé."""
    b = Builder()
    mat = material("cape", WHITE, 0.9)
    b.surface(12, 18, lambda u, v: Vector((
        (0.2 + 0.1 * v) * (u * 2 - 1),
        0.15 + 0.03 * math.sin(math.pi * u) + 0.04 * v,
        1.47 - 0.85 * v)), T_BODY, mat)
    obj = b.to_object(name)
    bind(obj, rig, force="torse")
    return obj


# ----------------------------------------------------------------------------------------

PARTS = [
    # (emplacement, id, étiquettes, fabrique)
    ("corps", "corps_mince", ["mince"], lambda r, n: make_body(r, n, 0.86)),
    ("corps", "corps_moyen", ["moyen"], lambda r, n: make_body(r, n, 1.0)),
    ("corps", "corps_costaud", ["costaud", "large"], lambda r, n: make_body(r, n, 1.16)),
    ("tete", "tete_ronde", ["ronde"], lambda r, n: make_head(r, n, HEAD_RADII)),
    ("tete", "tete_ovale", ["ovale", "fine"],
     lambda r, n: make_head(r, n, Vector((0.1, 0.115, 0.14)))),
    ("tete", "tete_carree", ["carree"], lambda r, n: make_head(r, n, HEAD_RADII, 0.45)),
    ("yeux", "yeux_ronds", ["ronds"], lambda r, n: make_eyes(r, n, 0.019, 1.0)),
    ("yeux", "yeux_amande", ["amande"], lambda r, n: make_eyes(r, n, 0.019, 0.6)),
    ("yeux", "yeux_grands", ["grands"], lambda r, n: make_eyes(r, n, 0.024, 1.0)),
    ("cheveux", "cheveux_courts", ["courts"], lambda r, n: make_hair(r, n, "courts")),
    ("cheveux", "cheveux_longs", ["longs"], lambda r, n: make_hair(r, n, "longs")),
    ("cheveux", "cheveux_herisses", ["herisses", "punk"],
     lambda r, n: make_hair(r, n, "herisses")),
    ("cheveux", "cheveux_chignon", ["chignon", "attaches"],
     lambda r, n: make_hair(r, n, "chignon")),
    ("haut", "haut_tshirt", ["tshirt", "decontracte"], lambda r, n: make_top(r, n, "tshirt")),
    ("haut", "haut_pull", ["pull", "chaud", "hiver"], lambda r, n: make_top(r, n, "pull")),
    ("haut", "haut_debardeur", ["debardeur", "ete", "sport"],
     lambda r, n: make_top(r, n, "debardeur")),
    ("bas", "bas_pantalon", ["pantalon", "hiver"], lambda r, n: make_bottom(r, n, "pantalon")),
    ("bas", "bas_short", ["short", "ete", "sport"], lambda r, n: make_bottom(r, n, "short")),
    ("bas", "bas_jupe", ["jupe", "tissu"], lambda r, n: make_bottom(r, n, "jupe")),
    ("chaussures", "chaussures_baskets", ["baskets", "sport"],
     lambda r, n: make_shoes(r, n, "baskets")),
    ("chaussures", "chaussures_bottes", ["bottes", "hiver"],
     lambda r, n: make_shoes(r, n, "bottes")),
    ("chapeau", "chapeau_haut_de_forme", ["haut_de_forme", "elegant"],
     lambda r, n: make_hat(r, n, "haut_de_forme")),
    ("chapeau", "chapeau_casquette", ["casquette", "sport"],
     lambda r, n: make_hat(r, n, "casquette")),
    ("chapeau", "chapeau_bonnet", ["bonnet", "hiver"], lambda r, n: make_hat(r, n, "bonnet")),
    ("cape", "cape_longue", ["cape", "tissu"], lambda r, n: make_cape(r, n)),
]


def export(rig, obj, path):
    bpy.ops.object.select_all(action="DESELECT")
    rig.select_set(True)
    obj.select_set(True)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_skins=True,
        export_morph=True,
        export_morph_normal=True,
        export_animations=True,
        export_animation_mode="NLA_TRACKS",
        export_force_sampling=False,
        export_apply=False,
    )


# Ajustement des vêtements à la carrure (échelle 0,86 / 1,16 ; corpulence = +28 % radial).
FIT = {"corps_mince": -0.45, "corps_costaud": 0.62}

# Pièces souples, que le vent soulève : hauteur attachée sous le haut (m), masse (kg/m²).
SOFT = {
    "cheveux_longs": {"pin_height": 0.2, "density": 0.8, "stretch": 100.0, "friction": 0.4},
    "bas_jupe": {"pin_height": 0.13, "density": 0.2},
    "cape_longue": {"pin_height": 0.03, "density": 0.3},
}

catalog = {"version": 1, "skeleton_bones": list(BONES), "parts": []}
for slot, part_id, tags, factory in PARTS:
    reset()
    rig = make_rig()
    obj = factory(rig, part_id)
    folder = os.path.join(OUT, slot)
    os.makedirs(folder, exist_ok=True)
    rel = f"{slot}/{part_id}.glb"
    export(rig, obj, os.path.join(OUT, rel))
    keys = obj.data.shape_keys
    morphs = [k.name for k in keys.key_blocks[1:]] if keys else []
    entry = {"id": part_id, "slot": slot, "model": rel, "tags": tags, "morphs": morphs}
    if part_id in FIT:
        # Vêtements taillés pour « corps_moyen » : morph ajouté aux autres pièces.
        entry["fit"] = {"corpulence": FIT[part_id]}
    if part_id in SOFT:
        entry["soft"] = SOFT[part_id]
    catalog["parts"].append(entry)
    print(f"exporté : {rel} ({len(obj.data.vertices)} sommets, morphs : {morphs})")

with open(os.path.join(OUT, "catalog.json"), "w", encoding="utf-8") as f:
    json.dump(catalog, f, ensure_ascii=False, indent=2)
    f.write("\n")
print(f"catalogue : {len(catalog['parts'])} pièces")
