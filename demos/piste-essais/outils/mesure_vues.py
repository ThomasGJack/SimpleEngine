"""Images par seconde du break dans ses vues principales, pour comparer deux versions du modèle.

Usage : python mesure_vues.py CLIENT DOSSIER [AUTRE_MODELE.glb]
CLIENT : exécutable du client. DOSSIER : où écrire les mesures et les captures.
AUTRE_MODELE : seconde voiture, mesurée en alternance dans une copie des assets.
Réglages : TAILLE (1920x1080), QUALITE (high), TOURS (2). Bibliothèque standard seule.
"""
import json, os, pathlib, shutil, subprocess, sys, time

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE.parent / "assets"
# Vue mesurée, et touches à presser pour y arriver depuis la précédente.
VUES = (("poursuite", ()), ("conducteur", ("camera",)), ("recul", ("rapport_moins",)), ("roue", ("rapport_plus", "camera", "camera")))
exe, out = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve()
out.mkdir(parents=True, exist_ok=True)
os.environ["SE_DEMO_SORTIE"] = str(out)
sys.stdout.reconfigure(encoding="utf8")
sys.path.insert(0, str(HERE.parents[1] / "dernier-virage/outils"))


def mesurer(nom, assets, tour):
    """Lance le jeu, passe de vue en vue et mesure chacune pendant quelques secondes."""
    game = subprocess.Popen(
        [exe, "--assets", str(assets), "--scripts", str(assets / "scripts"), str(assets / "scenes/piste.sescene"),
         "--no-vsync", "--fps-limit", "0", "--window-size", os.environ.get("TAILLE", "1920x1080"), "--quality", os.environ.get("QUALITE", "high"),
         "--mcp", "--mcp-port", "7899", "--mcp-config", str(out / "mcp.toml")],
        stdout=open(out / f"jeu_{nom}.log", "w"), stderr=subprocess.STDOUT)
    try:
        for _ in range(120):
            time.sleep(1)
            sys.modules.pop("client_mcp", None)
            try:
                import client_mcp as m
                m.start()
                json.loads(m.call("vehicle_status"))["vehicles"][0]
                break
            except Exception:
                continue
        else:
            sys.exit(f"le jeu ne répond pas : voir {out / f'jeu_{nom}.log'}")
        time.sleep(15)
        for vue, touches in VUES:
            for touche in touches:
                m.call("press_action", {"actions": [touche], "ticks": 2})
                m.call("step", {"ticks": 2})
            m.call("run", {})
            time.sleep(3)
            m.call("profile_start")
            time.sleep(5)
            texte = m.call("profile_stop")
            (out / f"{nom}_{vue}_{tour}.txt").write_text(texte, encoding="utf8")
            print(f"== {nom}, {vue}, tour {tour + 1}\n{texte[:700]}", flush=True)
            if tour == 0:
                r = m.call("screenshot", {"width": 1920, "height": 1080})
                if "IMAGE" in r:
                    shutil.move(r.split("IMAGE ")[1].split("\n")[0], out / f"{nom}_{vue}.png")
    finally:
        game.terminate()
        game.wait()


versions = [("actuelle", ASSETS)]
if len(sys.argv) > 3:
    copie = out / "assets_autre"
    shutil.copytree(ASSETS, copie, dirs_exist_ok=True)
    shutil.copy(sys.argv[3], copie / "models/voitures/cevenne.glb")
    versions.append(("autre", copie))
for tour in range(int(os.environ.get("TOURS", "2"))):
    for nom, assets in versions:
        mesurer(nom, assets, tour)
