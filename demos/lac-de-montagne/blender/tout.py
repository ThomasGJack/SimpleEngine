"""Fabrique tous les modèles et la scène du lac de montagne (3 à 5 minutes) : `python3 tout.py`.

Demande `numpy`, `scipy`, `pillow`, `numba` et `fastscapelib` (relief des montagnes)."""

import subprocess
import sys

from outils import ICI, MODELES

ETAPES = ((("relief.py",),), (("village.py",), ("sol.py", "tour"), ("vegetation.py",)),
          (("sol.py", "sol_ouest"), ("sol.py", "montagnes")), (("sol.py", "sol_est"),), (("scene.py",),))

if __name__ == "__main__":
    MODELES.mkdir(parents=True, exist_ok=True)
    for groupe in ETAPES:
        ps = [subprocess.Popen([sys.executable, ICI / k[0], *k[1:]], cwd=ICI) for k in groupe]
        if any([p.wait() for p in ps]):
            sys.exit(f"une étape a échoué : {groupe}")
