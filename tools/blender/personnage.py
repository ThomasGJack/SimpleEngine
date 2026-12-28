"""Génère un personnage articulé (squelette + animations) et l'exporte en .glb.

Phase 18 : squelette et clips « marche » / « repos » (bots 3D).
Phase 31 : os ajoutés (aucun os existant renommé) pour l'IK — « avant-bras.G/D »,
« main.G/D », « pied.G/D » — et clips calculés analytiquement :
  - « repos » (respiration), « marche » (1,1 m/s), « course » (2,3 m/s), « recul »
    (marche à reculons), « salut » (main levée, 2 s), « poignee_de_main » (3 s).
Pendant l'appui, la cheville recule exactement à la vitesse annoncée : un personnage qui
avance à cette vitesse a les pieds immobiles au sol (aucun glissement), ce que l'IK des
pieds verrouille ensuite.

Convention du moteur : le personnage regarde −Z en glTF (+Y dans Blender) ; les os « .G »
sont du côté +X.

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
FPS = 30
scene.render.fps = FPS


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
shoes = material("chaussures", (0.25, 0.14, 0.08))

# --- Dimensions (Blender : Z vers le haut, 1 unité = 1 m, personnage de 1,8 m) ---
HIP_Z = 0.95  # hanches = tête du bassin
ANKLE_Z = 0.08  # cheville au repos (semelle à 0)
THIGH = HIP_Z - 0.5
SHIN = 0.5 - ANKLE_Z
SHOULDER = (0.24, 1.45)  # (x, z)
UPPER_ARM = 0.28
FOREARM = 0.27
HAND = 0.08
FOOT = Vector((0.0, 0.14, -0.05))  # cheville → orteils
HEEL_Y, TOE_Y = -0.07, 0.17  # bouts de la semelle, comptés depuis la cheville

# --- Squelette ---
arm_data = bpy.data.armatures.new("squelette")
rig = bpy.data.objects.new("personnage", arm_data)
scene.collection.objects.link(rig)
bpy.context.view_layer.objects.active = rig
bpy.ops.object.mode_set(mode="EDIT")
sx, sz = SHOULDER
elbow_z = sz - UPPER_ARM
wrist_z = elbow_z - FOREARM
bones = {
    # nom : (tête, queue, parent) — ordre : parents d'abord
    "bassin": ((0, 0, HIP_Z), (0, 0, 1.1), None),
    "torse": ((0, 0, 1.1), (0, 0, 1.5), "bassin"),
    "tete": ((0, 0, 1.5), (0, 0, 1.8), "torse"),
    "bras.G": ((sx, 0, sz), (sx, 0, elbow_z), "torse"),
    "bras.D": ((-sx, 0, sz), (-sx, 0, elbow_z), "torse"),
    "cuisse.G": ((0.1, 0, HIP_Z), (0.1, 0, 0.5), "bassin"),
    "cuisse.D": ((-0.1, 0, HIP_Z), (-0.1, 0, 0.5), "bassin"),
    "tibia.G": ((0.1, 0, 0.5), (0.1, 0, ANKLE_Z), "cuisse.G"),
    "tibia.D": ((-0.1, 0, 0.5), (-0.1, 0, ANKLE_Z), "cuisse.D"),
    # Phase 31
    "avant-bras.G": ((sx, 0, elbow_z), (sx, 0, wrist_z), "bras.G"),
    "avant-bras.D": ((-sx, 0, elbow_z), (-sx, 0, wrist_z), "bras.D"),
    "main.G": ((sx, 0, wrist_z), (sx, 0, wrist_z - HAND), "avant-bras.G"),
    "main.D": ((-sx, 0, wrist_z), (-sx, 0, wrist_z - HAND), "avant-bras.D"),
    "pied.G": ((0.1, 0, ANKLE_Z), tuple(Vector((0.1, 0, ANKLE_Z)) + FOOT), "tibia.G"),
    "pied.D": ((-0.1, 0, ANKLE_Z), tuple(Vector((-0.1, 0, ANKLE_Z)) + FOOT), "tibia.D"),
}
for name, (head, tail, parent) in bones.items():
    b = arm_data.edit_bones.new(name)
    b.head, b.tail = head, tail
    b.roll = 0.0
    if parent:
        b.parent = arm_data.edit_bones[parent]
bpy.ops.object.mode_set(mode="OBJECT")

# --- Corps : une boîte par os, chaque sommet attaché à 100 % à son os ---
arm_mid = (sz + elbow_z) / 2
fore_mid = (elbow_z + wrist_z) / 2
parts = [
    # os, centre, taille, matériau
    ("bassin", (0, 0, 1.0), (0.34, 0.2, 0.2), pants),
    ("torse", (0, 0, 1.3), (0.4, 0.22, 0.42), shirt),
    ("tete", (0, 0, 1.64), (0.24, 0.24, 0.26), skin),
    ("tete", (0, 0.13, 1.63), (0.05, 0.05, 0.06), skin),  # nez : montre l'avant
    ("bras.G", (0.27, 0, arm_mid), (0.1, 0.1, UPPER_ARM), shirt),
    ("bras.D", (-0.27, 0, arm_mid), (0.1, 0.1, UPPER_ARM), shirt),
    ("avant-bras.G", (0.27, 0, fore_mid), (0.085, 0.085, FOREARM), skin),
    ("avant-bras.D", (-0.27, 0, fore_mid), (0.085, 0.085, FOREARM), skin),
    ("main.G", (0.26, 0, wrist_z - 0.05), (0.06, 0.09, 0.1), skin),
    ("main.D", (-0.26, 0, wrist_z - 0.05), (0.06, 0.09, 0.1), skin),
    ("cuisse.G", (0.1, 0, 0.72), (0.13, 0.14, 0.46), pants),
    ("cuisse.D", (-0.1, 0, 0.72), (0.13, 0.14, 0.46), pants),
    ("tibia.G", (0.1, 0, 0.29), (0.12, 0.14, 0.42), pants),
    ("tibia.D", (-0.1, 0, 0.29), (0.12, 0.14, 0.42), pants),
    ("pied.G", (0.1, 0.05, 0.04), (0.1, 0.24, 0.08), shoes),
    ("pied.D", (-0.1, 0.05, 0.04), (0.1, 0.24, 0.08), shoes),
]
mesh = bpy.data.meshes.new("corps")
body = bpy.data.objects.new("corps", mesh)
scene.collection.objects.link(body)
for mat in (skin, shirt, pants, shoes):
    mesh.materials.append(mat)
bm = bmesh.new()
groups = {}
for bone, center, size, mat in parts:
    m = Matrix.Translation(Vector(center)) @ Matrix.Diagonal((*size, 1.0))
    res = bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    for f in {f for v in res["verts"] for f in v.link_faces}:
        f.material_index = list(mesh.materials).index(mat)
    bm.verts.index_update()
    groups.setdefault(bone, []).extend(v.index for v in res["verts"])
bm.to_mesh(mesh)
bm.free()
for bone, verts in groups.items():
    g = body.vertex_groups.new(name=bone)
    g.add(verts, 1.0, "REPLACE")
body.parent = rig
mod = body.modifiers.new("squelette", "ARMATURE")
mod.object = rig


# --- Outils de pose : positions des articulations → matrices d'os ---
def two_bone(root, target, l1, l2, pole):
    """Position du coude / genou : chaîne root → milieu → target, pliée vers `pole`."""
    to = target - root
    d = min(max(to.length, abs(l1 - l2) + 1e-4), l1 + l2 - 1e-4)
    axis = to.normalized()
    bend = pole - axis * pole.dot(axis)
    if bend.length < 1e-6:
        bend = Vector((0, 1, 0))
    bend.normalize()
    a = (l1 * l1 - l2 * l2 + d * d) / (2 * d)
    h = math.sqrt(max(l1 * l1 - a * a, 0.0))
    return root + axis * a + bend * h, root + axis * d


def frame(axis, hinge):
    """Repère d'un os : son axe, et la charnière ramenée d'équerre."""
    x = (hinge - axis * hinge.dot(axis)).normalized()
    return Matrix((axis, x, axis.cross(x))).transposed()


def apply_pose(joints):
    """joints : {os: (tête, queue)} en repère armature. Pose les os, parents d'abord.

    Un os du bras porte en plus l'axe de son coude (+X au repos) : le coude reste une
    charnière, c'est l'épaule qui tourne."""
    for name in bones:
        pb = rig.pose.bones[name]
        rest = rig.data.bones[name]
        h0 = rest.head_local
        d0 = (rest.tail_local - h0).normalized()
        head, tail, *hinge = joints[name]
        d = (tail - head).normalized()
        if hinge:
            turn = frame(d, hinge[0]) @ frame(d0, Vector((1, 0, 0))).transposed()
        else:
            turn = d0.rotation_difference(d).to_matrix()
        rot = turn.to_4x4() @ rest.matrix_local.to_3x3().to_4x4()
        pb.matrix = Matrix.Translation(head) @ rot
        bpy.context.view_layer.update()


def body_pose(pelvis, ankles, arms, torso_pitch=0.0, head_yaw=0.0, pitches=(0.0, 0.0)):
    """Construit toutes les articulations.

    pelvis : position du bassin ; ankles : (cheville G, cheville D) ;
    arms : (main G, main D) positions des poignets (IK, coude vers le bas et l'arrière) ;
    pitches : inclinaison (rad) des pieds G et D, + pointe en bas.
    """
    up = Vector((0, math.sin(torso_pitch), math.cos(torso_pitch)))
    j = {}
    torso0 = pelvis + Vector((0, 0, 0.15))
    j["bassin"] = (pelvis, torso0)
    j["torse"] = (torso0, torso0 + up * 0.4)
    head_dir = Vector((math.sin(head_yaw) * 0.2, math.sin(torso_pitch), 1.0)).normalized()
    j["tete"] = (torso0 + up * 0.4, torso0 + up * 0.4 + head_dir * 0.3)
    for side, sign, ankle, wrist, pitch in (
        ("G", 1, ankles[0], arms[0], pitches[0]),
        ("D", -1, ankles[1], arms[1], pitches[1]),
    ):
        hip = pelvis + Vector((0.1 * sign, 0, 0))
        knee, ankle_reached = two_bone(hip, ankle, THIGH, SHIN, Vector((0, 1, 0)))
        j[f"cuisse.{side}"] = (hip, knee)
        j[f"tibia.{side}"] = (knee, ankle_reached)
        j[f"pied.{side}"] = (ankle_reached, ankle_reached + Matrix.Rotation(-pitch, 3, "X") @ FOOT)
        shoulder = torso0 + up * 0.35 + Vector((sx * sign, 0, 0))
        pole = Vector((0.4 * sign, -1.0, -0.6))
        elbow, wrist_reached = two_bone(shoulder, wrist, UPPER_ARM, FOREARM, pole)
        hand_dir = (wrist_reached - elbow).normalized()
        hinge = (elbow - shoulder).normalized().cross(hand_dir).normalized()
        j[f"bras.{side}"] = (shoulder, elbow, hinge)
        j[f"avant-bras.{side}"] = (elbow, wrist_reached, hinge)
        j[f"main.{side}"] = (wrist_reached, wrist_reached + hand_dir * HAND, hinge)
    return j


def hanging_wrist(pelvis, sign, swing=0.0, bend=0.15, out=0.0):
    """Poignet d'un bras ballant : `swing` (rad, + vers l'avant), coude plié de `bend`."""
    shoulder = pelvis + Vector((sx * sign, 0, 0.5))
    upper = Vector((out * sign, math.sin(swing), -math.cos(swing))).normalized()
    elbow = shoulder + upper * UPPER_ARM
    fore = Vector((out * sign, math.sin(swing + bend), -math.cos(swing + bend))).normalized()
    return elbow + fore * FOREARM


def record(action_name, duration, pose_at):
    """Clé à chaque image de `pose_at(t)` → joints, pour t ∈ [0, duration]."""
    action = bpy.data.actions.new(action_name)
    rig.animation_data_create()
    rig.animation_data.action = action
    frames = round(duration * FPS)
    # L'image 0 est refaite à la fin : à sa première pose, les pistes déjà rangées tiennent encore
    # le bassin du clip précédent, et la boucle sauterait de trois centimètres.
    for f in [*range(frames + 1), 0]:
        t = f / FPS
        apply_pose(pose_at(t))
        for name in bones:
            pb = rig.pose.bones[name]
            pb.rotation_mode = "QUATERNION"
            pb.keyframe_insert("rotation_quaternion", frame=f)
            pb.keyframe_insert("location", frame=f)
    track = rig.animation_data.nla_tracks.new()
    track.name = action_name
    track.strips.new(action_name, 0, action)
    rig.animation_data.action = None
    for pb in rig.pose.bones:
        pb.matrix_basis = Matrix.Identity(4)


def eased(keys, u):
    """Valeur au temps `u` d'un cycle décrit par des clés (temps, valeur), sans à-coup."""
    keys = [(keys[-1][0] - 1, keys[-1][1]), *keys, (keys[0][0] + 1, keys[0][1])]
    for (u0, v0), (u1, v1) in zip(keys, keys[1:]):
        if u0 <= u <= u1:
            s = (u - u0) / (u1 - u0)
            return v0 + (v1 - v0) * s * s * (3 - 2 * s)
    raise ValueError(f"temps {u} hors du cycle")


