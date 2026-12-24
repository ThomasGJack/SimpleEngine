"""Bruitages de la ferme du col, calculés (aucun enregistrement). Usage : python3 bruitages.py DOSSIER_DE_SORTIE (ffmpeg requis)."""
import os, subprocess, sys, wave
import numpy as np
R, out = 44100, sys.argv[1]
rng = np.random.default_rng(4)
t = lambda s: np.arange(int(R * s)) / R
def low(x, k):  # adoucit : moyenne glissante
    return np.convolve(x, np.ones(k) / k, "same")
def band(s, a, b):
    n = int(R * s); f = np.fft.rfftfreq(n, 1 / R)
    return np.fft.irfft(np.fft.rfft(rng.normal(size=n)) * ((f > a) & (f < b)), n)
def norm(x): return x / np.abs(x).max()
def tone(s, freqs, decay):
    x = t(s); return sum(a * np.sin(2 * np.pi * f * x) * np.exp(-x * d * decay) for f, a, d in freqs)
def drops(s, n, f0, f1):
    y = np.zeros(int(R * s))
    for _ in range(n):
        d = t(.05 + rng.random() * .05); f = rng.uniform(f0, f1)
        p = np.sin(2 * np.pi * (f * d + f * 4 * d * d)) * np.exp(-d * 60) * rng.uniform(.3, 1)
        i = rng.integers(0, len(y) - len(p)); y[i:i + len(p)] += p
    return y
def put(y, x, at):
    i = int(at * R); y[i:i + len(x)] += x[: len(y) - i]
env = lambda s, a, d: np.minimum(t(s) / a, 1) * np.exp(-t(s) * d)
bell = lambda f, s: tone(s, [(f, 1, 1), (f * 2.0, .6, 1.6), (f * 2.4, .45, 2), (f * 3.01, .3, 3), (f * 4.2, .2, 5), (f * 5.4, .12, 8)], 1.9)
S = {}
S["eau"] = norm(band(.9, 200, 1400) * env(.9, .03, 4)) * .5 + drops(.9, 40, 350, 900) * .25
S["arroser"] = norm(band(1.1, 1800, 8000) * env(1.1, .12, 2.6)) * .4 + drops(1.1, 110, 900, 2600) * .16
y = np.zeros(int(R * .6))
for i in range(5): put(y, band(.12, 500, 5000) * env(.12, .004, 40), i * .085)
S["recolte"] = norm(y) * .7
y = np.zeros(int(R * .7)); [put(y, bell(f, .45) * .5, i * .09) for i, f in enumerate((660, 880))]; S["mur"] = norm(y) * .4
y = np.zeros(int(R * 1.0)); [put(y, bell(f, .6) * .5, i * .08) for i, f in enumerate((523, 659, 784, 1047))]; S["points"] = norm(y) * .6
y = np.zeros(int(R * .3)); [put(y, band(.07, 700, 3000) * env(.07, .003, 60), i * .12) for i in range(2)]; S["miam"] = norm(y) * .3
y = tone(.35, [(180, 1, 3), (410, .6, 5), (730, .4, 8)], 9); y[: int(R * .02)] += band(.02, 500, 6000) * .4; S["bois"] = norm(y) * .7
y = np.zeros(int(R * .9))
for i in range(3):  # cri d'alarme rauque, comme une oie
    d = t(.2); f = 420 + 160 * np.sin(np.pi * d / .2)
    ph = 2 * np.pi * np.cumsum(f) / R
    put(y, low(sum(np.sin(k * ph) / k ** .7 for k in range(1, 9)), 4) * np.sin(np.pi * d / .2) ** .5, i * .27)
S["alerte"] = norm(y) * .55
y = np.zeros(int(R * 2.6)); [put(y, bell(587, 1.8), i * .42) for i in range(3)]; S["cloche"] = norm(y) * .7
for name, y in S.items():
    f = f"/tmp/{name}.wav"
    with wave.open(f, "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(R); w.writeframes((np.clip(y, -1, 1) * 32000).astype("<i2").tobytes())
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", f, "-c:a", "libvorbis", "-q:a", "4", os.path.join(out, name + ".ogg")], check=True)
    os.remove(f)
