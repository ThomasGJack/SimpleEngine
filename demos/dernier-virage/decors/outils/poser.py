"""Pose les décors dans la scène ouverte, par le MCP de SimpleEngine.

    python decors/outils/poser.py terrain          # arase la butte, creuse le ravin, recuit le terrain
    python decors/outils/poser.py [famille…]       # pose tout, ou seulement ces familles
    python decors/outils/poser.py --sans-lampes …
    python decors/outils/poser.py retire foret/ …  # supprime les entités de ces préfixes

Même réglage que `outils/client_mcp.py` (variable SE_DEMO_SORTIE). `terrain` se lance une seule
fois, sur le relief d'origine. Depuis un autre script : `poser.terrain(mcp)`, `poser.decors(mcp)`.
"""
import collections
import json
import math
import pathlib
import sys

DECORS = pathlib.Path(__file__).resolve().parents[1]
CARTE = "terrains/col.seterrain"
FAMILLES = ("route", "ouvrages", "station", "chalets", "mobilier", "rochers", "vegetation", "sol", "goudron", "vie", "port", "lointains")


def appel(mcp, outil, **a):
    r = mcp.call(outil, a)
    if r.startswith("ERREUR"):
        raise SystemExit(f"{outil} {json.dumps(a)[:200]} : {r[:600]}")
    return r


def terrain(mcp, cuire=True):
    """Corrige le relief pour la route et le pont. `route_terrain.json` : hauteurs [x, z, y] à atteindre."""
    points = json.loads((DECORS / "poses/route_terrain.json").read_text(encoding="utf8"))
    par_hauteur = collections.defaultdict(list)
    for x, z, y in points:
        par_hauteur[round(y / 0.04) * 0.04].append([x, z])
    for y, pts in sorted(par_hauteur.items()):
        appel(mcp, "terrain_sculpt", path=CARTE, kind="flatten", points=pts, radius=1, strength=1,
              falloff="constant", target=round(y, 2))
    for a in json.loads((DECORS / "poses/ouvrages_terrain.json").read_text(encoding="utf8"))["appels"]:
        appel(mcp, "terrain_sculpt", **a)
    # Sol du parking 5 cm sous le goudron, qui est à y = 0,03.
    dalle = [[x, z] for x in range(-50, 57, 2) for z in range(-28, 29, 2) if x >= -44 and x <= 44 or -10 <= z <= 12]
    appel(mcp, "terrain_sculpt", path=CARTE, kind="flatten", points=dalle, radius=1, strength=1, falloff="constant", target=-0.02)
    if cuire:
        appel(mcp, "terrain_bake", path=CARTE, confirm=True, chunk_size=200, texture_size=512)


def retire(mcp, debut):
    """Supprime les entités dont le nom commence par `debut` (« foret/ », « decors/ »…)."""
    n = 0
    while True:
        d, _ = json.JSONDecoder().raw_decode(appel(mcp, "query_entities", name_contains=debut))
        ids = [e["id"] for e in d["entities"] if e["name"].startswith(debut)]
        if not ids:
            return n
        for i in ids:
            appel(mcp, "delete_entity", id=i, confirm=True)
        n += len(ids)


def hauteurs(mcp, pts):
    h = []
    for i in range(0, len(pts), 100):
        d, _ = json.JSONDecoder().raw_decode(appel(mcp, "terrain_height_at", path=CARTE, points=pts[i:i + 100]))
        liste = d if isinstance(d, list) else next(v for v in d.values() if isinstance(v, list))
        h += [p["height"] for p in liste]
    return h


def tourne(p, lacet):
    """Vecteur du modèle (repère moteur) tourné de `lacet` degrés autour de Y."""
    a = math.radians(lacet)
    return [p[0] * math.cos(a) + p[2] * math.sin(a), p[1], -p[0] * math.sin(a) + p[2] * math.cos(a)]


def decors(mcp, familles=FAMILLES, lampes=True):
    for famille in familles:
        if not (DECORS / f"poses/{famille}.json").exists():
            continue
        poses = json.loads((DECORS / f"poses/{famille}.json").read_text(encoding="utf8"))
        if famille == "vegetation":
            # Le ravin et la butte ont changé le sol : les plantes le suivent.
            for p, h in zip(poses, hauteurs(mcp, [(p.get("position") or p["composants"]["Transform3d"]["translation"])[::2] for p in poses])):
                if "position" in p and abs(p["position"][1] - h) > 0.4:
                    p["position"][1] = round(h - 0.1, 3)
        fiches, n = {}, 0
        for p in poses:
            if "composants" in p:      # herbe, marque au sol, lampe : pas un modèle
                appel(mcp, "create_entity", components={"Name": p["nom"], **p["composants"]})
                n += 1
                continue
            f = fiches.get(p["modele"])
            if f is None:
                f = fiches[p["modele"]] = json.loads((DECORS / f"fiches/{p['modele']}.json").read_text(encoding="utf8"))
            lacet, ech = p.get("lacet", 0), p.get("echelle", 1)
            c = {"Name": p["nom"], "Model3d": {"model": f["modele"], **({"tint": [*p["teinte"], 1]} if "teinte" in p else {})},
                 "Transform3d": {"translation": p["position"], "rotation": [0, lacet, 0], "scale": [ech] * 3}}
            if f["collider"]:
                c["Collider3d"] = f["collider"]
            appel(mcp, "create_entity", components=c)
            n += 1
            for l in f["lumieres"] if lampes else []:
                r = {k: v for k, v in l.items() if k not in ("nom", "position", "direction")}
                q = tourne([v * ech for v in l["position"]], lacet)
                if "direction" in l:
                    r["direction"] = [round(v, 4) for v in tourne(l["direction"], lacet)]
                appel(mcp, "light_add", name=f"{p['nom']}/{l['nom']}",
                      position=[round(a + b, 3) for a, b in zip(p["position"], q)], **r)
        print(f"{famille} : {n} décors posés", flush=True)


if __name__ == "__main__":
    sys.path.insert(0, str(DECORS.parent / "outils"))
    import client_mcp
    client_mcp.start()
    args = sys.argv[1:]
    if args == ["terrain"]:
        terrain(client_mcp)
    elif args[:1] == ["retire"]:
        for debut in args[1:]:
            print(debut, retire(client_mcp, debut), "entités retirées")
    else:
        decors(client_mcp, [a for a in args if not a.startswith("--")] or FAMILLES, "--sans-lampes" not in args)
