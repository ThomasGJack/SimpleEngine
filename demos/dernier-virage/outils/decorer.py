"""Ajoute à la carte libre les décors et les portes du chrono : python outils/decorer.py

Moteur lancé avec son MCP, réglages de client_mcp.py. Peut être relancé : les anciens sapins,
décors et portes sont retirés d'abord. Ensuite : python outils/assembler.py
"""
import json, math, sys
from pathlib import Path
sys.stdout.reconfigure(encoding="utf8")
GAME = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(GAME / "decors/outils"))
import client_mcp as mcp, poser, zones

SCENE = "scenes/rassemblement.sescene"
ROAD = [[-40,-60],[60,-60],[170,-70],[260,-130],[280,-230],[200,-300],[110,-260],[30,-290],[-50,-370],[-160,-380],[-250,-310],[-230,-210],[-150,-170],[-130,-100],[-40,-60]]
STOPS = (0, 2, 4, 6, 8, 10, 12)  # points de la route qui portent une porte


def gates():
    """La porte 0 est sous l'arche de départ des décors ; les autres suivent la route, dans l'ordre."""
    places = [(20, -60)] + [tuple(ROAD[k]) for k in STOPS[1:]]
    for i, ((x, z), h) in enumerate(zip(places, zones.heights([list(p) for p in places]))):
        k = STOPS[i]
        a, b = (ROAD[0], ROAD[1]) if i == 0 else (ROAD[k - 1], ROAD[k + 1])
        yaw = round(math.degrees(math.atan2(a[0] - b[0], a[1] - b[1])), 1)
        poser.appel(mcp, "create_entity", components={
            "Name": f"chrono/porte_{i}", "Transform3d": {"translation": [x, round(h, 2), z], "rotation": [0, yaw, 0], "scale": [1, 1, 1]},
            "Zone": {"size": [16, 8, 4], "offset": [0, 3, 0], "detects": ["Player"]},
            "Script": {"path": "chrono/server/porte.luau"}, "Data": {"index": i, "count": len(places)}})
    print("chrono :", len(places), "portes")


if __name__ == "__main__":
    mcp.start()
    poser.appel(mcp, "load_scene", path=SCENE)
    prefixes = {"foret/", "chrono/"} | {p["nom"].split("/")[0] + "/" for f in poser.FAMILLES
                for p in json.loads((GAME / f"decors/poses/{f}.json").read_text(encoding="utf8")) if "/" in p["nom"]}
    for prefix in sorted(prefixes):
        print("retiré", prefix, poser.retire(mcp, prefix))
    poser.decors(mcp)
    gates()
    # Ciel et étalonnage des décors. L'heure reste celle de la scène.
    for call in json.loads((GAME / "decors/poses/ambiance_brume.json").read_text(encoding="utf8"))["appels"]:
        if call["outil"] != "set_time_of_day":
            poser.appel(mcp, call["outil"], **call["arguments"])
    poser.appel(mcp, "save_scene", path=SCENE, confirm=True)
