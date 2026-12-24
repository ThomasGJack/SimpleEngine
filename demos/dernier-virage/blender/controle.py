"""Contrôle des voitures livrées : lit chaque .glb sans Blender et dit ce qui manque.

    python controle.py <dossier des .glb> [voiture …]

Vérifie les noms attendus par le moteur, l'absence de suffixe `.001`, les pivots, les repères du
volant et des aiguilles, les matières lumineuses, les triangles et la taille. Sort en erreur au
premier dossier fautif.
"""

import json
import math
import re
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from forme import T_BUMPER, Car  # noqa: E402

COTES = ("l", "r")
MAX_TRIANGLES, MAX_ROUE, MAX_OCTETS = 120_000, 6_000, 8 * 1024 * 1024


def lire(path):
    data = path.read_bytes()
    size = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20:20 + size])


def attendus(car):
    names = {"body", "body.seams", "hood", "trunk", "trunk.brake", "bumper_front", "bumper_rear", "windshield", "rear_window",
             "engine", "interior", "interior.steering_wheel", "interior.dial", "interior.needle_fuel", "interior.needle_temp"}
    if car.s["spoiler"]:
        names.add("spoiler")
    ends = ("f", "r")
    for side in COTES:
        names |= {f"mirror_{side}", f"body.quarter_{side}", f"headlight_{side}", f"taillight_{side}"}
        names |= {f"headlight_{side}.{k}" for k in ("low", "high", "drl", "indicator")}
        names |= {f"taillight_{side}.{k}" for k in ("tail", "brake", "indicator", "reverse")}
        names |= {f"{part}_{end}{side}" for part in ("wheel", "hub", "fender") for end in ends}
        for end in ends[:car.s["doors"]]:
            names |= {f"door_{end}{side}", f"door_{end}{side}.panel", f"window_{end}{side}"}
    return names


def tourner(q, v):
    """Vecteur tourné par un quaternion glTF (x, y, z, w)."""
    x, y, z, w = q
    t = [2 * (y * v[2] - z * v[1]), 2 * (z * v[0] - x * v[2]), 2 * (x * v[1] - y * v[0])]
    return [v[0] + w * t[0] + y * t[2] - z * t[1], v[1] + w * t[1] + z * t[0] - x * t[2], v[2] + w * t[2] + x * t[1] - y * t[0]]


