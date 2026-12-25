"""Coût d'un dérapage : la même glissade avec et sans les effets des pneus, en alternance.

Usage : python mesure_derapage.py CLIENT [DOSSIER]
CLIENT : exécutable du client. DOSSIER : où écrire mcp.toml, le journal et une capture.
Seule la bibliothèque standard de Python est utilisée.
"""
import json, math, os, pathlib, subprocess, sys, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE.parent / "assets"
exe = str(pathlib.Path(sys.argv[1]).resolve())
out = pathlib.Path(sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp()).resolve()
out.mkdir(parents=True, exist_ok=True)
os.environ["SE_DEMO_SORTIE"] = str(out)
sys.stdout.reconfigure(encoding="utf8")

game = subprocess.Popen(
    [exe, "--assets", str(ASSETS), "--scripts", str(ASSETS / "scripts"), str(ASSETS / "scenes/piste.sescene"),
     "--no-vsync", "--fps-limit", "0", "--window-size", os.environ.get("TAILLE", "1920x1080"), "--quality", os.environ.get("QUALITE", "high"),
     "--mcp", "--mcp-port", "7899", "--mcp-config", str(out / "mcp.toml")],
    stdout=open(out / "jeu.log", "w"), stderr=subprocess.STDOUT)
try:
    for _ in range(120):
        time.sleep(1)
        try:
            sys.path.insert(0, str(HERE.parents[1] / "dernier-virage/outils"))
            import client_mcp as m
            m.start()
            CAR = json.loads(m.call("vehicle_status"))["vehicles"][0]["id"]
            break
        except Exception:
            sys.modules.pop("client_mcp", None)
    else:
        sys.exit(f"le jeu ne répond pas : voir {out / 'jeu.log'}")

    def put(component, value):
        r = m.call("set_component", {"id": CAR, "component": component, "value": value})
        if r.startswith("ERREUR"):
            sys.exit(r)

    def slide():
        """Lancée à 80 km/h, presque en travers, sur le goudron."""
        v = 80 / 3.6
        yaw = math.radians(65)
        put("VehicleState", {"position": [92, 0.5, 42], "yaw": yaw, "speed": v * math.cos(yaw), "yaw_rate": 0,
                             "velocity": [0, 0, -v], "car": {"wheel_speed": [0, 0, 0, 0], "gear": 2, "rpm": 1500}})

    def measure(on, shot=None):
        x = 1.0 if on else 0.0
        put("TyreEffects", {"sound": x, "smoke": x, "dust": x, "marks": x})
        slide()
        time.sleep(1.5)
        m.call("profile_start")
        for _ in range(4):
            slide()
            time.sleep(1.5)
        if shot:
            print(m.call("screenshot", {"width": 1280, "height": 720}).strip()[-200:])
            print(m.call("vehicle_tyres", {"id": CAR})[:900])
        return m.call("profile_stop")

    time.sleep(float(os.environ.get("ATTENTE", "20")))
    measure(True)
    for turn in range(3):
        for on in (False, True):
            text = measure(on)
            name = "avec" if on else "sans"
            (out / f"{name}_{turn}.txt").write_text(text, encoding="utf8")
            print(f"== tour {turn + 1}, {name} effets")
            print(text[:1500])
    measure(True, shot=True)
finally:
    game.terminate()
