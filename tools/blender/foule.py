"""Phase 33 (foules) : niveaux de détail du personnage et pièces d'équipement.

Reconstruit le personnage de `personnage.py` (sans modifier ce script), puis exporte :
  - personnage_lod0.glb : complet (arêtes arrondies par un biseau, ~1 800 triangles) ;
  - personnage_lod1.glb : simplifié (Decimate « collapse », ~30 %) ;
  - personnage_lod2.glb : très simplifié (Decimate, ~6 %, proche des boîtes d'origine) ;
  - chapeau.glb, sac.glb : pièces d'équipement riggées sur le même squelette (fusion des
    équipements : `ModelData::merge_parts` côté moteur).

Tous les niveaux gardent le même squelette (mêmes noms d'os) et les mêmes animations.

Usage (Blender 4.2+ ou module Python « bpy ») :
    python3 tools/blender/foule.py assets/models
    blender --background --python tools/blender/foule.py -- assets/models
"""

import os
import sys

import bpy  # isort: skip  (bpy doit être importé avant bmesh et mathutils)
import bmesh
from mathutils import Matrix, Vector

out_dir = sys.argv[-1] if os.path.isdir(sys.argv[-1]) else "."
here = os.path.dirname(os.path.abspath(__file__))

# --- Personnage de base : on exécute personnage.py (il exporte une copie jetable). ---
tmp = os.path.join(out_dir, "_personnage_tmp.glb")
saved_argv = sys.argv
sys.argv = [saved_argv[0], tmp]
with open(os.path.join(here, "personnage.py"), encoding="utf-8") as f:
    exec(compile(f.read(), "personnage.py", "exec"))  # noqa: S102 (script du dépôt)
sys.argv = saved_argv
os.remove(tmp)

scene = bpy.context.scene
rig = bpy.data.objects["personnage"]
body = bpy.data.objects["corps"]


def export(path, objects, animations=True):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        export_yup=True,
        export_skins=True,
        export_apply=True,
        use_selection=True,
        export_animations=animations,
        export_animation_mode="NLA_TRACKS",
        export_force_sampling=False,
    )
    print(f"exporté : {path}")


def triangles(obj):
    deps = bpy.context.evaluated_depsgraph_get()
    mesh = obj.evaluated_get(deps).to_mesh()
    count = sum(len(p.vertices) - 2 for p in mesh.polygons)
    obj.evaluated_get(deps).to_mesh_clear()
    return count


# Le biseau et la décimation passent avant l'armature : les poids d'os sont interpolés.
bevel = body.modifiers.new("biseau", "BEVEL")
bevel.width = 0.025
bevel.segments = 3
bevel.limit_method = "NONE"
decimate = body.modifiers.new("decimation", "DECIMATE")
decimate.decimate_type = "COLLAPSE"
# Ordre voulu : biseau, décimation, armature.
body.modifiers.move(body.modifiers.find("squelette"), len(body.modifiers) - 1)

for level, ratio in ((0, 1.0), (1, 0.3), (2, 0.06)):
    decimate.ratio = ratio
    print(f"LOD {level} : {triangles(body)} triangles")
    export(os.path.join(out_dir, f"personnage_lod{level}.glb"), [rig, body])


# --- Équipements : chaque pièce est liée à 100 % à un os. ---
def piece(name, bone, color, build):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1.0)
    bsdf.inputs["Roughness"].default_value = 0.8
    mesh = bpy.data.meshes.new(name)
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    mesh.materials.append(mat)
    bm = bmesh.new()
    build(bm)
    bm.to_mesh(mesh)
    bm.free()
    group = obj.vertex_groups.new(name=bone)
    group.add([v.index for v in mesh.vertices], 1.0, "REPLACE")
    obj.parent = rig
    mod = obj.modifiers.new("squelette", "ARMATURE")
    mod.object = rig
    return obj


def hat(bm):
    # Bord large + calotte.
    bmesh.ops.create_cone(
        bm, cap_ends=True, segments=16, radius1=0.24, radius2=0.24, depth=0.03,
        matrix=Matrix.Translation(Vector((0, 0, 1.78))),
    )
    bmesh.ops.create_cone(
        bm, cap_ends=True, segments=16, radius1=0.14, radius2=0.12, depth=0.16,
        matrix=Matrix.Translation(Vector((0, 0, 1.86))),
    )


def bag(bm):
    m = Matrix.Translation(Vector((0, 0.17, 1.3))) @ Matrix.Diagonal((0.3, 0.12, 0.34, 1.0))
    bmesh.ops.create_cube(bm, size=1.0, matrix=m)


chapeau = piece("chapeau", "tete", (0.45, 0.28, 0.1), hat)
sac = piece("sac", "torse", (0.25, 0.4, 0.15), bag)
export(os.path.join(out_dir, "chapeau.glb"), [rig, chapeau], animations=False)
export(os.path.join(out_dir, "sac.glb"), [rig, sac], animations=False)
