"""Construit une voiture de Dernier Virage dans Blender : entière, et en pièces détachées.

    blender --background --factory-startup --python voitures.py -- <voiture> <dossier de sortie> [blend]

Écrit <voiture>.glb (une pièce nommée par objet, origine sur sa charnière : voir
docs/wiki/Voitures-deformables.md), <voiture>_sans_roues.glb et <voiture>_roue.glb ; <voiture>.blend
avec l'option `blend`. L'avant regarde +Y dans Blender, donc −Z dans le moteur. L'origine est celle
de la physique, à `ride` du sol. `controle.py` vérifie le résultat, `apercu.py` le montre.

Les modules : `forme` (courbes), `maille` (atelier), `cartes` et `matieres`, `carrosserie`,
`exterieur`, `feux`, `roues`, `habitacle`.
"""

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import bpy  # noqa: E402
import cartes  # noqa: E402
import exterieur  # noqa: E402
import feux  # noqa: E402
import habitacle  # noqa: E402
import matieres  # noqa: E402
import roues  # noqa: E402
from carrosserie import Tole  # noqa: E402
from forme import T_BUMPER, Car  # noqa: E402
from maille import Atelier, texte  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

args = sys.argv[sys.argv.index("--") + 1:]
name, out = args[0], Path(args[1])
out.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
car = Car(name)
S = car.s

materials = matieres.creer(
    name, S["paint"],
    cartes.image("pneu_relief", cartes.pneu(texte("DERNIER VIRAGE", .095), roues.MOTIFS[name])),
    cartes.image("plaque", cartes.plaque(name, texte), True),
    cartes.image("ecran", cartes.ecran(texte, matieres.AMBIANCES[name]["accent"]), True))
atelier = Atelier(materials, S["ride"])

# Charnière ou milieu de la fixation, côté droit ; les autres pièces : leur centre.
atelier.poser("body", (0, 0, S["ride"]))
atelier.poser("interior", (0, 0, S["ride"]))
atelier.poser("hood", (0, *car.surface(car.hood[1], 8)[1:]))
atelier.poser("trunk", (0, *car.surface(car.trunk[0], 8)[1:]))
atelier.poser("bumper_front", (0, *car.surface(1, T_BUMPER)[1:]))
atelier.poser("bumper_rear", (0, *car.surface(2, T_BUMPER)[1:]))
for key, (u0, _) in zip(("f", "r"), car.doors):
    atelier.poser(f"door_{key}r", car.surface(u0 + .004, 3.6))

tole = Tole(car, atelier)
tole.coque()
tole.toit()
feux.phares(tole)
feux.feux_arriere(tole)
exterieur.Exterieur(tole).tout()
habitacle.Habitacle(tole).tout()
roues.monter(atelier, name, S)

exports = bpy.data.collections.new("export")
bpy.context.scene.collection.children.link(exports)


def write(path, keep=lambda label: True):
    for o in bpy.context.scene.objects:
        o.select_set(False)
    for o in exports.objects:
        o.select_set(keep(o.name))
    bpy.ops.export_scene.gltf(filepath=str(path), export_format="GLB", use_selection=True, export_yup=True,
                              export_apply=True, export_animations=False)


sheet = atelier.fabriquer(exports)
bpy.context.view_layer.update()
write(out / f"{name}.glb")
write(out / f"{name}_sans_roues.glb", lambda label: not label.startswith("wheel_"))
wheel = bpy.data.objects["wheel_fr"].copy()
wheel.data = wheel.data.copy()
wheel.name = wheel.data.name = "wheel"
wheel.matrix_world = Matrix.Identity(4)
exports.objects.link(wheel)
write(out / f"{name}_roue.glb", lambda label: label == "wheel")
if "blend" in args[2:]:
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{name}.blend"))

c = habitacle.STYLES[name]
hub, axis = Vector(c["moyeu"]), Matrix.Rotation(c["pente"], 3, "X") @ Vector((0, 0, 1))
print("VOITURE", name, "triangles", sum(sheet.values()), json.dumps(sheet))
print("CONDUITE", json.dumps({
    "volant": [round(v, 3) for v in (hub.x, hub.z - S["ride"], -hub.y)], "axe": [round(v, 3) for v in (axis.x, axis.z, -axis.y)],
    "rayon": c["rayon"], "assise": [-.4, round(c["assise"] - S["ride"], 3), .16], "inclinaison_dossier": c["dossier"][0]}))
