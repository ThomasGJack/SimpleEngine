"""Compose les deux morceaux de la voiture : audio/ligne_droite.ogg et audio/petit_matin.ogg.

    python musique.py [dossier assets]     (demande ffmpeg)
"""

import subprocess
import sys
from pathlib import Path

import numpy as np

ASSETS = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "assets"
F = 44100


def note(n, duree, harmoniques, attaque=.005, chute=3.0):
    t = np.arange(int(duree * F)) / F
    f = 440 * 2 ** ((n - 69) / 12)
    x = sum(a * np.sin(2 * np.pi * f * k * t) * np.exp(-t * chute * k ** .5) for k, a in harmoniques if f * k < 15000)
    return x * np.clip(t / attaque, 0, 1) * np.clip((duree - t) / .02, 0, 1)


def morceau(nom, tempo, accords, basse, batterie, tours=4):
    temps = 60 / tempo
    long = int(len(accords) * 4 * temps * tours * F)
    mix = np.zeros((long + F * 3, 2), np.float32)
    hasard = np.random.default_rng(5)

    def ajouter(quand, x, volume, cote=0.):
        i = int(quand * F)
        x = x[:len(mix) - i]
        mix[i:i + len(x), 0] += x * volume * (1 - max(cote, 0))
        mix[i:i + len(x), 1] += x * volume * (1 + min(cote, 0))

    doux = [(1, 1), (2, .35), (3, .18), (4, .08), (6, .04)]
    nappe = [(1, .9), (1.004, .7), (2, .25), (3.003, .12)]
    for tour in range(tours):
        for m, accord in enumerate(accords):
            debut = (tour * len(accords) + m) * 4 * temps
            for n in accord:
                ajouter(debut, note(n, 4 * temps, nappe, .35, .25), .055)
            motif = [0, 2, 1, 3, 2, 1, 3, 2]
            for k in range(8):
                n = accord[motif[k] % len(accord)] + (12 if (k + tour) % 3 else 0)
                ajouter(debut + k * temps / 2, note(n, temps * 1.4, doux, .004, 4), .11 if tour else .08, .5 * (-1) ** k)
            for k in basse:
                ajouter(debut + k * temps, note(accord[0] - 24, temps * .9, [(1, 1), (2, .5), (3, .2)], .006, 2.2), .24)
            if batterie and tour:
                for k in range(4):
                    t = np.arange(int(.28 * F)) / F
                    if k % 2 == 0:
                        ajouter(debut + k * temps, np.sin(2 * np.pi * (48 * t + 9 * (1 - np.exp(-t * 28)))) * np.exp(-t * 11), .42)
                    else:
                        ajouter(debut + k * temps, hasard.normal(0, 1, len(t)) * np.exp(-t * 24), .055)
                    for demi in (0, .5):
                        s = hasard.normal(0, 1, int(.05 * F))
                        ajouter(debut + (k + demi) * temps, np.diff(s, prepend=0) * np.exp(-np.arange(len(s)) / F * 90), .022, .3)
    # Écho, puis la queue revient au début : la boucle ne s'entend pas.
    retard = int(temps * .75 * F)
    for _ in range(2):
        mix[retard:] += mix[:-retard, ::-1] * .22
    mix[:len(mix) - long] += mix[long:]
    son = np.tanh(mix[:long] / np.abs(mix[:long]).max() * 1.3) * .8
    (ASSETS / "audio").mkdir(parents=True, exist_ok=True)
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "s16le", "-ar", str(F), "-ac", "2", "-i", "-", "-c:a", "libvorbis",
                    "-q:a", "3", str(ASSETS / f"audio/{nom}.ogg")], input=np.int16(son * 32767).tobytes(), check=True)
    print(nom, round(long / F, 1), "s")


morceau("ligne_droite", 104, [(57, 60, 64, 67), (53, 57, 60, 64), (48, 55, 60, 64), (55, 59, 62, 67)], (0, .75, 1.5, 2, 2.75, 3.5), True)
morceau("petit_matin", 76, [(50, 57, 60, 65), (55, 59, 62, 65), (48, 55, 59, 64), (57, 60, 64, 67)], (0, 2), False, 3)
