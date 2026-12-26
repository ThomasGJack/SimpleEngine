"""Plateau de tournage : lance le jeu en pause, conduit le break et calcule les images une à une.

Les films de ce dossier s'en servent. Réglages : TAILLE (1920x1080), QUALITE (ultra), PAS (1 ;
10 = une image sur dix, pour un essai), FENETRE (1 ; 0 = sans fenêtre), PLANS (débuts de noms
séparés par des virgules : ne tourne que ces plans). Bibliothèque standard seule.
"""
import json, math, os, pathlib, subprocess, sys, time, zipfile

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE.parent / "assets"
ROUE = .328


def doux(k):
    return k * k * (3 - 2 * k)


def entre(a, b, k):
    return [p + (q - p) * k for p, q in zip(a, b)]


class Plateau:
    """Une partie en pause : `with Plateau(client, dossier) as p:` puis `p.plan(...)`."""

    def __init__(self, client, dossier):
        self.out = pathlib.Path(dossier).resolve()
        self.out.mkdir(parents=True, exist_ok=True)
        os.environ["SE_DEMO_SORTIE"] = str(self.out)
        sys.stdout.reconfigure(encoding="utf8")
        sys.path.insert(0, str(HERE.parents[1] / "dernier-virage/outils"))
        self.taille = [int(k) for k in os.environ.get("TAILLE", "1920x1080").split("x")]
        self.pas = int(os.environ.get("PAS", "1"))
        self.choix = tuple(k for k in os.environ.get("PLANS", "").split(",") if k)
        self.exe = str(pathlib.Path(client).resolve())

    def __enter__(self):
        args = [self.exe, "--assets", str(ASSETS), "--scripts", str(ASSETS / "scripts"), str(ASSETS / "scenes/piste.sescene"),
                "--paused", "--tick-rate", "30", "--quality", os.environ.get("QUALITE", "ultra"),
                "--mcp", "--mcp-port", "7899", "--mcp-config", str(self.out / "mcp.toml")]
        if os.environ.get("FENETRE", "1") == "0":
            args.append("--headless")
        self.jeu = subprocess.Popen(args, stdout=open(self.out / "jeu.log", "w"), stderr=subprocess.STDOUT)
        try:
            self._attendre()
            entites = json.loads((ASSETS / "scenes/piste.sescene").read_text(encoding="utf8"))["entities"]
            self.ciel = next(e["id"] for e in entites if e["components"].get("Name") == "Ciel")
            self.depart = self.etat()
            # Boîte automatique sur D. Le script n'écoute le clavier que si un joueur conduit :
            # son état est donc réglé ici, et le compteur affiche le bon rapport.
            self.outil("vehicle_equip", id=self.voiture, gearbox="automatic")
            self.outil("step", ticks=1)
            jeu = next(e["id"] for e in entites if e["components"].get("Name") == "Jeu")
            etat = json.loads(self.outil("get_component", id=jeu, component="Data"))
            etat.update(manual=False, selector="D", box="Automatique P R N D")
            self.outil("set_component", id=jeu, component="Data", value=etat)
            self.paquet = zipfile.ZipFile(self.out / "images.zip", "w")
        except BaseException:
            self.jeu.terminate()
            raise
        return self

    def __exit__(self, *_):
        self.paquet.close()
        self.jeu.terminate()
        self.jeu.wait()

    def _attendre(self):
        for _ in range(120):
            time.sleep(1)
            sys.modules.pop("client_mcp", None)
            try:
                import client_mcp as m
                m.start()
                self.m, self.voiture = m, json.loads(m.call("vehicle_status"))["vehicles"][0]["id"]
                return
            except Exception:
                continue
        sys.exit(f"le jeu ne répond pas : voir {self.out / 'jeu.log'}")

    def outil(self, nom, **a):
        r = self.m.call(nom, a)
        if r.startswith("ERREUR"):
            sys.exit(f"{nom} : {r[:400]}")
        return r

    def pose(self, composant, valeur):
        self.outil("set_component", id=self.voiture, component=composant, value=valeur)

    def etat(self):
        return json.loads(self.outil("vehicle_status"))["vehicles"][0]

    def exposition(self, plus):
        """Comme en jeu : dans l'habitacle, l'œil s'habitue à l'ombre."""
        reglages = json.loads(self.outil("get_component", id=self.ciel, component="RenderSettings"))
        reglages["exposure"] = {"compensation": plus}
        self.outil("set_component", id=self.ciel, component="RenderSettings", value=reglages)

    def placer(self, place, lacet, kmh):
        v = kmh / 3.6
        self.pose("VehicleState", {"position": place, "yaw": lacet, "speed": v, "velocity": [-math.sin(lacet) * v, 0, -math.cos(lacet) * v],
                                   "car": {"wheel_speed": [v / ROUE] * 4, "gear": 1 if kmh < 12 else 2 if kmh < 38 else 3, "rpm": 2000 if kmh else 850}})

    def conduire(self, x, kmh, e):
        """Tient l'axe `x` de la voie, vers -Z, à la vitesse voulue."""
        gauche = max(-.20, min(.20, (e["position"][0] - x) * .10)) - math.sin(math.radians(e["heading_deg"]))
        vite = e["speed_kmh"]
        self.pose("VehicleControls", {"throttle": 1 if vite < kmh else -1 if vite > kmh + 8 else 0,
                                      "steer": 0 if abs(gauche) < .03 else -1 if gauche > 0 else 1, "buttons": 0})

    def plan(self, nom, duree, camera, kmh=0, place=None, lacet=0., elan=20, axe=None, plus=0., monde=False):
        """Tourne `duree` secondes. `camera(k)` rend (œil, cible), dans le repère de la voiture (x à
        droite, -z devant), ou en `monde` avec la place de la voiture en second argument."""
        if self.choix and not nom.startswith(self.choix):
            return
        self.exposition(plus)
        if place:
            self.placer(place, lacet, kmh)
        n = round(duree * 30)
        for i in range(-elan, n):
            e = self.etat()
            if kmh:
                self.conduire(place[0] if axe is None else axe, kmh, e)
            else:
                self.pose("VehicleControls", {"throttle": 0, "steer": 0, "buttons": 0})
            self.outil("step", ticks=1)
            if i < 0 or i % self.pas:
                continue
            e = self.etat()
            p, k = e["position"], i / max(n - 1, 1)
            if monde:
                oeil, cible = camera(k, p)
            else:
                q = math.radians(e["heading_deg"])
                c, s = math.cos(q), math.sin(q)
                oeil, cible = ([p[0] + x * c + z * s, p[1] + y, p[2] - x * s + z * c] for x, y, z in camera(k))
            r = self.outil("screenshot", width=self.taille[0], height=self.taille[1], eye=oeil, look_at=cible)
            image = pathlib.Path(r.split("IMAGE ")[1].split("\n")[0])
            self.paquet.write(image, f"{nom}_{i:03d}.png")
            image.unlink()
        print(nom, "fini", [round(k, 1) for k in e["position"]], round(e["speed_kmh"]), "km/h", flush=True)


def tourne(rayon, haut, debut, fin, cible):
    """La caméra tourne autour de la voiture, de `debut` à `fin` degrés (0 : devant)."""
    def vue(k):
        q = math.radians(debut + (fin - debut) * doux(k))
        return [rayon * math.sin(q), haut, -rayon * math.cos(q)], cible
    return vue


def glisse(oeil0, oeil1, cible0, cible1):
    return lambda k: (entre(oeil0, oeil1, doux(k)), entre(cible0, cible1, doux(k)))


def suit(oeil, haut=.0):
    """Caméra posée au bord de la piste, qui suit la voiture des yeux."""
    return lambda k, p: (oeil, [p[0], p[1] + haut, p[2]])
