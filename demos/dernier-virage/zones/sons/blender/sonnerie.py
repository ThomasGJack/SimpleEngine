"""Sonnerie de téléphone à cloches, calculée (aucun son tiers).
usage : python3 sonnerie.py SORTIE.ogg   (il faut numpy et ffmpeg)
Deux cloches d'acier frappées 25 fois par seconde pendant 1,3 s, puis 0,7 s de silence : la boucle fait 2 s."""
import subprocess, sys
import numpy as np

RATE, LOOP = 48000, 2.0
# Partiels d'une petite cloche hémisphérique : rapport à la fondamentale, force, durée (s).
PARTIALS = [(1.0, 1.0, 0.30), (2.76, 0.55, 0.16), (5.40, 0.30, 0.08), (8.93, 0.14, 0.04)]

def bell(freq, seconds=0.5):
    t = np.arange(int(seconds * RATE)) / RATE
    out = sum(g * np.sin(2 * np.pi * freq * r * t + r) * np.exp(-t / d) for r, g, d in PARTIALS)
    click = np.random.default_rng(3).standard_normal(len(t)) * np.exp(-t / 0.0015) * 0.35
    return out + click

n = int(LOOP * RATE)
ring = np.zeros(n)
bells = [bell(1180), bell(1490)]
for i in range(32):
    at = int(i * 0.04 * RATE)
    hit = bells[i % 2] * (0.9 + 0.1 * np.sin(i * 1.7))
    idx = (at + np.arange(len(hit))) % n  # la fin résonne au début de la boucle : pas de clic
    ring[idx] += hit
ring *= 0.8 / np.abs(ring).max()
pcm = (ring * 32767).astype("<i2").tobytes()
subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "s16le", "-ar", str(RATE), "-ac", "1", "-i", "-",
                "-c:a", "libvorbis", "-q:a", "5", sys.argv[1]], input=pcm, check=True)
