"""Construit la berline de la vidéo de référence avec l'atelier de Dernier Virage.

    python3 construire.py <dossier de sortie>      (module `bpy`, ou `blender --background --python … --`)

Écrit berline.glb, une pièce nommée par objet (docs/wiki/Voitures-deformables.md). Cotes relevées sur
la vidéo : empattement 2,58 m, voie 1,47 m, roue de 0,32 m, 3,99 m de long. L'avant regarde +Y dans
Blender, donc −Z dans le moteur ; l'origine est celle de la physique, à `ride` du sol.
"""

import sys
from pathlib import Path

ICI = Path(__file__).resolve().parent
sys.path[:0] = [str(ICI), str(ICI.parents[1] / "dernier-virage" / "blender")]

import bpy  # noqa: E402
import cartes  # noqa: E402
import exterieur  # noqa: E402
import feux  # noqa: E402
import forme  # noqa: E402
import habitacle  # noqa: E402
import matieres  # noqa: E402
import roues  # noqa: E402
from carrosserie import OUVERTURES, Tole  # noqa: E402
from chassis import chassis  # noqa: E402
from chassis import matieres as matieres_chassis  # noqa: E402
from maille import Atelier, texte  # noqa: E402
from mathutils import Vector  # noqa: E402

args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
out = Path(args[0])
out.mkdir(parents=True, exist_ok=True)
# L'atelier choisit ses dessins par nom de voiture : la berline reprend ceux de la « lisiere », à ses cotes.
NOM = "lisiere"
forme.SPECS[NOM] = {
    "length": 3.99, "width": 1.70, "height": 1.34, "wheelbase": 2.58, "track": 1.47,
    "wheel": .32, "tyre": .205, "ride": .50, "paint": (.70, .295, .022), "doors": 2,
    "half": [(0, .80), (.05, .90), (.16, .97), (.35, .985), (.6, .99), (.8, .985), (.94, .90), (1, .80)],
    "bottom": [(0, .24), (.08, .20), (.5, .19), (.9, .22), (1, .30)],
    "belt": [(0, .60), (.05, .655), (.2, .775), (.4, .830), (.6, .840), (.8, .835), (.93, .800), (1, .74)],
    "deck": [(0, .64), (.05, .705), (.2, .835), (.3, .900), (.6, .910), (.86, .900), (.95, .860), (1, .80)],
    "cabin": (.262, .455, .640, .875), "bulge": (.24, .20), "spoiler": False, "spokes": 5,
    "flank": [(2.6, .5, -.006, .30, .72)], "deck_lines": [],
}
cartes.PLAQUES[NOM] = "SE-182-REF"
# Phares en rectangle, fente fine entre eux, prise d'air basse autour de la plaque.
OUVERTURES[NOM] = {
    "phare": ([(.60, 4.10), (1.045, 4.10), (1.045, 4.72), (.60, 4.72)], [.015, .015, .015, .015]),
    "feu": ([(1.945, 4.10), (2.42, 4.10), (2.42, 4.62), (1.945, 4.62)], [.02, .02, .02, .02]),
    "calandre": ([(0, 4.12), (.52, 4.12), (.52, 4.52), (0, 4.52)], [0, .012, .012, 0]),
    "bouche": ([(0, 1.75), (.70, 1.75), (.70, 3.05), (0, 3.05)], [0, .02, .02, 0]),
    "prise": ([(.80, 2.0), (.86, 2.0), (.86, 2.3), (.80, 2.3)], [.005, .005, .005, .005]),
}
habitacle.STYLES[NOM] = {**habitacle.STYLES[NOM], **{"moyeu": (-.36, .30, .79)}}



class Dehors(exterieur.Exterieur):
    """Sans nom ni écusson : la voiture n'est d'aucune marque."""

    def emblemes(self):
        p, n = Vector(self.car.surface(0, 2.40)), Vector(self.car.normal(0, 2.40))
        self.plaque("bumper_front.plate", p + n * .008, n, exterieur.FACE)


bpy.ops.wm.read_factory_settings(use_empty=True)
car = forme.Car(NOM)
S = car.s
materials = matieres.creer(
    NOM, S["paint"],
    cartes.image("pneu_relief", cartes.pneu(texte("SIMPLE ENGINE", .095), roues.MOTIFS[NOM])),
    cartes.image("plaque", cartes.plaque(NOM, texte), True),
    cartes.image("ecran", cartes.ecran(texte, matieres.AMBIANCES[NOM]["accent"]), True))
matieres_chassis(materials)
a = Atelier(materials, S["ride"])
a.poser("body", (0, 0, S["ride"]))
a.poser("interior", (0, 0, S["ride"]))
a.poser("hood", (0, *car.surface(car.hood[1], 8)[1:]))
a.poser("trunk", (0, *car.surface(car.trunk[0], 8)[1:]))
a.poser("bumper_front", (0, *car.surface(1, forme.T_BUMPER)[1:]))
a.poser("bumper_rear", (0, *car.surface(2, forme.T_BUMPER)[1:]))
a.poser("chassis", (0, 0, S["ride"]))
for key, (u0, _) in zip(("f", "r"), car.doors):
    a.poser(f"door_{key}r", car.surface(u0 + .004, 3.6))

tole = Tole(car, a)
tole.coque()
tole.toit()
feux.phares(tole)
feux.feux_arriere(tole)
Dehors(tole).tout()
habitacle.Habitacle(tole).tout()
roues.monter(a, NOM, S)
chassis(a, S)

exports = bpy.data.collections.new("export")
bpy.context.scene.collection.children.link(exports)
sheet = a.fabriquer(exports)
print("TRIANGLES", sum(sheet.values()), sorted(sheet.items(), key=lambda k: -k[1])[:14])
bpy.context.view_layer.update()
bpy.ops.export_scene.gltf(filepath=str(out / "berline.glb"), export_format="GLB", export_yup=True, export_apply=True, export_animations=False)
