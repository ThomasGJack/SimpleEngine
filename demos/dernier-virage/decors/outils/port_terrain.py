"""Creuse le bassin du port et adoucit le relief sur sa route d'accès.

    python decors/outils/port_terrain.py            # calcule decors/poses/port_terrain.json et port_route.json
    python decors/outils/port_terrain.py appliquer  # rejoue les appels dans le moteur (MCP), sans recuire

Le calcul part du relief d'avant (`--depuis <dossier>` : copie de assets/terrains non creusée). À rejouer
après `poser.py terrain`, avant `terrain_bake`, et ne jamais relancer `terrain_paint auto` ensuite.
"""
import collections
import json
import pathlib
import sys

import numpy as np
from PIL import Image

DECORS = pathlib.Path(__file__).resolve().parents[1]
CARTE = "terrains/col.seterrain"
CX, CZ, FOND = -380, 260, -13.0
LARGEUR = 7.0
# Axe de la route : quitte la route du col à (-130, -100), passe entre les zones O1 et O2, contourne
# la piste par l'ouest et arrive derrière le quai.
AXE = [(-130, -100), (-143, -85), (-155, -62), (-160, -25), (-160, 40), (-160, 95), (-170, 132), (-205, 154),
       (-262, 163), (-320, 178), (-358, 198), (-381, 204)]


def courbe(axe, pas=2.0):
    p = np.array(axe, float)
    p = np.concatenate([[2 * p[0] - p[1]], p, [2 * p[-1] - p[-2]]])
    fin = []
    for p0, p1, p2, p3 in zip(p, p[1:], p[2:], p[3:]):
        t = np.linspace(0, 1, 80, endpoint=False)[:, None]
        fin.append(.5 * (2 * p1 + (p2 - p0) * t + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t**2 + (3 * p1 - p0 - 3 * p2 + p3) * t**3))
    fin = np.concatenate(fin + [p[-2:-1]])
    s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(fin, axis=0), axis=1))]
    q = np.arange(0, s[-1], pas)
    return np.stack([np.interp(q, s, fin[:, k]) for k in (0, 1)], 1)


def lisse(x):
    x = np.clip(x, 0, 1)
    return x * x * (3 - 2 * x)