def rolled_ankle(pitch):
    """Déplacement de la cheville quand le pied roule sur sa pointe (+) ou sur son talon (−)."""
    pivot = Vector((0, TOE_Y if pitch > 0 else HEEL_Y, -ANKLE_Z))
    return pivot - Matrix.Rotation(-pitch, 3, "X") @ pivot


def gait(speed, period, stance, lift, drop, bob, arm_swing, roll, backward=False):
    """Cycle de locomotion : appui = fraction `stance` du cycle, semelle au sol qui recule
    exactement à `speed` (m/s).

    `roll` : inclinaison du pied (degrés, + pointe en bas) par clés du cycle. Le talon se pose,
    le pied est à plat, puis le talon se lève : sans cela, la cheville plierait de 48°, bien
    au-delà des 20° d'un humain. `bob` : le bassin est au plus haut au milieu de l'appui en
    marchant (+), au plus bas en courant (−).
    """
    reach = speed * period * stance / 2  # demi-longueur d'appui

    def foot(u):
        u %= 1.0
        pitch = math.radians(eased(roll, u))
        if u < stance:  # appui : de +reach à −reach, au sol
            flat = Vector((0, reach - 2 * reach * u / stance, ANKLE_Z))
        else:
            s = (u - stance) / (1 - stance)  # vol : de −reach à +reach, levé
            y = -reach + 2 * reach * (0.5 - 0.5 * math.cos(math.pi * s))
            flat = Vector((0, y, ANKLE_Z + lift * math.sin(math.pi * s)))
        return flat + rolled_ankle(pitch), pitch

    def pose(t):
        u = t / period
        if backward:
            u = -u
        rise = -bob * math.cos(4 * math.pi * (u - stance / 2 + 0.25))
        pelvis = Vector((0, 0, HIP_Z - drop + rise))
        (fl, pl), (fr, pr) = foot(u), foot(u + 0.5)
        ankles = (fl + Vector((0.1, 0, 0)), fr + Vector((-0.1, 0, 0)))
        phase = math.sin(2 * math.pi * (u + 0.25 - stance / 2))
        wl = hanging_wrist(pelvis, 1, -arm_swing * phase, 0.25)
        wr = hanging_wrist(pelvis, -1, arm_swing * phase, 0.25)
        return body_pose(pelvis, ankles, (wl, wr), torso_pitch=0.04 * speed, pitches=(pl, pr))

    return pose


