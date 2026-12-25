"""Aperçu du break avec l'outil de l'atelier : `-- <dossier> [vue …] [option …]` (voir apercu.py)."""

import sys
from pathlib import Path

ICI = Path(__file__).resolve().parent
ATELIER = ICI.parents[1] / "dernier-virage" / "blender"
sys.path[:0] = [str(ICI), str(ATELIER)]

import forme  # noqa: E402
from forme_break import NOM, Break  # noqa: E402

forme.Car = lambda _: Break()
at = sys.argv.index("--") + 1
sys.argv.insert(at, NOM)
source = (ATELIER / "apercu.py").read_text(encoding="utf-8")
source = source.replace("DEDANS = {", "VUES.update(EN_PLUS)\nDEDANS = {", 1)
source = source.replace("for label in wanted:", "for o in list(scene.objects):\n    if o.name.startswith(SANS):\n        bpy.data.objects.remove(o)\nfor label in wanted:", 1)
SANS = tuple(v for a in sys.argv if a.startswith("sans=") for v in a[5:].split(",")) or ("rien",)  # objets cachés ; « Plane » est le sol
EN_PLUS = {  # vues de la mécanique, du dessous et du coffre
    "moteur": ((1.35, 2.75, 1.25), (.02, 1.45, .50), 42),
    "moteur2": ((-1.5, 2.5, 1.15), (-.05, 1.42, .48), 42),
    "boite": ((-1.15, .55, .85), (-.12, 1.40, .42), 45),
    "train": ((1.75, 2.25, .30), (.45, 1.33, .40), 40),
    "train2": ((-1.3, .35, .12), (-.40, 1.30, .38), 34),
    "arrieredessous": ((1.2, -.15, .04), (.15, -1.45, .36), 26),
    "dessous": ((0, .0, -4.6), (0, .001, .3), 34),
    "dessus": ((0, 1.45, 3.2), (0, 1.451, .3), 60),
    "chargement": ((.55, -3.35, 1.45), (0, -1.6, .72), 32),
    "levier": ((-.30, -.32, 1.02), (.0, .12, .58), 32),
    "centre": ((-.16, -.30, 1.08), (0, .50, .82), 34),
    "pedalier": ((-.38, .05, .60), (-.40, .80, .34), 28),
}
exec(compile(source, str(ATELIER / "apercu.py"), "exec"), {"__name__": "__main__", "__file__": str(ATELIER / "apercu.py"), "EN_PLUS": EN_PLUS, "SANS": SANS})
