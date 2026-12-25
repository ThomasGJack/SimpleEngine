"""Garde le squelette (22 os, sans les doigts ni la peau) et des clips d'un `.glb` de référence.

    python3 tools/marche/extraire.py 15_personnage.glb sortie.glb marche course repos

Sert à la phase 190 : `crates/anim/data/humain.glb` (cycles rejoués par `Stride`) et
`crates/anim/tests/data/15_mouvements.glb` (essais de l'analyse de la marche). Rotations en
entiers 16 bits normalisés (glTF 2.0). Source des mouvements : mocap.cs.cmu.edu.
"""

import json
import struct
import sys

import numpy as np


def read(path):
    data = open(path, "rb").read()
    size = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20 : 20 + size]), data[28 + size :]


def values(doc, blob, index):
    a = doc["accessors"][index]
    v = doc["bufferViews"][a["bufferView"]]
    width = {"SCALAR": 1, "VEC3": 3, "VEC4": 4}[a["type"]]
    start = v.get("byteOffset", 0) + a.get("byteOffset", 0)
    assert a["componentType"] == 5126 and "byteStride" not in v
    return np.frombuffer(blob, "<f4", a["count"] * width, start).reshape(-1, width)


def main(source, target, *clips):
    doc, blob = read(source)
    nodes = doc["nodes"]
    parent = {c: i for i, n in enumerate(nodes) for c in n.get("children", [])}
    hips = next(i for i, n in enumerate(nodes) if n.get("name") == "bassin")
    order = [parent[hips]] if hips in parent else []

    def walk(i):
        if any(f in nodes[i]["name"] for f in ("Index", "Middle", "Pinky", "Ring", "Thumb")):
            return
        order.append(i)
        for c in nodes[i].get("children", []):
            walk(c)

    walk(hips)
    new = {old: k for k, old in enumerate(order)}
    out = {
        "asset": {"version": "2.0", "generator": "SimpleEngine tools/marche",
                  "copyright": doc["asset"].get("copyright", "Mouvements : mocap.cs.cmu.edu (NSF EIA-0196217)")},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [], "animations": [],
        "accessors": [], "bufferViews": [],
    }
    for old in order:
        n = {k: nodes[old][k] for k in ("name", "translation", "rotation", "scale") if k in nodes[old]}
        kids = [new[c] for c in nodes[old].get("children", []) if c in new]
        if kids:
            n["children"] = kids
        out["nodes"].append(n)
    body = bytearray()

    def push(array, kind, component, **extra):
        while len(body) % 4:
            body.append(0)
        raw = array.tobytes()
        out["bufferViews"].append({"buffer": 0, "byteOffset": len(body), "byteLength": len(raw)})
        body.extend(raw)
        out["accessors"].append({"bufferView": len(out["bufferViews"]) - 1, "componentType": component,
                                 "count": len(array), "type": kind, **extra})
        return len(out["accessors"]) - 1

    for clip in clips:
        a = next(a for a in doc["animations"] if a["name"] == clip)
        made = {"name": clip, "channels": [], "samplers": []}
        times = {}
        for c in a["channels"]:
            node, path = c["target"]["node"], c["target"]["path"]
            if node not in new or path == "scale" or (path == "translation" and node != hips):
                continue
            s = a["samplers"][c["sampler"]]
            if s["input"] not in times:
                t = values(doc, blob, s["input"]).astype("<f4")
                times[s["input"]] = push(t, "SCALAR", 5126, min=[float(t.min())], max=[float(t.max())])
            v = values(doc, blob, s["output"])
            if path == "rotation":
                view = push(np.round(v * 32767).astype("<i2"), "VEC4", 5122, normalized=True)
            else:
                view = push(v.astype("<f4"), "VEC3", 5126)
            made["samplers"].append({"input": times[s["input"]], "output": view,
                                     "interpolation": s.get("interpolation", "LINEAR")})
            made["channels"].append({"sampler": len(made["samplers"]) - 1,
                                     "target": {"node": new[node], "path": path}})
        out["animations"].append(made)
    while len(body) % 4:
        body.append(0)
    out["buffers"] = [{"byteLength": len(body)}]
    text = json.dumps(out, ensure_ascii=False, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    with open(target, "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(body)))
        f.write(struct.pack("<I4s", len(text), b"JSON") + text)
        f.write(struct.pack("<I4s", len(body), b"BIN\0") + bytes(body))


main(*sys.argv[1:])
