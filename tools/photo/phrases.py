"""Nombres SigLIP 2 des phrases de crates/photo/data/phrases.toml.

Usage : python phrases.py <dossier du modèle google/siglip2-base-patch16-224> <racine du dépôt>
Demande torch, transformers, safetensors et tokenizers. À relancer quand phrases.toml change : le
moteur, lui, n'a besoin que du fichier produit (demi-précision, 768 nombres par phrase).
"""
import pathlib
import sys
import tomllib

import numpy as np
import torch
from tokenizers import Tokenizer
from safetensors.torch import load_file
from transformers import SiglipConfig, SiglipModel

model_dir, root = sys.argv[1], pathlib.Path(sys.argv[2])
source = root / "crates/photo/data/phrases.toml"
data = tomllib.loads(source.read_text(encoding="utf-8"))
texts = [t for g in ("material", "kind", "warning") for e in data[g] for t in e["texts"]]
tokens = Tokenizer.from_file(f"{model_dir}/tokenizer.json")
model = SiglipModel(SiglipConfig(text_config={"vocab_size": 256000}))
model.load_state_dict(load_file(f"{model_dir}/model.safetensors"))
model.eval()
# Le modèle a été entraîné sur des phrases en minuscules, sans ponctuation, de 64 jetons.
def ids(text):
    # Jetons, fin de phrase (1), puis remplissage (0) jusqu'à 64.
    found = [i for i in tokens.encode(text.lower(), add_special_tokens=False).ids][:63] + [1]
    return found + [0] * (64 - len(found))


batch = torch.tensor([ids(t) for t in texts])
with torch.no_grad():
    out = model.get_text_features(input_ids=batch)
    v = out if isinstance(out, torch.Tensor) else out.pooler_output
v = v / v.norm(dim=-1, keepdim=True)
target = root / "crates/photo/data/phrases.bin"
target.write_bytes(v.numpy().astype("<f2").tobytes())
print(len(texts), "phrases,", target.stat().st_size, "octets")
print("échelle", model.logit_scale.exp().item(), "décalage", model.logit_bias.item())
