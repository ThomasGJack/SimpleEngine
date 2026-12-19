"""Génère la scène de test 3D (phase 17) avec Blender et l'exporte en .glb.

Produit aussi « tonneau.glb » dans le même dossier.

Usage (Blender 4.2+ ou module Python « bpy ») :
    blender --background --python tools/blender/village.py -- assets/models/village.glb
    python3 tools/blender/village.py assets/models/village.glb

Réglages d'export utilisés : glTF Binary (.glb), +Y vers le haut, textures PNG.
"""

import math
import sys

import bpy

out = sys.argv[-1] if sys.argv[-1].endswith(".glb") else "village.glb"

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def material(name, color, metallic=0.0, roughness=0.6, image=None):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1.0)
    bsdf.inputs["Metallic"].default_value = metallic
    bsdf.inputs["Roughness"].default_value = roughness
    if image is not None:
        tex = mat.node_tree.nodes.new("ShaderNodeTexImage")
        tex.image = image
        mat.node_tree.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    return mat


def assign(obj, mat):
    obj.data.materials.clear()
    obj.data.materials.append(mat)
    return obj


def checker(name, size, a, b, cells):
    img = bpy.data.images.new(name, size, size)
    px = []
    for y in range(size):
        for x in range(size):
            c = a if ((x * cells // size) + (y * cells // size)) % 2 == 0 else b
            px.extend((*c, 1.0))
    img.pixels = px
    img.file_format = "PNG"
    img.pack()
    return img


planks = checker("planches", 64, (0.55, 0.36, 0.2), (0.45, 0.28, 0.15), 8)

grass = material("herbe", (0.23, 0.42, 0.16), roughness=0.95)
walls = material("murs", (0.86, 0.8, 0.68), roughness=0.85)
roof = material("toit", (0.62, 0.17, 0.12), roughness=0.7)
wood = material("bois", (0.36, 0.22, 0.12), roughness=0.8)
leaves = material("feuillage", (0.12, 0.38, 0.14), roughness=0.9)
metal = material("metal", (0.92, 0.75, 0.38), metallic=1.0, roughness=0.25)
crate = material("caisse", (1.0, 1.0, 1.0), roughness=0.75, image=planks)
stone = material("pierre", (0.5, 0.5, 0.52), roughness=0.9)

# Sol
bpy.ops.mesh.primitive_plane_add(size=24, location=(0, 0, 0))
assign(bpy.context.object, grass).name = "sol"

# Maison (Blender : Z vers le haut ; l'export glTF convertit en Y vers le haut)
bpy.ops.mesh.primitive_cube_add(size=1, location=(0, 0, 1.25))
house = bpy.context.object
house.scale = (4, 3, 2.5)
house.name = "maison"
assign(house, walls)
bpy.ops.mesh.primitive_cone_add(vertices=4, radius1=3.3, depth=1.8, location=(0, 0, 3.4))
r = bpy.context.object
r.rotation_euler = (0, 0, math.radians(45))
r.scale = (1.0, 0.78, 1.0)
r.name = "toit"
assign(r, roof)
bpy.ops.mesh.primitive_cube_add(size=1, location=(0, -1.51, 0.9))
door = bpy.context.object
door.scale = (0.9, 0.05, 1.8)
door.name = "porte"
assign(door, wood)

# Arbres
for i, (x, y, h) in enumerate([(-6, 3, 1.0), (-5, -4, 1.3), (6, 4, 1.1), (7, -2, 0.9), (-8, -1, 1.2)]):
    bpy.ops.mesh.primitive_cylinder_add(radius=0.18, depth=1.6 * h, location=(x, y, 0.8 * h))
    t = bpy.context.object
    t.name = f"tronc_{i}"
    assign(t, wood)
    bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=2, radius=1.0 * h, location=(x, y, 2.1 * h))
    f = bpy.context.object
    f.name = f"feuillage_{i}"
    bpy.ops.object.shade_flat()
    assign(f, leaves)

# Caisses texturées
for i, (x, y, rz) in enumerate([(3.2, -2.6, 10), (3.9, -1.7, -25), (3.5, -2.1, 40)]):
    z = 0.4 if i < 2 else 1.2
    bpy.ops.mesh.primitive_cube_add(size=0.8, location=(x, y, z))
    c = bpy.context.object
    c.rotation_euler = (0, 0, math.radians(rz))
    c.name = f"caisse_{i}"
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.uv.cube_project(cube_size=0.8)
    bpy.ops.object.mode_set(mode="OBJECT")
    assign(c, crate)

# Statue métallique sur socle
bpy.ops.mesh.primitive_cylinder_add(radius=0.7, depth=0.6, location=(-2.5, -5, 0.3))
assign(bpy.context.object, stone).name = "socle"
bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=24, radius=0.6, location=(-2.5, -5, 1.2))
bpy.ops.object.shade_smooth()
assign(bpy.context.object, metal).name = "sphere_doree"

bpy.ops.export_scene.gltf(
    filepath=out,
    export_format="GLB",
    export_yup=True,
    export_image_format="AUTO",
    export_apply=True,
    export_cameras=False,
    export_lights=False,
)
print(f"exporté : {out}")

# --- Deuxième modèle : un tonneau, ajouté par l'IA via MCP dans le test de validation. ---
import os  # noqa: E402

bpy.ops.wm.read_factory_settings(use_empty=True)
staves = material("douelles", (0.45, 0.27, 0.13), roughness=0.8)
hoops = material("cerclages", (0.25, 0.25, 0.27), metallic=1.0, roughness=0.4)
bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.4, depth=1.0, location=(0, 0, 0.5))
body = bpy.context.object
body.name = "tonneau"
# Ventre bombé : on coupe les côtés en anneaux puis on élargit le milieu.
import bmesh  # noqa: E402

bm = bmesh.new()
bm.from_mesh(body.data)
vertical = [e for e in bm.edges if abs(e.verts[0].co.z - e.verts[1].co.z) > 0.5]
bmesh.ops.subdivide_edges(bm, edges=vertical, cuts=5, use_grid_fill=False)
for v in bm.verts:
    if abs(v.co.z) < 0.499:
        bulge = 1.0 + 0.15 * (1.0 - (v.co.z / 0.5) ** 2)
        v.co.x *= bulge
        v.co.y *= bulge
bm.to_mesh(body.data)
bm.free()
bpy.ops.object.shade_smooth()
assign(body, staves)
for z in (0.12, 0.88):
    bpy.ops.mesh.primitive_torus_add(major_radius=0.415, minor_radius=0.03, location=(0, 0, z))
    assign(bpy.context.object, hoops).name = f"cerclage_{z}"
barrel = os.path.join(os.path.dirname(out) or ".", "tonneau.glb")
bpy.ops.export_scene.gltf(filepath=barrel, export_format="GLB", export_yup=True, export_apply=True)
print(f"exporté : {barrel}")
