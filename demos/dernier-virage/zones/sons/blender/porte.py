"""Porte vitrée de studio et armoire creuse. usage : python3 porte.py DOSSIER_DE_SORTIE
porte.glb : 1,1 × 2,38 × 0,06 m, centrée (repère d'un NavDoor). armoire.glb : 0,9 × 1,15 × 0,9 m, base au sol, ouverte vers −Y dans Blender (+Z dans le moteur)."""
import os, sys
import bpy

def material(name, color, rough, metal=0.0, alpha=1.0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Metallic"].default_value = metal
    b.inputs["Alpha"].default_value = alpha
    if alpha < 1: m.surface_render_method = "BLENDED"
    return m

def box(at, size, mat, bevel=0.006):
    bpy.ops.mesh.primitive_cube_add(size=1, location=at)
    o = bpy.context.object
    o.scale = size
    bpy.ops.object.transform_apply(scale=True)
    o.data.materials.append(mat)
    if bevel:
        m = o.modifiers.new("b", "BEVEL"); m.width, m.segments = bevel, 2

def export(name):
    bpy.ops.export_scene.gltf(filepath=os.path.join(sys.argv[1], name), export_format="GLB", export_yup=True, export_apply=True)

bpy.ops.wm.read_factory_settings(use_empty=True)
wood = material("chene", (0.42, 0.22, 0.09), 0.5)
glass = material("vitre", (0.75, 0.9, 0.95), 0.08, 0.0, 0.22)
metal = material("laiton", (0.8, 0.58, 0.25), 0.25, 1.0)
W, H, T = 1.1, 2.38, 0.06
for x in (-1, 1): box((x * (W / 2 - 0.05), 0, 0), (0.1, T, H), wood)
box((0, 0, -H / 2 + 0.55), (W - 0.2, T, 1.1), wood)
box((0, 0, H / 2 - 0.05), (W - 0.2, T, 0.1), wood)
box((0, 0, 0.52), (W - 0.2, T, 0.06), wood)
box((0, 0, 0.55), (W - 0.2, 0.012, 1.1), glass, 0)
box((0, 0, -H / 2 + 0.6), (0.62, T + 0.02, 0.62), wood, 0.012)
for y in (-1, 1):
    box((W / 2 - 0.1, y * (T / 2 + 0.03), -0.1), (0.03, 0.03, 0.26), metal)
export("porte.glb")

bpy.ops.wm.read_factory_settings(use_empty=True)
side = material("tole_bleue", (0.05, 0.16, 0.22), 0.45, 0.3)
inside = material("interieur", (0.75, 0.66, 0.45), 0.7)
W, H, D, t = 0.9, 1.15, 0.9, 0.04
for x in (-1, 1): box((x * (W - t) / 2, 0, H / 2), (t, D, H), side)
box((0, 0, H - t / 2), (W, D, t), side)
box((0, 0, 0.05), (W, D, 0.1), side)
box((0, (D - t) / 2, H / 2), (W, t, H), side)
box((0, D / 2 - t - 0.008, H / 2 + 0.03), (W - 2 * t, 0.012, H - 0.15), inside, 0)
box((0, 0.05, 0.48), (W - 2 * t, D - 0.2, 0.03), inside)
export("armoire.glb")

# conteneur.glb : 2,5 × 2,6 × 6,1 m, base au sol, ouvert au-dessus et vers −Y (+Z dans le moteur), sans sol.
bpy.ops.wm.read_factory_settings(use_empty=True)
paint = material("peinture", (0.8, 0.8, 0.8), 0.5, 0.3)
def rib(at, size): box(at, size, paint, 0)
for s in (-1, 1):
    rib((s * 1.2, 0, 1.25), (0.05, 6, 2.5))
    for i in range(20):
        rib((s * 1.24, -2.85 + i * 0.3, 1.25), (0.06, 0.15, 2.3)); rib((s * 1.16, -2.7 + i * 0.3, 1.25), (0.04, 0.15, 2.3))
    for y, z, size in [(0, 2.5, (0.14, 6.1, 0.12)), (0, 0.08, (0.14, 6.1, 0.16)), (-3, 1.3, (0.16, 0.16, 2.6)), (3, 1.3, (0.16, 0.16, 2.6))]:
        rib((s * 1.22, y, z), size)
rib((0, 2.98, 1.25), (2.4, 0.05, 2.5))
for i in range(8): rib((-1.05 + i * 0.3, 3.03, 1.25), (0.15, 0.06, 2.3))
rib((0, 3, 2.5), (2.5, 0.14, 0.12))
bpy.ops.object.select_all(action="SELECT"); bpy.ops.object.join()
export("conteneur.glb")
