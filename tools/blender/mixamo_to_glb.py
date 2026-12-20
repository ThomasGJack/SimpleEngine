"""Import Mixamo : convertit un .fbx Mixamo (personnage ou animation seule) en .glb lisible
par SimpleEngine (phase 31).

- Les os gardent leurs noms Mixamo (« mixamorig:Hips »…) : le moteur les reconnaît
  (`se_anim::MIXAMO_BONES`) et recible les clips sur ses propres personnages
  (clip « chemin.glb#nom » dans `Emote`, un graphe `.seanimgraph` ou l'outil MCP
  `anim_retarget`).
- Chaque action importée devient un clip nommé d'après `--clip` (ou le nom du fichier).
- `--demo` génère sans Mixamo un squelette de test au format Mixamo (noms, échelle en
  centimètres, regard +Z glTF) avec un clip « salut_mixamo » : sert aux tests du moteur.

Usage (module Python « bpy », `pip install bpy`) :
    python3 tools/blender/mixamo_to_glb.py entree.fbx assets/models/danse.glb [--clip danse]
    python3 tools/blender/mixamo_to_glb.py --demo assets/models/mixamo_demo.glb
"""

import math
import pathlib
import sys

import bpy  # isort: skip
from mathutils import Euler

args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]


def export(out):
    bpy.ops.export_scene.gltf(
        filepath=out,
        export_format="GLB",
        export_yup=True,
        export_skins=True,
        export_animations=True,
        export_animation_mode="NLA_TRACKS",
        export_force_sampling=True,
    )
    print(f"exporté : {out}")


def push_to_nla(rig, action, name):
    action.name = name
    rig.animation_data_create()
    track = rig.animation_data.nla_tracks.new()
    track.name = name
    track.strips.new(name, int(action.frame_range[0]), action)
    rig.animation_data.action = None


def convert(fbx, out, clip):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=fbx, automatic_bone_orientation=False)
    rigs = [o for o in bpy.context.scene.objects if o.type == "ARMATURE"]
    if not rigs:
        sys.exit(f"« {fbx} » : aucun squelette (armature) trouvé ; exporter depuis Mixamo en FBX avec le squelette")
    rig = rigs[0]
    actions = list(bpy.data.actions)
    if not actions:
        print("aucune animation : seul le personnage est exporté")
    for i, action in enumerate(actions):
        name = clip if len(actions) == 1 else f"{clip}_{i + 1}"
        push_to_nla(rig, action, name)
    export(out)


def demo(out):
    """Squelette « Mixamo » minimal : armature à l'échelle 0,01 (cm), regard −Y Blender."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.fps = 30
    data = bpy.data.armatures.new("Armature")
    rig = bpy.data.objects.new("Armature", data)
    scene.collection.objects.link(rig)
    rig.scale = (0.01, 0.01, 0.01)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    # Centimètres ; gauche du personnage = +X (il regarde −Y).
    bones = {
        "Hips": ((0, 0, 100), (0, 0, 110), None),
        "Spine": ((0, 0, 110), (0, 0, 125), "Hips"),
        "Spine1": ((0, 0, 125), (0, 0, 138), "Spine"),
        "Spine2": ((0, 0, 138), (0, 0, 150), "Spine1"),
        "Neck": ((0, 0, 150), (0, 0, 158), "Spine2"),
        "Head": ((0, 0, 158), (0, 0, 180), "Neck"),
        "LeftShoulder": ((5, 0, 148), (18, 0, 148), "Spine2"),
        "LeftArm": ((18, 0, 148), (46, 0, 148), "LeftShoulder"),
        "LeftForeArm": ((46, 0, 148), (72, 0, 148), "LeftArm"),
        "LeftHand": ((72, 0, 148), (80, 0, 148), "LeftForeArm"),
        "RightShoulder": ((-5, 0, 148), (-18, 0, 148), "Spine2"),
        "RightArm": ((-18, 0, 148), (-46, 0, 148), "RightShoulder"),
        "RightForeArm": ((-46, 0, 148), (-72, 0, 148), "RightArm"),
        "RightHand": ((-72, 0, 148), (-80, 0, 148), "RightForeArm"),
        "LeftUpLeg": ((10, 0, 100), (10, 0, 55), "Hips"),
        "LeftLeg": ((10, 0, 55), (10, 0, 9), "LeftUpLeg"),
        "LeftFoot": ((10, 0, 9), (10, -14, 2), "LeftLeg"),
        "RightUpLeg": ((-10, 0, 100), (-10, 0, 55), "Hips"),
        "RightLeg": ((-10, 0, 55), (-10, 0, 9), "RightUpLeg"),
        "RightFoot": ((-10, 0, 9), (-10, -14, 2), "RightLeg"),
    }
    for name, (head, tail, parent) in bones.items():
        b = data.edit_bones.new(f"mixamorig:{name}")
        b.head, b.tail = head, tail
        if parent:
            b.parent = data.edit_bones[f"mixamorig:{parent}"]
    bpy.ops.object.mode_set(mode="OBJECT")
    # Bras droit (T-pose → levé vers le haut, en agitant l'avant-bras), 2 s.
    action = bpy.data.actions.new("salut_mixamo")
    rig.animation_data_create()
    rig.animation_data.action = action
    arm = rig.pose.bones["mixamorig:RightArm"]
    fore = rig.pose.bones["mixamorig:RightForeArm"]
    for pb in (arm, fore):
        pb.rotation_mode = "XYZ"
    for f in range(0, 61, 5):
        t = f / 30
        up = min(t / 0.5, 1.0)
        # Axe Y de l'os = le long du bras ; rotation autour de l'axe X local : vers le haut.
        arm.rotation_euler = Euler((math.radians(70) * up, 0, 0))
        fore.rotation_euler = Euler((math.radians(30 + 25 * math.sin(2 * math.pi * 2 * t)) * up, 0, 0))
        for pb in (arm, fore):
            pb.keyframe_insert("rotation_euler", frame=1 + f)
    push_to_nla(rig, action, "salut_mixamo")
    export(out)


if "--demo" in args:
    target = next((a for a in args if a.endswith(".glb")), "mixamo_demo.glb")
    demo(target)
else:
    fbx = next((a for a in args if a.lower().endswith(".fbx")), None)
    out = next((a for a in args if a.endswith(".glb")), None)
    if fbx is None or out is None:
        sys.exit(__doc__)
    clip = args[args.index("--clip") + 1] if "--clip" in args else pathlib.Path(fbx).stem
    convert(fbx, out, clip)
