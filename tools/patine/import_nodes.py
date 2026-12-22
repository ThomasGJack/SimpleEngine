#!/usr/bin/env python3
"""Refait la bibliothèque de nœuds de Patine à partir du dépôt de Material Maker.

Usage : python3 -I tools/patine/import_nodes.py <dépôt material-maker> crates/patine/data/nodes.json

Material Maker (Rodolphe Suescun et contributeurs) est sous licence MIT, voir
crates/patine/data/LICENSE-material-maker.md. Les nœuds de EXCLUDED sont écartés : leur code
vient d'ailleurs, sous une licence absente ou incompatible.
"""

import json
import re
import sys
from pathlib import Path

EXCLUDED = {
    # CC BY-SA 3.0 (get_line_intersection, softSurfer / Nexii Malthus)
    "skewed_bricks", "skewed_uneven_bricks",
    # Shadertoy sans licence indiquée : CC BY-NC-SA par défaut
    "shard_fbm", "voronoi_triangle",
    # inspiré de plusieurs sources, licence non vérifiable
    "hbao",
}
# Sans objet dans SE : pinceaux de l'outil de peinture, essais, sorties propres à Godot.
USELESS = {
    "brush", "brush_3d", "brush_select_from_id", "brush_triplanar", "material_3d",
    "material_tesselated", "material_raymarching", "material_dynamic_sky", "mesh_3d",
    "raymarching_preview", "raymarching", "webcam", "debug", "trimsheet",
}
CODE = ("global", "instance", "code")
TYPES = ("f", "rgb", "rgba", "sdf2d", "sdf3d", "sdf3dc", "tex3d", "tex3d_gs", "v4v4", "fill", "any")


def load(path):
    text = path.read_text(encoding="utf-8")
    # Godot accepte une virgule en trop et les tabulations dans les chaînes.
    return json.loads(re.sub(r",(\s*[\]}])", r"\1", text), strict=False)


def joined(value):
    return "\n".join(value) if isinstance(value, list) else value


def pick(source, keys):
    return {k: source[k] for k in keys if k in source and source[k] not in ("", None, [], {})}


def model(m, with_code=True):
    out = pick(m, ("name", "shortdesc", "longdesc"))
    if with_code:
        out.update({k: joined(m[k]) for k in CODE if joined(m.get(k)) })
        out.update(pick(m, ("includes",)))
    out["inputs"] = [pick(i, ("name", "type", "label", "shortdesc", "longdesc", "function", "default"))
                     for i in m.get("inputs", [])]
    if with_code:
        out["outputs"] = [pick(o, ("shortdesc", "longdesc", "type") + TYPES) for o in m.get("outputs", [])]
    params = []
    for p in m.get("parameters", []):
        q = {k: p[k] for k in ("name", "type", "label", "shortdesc", "longdesc", "default",
                               "min", "max", "step", "first", "last") if p.get(k) not in ("", None)}
        if "values" in p:
            q["values"] = [pick(v, ("name", "value")) for v in p["values"]]
        params.append(q)
    out["parameters"] = params
    return out


def node(n, top=False):
    out = pick(n, ("name", "type", "label", "shortdesc", "longdesc", "parameters", "generic_size",
                   "seed_locked", "ports", "io", "version"))
    for key in ("seed_int", "seed", "seed_value"):
        if key in n:
            out[key] = n[key]
            break
    else:
        if not top:
            out["node_position"] = n.get("node_position", {"x": 0, "y": 0})
    if "ports" in out:
        out["ports"] = [pick(p, ("name", "type", "shortdesc", "longdesc")) for p in out["ports"]]
    if "widgets" in n:
        out["widgets"] = n["widgets"]
    if "nodes" in n:
        out["nodes"] = [node(c) for c in n["nodes"] if c.get("type") not in ("comment", "comment_line")]
        out["connections"] = [[c["from"], c["from_port"], c["to"], c["to_port"]]
                              for c in n.get("connections", [])]
    if "shader_model" in n:
        out["shader_model"] = model(n["shader_model"], n.get("type") != "material_export")
    return out


def types_used(n):
    for c in n.get("nodes", []):
        yield c.get("type")
        yield from types_used(c)


def main():
    root, target = Path(sys.argv[1]), Path(sys.argv[2])
    nodes = {}
    for path in sorted((root / "addons/material_maker/nodes").glob("*.mmg")):
        if path.stem not in EXCLUDED | USELESS:
            nodes[path.stem] = node(load(path), top=True)
    # Vieux nœuds qui citent des fonctions ou des entrées renommées depuis : ils ne marchent plus.
    for name in ("bricks_nontileable",):
        del nodes[name]
    while True:  # un nœud composé d'un nœud écarté est écarté aussi
        bad = [k for k, n in nodes.items() if (EXCLUDED | USELESS) & set(types_used(n))]
        includes = [k for k, n in nodes.items()
                    if EXCLUDED & set(n.get("shader_model", {}).get("includes", []))]
        if not bad and not includes:
            break
        print("écartés en plus :", bad + includes)
        for k in set(bad + includes):
            del nodes[k]
    library = json.loads((root / "material_maker/library/base.json").read_text(encoding="utf-8"))
    places = {}
    for item in library["lib"]:
        if item.get("type") in nodes:
            places.setdefault(item["type"], item["tree_item"])
    aliases = json.loads((root / "material_maker/library/aliases.json").read_text(encoding="utf-8"))
    for name, place in places.items():
        nodes[name]["place"] = place
        if place in aliases:
            nodes[name]["words"] = aliases[place]
    lines = [f"{json.dumps(k)}: {json.dumps(v, ensure_ascii=False, separators=(',', ':'))}"
             for k, v in nodes.items()]
    target.write_text("{\n" + ",\n".join(lines) + "\n}\n", encoding="utf-8")
    print(len(nodes), "nœuds,", target.stat().st_size // 1024, "Ko")


main()
