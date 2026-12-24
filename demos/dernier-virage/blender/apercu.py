"""Aperçu d'une voiture à partir de son .glb, comme le moteur la recevra.

    blender --background --factory-startup --python apercu.py -- <voiture> <dossier des .glb> [vue …] [option …]

Vues : avant, profil, arriere, poste, phare, feu, bord, volant, roue, toit. Sans vue, les six premières.
Options : l=960 (largeur), e=24 (échantillons), nuit, eteint (feux coupés), ouvert (portières et capots).
Les feux suivent le jeu : veilleuses allumées, stops, clignotants et recul éteints.
"""

import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import bpy  # noqa: E402
from forme import Car  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

args = sys.argv[sys.argv.index("--") + 1:]
name, folder = args[0], Path(args[1])
flags = {a for a in args[2:] if a in ("nuit", "eteint", "ouvert")}
values = dict(a.split("=") for a in args[2:] if "=" in a)
wanted = [a for a in args[2:] if "=" not in a and a not in flags] or ["avant", "profil", "arriere", "poste", "phare", "feu"]

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
S = Car(name).s
night = "nuit" in flags

bpy.ops.import_scene.gltf(filepath=str(folder / f"{name}.glb"))
for o in bpy.context.selected_objects:
    if o.parent is None:
        o.location.z += S["ride"]

# --- État des feux : une copie de matière par feu, son émission multipliée comme dans le jeu ---
FORCE = {"low": 14 if night else .15, "high": .0, "drl": 5, "indicator": 0, "tail": 1.6, "brake": 0, "reverse": 0}
for o in list(scene.objects):
    kind = o.name.partition(".")[2]
    if o.type == "MESH" and kind in FORCE:
        o.data = o.data.copy()
        for k, m in enumerate(o.data.materials):
            m = m.copy()
            o.data.materials[k] = m
            b = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
            b.inputs["Emission Strength"].default_value = 0 if "eteint" in flags else FORCE[kind]

if "ouvert" in flags:
    turns = {"door_fl": ("Z", -62), "door_fr": ("Z", 62), "door_rl": ("Z", -62), "door_rr": ("Z", 62), "hood": ("X", 48), "trunk": ("X", -55)}
    owners = {k: scene.objects.get(k) for k in turns}
    for o in scene.objects:
        part = o.name.partition(".")[0].replace("window_", "door_").replace("mirror_l", "door_fl").replace("mirror_r", "door_fr")
        if part in turns and owners[part]:
            axis, angle = turns[part]
            c = Matrix.Translation(owners[part].matrix_world.translation if o is not owners[part] else o.location)
            o["pose"] = [v for row in c @ Matrix.Rotation(math.radians(angle), 4, axis) @ c.inverted() for v in row]
    for o in scene.objects:
        if "pose" in o:
            v = list(o["pose"])
            o.matrix_world = Matrix([v[i:i + 4] for i in range(0, 16, 4)]) @ o.matrix_world

