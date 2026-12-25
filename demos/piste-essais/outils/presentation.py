"""Film de présentation du break : images calculées une à une, donc fluides sur toute machine.

Usage : python presentation.py CLIENT DOSSIER
Écrit DOSSIER/images.zip (plan_numéro.png, 30 images par seconde).
Réglages : TAILLE (1920x1080), QUALITE (ultra), PAS (1 ; 10 = une image sur dix, pour un essai),
FENETRE (1 ; 0 = sans fenêtre). Bibliothèque standard seule.
"""
import json, math, os, pathlib, subprocess, sys, time, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE.parent / "assets"
exe, out = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve()
out.mkdir(parents=True, exist_ok=True)
os.environ["SE_DEMO_SORTIE"] = str(out)
sys.stdout.reconfigure(encoding="utf8")
sys.path.insert(0, str(HERE.parents[1] / "dernier-virage/outils"))
largeur, hauteur = map(int, os.environ.get("TAILLE", "1920x1080").split("x"))
pas = int(os.environ.get("PAS", "1"))


def doux(k):
    return k * k * (3 - 2 * k)


def entre(a, b, k):
    return [p + (q - p) * k for p, q in zip(a, b)]


def tourne(rayon, haut, debut, fin, cible):
    """La caméra tourne autour de la voiture, de `debut` à `fin` degrés (0 : devant)."""
    def vue(k):
        q = math.radians(debut + (fin - debut) * doux(k))
        return [rayon * math.sin(q), haut, -rayon * math.cos(q)], cible
    return vue


def glisse(oeil0, oeil1, cible0, cible1):
    return lambda k: (entre(oeil0, oeil1, doux(k)), entre(cible0, cible1, doux(k)))


# Nom, durée (s), vitesse (km/h), caméra dans le repère de la voiture (x à droite, −z devant).
PLANS = (
    ("a_avant", 4.0, 0, tourne(4.3, .55, 62, 12, [0, .0, -.2])),
    ("b_phare", 2.5, 0, glisse([1.5, .40, -3.0], [.8, .34, -3.1], [.62, .18, -2.0], [.2, .15, -2.1])),
    ("c_flanc", 3.5, 0, glisse([2.6, .75, -2.2], [2.6, .60, 2.0], [.9, .10, -1.0], [.9, .10, 1.1])),
    ("d_roue", 2.5, 45, glisse([1.8, .02, -1.9], [1.6, .05, -1.3], [.8, -.12, -1.35], [.8, -.12, -1.35])),
    ("e_volant", 3.0, 0, glisse([-.38, .70, .42], [-.10, .66, .30], [-.36, .16, -.7], [.10, .10, -.7])),
    ("f_siege", 2.5, 0, glisse([.42, .66, -.20], [.16, .60, -.12], [-.42, .16, .50], [-.44, .06, .42])),
    ("g_arriere", 3.5, 0, tourne(4.3, .70, 215, 160, [0, .05, .3])),
    ("h_route", 2.8, 60, tourne(4.9, .50, 40, 75, [0, .05, -.2])),
)

args = [exe, "--assets", str(ASSETS), "--scripts", str(ASSETS / "scripts"), str(ASSETS / "scenes/piste.sescene"), "--paused", "--tick-rate", "30",
        "--quality", os.environ.get("QUALITE", "ultra"), "--mcp", "--mcp-port", "7899", "--mcp-config", str(out / "mcp.toml")]
if os.environ.get("FENETRE", "1") == "0":
    args.append("--headless")
game = subprocess.Popen(args, stdout=open(out / "jeu.log", "w"), stderr=subprocess.STDOUT)
try:
    for _ in range(120):
        time.sleep(1)
        sys.modules.pop("client_mcp", None)
        try:
            import client_mcp as m
            m.start()
            voiture = json.loads(m.call("vehicle_status"))["vehicles"][0]["id"]
            break
        except Exception:
            continue
    else:
        sys.exit(f"le jeu ne répond pas : voir {out / 'jeu.log'}")

    def outil(nom, **a):
        r = m.call(nom, a)
        if r.startswith("ERREUR"):
            sys.exit(f"{nom} : {r[:400]}")
        return r

    def pose(composant, valeur):
        outil("set_component", id=voiture, component=composant, value=valeur)

    def etat():
        return json.loads(outil("vehicle_status"))["vehicles"][0]

    depart = etat()
    scene = json.loads((ASSETS / "scenes/piste.sescene").read_text(encoding="utf8"))
    ciel = next(e["id"] for e in scene["entities"] if e["components"].get("Name") == "Ciel")
    outil("vehicle_equip", id=voiture, gearbox="automatic")
    outil("press_action", actions=["feux"], ticks=2)
    with zipfile.ZipFile(out / "images.zip", "w") as paquet:
        for nom, duree, kmh, camera in PLANS:
            v = kmh / 3.6
            # Comme en jeu : dans l'habitacle, l'œil s'habitue à l'ombre.
            image_reglee = json.loads(outil("get_component", id=ciel, component="RenderSettings"))
            image_reglee["exposure"] = {"compensation": 1.1 if nom in ("e_volant", "f_siege") else 0.0}
            outil("set_component", id=ciel, component="RenderSettings", value=image_reglee)
            # À l'arrêt, sur le parking du départ ; en mouvement, sur le goudron du cercle de dérapage.
            place, lacet = ([92, .5, 40], 0) if kmh else (depart["position"], math.radians(depart["heading_deg"]))
            pose("VehicleState", {"position": place, "yaw": lacet, "speed": v, "velocity": [0, 0, -v],
                                  "car": {"wheel_speed": [v / .328] * 4, "gear": 3 if kmh else 1, "rpm": 2000 if kmh else 850}})
            if not kmh:
                pose("VehicleControls", {"throttle": 0, "steer": 0, "buttons": 0})
            n = round(duree * 30)
            for i in range(-20, n):
                if kmh:
                    pose("VehicleControls", {"throttle": 1 if etat()["speed_kmh"] < kmh else 0, "steer": 0, "buttons": 0})
                if i >= 0 or kmh or i > -10:
                    outil("step", ticks=1)
                if i < 0 or i % pas:
                    continue
                e = etat()
                q, p = math.radians(e["heading_deg"]), e["position"]
                c, s = math.cos(q), math.sin(q)
                oeil, cible = ([p[0] + x * c + z * s, p[1] + y, p[2] - x * s + z * c] for x, y, z in camera(i / max(n - 1, 1)))
                r = outil("screenshot", width=largeur, height=hauteur, eye=oeil, look_at=cible)
                image = pathlib.Path(r.split("IMAGE ")[1].split("\n")[0])
                paquet.write(image, f"{nom}_{i:03d}.png")
                image.unlink()
            print(nom, "fini", flush=True)
finally:
    game.terminate()
    game.wait()
