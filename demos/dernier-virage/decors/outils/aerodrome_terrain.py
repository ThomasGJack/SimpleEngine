"""Aplanit l'aérodrome et les places d'hélicoptère, baisse le sol sous le quai du port et sous l'entrée du parking.

    python decors/outils/aerodrome_terrain.py            # calcule decors/poses/aerodrome_terrain.json
    python decors/outils/aerodrome_terrain.py appliquer  # rejoue les appels dans le moteur (MCP), sans recuire

À rejouer après `port_terrain.py appliquer` et `montagnes.py`, avant `terrain_bake`.
"""
import collections
import json
import sys

import numpy as np

import montagnes as mt

SORTIE = mt.DECORS / "poses/aerodrome_terrain.json"
AIRE = (-130, 130, 115, 185)                                  # x0, x1, z0, z1, à y = 0
HELICOS = [(70, 248), (150, 310), (-60, 295), (-190, 260)]    # disques de 18 m, à y = 0
RACCORD = 22


def calcule():
    t, h = mt.charge()
    pas, (ox, oz) = t["resolution"], t["origin"]
    z, x = np.mgrid[0:h.shape[0], 0:h.shape[1]].astype(float) * pas
    x, z = x + ox, z + oz
    but = h.copy()
    x0, x1, z0, z1 = AIRE
    loin = np.hypot(np.maximum(np.maximum(x0 - 2 - x, x - x1 - 2), 0), np.maximum(np.maximum(z0 - 2 - z, z - z1 - 2), 0))
    but *= mt.lisse(loin, 0, RACCORD)
    for a, b in HELICOS:
        but *= mt.lisse(np.hypot(x - a, z - b), 20, 20 + RACCORD)
    # Sous les dalles du quai (4 m, dessus à y = 0) : le sol affleurait.
    quai = (np.abs(x + 380) <= 80) & (z >= 214) & (z <= 219)
    but[quai] = np.minimum(but[quai], -0.12)
    # Entrée du parking : l'accès descend de sa hauteur jusqu'à la dalle (y = 0,03) entre z = -40 et -31.
    entree = (np.abs(x) <= 8) & (z >= -40) & (z <= -26)
    but[entree] = np.minimum(but, but * (1 - mt.lisse(z, -42, -33)) - 0.05 * mt.lisse(z, -42, -33))[entree]
    par_hauteur = collections.defaultdict(list)
    for j, i in zip(*np.nonzero(np.abs(but - h) > 0.008)):
        par_hauteur[round(round(but[j, i] / 0.02) * 0.02, 2) + 0.0].append([int(x[j, i]), int(z[j, i])])
    appels = [{"outil": "terrain_sculpt", "arguments": {"path": "terrains/col.seterrain", "kind": "flatten", "radius": 1,
               "strength": 1, "falloff": "constant", "target": k, "points": v}} for k, v in sorted(par_hauteur.items())]
    SORTIE.write_text('{"appels": [\n' + ",\n".join(json.dumps(a, separators=(",", ":")) for a in appels) + "\n]}\n", encoding="utf8")
    print(len(appels), "appels ;", sum(map(len, par_hauteur.values())), "points")


if __name__ == "__main__":
    if sys.argv[1:2] == ["appliquer"]:
        sys.path.insert(0, str(mt.DECORS.parent / "outils"))
        import client_mcp
        client_mcp.start()
        for a in json.loads(SORTIE.read_text(encoding="utf8"))["appels"]:
            r = client_mcp.call(a["outil"], a["arguments"])
            if r.startswith("ERREUR"):
                raise SystemExit(f"{a['outil']} : {r[:600]}")
    else:
        calcule()
