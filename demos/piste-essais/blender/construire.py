"""Construit le break Cévenne dans Blender : carrosserie, habitacle, moteur, boîte, direction, suspension.

    blender --background --factory-startup --python construire.py -- <dossier de sortie> [blend] [tole] [dedans] [mecanique]

Écrit cevenne.glb, une pièce nommée par objet, origine sur son axe : le moteur anime ces noms
(docs/wiki/Mecanique-visible.md). `blend` garde aussi le fichier Blender ; `tole`, `dedans`
et `mecanique` ne font que ces parties, pour les régler vite. L'avant regarde +Y dans Blender, donc −Z dans le moteur.
"""

import sys
from pathlib import Path

ICI = Path(__file__).resolve().parent
sys.path[:0] = [str(ICI), str(ICI.parents[1] / "dernier-virage" / "blender")]

import alleger  # noqa: E402
import bpy  # noqa: E402
import cartes  # noqa: E402
import dedans_break  # noqa: E402
import dehors  # noqa: E402
import matieres  # noqa: E402
import mecanique  # noqa: E402
import reglages  # noqa: E402
import roues  # noqa: E402
import roues_break  # noqa: E402
from forme_break import NOM, T_BOUCLIER, T_HAYON, Break  # noqa: E402
from maille import Atelier, texte  # noqa: E402
from tole_break import ToleBreak  # noqa: E402

args = sys.argv[sys.argv.index("--") + 1:]
out = Path(args[0])
out.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
car = Break()
S = car.s
materials = matieres.creer(
    NOM, S["paint"],
    cartes.image("pneu_relief", roues_break.carte_pneu()),
    cartes.image("plaque", cartes.plaque(NOM, texte), True),
    cartes.image("ecran", reglages.ecran_eteint(), True))
reglages.matieres(materials)
a = Atelier(materials, S["ride"])
a.poser("body", (0, 0, S["ride"]))
a.poser("interior", (0, 0, S["ride"]))
a.poser("hood", (0, *car.surface(car.hood[1], 8)[1:]))
a.poser("trunk", (0, car.y_de(car.f_de(-1.985)), car.cabin(car.f_de(-1.985), 5)[2] - .01))
a.poser("bumper_front", (0, *car.surface(1, T_BOUCLIER)[1:]))
a.poser("bumper_rear", (0, *car.surface(2, T_HAYON)[1:]))
for key, (u0, _) in zip(("f", "r"), car.doors):
    a.poser(f"door_{key}r", car.surface(u0 + .004, 3.6))
tole = ToleBreak(car, a)
choix = {"tole", "dedans", "mecanique"} & set(args) or {"tole", "dedans", "mecanique"}
if "tole" in choix:
    tole.coque()
    tole.toit()
    roues.monter(a, NOM, S)
    dehors.tout(tole)
if "dedans" in choix:
    dedans_break.tout(tole)
if "mecanique" in choix:
    mecanique.tout(tole, reglages.STYLES[NOM]["moyeu"], reglages.STYLES[NOM]["pente"])

exports = bpy.data.collections.new("export")
bpy.context.scene.collection.children.link(exports)
sheet = a.fabriquer(exports)
print("TRIANGLES", sum(sheet.values()), sorted(sheet.items(), key=lambda k: -k[1])[:14])
bpy.context.view_layer.update()
bpy.ops.export_scene.gltf(filepath=str(out / f"{NOM}.glb"), export_format="GLB", export_yup=True, export_apply=True, export_animations=False)
alleger.alleger(out / f"{NOM}.glb")
if "blend" in args:
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{NOM}.blend"))
