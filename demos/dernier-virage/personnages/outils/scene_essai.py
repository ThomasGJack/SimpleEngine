"""Écrit `zones/personnages/personnages.sescene` : sol, escalier, pente, mur, voiture garée."""
import json
from pathlib import Path

JEU = Path(__file__).resolve().parents[2]


def boite(nom, lieu, taille, couleur, rotation=(0, 0, 0)):
    return {"components": {
        "Name": f"personnages/{nom}",
        "Transform3d": {"translation": list(lieu), "rotation": list(rotation), "scale": list(taille)},
        "Model3d": {"model": "@cube", "tint": [*couleur, 1.0]},
        "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}},
    }}


BETON, BOIS, ROUGE = (0.42, 0.42, 0.44), (0.45, 0.3, 0.18), (0.6, 0.12, 0.08)
scene = [
    boite("sol", (0, -0.5, 0), (120, 1, 120), (0.23, 0.24, 0.25)),
    boite("pente", (-8, 0.55, -6), (3, 0.3, 7), BETON, (15, 0, 0)),
    boite("mur", (12, 1, -30), (8, 2, 1), ROUGE),
    boite("tour", (-16, 3, -6), (3, 6, 3), BETON),
    {"components": {"Name": "personnages/ciel", "Environment": {"time_of_day": 16.0, "day_length": 0.0, "weather": "clear"}}},
    {"components": {"Name": "personnages/soleil", "DirectionalLight": {}, "Transform3d": {"translation": [0, 10, 0]}}},
    {"components": {"Name": "personnages/regles", "Data": {"arrivees": 0}}},
]
scene += [boite(f"marche_{i}", (6, 0.09 + 0.18 * i, -4 - 0.3 * i), (2.5, 0.18, 0.3), BOIS) for i in range(8)]
(JEU / "zones/personnages/personnages.sescene").write_text(
    json.dumps({"version": 1, "entities": scene}, ensure_ascii=False, indent=2) + "\n", encoding="utf8"
)
