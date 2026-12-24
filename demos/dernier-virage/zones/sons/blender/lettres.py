"""Lettres en relief. usage : python3 lettres.py DOSSIER. Texte centré, face lisible vers −Y dans Blender (+Z dans le moteur)."""
import math, os, sys
import bpy
TEXTS = {"titre": ("À L'OREILLE", 1.25, (1.0, 0.62, 0.12), 2.5), "acier": ("ACIER", 0.3, (0.85, 0.9, 1.0), 0.8),
         "chene": ("CHÊNE", 0.3, (1.0, 0.7, 0.35), 0.8), "verre": ("VERRE", 0.3, (0.5, 1.0, 0.95), 0.8),
         "aide": ("AIDE VISUELLE", 0.2, (0.45, 0.75, 1.0), 0.8), "depart": ("DÉPART", 0.3, (1.0, 0.4, 0.3), 0.8),
         "granite": ("GRANITE", 0.3, (1.0, 0.75, 0.75), 0.8)}
for name, (text, size, color, glow) in TEXTS.items():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.object.text_add(rotation=(math.pi / 2, 0, 0))
    o = bpy.context.object
    o.data.body, o.data.size, o.data.extrude = text, size, size * 0.06
    o.data.align_x, o.data.align_y, o.data.resolution_u = "CENTER", "CENTER", 4
    m = bpy.data.materials.new("lettres"); m.use_nodes = True
    b = m.node_tree.nodes["Principled BSDF"]
    b.inputs["Base Color"].default_value = (*color, 1); b.inputs["Roughness"].default_value = 0.4
    b.inputs["Emission Color"].default_value = (*color, 1); b.inputs["Emission Strength"].default_value = glow
    o.data.materials.append(m)
    bpy.ops.object.convert(target="MESH")
    print(name, tuple(round(x, 2) for x in bpy.context.object.dimensions))
    bpy.ops.export_scene.gltf(filepath=os.path.join(sys.argv[1], f"lettres_{name}.glb"), export_format="GLB", export_yup=True, export_apply=True)