def calcule(dossier):
    t = json.loads((dossier / "col.seterrain").read_text(encoding="utf8"))
    bas, haut = t["height_range"]
    h = np.asarray(Image.open(dossier / t["heights"])).astype(float) / 65535 * (haut - bas) + bas
    ox, oz = t["origin"]
    pas = t["resolution"]
    z, x = np.mgrid[0:h.shape[0], 0:h.shape[1]].astype(float) * pas
    x, z = x + ox, z + oz
    lit = lambda a, b: h[np.round((np.asarray(b) - oz) / pas).astype(int), np.round((np.asarray(a) - ox) / pas).astype(int)]
    but = h.copy()

    # Route : profil lissé, départ à la hauteur du bord de la route du col, arrivée à 0.
    xz = courbe(AXE)
    y = lit(xz[:, 0], xz[:, 1])
    depart = y[2]
    n = 18
    y = np.convolve(np.pad(y, n, mode="edge"), np.hanning(2 * n + 1) / np.hanning(2 * n + 1).sum(), "valid")
    s = np.arange(len(xz)) * 2.0
    y = depart + (y - depart) * lisse((s - 6) / 75)
    y = y * (1 - lisse((s - s[-1] + 70) / 60))
    d = np.full(h.shape, 1e9)
    proche = np.zeros(h.shape, int)
    for k, (a, b) in enumerate(xz):
        e = np.hypot(x - a, z - b)
        m = e < d
        d[m], proche[m] = e[m], k
    poids = 1 - lisse((d - LARGEUR / 2 - 1.2) / 10)
    but = but + (y[proche] - but) * poids

    # Port : plat à 0 autour du bassin, raccord de 30 m.
    dx, dz = x - CX, z - CZ
    loin = np.hypot(np.maximum(np.abs(dx) - 88, 0), np.maximum(np.abs(dz - 12) - 74, 0))
    but = but * lisse(loin / 30)
    # Le bassin : mur raide sous le quai (z de -42 à -40, caché derrière ses blocs), rives en pente ailleurs.
    onde = 1.6 * np.sin(x / 9.0) * np.sin(z / 13.0 + 1) + 1.1 * np.sin((x + z) / 5.3)
    rive = np.minimum(78 - np.abs(dx), 62 - dz)
    q = np.clip(rive / (12 + onde), 0, 1)
    pente = FOND * (0.75 * q + 0.25 * lisse(q))
    dedans = (dz >= -40) & (rive > 0)
    but[dedans] = np.maximum(pente, FOND)[dedans]

    # Ne jamais toucher à la route du col : ses modèles sont posés au centimètre.
    sys.path.insert(0, str(DECORS / "outils"))
    import col
    col_xz = col.Route().xz[::2]
    dc = np.full(h.shape, 1e9)
    zone = np.abs(x + 130) + np.abs(z + 100) < 160
    dc[zone] = np.hypot(x[zone][:, None] - col_xz[:, 0], z[zone][:, None] - col_xz[:, 1]).min(1)
    but = h + (but - h) * lisse((dc - 7) / 6)

    par_hauteur = collections.defaultdict(list)
    for j, i in zip(*np.nonzero(np.abs(but - h) > 0.008)):
        par_hauteur[round(round(but[j, i] / 0.02) * 0.02, 2) + 0.0].append([int(x[j, i]), int(z[j, i])])
    appels = [{"outil": "terrain_sculpt", "arguments": {"path": CARTE, "kind": "flatten", "radius": 1, "strength": 1,
               "falloff": "constant", "target": k, "points": v}} for k, v in sorted(par_hauteur.items())]
    peint = lambda couche, pts, r, f=1.0, bord="constant": appels.append({"outil": "terrain_paint", "arguments": {
        "path": CARTE, "layer": couche, "points": [[round(float(a), 1), round(float(b), 1)] for a, b in pts], "radius": r, "strength": f, "falloff": bord}})
    peint("dirt", xz[5:], LARGEUR / 2 + 3, 0.6, "smooth")
    peint("road", xz[3:], LARGEUR / 2)
    peint("dirt", [(CX + a, CZ - 52) for a in range(-76, 77, 4)], 9, 0.8, "smooth")
    peint("rock", [(a, b) for a in range(CX - 78, CX + 79, 4) for b in range(CZ - 40, CZ + 63, 4)], 3, 1.0)
    (DECORS / "poses/port_terrain.json").write_text('{"note": "Rejoué par outils/port_terrain.py appliquer, dans l\'ordre, avant terrain_bake.", "appels": [\n'
        + ",\n".join(json.dumps(a, separators=(",", ":")) for a in appels) + "\n]}\n", encoding="utf8")

    # Plantes et décors sur le passage.
    gene = []
    for f in ("vegetation", "rochers", "mobilier", "route", "chalets"):
        for p in json.loads((DECORS / f"poses/{f}.json").read_text(encoding="utf8")):
            a = p.get("position") or p["composants"]["Transform3d"]["translation"]
            sur_route = np.hypot(xz[:, 0] - a[0], xz[:, 1] - a[2]).min() < LARGEUR / 2 + 2.5
            if sur_route or abs(a[0] - CX) < 95 and -62 < a[2] - CZ < 84:
                gene.append({"famille": f, "nom": p["nom"], "position": a})
    route = {"note": "Axe de la route du port, [x, z, y] tous les 2 m, en repère moteur ; y = le sol à atteindre par le terrain.",
             "largeur": LARGEUR, "longueur": round(float(s[-1]), 1), "depart": "bord sud-ouest de la route du col, à (-130, -100) ; les 5 premiers mètres sont sous elle",
             "arrivee": "esplanade du quai d'accueil", "esplanade": {"x": [CX - 78, CX + 78], "z": [CZ - 60, CZ - 44], "y": 0},
             "points": [[round(float(a), 2), round(float(b), 2), round(float(c), 3)] for (a, b), c in zip(xz, y)],
             "a_retirer": gene}
    (DECORS / "poses/port_route.json").write_text(json.dumps(route, ensure_ascii=False).replace('"points"', '\n"points"').replace('"a_retirer"', '\n"a_retirer"') + "\n", encoding="utf8")
    print(len(appels), "appels ;", sum(len(v) for v in par_hauteur.values()), "points ; route", route["longueur"], "m, de", y.min().round(2), "à", y.max().round(2),
          "; pente max", round(float(np.abs(np.diff(y)).max() / 2 * 100), 1), "% ;", len(gene), "décors sur le passage")


def appliquer(mcp):
    for a in json.loads((DECORS / "poses/port_terrain.json").read_text(encoding="utf8"))["appels"]:
        r = mcp.call(a["outil"], a["arguments"])
        if r.startswith("ERREUR"):
            raise SystemExit(f"{a['outil']} : {r[:600]}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["appliquer"]:
        sys.path.insert(0, str(DECORS.parent / "outils"))
        import client_mcp
        client_mcp.start()
        appliquer(client_mcp)
    else:
        i = sys.argv.index("--depuis") if "--depuis" in sys.argv else 0
        calcule(pathlib.Path(sys.argv[i + 1]) if i else DECORS.parent / "assets/terrains")
