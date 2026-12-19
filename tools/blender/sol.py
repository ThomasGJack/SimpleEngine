"""Génère un grand sol herbeux (120 m × 120 m) et l'exporte en .glb.

Usage : python3 tools/blender/sol.py assets/models/sol.glb
"""

import sys

import bpy

out = sys.argv[-1] if sys.argv[-1].endswith(".glb") else "sol.glb"
bpy.ops.wm.read_factory_settings(use_empty=True)
mat = bpy.data.materials.new("herbe")
mat.use_nodes = True
bsdf = mat.node_tree.nodes["Principled BSDF"]
bsdf.inputs["Base Color"].default_value = (0.2, 0.38, 0.14, 1.0)
bsdf.inputs["Roughness"].default_value = 0.95
bpy.ops.mesh.primitive_plane_add(size=120, location=(0, 0, 0))
ground = bpy.context.object
ground.name = "sol"
ground.data.materials.append(mat)
bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_yup=True)
print(f"exporté : {out}")
