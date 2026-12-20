"""Convertit un checkpoint NeDO (PyTorch `.pt`) en fichier `.senedo` lisible par `se_cloth`.

NeDO (Neural Deformable Optimizer, NVIDIA / université de technologie de Dalian, 2026) :
https://github.com/zhojyu/nedo — licence Apache 2.0. Les poids convertis restent sous cette
licence (voir `assets/nedo/NOTICE.md`).

Format `.senedo` (version 1) :
    8 octets   magie « SENEDO\\0\\0 »
    4 octets   longueur L de l'en-tête JSON (u32 petit-boutiste)
    L octets   en-tête JSON UTF-8 : version, architecture, liste des tenseurs
               (nom, forme, décalage et nombre de f32 dans la zone de données)
    0-3 octets bourrage (zéros) pour aligner les données sur 4 octets
    reste      poids f32 petit-boutistes, dans l'ordre de la liste

Usage (PyTorch CPU suffit, le GPU n'est pas nécessaire) :
    python3 tools/nedo/convert.py chemin/vers/2026-12-05.pt assets/nedo/nedo-2026-12-05.senedo

Le checkpoint est ouvert avec `weights_only=True` (aucun code du fichier n'est exécuté).
"""

import json
import struct
import sys
from pathlib import Path

import torch

MAGIC = b"SENEDO\0\0"
FORMAT_VERSION = 1

# Ordre et formes attendus (LearnedOptimizer, width = 96, depth = 1).
EXPECTED = [
    ("input_encoder.0.weight", (96, 9)),
    ("input_encoder.0.bias", (96,)),
    ("input_encoder.2.weight", (96, 96)),
    ("input_encoder.2.bias", (96,)),
    ("blocks.0.norm1.weight", (96,)),
    ("blocks.0.norm1.bias", (96,)),
    ("blocks.0.projection.weight", (96, 96)),
    ("blocks.0.projection.bias", (96,)),
    ("blocks.0.norm2.weight", (96,)),
    ("blocks.0.norm2.bias", (96,)),
    ("blocks.0.mlp.0.weight", (384, 96)),
    ("blocks.0.mlp.0.bias", (384,)),
    ("blocks.0.mlp.2.weight", (96, 384)),
    ("blocks.0.mlp.2.bias", (96,)),
    ("output_norm.weight", (96,)),
    ("output_norm.bias", (96,)),
    ("direction_head.0.weight", (96, 96)),
    ("direction_head.0.bias", (96,)),
    ("direction_head.2.weight", (3, 96)),
    ("direction_head.2.bias", (3,)),
    ("scale_head.0.weight", (96, 96)),
    ("scale_head.0.bias", (96,)),
    ("scale_head.2.weight", (3, 96)),
    ("scale_head.2.bias", (3,)),
]


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    source, target = Path(sys.argv[1]), Path(sys.argv[2])
    checkpoint = torch.load(source, map_location="cpu", weights_only=True)
    network = checkpoint.get("network")
    if network is None:
        print(f"« {source} » n'a pas de clé « network » ; clés : {list(checkpoint)}")
        return 1
    config = checkpoint.get("config", {}).get("network", {})
    if config.get("width", 96) != 96 or config.get("depth", 1) != 1:
        print(f"architecture non prise en charge : {config} (attendu width=96, depth=1)")
        return 1
    missing = [name for name, _ in EXPECTED if name not in network]
    extra = [name for name in network if name not in dict(EXPECTED)]
    if missing or extra:
        print(f"tenseurs manquants : {missing} ; inattendus : {extra}")
        return 1

    tensors, blobs, offset = [], [], 0
    for name, shape in EXPECTED:
        value = network[name].detach().to(torch.float32).contiguous()
        if tuple(value.shape) != shape:
            print(f"« {name} » a la forme {tuple(value.shape)}, attendu {shape}")
            return 1
        flat = value.flatten().tolist()
        tensors.append({"name": name, "shape": list(shape), "offset": offset, "count": len(flat)})
        blobs.append(struct.pack(f"<{len(flat)}f", *flat))
        offset += len(flat)

    header = {
        "version": FORMAT_VERSION,
        "format": "senedo",
        "architecture": "nedo-learned-optimizer",
        "width": 96,
        "depth": 1,
        "initial_scale": float(config.get("initial_scale", 1e-4)),
        "layer_norm_eps": 1e-5,
        "source": source.name,
        "license": "Apache-2.0 (https://github.com/zhojyu/nedo)",
        "parameters": offset,
        "tensors": tensors,
    }
    head = json.dumps(header, ensure_ascii=False, indent=1).encode("utf-8")
    padding = (-(len(MAGIC) + 4 + len(head))) % 4
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("wb") as out:
        out.write(MAGIC)
        out.write(struct.pack("<I", len(head)))
        out.write(head)
        out.write(b"\0" * padding)
        for blob in blobs:
            out.write(blob)
    print(f"{target} : {offset} paramètres ({target.stat().st_size} octets)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