def standing(t, breath=True):
    b = 0.01 * math.sin(2 * math.pi * t / 2.0) if breath else 0.0
    pelvis = Vector((0, 0, HIP_Z - 0.01))
    ankles = (Vector((0.1, 0, ANKLE_Z)), Vector((-0.1, 0, ANKLE_Z)))
    wrists = (hanging_wrist(pelvis, 1, 0.0, 0.1, 0.08), hanging_wrist(pelvis, -1, 0.0, 0.1, 0.08))
    return pelvis, ankles, wrists, b


def idle(t):
    pelvis, ankles, wrists, b = standing(t)
    return body_pose(pelvis, ankles, wrists, torso_pitch=b, head_yaw=0.3 * math.sin(math.pi * t / 2))


def wave(t):
    """Salut de la main +X (« .G ») : bras levé, main qui oscille."""
    pelvis, ankles, wrists, _ = standing(t, False)
    up = min(t / 0.4, (2.0 - t) / 0.4, 1.0)
    rest = wrists[0]
    raised = Vector((0.42 + 0.08 * math.sin(2 * math.pi * 2 * t), 0.08, 1.72))
    up = max(up, 0.0)
    # La main monte en arc devant l'épaule : en ligne droite, elle la traverserait.
    wl = rest.lerp(raised, up) + Vector((0.12, 0.3, 0)) * math.sin(math.pi * up)
    return body_pose(pelvis, ankles, (wl, wrists[1]), head_yaw=0.2)