def controler(folder, name):
    faults, car = [], Car(name)
    s, path = car.s, folder / f"{name}.glb"
    gltf = lire(path)
    nodes = {n["name"]: n for n in gltf["nodes"]}
    meshes = [m["name"] for m in gltf["meshes"]]

    def count(node):
        mesh = gltf["meshes"][node["mesh"]]
        return sum(gltf["accessors"][p["indices"]]["count"] // 3 for p in mesh["primitives"])

    for kind, labels in (("nœud", list(nodes)), ("maillage", meshes)):
        faults += [f"{kind} à suffixe Blender : {x}" for x in labels if re.search(r"\.\d{3}$", x)]
    missing = attendus(car) - set(nodes)
    faults += [f"pièce absente : {x} (présentes : {', '.join(sorted(nodes))})" for x in sorted(missing)]
    faults += [f"nœud {k} : maillage nommé {gltf['meshes'][n['mesh']]['name']}" for k, n in nodes.items()
               if gltf["meshes"][n["mesh"]]["name"] != k]
    for stem in ("needle_speed_", "needle_rpm_"):
        found = [k for k in nodes if re.fullmatch(rf"interior\.{stem}\d+", k)]
        if len(found) != 1:
            faults.append(f"une seule aiguille interior.{stem}<max> attendue, trouvé : {found}")

    # Pivots, dans le repère du moteur (y en haut, avant vers −Z).
    def moteur(x, y, z):
        return x, z - s["ride"], -y

    def pivot(label, want, tolerance=.002):
        got = nodes.get(label, {}).get("translation", [0, 0, 0])
        if label in nodes and math.dist(got, want) > tolerance:
            faults.append(f"pivot de {label} : {[round(v, 3) for v in got]}, attendu {[round(v, 3) for v in want]}")

    base, half = s["wheelbase"] / 2, s["track"] / 2
    for part in ("wheel", "hub"):
        for key, sx, sy in (("fl", -1, 1), ("fr", 1, 1), ("rl", -1, -1), ("rr", 1, -1)):
            pivot(f"{part}_{key}", moteur(sx * half, sy * base, s["wheel"]))
    for label in ("body", "interior", "interior.dial", "body.seams"):
        pivot(label, (0, 0, 0))
    pivot("hood", moteur(0, *car.surface(car.hood[1], 8)[1:]))
    pivot("trunk", moteur(0, *car.surface(car.trunk[0], 8)[1:]))
    pivot("bumper_front", moteur(0, *car.surface(1, T_BUMPER)[1:]))
    pivot("bumper_rear", moteur(0, *car.surface(2, T_BUMPER)[1:]))
    for end, (u0, _) in zip(("f", "r"), car.doors):
        x, y, z = car.surface(u0 + .004, 3.6)
        for side, sign in (("l", -1), ("r", 1)):
            pivot(f"door_{end}{side}", moteur(sign * x, y, z))
            pivot(f"door_{end}{side}.panel", moteur(sign * x, y, z))
    # Volant et aiguilles : Z local de Blender = Y local du .glb, vers le conducteur (arrière et haut).
    for label, node in nodes.items():
        turned = label == "interior.steering_wheel" or label.startswith("interior.needle_")
        q = node.get("rotation", [0, 0, 0, 1])
        axis = tourner(q, (0, 1, 0))
        if turned and not (axis[2] > .5 and axis[1] > .1 and abs(axis[0]) < .05):
            faults.append(f"axe de {label} : {[round(v, 2) for v in axis]}, il doit regarder le conducteur")
        if not turned and math.dist(q, (0, 0, 0, 1)) > 1e-4:
            faults.append(f"rotation non appliquée : {label}")
        if math.dist(node.get("scale", [1, 1, 1]), (1, 1, 1)) > 1e-4:
            faults.append(f"échelle non appliquée : {label}")
        lit = re.search(r"\.(low|high|drl|indicator|tail|brake|reverse|dial)$", label)
        if lit:
            for p in gltf["meshes"][node["mesh"]]["primitives"]:
                m = gltf["materials"][p["material"]]
                if max(m.get("emissiveFactor", [0])) <= 0:
                    faults.append(f"{label} : matière {m['name']} sans émission")

    total = sum(count(n) for n in nodes.values())
    size = path.stat().st_size
    if total > MAX_TRIANGLES:
        faults.append(f"{total} triangles, au plus {MAX_TRIANGLES}")
    if size > MAX_OCTETS:
        faults.append(f"{size} octets, au plus {MAX_OCTETS}")
    for key in ("fl", "fr", "rl", "rr"):
        if f"wheel_{key}" in nodes and count(nodes[f"wheel_{key}"]) > MAX_ROUE:
            faults.append(f"wheel_{key} : {count(nodes[f'wheel_{key}'])} triangles, au plus {MAX_ROUE}")
    for extra, want in ((f"{name}_roue.glb", {"wheel"}), (f"{name}_sans_roues.glb", {k for k in nodes if not k.startswith("wheel_")})):
        if not (folder / extra).exists():
            faults.append(f"fichier absent : {extra}")
        elif {n["name"] for n in lire(folder / extra)["nodes"]} != want:
            faults.append(f"{extra} : pièces différentes de {name}.glb")
    print(f"{name} : {total} triangles, {size / 1048576:.2f} Mo, {len(nodes)} pièces, {len(gltf['materials'])} matières, "
          f"{len(gltf.get('images', []))} images")
    for f in faults:
        print("  DÉFAUT", f)
    return not faults


if __name__ == "__main__":
    chosen = sys.argv[2:] or ["orvane", "molosse", "lisiere"]
    sys.exit(0 if all([controler(Path(sys.argv[1]), n) for n in chosen]) else 1)
