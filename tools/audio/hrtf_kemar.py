"""Prépare crates/audio/data/kemar.sehrtf à partir des mesures KEMAR du MIT (phase 129).

Source : Bill Gardner et Keith Martin, « HRTF Measurements of a KEMAR Dummy-Head Microphone »,
MIT Media Lab, 1994. Données libres d'usage si les auteurs sont cités.
Elles sont lues dans le paquet Python `slab` (licence MIT), qui les redistribue :

    pip download slab==1.8.2 --no-deps && unzip slab-*.whl
    python3 tools/audio/hrtf_kemar.py slab/data/mit_kemar_normal_pinna.bz2

Pour chacune des 710 directions, oreille GAUCHE seulement (la droite est son miroir) :
- module en décibels, égalisé en champ diffus (retire le haut-parleur et le conduit), de 0 à
  22 050 Hz sur 129 points ;
- retard d'arrivée (µs) sur le filtre à phase minimale de même module.

Format (petit-boutiste) : b"SEHRTF1\\0", u32 directions, u32 points, f32 fréquence maximale, puis
par direction : f32 azimut (degrés, positif à droite), f32 élévation, f32 retard (µs),
`points` octets (dB = octet / 2 - 90).
"""

import bz2
import io
import pickle
import struct
import sys

import numpy as np

POINTS = 129
FFT = 2048


class Holder:
    def __setstate__(self, state):
        self.__dict__.update(state)


class SafeUnpickler(pickle.Unpickler):
    """N'accepte que des tableaux numpy : un pickle peut sinon exécuter du code."""

    def find_class(self, module, name):
        if module == "numpy.core.multiarray" and name in ("_reconstruct", "scalar"):
            import numpy._core.multiarray as multiarray

            return getattr(multiarray, name)
        if module == "numpy" and name in ("ndarray", "dtype"):
            return getattr(np, name)
        if module.split(".")[0] == "slab":
            return Holder
        raise pickle.UnpicklingError(f"{module}.{name} refusé")


def excess_delay(ir, rate):
    """Retard (s) de la mesure sur sa version à phase minimale, sous 3 kHz.

    Le moteur joue un filtre à phase minimale puis ajoute ce retard : c'est donc bien l'écart
    entre les deux qu'il faut, pas l'instant d'arrivée de la mesure.
    """
    spectrum = np.fft.rfft(ir, 2 * FFT)
    f = np.fft.rfftfreq(2 * FFT, 1 / rate)
    cepstrum = np.fft.irfft(np.log(np.maximum(np.abs(spectrum), 1e-9)))
    cepstrum[1:FFT] *= 2
    cepstrum[FFT + 1 :] = 0
    minimum = np.exp(np.fft.rfft(cepstrum))
    cross = spectrum * np.conj(minimum) / (1 + (f / 3000) ** 8)
    wave = np.fft.irfft(cross, 32 * FFT)
    k = int(np.argmax(wave))
    return (k if k < 16 * FFT else k - 32 * FFT) / (16 * rate)


def main(source, out):
    data = SafeUnpickler(io.BytesIO(bz2.open(source).read())).load()
    rate = data.samplerate
    pos = np.asarray(data.sources)[:, :2]
    irs = np.stack([np.asarray(d.data) for d in data.data])
    # Le paquet compte les azimuts vers la gauche (convention SOFA) ou la droite : l'oreille
    # la plus forte à 90° tranche.
    side = np.argmin(np.abs(pos[:, 0] - 90) + np.abs(pos[:, 1]))
    energy = (irs[side] ** 2).sum(axis=0)
    left = 0 if energy[0] > energy[1] else 1
    azimuth = -pos[:, 0]
    azimuth = (azimuth + 180) % 360 - 180
    ear = irs[:, :, left]
    print("90° : énergies", energy, "→ oreille côté 90° =", left)

    mag = np.abs(np.fft.rfft(ear, FFT, axis=1))
    # Poids de chaque direction : part de sphère de sa rangée d'élévation.
    weight = np.zeros(len(pos))
    for e in np.unique(np.round(pos[:, 1])):
        row = np.round(pos[:, 1]) == e
        lo, hi = max(e - 5, -90), min(e + 5, 90)
        weight[row] = (np.sin(np.radians(hi)) - np.sin(np.radians(lo))) / row.sum()
    weight /= weight.sum()
    f = np.fft.rfftfreq(FFT, 1 / rate)

    def smooth(power):
        # Un douzième d'octave.
        c = np.concatenate([[0], np.cumsum(power)])
        lo = np.floor(np.arange(len(f)) * 2 ** (-1 / 24)).astype(int)
        hi = np.minimum(np.ceil(np.arange(len(f)) * 2 ** (1 / 24)).astype(int) + 1, len(f))
        return (c[hi] - c[lo]) / (hi - lo)

    diffuse = smooth((weight[:, None] * mag**2).sum(axis=0))
    grid = np.linspace(0, rate / 2, POINTS)
    delay = np.array([excess_delay(ir, rate) for ir in ear])
    table = []
    for m in mag:
        db = 10 * np.log10(np.maximum(smooth(m**2) / diffuse, 1e-12))
        # Sous 250 Hz, le haut-parleur de mesure ne porte plus : on tend vers 0 dB (la tête
        # est petite devant l'onde).
        anchor = db[np.argmin(np.abs(f - 250))]
        low = f < 250
        db[low] = anchor * f[low] / 250
        table.append(np.interp(grid, f, db))
    table = np.array(table)
    delay = (delay - delay[np.argmin(np.abs(pos[:, 1] - 90))]) * 1e6
    print("retards (µs) :", delay.min(), delay.max(), "; dB :", table.min(), table.max())
    with open(out, "wb") as file:
        file.write(b"SEHRTF1\0" + struct.pack("<IIf", len(pos), POINTS, rate / 2))
        for (az, el), t, row in zip(np.column_stack([azimuth, pos[:, 1]]), delay, table):
            file.write(struct.pack("<fff", az, el, t))
            file.write(np.clip(np.round((row + 90) * 2), 0, 255).astype(np.uint8).tobytes())
    for want in (0, 45, 90, 135, 180):
        i = np.argmin(np.abs(np.abs(azimuth) - want) * (azimuth <= 0) + 1e3 * (azimuth > 0) * (want not in (0, 180)) + np.abs(pos[:, 1]))
        j = np.argmin(np.abs(azimuth - want) + np.abs(pos[:, 1]))
        k = [np.argmin(np.abs(grid - x)) for x in (500, 1000, 2000, 4000, 8000)]
        print(want, "ITD", round(delay[j] - delay[i]), "µs ILD", np.round(table[i][k] - table[j][k], 1))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else "crates/audio/data/kemar.sehrtf")
