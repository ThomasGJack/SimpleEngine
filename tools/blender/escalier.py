"""Génère un escalier droit (8 marches de 15 cm × 30 cm, puis un palier) et l'exporte en .glb.

Phase 31 : terrain de test de l'IK des pieds (« un personnage marche sur un escalier sans
glisser »). L'escalier monte vers −Z en glTF (+Y dans Blender), à partir de z = −2.
Avec `--scene chemin.sescene`, écrit aussi la scène de démonstration (sol, escalier, une
boîte de collision `Collider3d` par marche, personnage qui marche avec IK des pieds, deux
personnages pour la poignée de main).

Usage (module Python « bpy ») :
    python3 tools/blender/escalier.py assets/models/escalier.glb --scene assets/scenes/anim31.sescene
"""

import json
import sys

import bpy

STEPS = 8
RISE = 0.15
RUN = 0.30
WIDTH = 1.6
START = 2.0  # première contremarche à z = −START (glTF)
LANDING = 2.0

args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
out = next((a for a in args if a.endswith(".glb")), "escalier.glb")
scene_out = args[args.index("--scene") + 1] if "--scene" in args else None


def blocks():
    """(centre glTF, demi-tailles) de chaque bloc plein : marches puis palier."""
    out = []
    for k in range(1, STEPS + 1):
        top = RISE * k
        z0, z1 = START + RUN * (k - 1), START + RUN * k
        out.append(((0.0, top / 2, -(z0 + z1) / 2), (WIDTH / 2, top / 2, RUN / 2)))
    top = RISE * STEPS
    z0 = START + RUN * STEPS
    out.append(((0.0, top / 2, -(z0 + LANDING / 2)), (WIDTH / 2, top / 2, LANDING / 2)))
    return out


bpy.ops.wm.read_factory_settings(use_empty=True)
stone = bpy.data.materials.new("pierre")
stone.use_nodes = True
bsdf = stone.node_tree.nodes["Principled BSDF"]
bsdf.inputs["Base Color"].default_value = (0.55, 0.5, 0.45, 1.0)
bsdf.inputs["Roughness"].default_value = 0.9
edge = bpy.data.materials.new("nez_de_marche")
edge.use_nodes = True
edge.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.3, 0.27, 0.24, 1.0)
for i, ((x, y, z), (hx, hy, hz)) in enumerate(blocks()):
    # glTF (x, y, z) → Blender (x, −z, y)
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(x, -z, y))
    cube = bpy.context.object
    cube.name = f"marche_{i + 1}"
    cube.scale = (2 * hx, 2 * hz, 2 * hy)
    cube.data.materials.append(stone)
    # Bande sombre au bord de chaque marche (lisibilité des captures).
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(x, -z - hz + 0.025, 2 * hy + 0.002))
    band = bpy.context.object
    band.name = f"bord_{i + 1}"
    band.scale = (2 * hx, 0.05, 0.004)
    band.data.materials.append(edge)
bpy.ops.object.select_all(action="SELECT")
bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_yup=True)
print(f"exporté : {out}")

if scene_out:
    def entity(components):
        return {"components": components}

    entities = [
        entity(
            {
                "Name": "camera",
                "Transform3d": {"translation": [5.5, 2.6, -1.0]},
                "Camera3d": {"fov": 45.0, "far": 200.0, "target": [0.0, 0.8, -3.0]},
            }
        ),
        entity({"Name": "soleil", "DirectionalLight": {"direction": [-0.5, -1.0, -0.3], "intensity": 3.0}}),
        entity(
            {
                "Name": "sol",
                "Transform3d": {"translation": [0.0, 0.0, 0.0]},
                "Model3d": {"model": "models/sol.glb"},
                "Collider3d": {"shape": {"box": {"half_extents": [60.0, 0.01, 60.0]}}},
            }
        ),
        entity(
            {
                "Name": "escalier",
                "Transform3d": {"translation": [0.0, 0.0, 0.0]},
                "Model3d": {"model": "models/escalier.glb"},
            }
        ),
    ]
    for i, (c, h) in enumerate(blocks()):
        name = f"marche {i + 1}" if i < STEPS else "palier"
        entities.append(
            entity(
                {
                    "Name": name,
                    "Transform3d": {"translation": list(c)},
                    "Collider3d": {"shape": {"box": {"half_extents": list(h)}}},
                }
            )
        )
    entities.append(
        entity(
            {
                "Name": "marcheur",
                "Transform3d": {"translation": [0.0, 0.0, 0.0]},
                "Model3d": {"model": "models/personnage.glb"},
                "AnimGraph": {"graph": "anim/locomotion.seanimgraph", "params": {"vitesse": 1.1}},
                "FootIk": {},
            }
        )
    )
    for name, x, tint in (("alice", 2.5, [1.0, 0.8, 0.8, 1.0]), ("bob", 3.8, [0.8, 0.9, 1.0, 1.0])):
        entities.append(
            entity(
                {
                    "Name": name,
                    "Transform3d": {"translation": [x, 0.0, 1.0], "rotation": [0.0, 90.0 if x < 3 else -90.0, 0.0]},
                    "Model3d": {"model": "models/personnage.glb", "tint": tint},
                    "AnimGraph": {"graph": "anim/locomotion.seanimgraph"},
                    "FootIk": {},
                }
            )
        )
    with open(scene_out, "w", encoding="utf-8") as f:
        json.dump({"version": 1, "entities": entities}, f, indent=2, ensure_ascii=False)
        f.write("\n")
    print(f"scène : {scene_out}")
