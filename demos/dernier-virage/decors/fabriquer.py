"""Fabrique les décors : `python decors/fabriquer.py [--apercu] [modèle ou famille…]`.

Python 3.11 avec `pip install bpy==5.0.1 numpy scipy pillow`, ou, dans Blender :
`blender --background --python decors/fabriquer.py -- banc`. Sans nom : tout.
Écrit `assets/models/decors/<nom>.glb` et `decors/fiches/<nom>.json`, puis compare la collision à
l'image : le script finit en erreur si un choc dépasse du modèle de plus que sa tolérance.
"""
import importlib
import pathlib
import sys

ICI = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(ICI / "outils"), str(ICI / "modeles")]
import commun  # noqa: E402

args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
voir = "--apercu" in args
args = [a for a in args if a != "--apercu"]
# Une famille en cours d'écriture ne doit pas empêcher de fabriquer les autres.
familles = {f.stem: [] for f in sorted((ICI / "modeles").glob("*.py"))}
if len(args) and all(a in familles for a in args):
    a_lire = args
else:
    a_lire = list(familles)
for f in a_lire:
    avant = set(commun.MODELES)
    importlib.import_module(f)
    familles[f] = [n for n in commun.MODELES if n not in avant]
noms = [n for a in args or list(familles) for n in familles.get(a, [a])]
rates = []
for nom in noms:
    if nom not in commun.MODELES:
        raise SystemExit(f"modèle « {nom} » inconnu ; familles : {familles}")
    m, f = commun.fabrique(nom)
    c, tol = f["controle"], commun.MODELES[nom][2].get("tolerance", 0.06)
    bon = c["vide_max"] <= tol
    print(f"{'ok ' if bon else 'RATÉ'} {nom} : {f['taille']} m, {f['triangles']} triangles, {f['matieres']} matières, "
          f"{f['ko']} Ko ; choc dans le vide {c['vide_max']} m en {c['vide_ou']} ; traversable {c['traverse_max']} m en {c['traverse_ou']}",
          flush=True)
    if not bon:
        rates.append(nom)
    if voir:
        (ICI / "apercus").mkdir(exist_ok=True)
        commun.apercu(m, ICI / "apercus" / f"{nom}.png")
if rates:
    raise SystemExit(f"collision à revoir : {', '.join(rates)}")
