#!/usr/bin/env python3
"""Bruits de moteur en boucle, calculés. usage : sons.py DOSSIER (ffmpeg requis)"""
import subprocess
import sys

import numpy as np

R, T = 44100, 2.0
t = np.arange(int(R * T)) / R
rng = np.random.default_rng(3)


def noise(low, high):
    """Souffle filtré, périodique sur la boucle."""
    f = np.fft.rfftfreq(len(t), 1 / R)
    s = np.exp(2j * np.pi * rng.random(len(f))) * ((f > low) & (f < high)) / np.maximum(f, 40) ** 0.5
    n = np.fft.irfft(s, len(t))
    return n / np.abs(n).max()


def save(name, x):
    x = np.tanh(x / np.abs(x).max() * 1.6) * 0.75
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "f32le", "-ar", str(R), "-ac", "1", "-i", "-", "-c:a", "libvorbis", "-q:a", "4", f"{sys.argv[1]}/{name}.ogg"],
                   input=x.astype("float32").tobytes(), check=True)


# Hélice : quatre cylindres, 80 explosions par seconde, et le battement des pales.
prop = sum(np.sin(2 * np.pi * 40 * k * t + k * k) / k ** 0.9 for k in range(1, 26))
save("helice", prop * (1 + 0.25 * np.sin(2 * np.pi * 20 * t)) + 1.6 * noise(300, 5000))
# Rotor : 15 claquements de pale par seconde, turbine derrière.
blade = np.exp(-((t * 15) % 1) * 7) * (0.35 + noise(40, 900)) * 3
save("rotor", blade + 0.12 * np.sin(2 * np.pi * 880 * t) + 0.5 * noise(500, 6000) + 0.5 * np.sin(2 * np.pi * 30 * t))