def handshake(t):
    """Poignée de main (main +X) : bras tendu vers l'avant, à hauteur de taille ; l'IK de
    l'interaction l'amène ensuite sur le point de prise exact."""
    pelvis, ankles, wrists, _ = standing(t, False)
    w = min(t / 0.4, (3.0 - t) / 0.4, 1.0)
    pump = 0.04 * math.sin(2 * math.pi * 2 * t)
    grip = Vector((0.03, 0.28, 1.08 + pump))
    wl = wrists[0].lerp(grip, max(w, 0.0))
    return body_pose(pelvis, ankles, (wl, wrists[1]), torso_pitch=0.05 * max(w, 0.0))


# Le « repos » au tout début : le squelette lié est celui des os de repos.
record("repos", 2.0, idle)
WALK_ROLL = [(0.0, -14), (0.07, 0), (0.33, 0), (0.55, 34), (0.68, 42), (0.9, -6)]
RUN_ROLL = [(0.0, 0), (0.1, 0), (0.38, 42), (0.6, 55), (0.9, 5)]
BACK_ROLL = [(0.0, -5), (0.08, 0), (0.34, 0), (0.6, 28), (0.7, 35), (0.9, 0)]
record("marche", 1.0, gait(1.1, 1.0, 0.6, 0.04, 0.03, 0.016, 0.35, WALK_ROLL))
record("course", 0.7, gait(2.3, 0.7, 0.4, 0.12, 0.07, -0.02, 0.7, RUN_ROLL))
record("recul", 1.2, gait(0.7, 1.2, 0.6, 0.03, 0.025, 0.01, 0.2, BACK_ROLL, backward=True))
record("salut", 2.0, wave)
record("poignee_de_main", 3.0, handshake)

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