bpy.ops.mesh.primitive_plane_add(size=4000)
ground = bpy.data.materials.new("sol")
ground.use_nodes = True
g = next(n for n in ground.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
g.inputs["Base Color"].default_value = (.10, .10, .105, 1)
g.inputs["Roughness"].default_value = .55
bpy.context.active_object.data.materials.append(ground)

# --- Ciel : dégradé clair vers l'horizon, sol sombre, pour des reflets lisibles ---
world = bpy.data.worlds.new("ciel")
scene.world = world
world.use_nodes = True
nt = world.node_tree
back = next(n for n in nt.nodes if n.type == "BACKGROUND")
coord, split, ramp = (nt.nodes.new(k) for k in ("ShaderNodeTexCoord", "ShaderNodeSeparateXYZ", "ShaderNodeValToRGB"))
nt.links.new(coord.outputs["Generated"], split.inputs[0])
nt.links.new(split.outputs["Z"], ramp.inputs[0])
nt.links.new(ramp.outputs[0], back.inputs[0])
ramp.color_ramp.elements[0].color = (.62, .64, .68, 1)
ramp.color_ramp.elements[0].position = .0
ramp.color_ramp.elements[1].color = (.16, .27, .50, 1)
for place, color in ((.02, (.72, .74, .78, 1)), (.25, (.42, .52, .70, 1))):
    ramp.color_ramp.elements.new(place).color = color
back.inputs[1].default_value = .06 if night else .9
sun = bpy.data.objects.new("soleil", bpy.data.lights.new("soleil", "SUN"))
sun.data.energy, sun.data.angle = (0.02 if night else 3.2), .02
sun.rotation_euler = Vector((-.55, -.45, -.75)).to_track_quat("-Z", "Y").to_euler()
scene.collection.objects.link(sun)

camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
camera.data.clip_start = .02
scene.collection.objects.link(camera)
scene.camera = camera
scene.render.engine = "CYCLES"
scene.cycles.samples = int(values.get("e", 24))
scene.cycles.use_denoising = True
scene.cycles.max_bounces = 8
scene.cycles.transparent_max_bounces = 12
scene.view_settings.look = "AgX - Medium High Contrast"
wide = int(values.get("l", 960))
scene.render.resolution_x, scene.render.resolution_y = wide, round(wide * .5625)
scene.render.image_settings.file_format = "PNG"

L, half = S["length"] / 2, S["width"] / 2
hub = scene.objects.get("interior.steering_wheel")
hub = hub.matrix_world.translation if hub else Vector((-.4, .2, .7))
# L'œil du conducteur : au-dessus du bassin (y = -0,30), un peu en arrière du volant.
eye = Vector((-.4, -.34, S["height"] - .19 if S["height"] < 1.3 else min(S["height"] - .20, 1.19)))
base = S["wheelbase"] / 2
VUES = {  # œil, cible, focale
    "avant": ((4.3, 5.8, 1.55), (0, .15, .55), 50),
    "profil": ((8.4, 0, 1.0), (0, 0, .6), 55),
    "arriere": ((-4.3, -5.8, 1.7), (0, -.15, .58), 50),
    "poste": (eye, (-.17, .75, eye.z - .40), 19),
    "phare": ((half + .55, L + .95, .98), (half * .62, L - .12, .62), 55),
    "feu": ((-half - .5, -L - 1.15, 1.02), (-half * .55, -L + .1, .68), 48),
    "bord": (eye + Vector((0, .02, 0)), (-.4, hub.y + .2, hub.z - .01), 34),
    "volant": (eye + Vector((.38, .02, .02)), (-.1, .55, hub.z - .06), 24),
    "sieges": ((.05, .52, 1.08), (-.28, -.65, .60), 20),
    "arrieres": ((.0, -.30, 1.12), (.1, -1.5, .60), 20),
    "roue": ((half + 1.15, base + .45, .52), (half - .1, base, .34), 55),
    "toit": ((2.6, 3.4, 4.2), (0, 0, .7), 45),
    "face": ((.0, L + 4.2, .85), (0, 0, .55), 60),
    "cul": ((.0, -L - 4.2, .95), (0, 0, .55), 60),
    "vitre": ((-half - 1.0, .55, 1.32), (-.1, -.1, .62), 30),
    "coin": ((half + .3, -L - .25, 1.45), (half * .62, -L + .62, .92), 50),
    "retro": ((-half - .55, -.75, 1.12), (-half + .02, .75, .92), 40),
}
DEDANS = {"poste", "bord", "volant", "sieges", "arrieres"}  # vues posées pour l'ombre de l'habitacle
for label in wanted:
    place, target, lens = VUES[label]
    camera.location = place
    camera.data.lens = lens
    camera.rotation_euler = (Vector(target) - Vector(place)).to_track_quat("-Z", "Y").to_euler()
    scene.view_settings.exposure = 1.6 if label in DEDANS else 0
    scene.render.filepath = str(folder / f"apercu_{name}_{label}{''.join('_' + f for f in sorted(flags))}.png")
    bpy.ops.render.render(write_still=True)
