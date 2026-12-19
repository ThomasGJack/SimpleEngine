"""Génère un personnage articulé (squelette + animations « marche » et « repos ») et l'exporte en .glb.

Sert à tester les animations squelettiques (phase 18) et les bots 3D.

Usage (Blender 4.2+ ou module Python « bpy ») :
    blender --background --python tools/blender/personnage.py -- assets/models/personnage.glb
    python3 tools/blender/personnage.py assets/models/personnage.glb
"""

import math
import sys

import bpy  # isort: skip  (bpy doit être importé avant bmesh et mathutils)
import bmesh
from mathutils import Matrix, Vector

out = sys.argv[-1] if sys.argv[-1].endswith(".glb") else "personnage.glb"
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = 24


def material(name, color, roughness=0.7):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1.0)
    bsdf.inputs["Roughness"].default_value = roughness
    return mat


skin = material("peau", (0.8, 0.55, 0.42))
shirt = material("chemise", (0.15, 0.32, 0.65))
pants = material("pantalon", (0.18, 0.18, 0.22))

# --- Squelette (Blender : Z vers le haut, 1 unité = 1 m, personnage de 1,8 m) ---
arm_data = bpy.data.armatures.new("squelette")
rig = bpy.data.objects.new("personnage", arm_data)
scene.collection.objects.link(rig)
bpy.context.view_layer.objects.active = rig
bpy.ops.object.mode_set(mode="EDIT")
bones = {
    # nom : (tête, queue, parent)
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
for name, (head, tail, parent) in bones.items():
    b = arm_data.edit_bones.new(name)
    b.head, b.tail = head, tail
    if parent:
        b.parent = arm_data.edit_bones[parent]
bpy.ops.object.mode_set(mode="OBJECT")

# --- Corps : une boîte par os, chaque sommet attaché à 100 % à son os ---
parts = [
    # os, centre, taille, matériau
    ("bassin", (0, 0, 1.0), (0.34, 0.2, 0.2), pants),
    ("torse", (0, 0, 1.3), (0.4, 0.22, 0.42), shirt),
    ("tete", (0, 0, 1.64), (0.24, 0.24, 0.26), skin),
    ("bras.G", (0.27, 0, 1.22), (0.1, 0.1, 0.48), shirt),
    ("bras.D", (-0.27, 0, 1.22), (0.1, 0.1, 0.48), shirt),
    ("cuisse.G", (0.1, 0, 0.72), (0.13, 0.14, 0.46), pants),
    ("cuisse.D", (-0.1, 0, 0.72), (0.13, 0.14, 0.46), pants),
    ("tibia.G", (0.1, 0.02, 0.27), (0.12, 0.16, 0.46), pants),
    ("tibia.D", (-0.1, 0.02, 0.27), (0.12, 0.16, 0.46), pants),
]
mesh = bpy.data.meshes.new("corps")
body = bpy.data.objects.new("corps", mesh)
scene.collection.objects.link(body)
for mat in (skin, shirt, pants):
    mesh.materials.append(mat)
bm = bmesh.new()
groups = {}
for bone, center, size, mat in parts:
    m = Matrix.Translation(Vector(center)) @ Matrix.Diagonal((*size, 1.0))
    res = bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    for f in {f for v in res["verts"] for f in v.link_faces}:
        f.material_index = list(mesh.materials).index(mat)
    groups[bone] = [v.index for v in res["verts"]]
    bm.verts.index_update()
    groups[bone] = [v.index for v in res["verts"]]
bm.to_mesh(mesh)
bm.free()
for bone, verts in groups.items():
    g = body.vertex_groups.new(name=bone)
    g.add(verts, 1.0, "REPLACE")
body.parent = rig
mod = body.modifiers.new("squelette", "ARMATURE")
mod.object = rig


# --- Animations ---
def key(action_name, frames, poses):
    """poses : liste de (frame, {os: (rx, ry, rz) en degrés})."""
    action = bpy.data.actions.new(action_name)
    rig.animation_data_create()
    rig.animation_data.action = action
    for frame, pose in poses:
        for name in bones:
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
    walk.append(
        (
            1 + i * 6,
            {
                "cuisse.G": (swing * s, 0, 0),
                "cuisse.D": (-swing * s, 0, 0),
                "tibia.G": (-25 * max(0.0, -s), 0, 0),
                "tibia.D": (-25 * max(0.0, s), 0, 0),
                "bras.G": (-swing * s, 0, 0),
                "bras.D": (swing * s, 0, 0),
                "torse": (0, 4 * s, 0),
            },
        )
    )
key("marche", 25, walk)
key(
    "repos",
    49,
    [
        (1, {"torse": (0, 0, 0), "tete": (0, 0, 0)}),
        (25, {"torse": (3, 0, 0), "tete": (-4, 10, 0), "bras.G": (0, 0, 4), "bras.D": (0, 0, -4)}),
        (49, {"torse": (0, 0, 0), "tete": (0, 0, 0)}),
    ],
)

bpy.ops.export_scene.gltf(
    filepath=out,
    export_format="GLB",
    export_yup=True,
    export_skins=True,
    export_animations=True,
    export_animation_mode="NLA_TRACKS",
    export_force_sampling=False,
)
print(f"exporté : {out}")
