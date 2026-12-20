"""Produit la référence PyTorch de l'inférence NeDO pour le test de `se_cloth`.

Transcription indépendante (même structure de modules, chargement `strict=True` des poids
du checkpoint) du `LearnedOptimizer` de https://github.com/zhojyu/nedo (Apache 2.0), sur une
grille de tissu 6×5, deux itérations enchaînées (l'historique de la première nourrit la
seconde). Écrit un JSON : entrées (graphe, gradients, sommets épinglés) et sorties
(mises à jour, log_scale).

Usage :
    python3 tools/nedo/reference.py chemin/2026-12-05.pt crates/cloth/tests/data/nedo_reference.json
"""

import json
import math
import sys

import torch
from torch import nn


class Block(nn.Module):
    def __init__(self, w):
        super().__init__()
        self.norm1 = nn.LayerNorm(w)
        self.projection = nn.Linear(w, w)
        self.norm2 = nn.LayerNorm(w)
        self.mlp = nn.Sequential(nn.Linear(w, 4 * w), nn.GELU(), nn.Linear(4 * w, w))


class Net(nn.Module):
    def __init__(self, w=96):
        super().__init__()
        self.input_encoder = nn.Sequential(nn.Linear(9, w), nn.SiLU(), nn.Linear(w, w))
        self.blocks = nn.ModuleList([Block(w)])
        self.output_norm = nn.LayerNorm(w)
        self.direction_head = nn.Sequential(nn.Linear(w, w), nn.SiLU(), nn.Linear(w, 3))
        self.scale_head = nn.Sequential(nn.Linear(w, w), nn.SiLU(), nn.Linear(w, 3))


def soft_clip(x):
    return 10.0 * torch.tanh(x / 10.0)


def forward(net, neighbors, gradient, last_gradient, last_update, log_scale, pinned):
    mask = pinned[:, None]
    raw = gradient.masked_fill(mask, 0)
    peak = raw.abs().max()
    scaled = raw / (peak if peak > 0 else 1.0)
    count = max(int((~pinned).sum()) * 3, 1)
    tiny = torch.finfo(torch.float32).tiny
    rms = (peak * (scaled.square().sum() / count).clamp_min(tiny).sqrt()).clamp_min(tiny)
    scale = log_scale.exp().clamp_min(tiny)
    features = torch.cat((
        soft_clip(raw / rms),
        soft_clip(last_gradient.masked_fill(mask, 0) / rms),
        soft_clip(last_update.masked_fill(mask, 0) / scale),
    ), dim=-1)
    hidden = net.input_encoder(features)
    block = net.blocks[0]
    normed = block.norm1(hidden)
    mean = torch.stack([normed[n].mean(0) for n in neighbors])
    hidden = hidden + block.projection(mean)
    hidden = hidden + block.mlp(block.norm2(hidden))
    normalized = net.output_norm(hidden)
    direction = torch.tanh(net.direction_head(normalized))
    z = net.scale_head(normalized.mean(0))
    controller = 2.0 * torch.tanh(z / 2.0) - 1.0
    new_log_scale = (log_scale + controller).clamp_min(-20.0)
    return new_log_scale.exp() * direction, new_log_scale, raw


def main():
    checkpoint = torch.load(sys.argv[1], map_location="cpu", weights_only=True)
    net = Net()
    net.load_state_dict(checkpoint["network"], strict=True)
    net.eval()
    cols, rows = 6, 5
    n = cols * rows
    edges = set()
    for r in range(rows):
        for c in range(cols):
            i = r * cols + c
            if c + 1 < cols:
                edges.add((i, i + 1))
            if r + 1 < rows:
                edges.add((i, i + cols))
            if c + 1 < cols and r + 1 < rows:
                edges.add((i, i + cols + 1))
    neighbors = [[i] for i in range(n)]
    for a, b in sorted(edges):
        neighbors[a].append(b)
        neighbors[b].append(a)
    neighbors = [sorted(x) for x in neighbors]
    g = torch.Generator().manual_seed(32)
    pinned = torch.zeros(n, dtype=torch.bool)
    pinned[0] = pinned[cols - 1] = True
    grads = [torch.randn(n, 3, generator=g) * 3.0, torch.randn(n, 3, generator=g) * 2.0]
    last_gradient = torch.zeros(n, 3)
    last_update = torch.zeros(n, 3)
    log_scale = torch.full((3,), math.log(checkpoint["config"]["network"]["initial_scale"]))
    steps = []
    with torch.no_grad():
        for gradient in grads:
            update, new_log_scale, raw = forward(
                net, neighbors, gradient, last_gradient, last_update, log_scale, pinned)
            steps.append({
                "gradient": gradient.flatten().tolist(),
                "last_gradient": last_gradient.flatten().tolist(),
                "last_update": last_update.flatten().tolist(),
                "log_scale": log_scale.tolist(),
                "update": update.flatten().tolist(),
                "new_log_scale": new_log_scale.tolist(),
            })
            last_gradient, last_update, log_scale = raw, update, new_log_scale
    out = {
        "version": 1,
        "source": "tools/nedo/reference.py",
        "torch": torch.__version__,
        "vertices": n,
        "pinned": [i for i in range(n) if pinned[i]],
        "neighbors": neighbors,
        "steps": steps,
    }
    with open(sys.argv[2], "w", encoding="utf-8") as f:
        json.dump(out, f)
    print(f"{sys.argv[2]} : {n} sommets, {len(steps)} itérations")


if __name__ == "__main__":
    main()
