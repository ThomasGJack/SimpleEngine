"""Plans de tournage du short 0.3 : `python3 tools/tournage/plans.py` écrit un JSON par scène à côté de ce fichier.

Chaque JSON se filme avec l'exemple `tournage` du client, une image par tick à 60 ticks par seconde.
"""
import json
import math
from pathlib import Path

ICI = Path(__file__).resolve().parent
PLEIN = [1080, 1920]
CADRE = [1296, 1080]  # posé sur son propre flou par le montage


def outil(nom, _as=None, ptr=None, **args):
    o = {"tool": nom, "args": args}
    if _as:
        o["as"] = _as
    if ptr:
        o["ptr"] = ptr
    return o


def entite(nom, _as=None, **composants):
    return outil("create_entity", _as, components={"Name": nom, **composants})


def film(nom, images, size=PLEIN, **k):
    return {"film": nom, "frames": images, "size": size, **k}


def cam(*cles):
    return [list(c) for c in cles]


def bloc(nom, place, taille, teinte, **k):
    return entite(nom, _as=nom, Transform3d={"translation": place, "scale": taille}, Model3d={"model": "@cube", "tint": teinte},
                  Collider3d={"shape": {"box": {"half_extents": [.5, .5, .5]}}, **k.pop("collider", {})}, **k)


HEURE = lambda h: outil("set_time_of_day", hour=h, day_length=0)
QUALITE = outil("set_render_quality", quality="high")
VOITURE = outil("query_entities", "car", "/entities/0/id", **{"with": ["Vehicle"]})
P = {}

# --- mondes
P["lac"] = {"root": "demos/lac-de-montagne/assets", "scene": "scenes/lac.sescene", "ops": [
    QUALITE, {"warm": 20, "per": 3},
    film("lac_a", 210, cine="cine/travelling.secine", **{"from": 3, "to": 6.5}),
    film("lac_b", 210, cine="cine/travelling.secine", **{"from": 12, "to": 15.5}),
    film("lac_c", 210, cine="cine/travelling.secine", **{"from": 22, "to": 25.5})]}
P["riviere"] = {"root": "tmp", "ops": [
    QUALITE, outil("river_create", "vallee", "/suggested_screenshots/0", seed=3, confirm=True),
    outil("river_create", "virage", "/suggested_screenshots/1", seed=3, confirm=True), HEURE(10.5),
    {"step": 1200}, {"warm": 8, "view": "$vallee"},
    film("riviere", 180, view="$vallee", push=.10),
    outil("river_flood", strength=15, minutes=1), {"step": 120}, {"warm": 4, "view": "$virage", "aside": .22},
    film("crue", 130, view="$virage", push=.06, per=4, aside=.22),
    {"step": 7200}, {"warm": 4, "view": "$vallee"},
    film("mille_ans", 130, view="$vallee", push=.05, events={"45": [outil("river_age", years=1000), {"step": 3600}]})]}
ARBRES = [("un vieux sapin enneigé", -9), ("un jeune bouleau penché par le vent", 0), ("un vieux chêne en automne", 13)]
P["arbres"] = {"root": "tmp", "ops": [
    QUALITE, entite("sol", Model3d={"model": "@plan"}, Material3d={"base_color": [.075, .09, .03, 1], "roughness": .95},
                    Transform3d={"translation": [0, 0, 0], "scale": [3000, 1, 3000]}),
    HEURE(10), outil("set_wind", x=6, z=1),
    *[entite(f"arbre{i}", Model3d={"model": f"@pousse:{t}"}, Transform3d={"translation": [x * 1.3, 0, 0]}) for i, (t, x) in enumerate(ARBRES)],
    {"step": 60}, {"warm": 30, "eye": [-9, 2, 22], "look": [-9, 6, 0]},
    film("arbres", 260, cam=cam([0, [-12, 1.9, 34], [-11.7, 9, 0]], [.5, [0, 1.8, 15], [0, 3.6, 0]], [1, [16, 1.9, 34], [16.9, 9, 0]]))]}
P["mer"] = {"root": "tmp", "ops": [
    QUALITE, HEURE(15), outil("sea_create", wind=15, beach=True), {"step": 150}, {"warm": 12, "eye": [45, 5, 0], "look": [0, 1, 0]},
    film("mer_a", 180, cam=cam([0, [17, 2.0, 0], [0, 1.1, -4]], [1, [14, 1.9, 2], [0, 1.1, 3]]))]}
P["voilier"] = {"root": "tmp", "ops": [
    QUALITE, HEURE(15), outil("sea_create", wind=11, size=[6000, 6000]),
    outil("vehicle_design", "car", "/id", name="voilier", text="un voilier de 8 m", position=[0, 0, 0]), {"step": 600},
    {"warm": 12, "eye": [14, 4, 14], "look": [0, 3, 0]},
    film("mer_b", 120, track={"id": "$car", "smooth": .08, "keys": [[0, [-12, 3.4, -13], [0, 3.6, 0]], [1, [-15, 3.0, -9], [0, 3.6, 0]]]})]}

# --- animaux et créatures
PRE = [QUALITE, entite("sol", Model3d={"model": "@plan"}, Material3d={"base_color": [.075, .09, .03, 1], "roughness": .95},
                       Transform3d={"translation": [0, 0, 0], "scale": [3000, 1, 3000]})]
P["cerfs"] = {"ops": PRE + [
        outil("animals_scene", phrase="un troupeau de cerfs à l'orée du bois", hunted=True), HEURE(10),
    {"walker": 2.2, "from": [0, 0, 32]}, {"step": 240},
    film("cerfs", 260, CADRE, herd={"eye": [6, 2.0, 11], "look": [0, 1.3, 0], "smooth": .04})]}
P["nuee"] = {"ops": PRE + [
        outil("animals_scene", phrase="une nuée de dix mille étourneaux au crépuscule"), HEURE(10), {"step": 600},
    film("nuee", 140, cam=cam([0, [2, 2, 84], [14, 35, 0]], [1, [2, 2, 80], [18, 37, 0]]))]}
TEXTES = ["une araignée à huit pattes noire", "un chien à trois pattes roux", "une autruche", "un cheval brun", "un insecte à six pattes vert, lourd devant"]
P["creatures"] = {"root": "tmp", "ops": [
    QUALITE, bloc("sol", [0, -.5, -20], [80, 1, 120], [.30, .33, .24, 1]), HEURE(10),
    *[bloc(f"pierre{i}", [18 * ((i * 37) % 97) / 97 - 9, .03, -26 * ((i * 53) % 97) / 97], [.6 + ((i * 29) % 97) / 97, .1, .3 + .5 * ((i * 43) % 97) / 97], [.45, .43, .38, 1])
      for i in range(50)],
    *[outil("creature_create", f"c{i}", "/id", text=t, minutes=0, position=[1.6 * (i - 2), 0, 2.4 - (i % 2) * 1.5], yaw=0, goal=[1.6 * (i - 2), 0, -60]) for i, t in enumerate(TEXTES)],
    {"step": 150}, film("creatures", 200, CADRE, group={"ids": ["$c0", "$c1", "$c2", "$c3", "$c4"], "eye": [3.7, 1.8, -6.8], "look": [0, .55, 0], "smooth": .06})]}

# --- voitures
for sol, prof, heure in (("snow", .45, 9.5), ("sand", .3, 10)):
    nom = {"snow": "neige", "sand": "sable"}[sol]
    P[nom] = {"root": "demos/piste-essais/assets", "scene": "scenes/piste.sescene", "sans_scripts": True, "ops": [
        QUALITE, HEURE(heure), VOITURE, outil("loose_ground", position=[38, 0, 128], size=[44, 16], depth=prof, soil=sol, cell=.05),
        outil("vehicle_equip", id="$car", engine=True, gearbox="automatic"), {"drive_from": "$car", "deg": -90}, outil("vehicle_drive", id="$car", throttle=1),
        {"until": {"id": "$car", "x": 13}, "most": 900},
        film(nom, 120, CADRE, track={"id": "$car", "smooth": .2, "keys": [[0, [3.8, .8, 3.7], [.2, 0, 0]], [.5, [-.7, 1.6, 5.5], [0, -.1, 0]], [1, [-5.4, 2.5, 2.6], [-.3, -.2, 0]]]})]}
P["choc"] = {"root": "demos/voiture-reference/assets", "scene": "scenes/mur.sescene", "ops": [
    QUALITE, VOITURE, {"slow": 48},
    film("choc", 230, CADRE, slow=True, cam=cam([0, [5.2, 1.5, -8.6], [0, .7, -9.6]], [1, [4.2, 1.35, -10.0], [0, .65, -9.9]]))]}
P["pluie"] = {"root": "demos/piste-essais/assets", "scene": "scenes/piste.sescene", "sans_scripts": True, "ops": [
    QUALITE, VOITURE, outil("make_it_rain", mm_h=30, wait=0, minutes=10, x=0, z=128, thunder=False), {"step": 7200},
    outil("vehicle_equip", id="$car", engine=True, wipers="fast"), {"warm": 6, "eye": [0, 1.5, 126], "look": [0, 1, 128]},
    film("pare_brise", 110, track={"id": "$car", "turn": True, "keys": [[0, [-.36, .66, .30], [-.30, .48, -1.2]], [1, [-.20, .66, .24], [-.10, .48, -1.2]]]})]}
P["rouille"] = {"root": "demos/voiture-reference/assets", "scene": "scenes/acceleration.sescene", "sans_scripts": True, "ops": [
    QUALITE, VOITURE, {"step": 30}, {"warm": 4, "eye": [4, 1, -4], "look": [0, .6, 0]},
    film("rouille", 120, CADRE, track={"id": "$car", "turn": True, "keys": [[0, [3.5, .95, -4.1], [0, 0, -.3]], [1, [1.6, .9, -4.9], [0, 0, -.3]]]},
         events={str(i): [outil("wear_age", id="$car", years=.5, place="coast", shelter="open", pictures=False)] for i in range(10, 100, 2)})]}
COURSE = [{"step": 90}, outil("race_control", action="start"), outil("race_control", action="autopilot", on=True)]
P["coupe"] = {"root": "demos/circuit-cevenne/assets", "scene": "scenes/course.sescene", "ops": [
    QUALITE, VOITURE, {"warm": 40}, *COURSE, {"step": 250},
    film("coupe_a", 130, CADRE, track={"id": "$car", "turn": True, "smooth": 1, "keys": [[0, [3.2, .6, -5.6], [-.4, .3, .8]], [1, [1.4, .8, -6.2], [-1.0, .3, 3]]]}),
    {"step": 1000}, {"warm": 2},
    film("coupe_c", 130, CADRE, track={"id": "$car", "turn": True, "edge": True, "keys": [[0, [9.5, 1.3, -36], [0, .4, 0]], [1, [9.5, 1.3, -36], [0, .4, 0]]]}),
    {"step": 1100}, {"warm": 2},
    film("coupe_b", 330, CADRE, track={"id": "$car", "turn": True, "smooth": 1, "keys": [[0, [-1.2, 1.6, 7.6], [0, .2, -5]], [1, [1.4, 1.4, 7.2], [0, .2, -5]]]})]}
P["break"] = {"root": "demos/piste-essais/assets", "scene": "scenes/piste.sescene", "sans_scripts": True, "ops": [
    QUALITE, VOITURE, outil("vehicle_equip", id="$car", engine=True, gearbox="automatic"), {"drive_from": "$car", "at": [29, .5, 97], "deg": 0, "kmh": 48},
    {"step": 12},
    film("break", 270, CADRE, keep={"id": "$car", "x": 29, "kmh": 48}, track={"id": "$car", "turn": True, "smooth": 1, "keys": [[0, [3.2, 1.0, -5.6], [0, 0, -.2]], [.5, [5.6, 1.5, -.5], [0, 0, -.2]], [1, [3.4, 1.7, 6.0], [0, 0, -.2]]]})]}

# --- effets et personnages
P["feu"] = {"root": "tmp", "ops": [
    QUALITE, entite("sol", Model3d={"model": "@plan", "tint": [.35, .34, .32, 1]}, Transform3d={"translation": [0, 0, 0], "scale": [60, 1, 60]}),
    HEURE(20.6), outil("fire_create", text="feu de camp", settings={"wind": [.3, 0, 0], "soot": .1}, sparks=True),
    *[entite(f"buche{i}", Model3d={"model": "@cylindre"}, Material3d={"base_color": [.09, .05, .03, 1], "roughness": .95},
             Transform3d={"translation": [.17 * math.sin(i * 1.047), .09, .17 * math.cos(i * 1.047)], "rotation": [68, i * 60, 0], "scale": [.1, .6, .1]}) for i in range(6)],
    *[entite(f"pierre{i}", Model3d={"model": "@sphere"}, Material3d={"base_color": [.2, .19, .18, 1], "roughness": .9},
             Transform3d={"translation": [.62 * math.sin(i * .5236), .05, .62 * math.cos(i * .5236)], "rotation": [i * 40, i * 70, 0], "scale": [.28, .2 + .05 * (i % 3), .24]}) for i in range(12)],
    {"step": 120},
    {"warm": 90, "eye": [0, 1, 4.2], "look": [0, 1.2, 0]},
    film("feu", 120, cam=cam([0, [0, .9, 3.9], [0, 1.15, 0]], [1, [.5, 1.1, 3.5], [0, 1.15, 0]]))]}
HERBE, ALICE = [.2, .32, .14, 1], "$alice"
P["caisse"] = {"root": "tmp", "ops": [
    QUALITE, HEURE(10),
    bloc("rive", [-10, -2, 0], [20, 4, 60], HERBE), bloc("fond", [3, -3.75, 0], [6, .5, 60], [.3, .27, .2, 1]), bloc("berge", [21, -2, 0], [30, 4, 60], HERBE),
    bloc("cabane", [10.5, 1, 0], [3, 2, 4], [.5, .42, .34, 1]),
    outil("liquid_surface", position=[3, -.3, 0], size=[6, 60], depth=3.2),
    entite("alice", "alice", Transform3d={"translation": [-2.5, 0, 0], "rotation": [0, -90, 0]}, Model3d={"model": "models/corps_reference.glb"}),
    outil("clothes_dress", id=ALICE, pieces=[{"garment": "tshirt", "color": [.75, .3, .06]}, {"garment": "short", "color": [.05, .09, .2]}]),
    bloc("caisse", [-1.8, .16, 0], [.3, .3, .4], [.5, .33, .16, 1], collider={"density": 280}, RigidBody3d={}),
    {"step": 30}, {"warm": 30, "eye": [-1, 2, 5], "look": [-2, 1, 0]}, outil("hand_lift", id=ALICE, item="$caisse", way="back"), {"step": 480},
    outil("gesture_travel", id=ALICE, to=[[7.5, 0, 0], [10.5, 2, 0]]),
    {"until": {"id": ALICE, "does": "breaststroke"}, "most": 2400}, {"step": 40},
    film("caisse_a", 150, CADRE, track={"id": ALICE, "smooth": .1, "keys": [[0, [2.0, 2.6, 2.2], [.2, 1.75, 0]], [1, [1.4, 2.5, 2.0], [.3, 1.75, 0]]]}),
    {"until": {"id": ALICE, "does": "hoist"}, "most": 3000},
    film("caisse_b", 150, CADRE, track={"id": ALICE, "smooth": .1, "keys": [[0, [-2.2, 1.3, 4.0], [.4, 1.0, 0]], [1, [-1.4, 1.6, 4.2], [.4, .9, 0]]]})]}
TENUES = [(-1.15, 20, "course", [{"garment": "tshirt", "ease": 1.5, "color": [.8, .78, .72]}, {"garment": "short", "color": [.05, .09, .2]}]),
          (0, 0, "course", [{"garment": "robe", "color": [.5, .04, .07]}]),
          (1.15, -20, "course", [{"garment": "tshirt", "color": [.1, .11, .13]}, {"garment": "pantalon", "color": [.1, .08, .06]}, {"garment": "cape", "color": [.25, .02, .03]}])]
P["tenues"] = {"root": "tmp", "ops": PRE + [
    HEURE(10), outil("set_wind", x=5, z=1),
    *[o for i, (x, yaw, clip, pieces) in enumerate(TENUES) for o in (
        entite(f"p{i}", f"p{i}", Transform3d={"translation": [x, 0, 0], "rotation": [0, yaw, 0]}, Model3d={"model": "models/corps_reference.glb"}, Animator={"clip": clip}),
        outil("clothes_dress", id=f"$p{i}", pieces=pieces))],
    {"warm": 60, "eye": [0, 1.3, -5], "look": [0, 1, 0]}, {"step": 60},
    film("tenues", 130, CADRE, cam=cam([0, [1.3, 1.1, -3.6], [0, .95, 0]], [1, [-1.0, 1.2, -3.4], [0, .95, 0]]))]}

if __name__ == "__main__":
    for nom, plan in P.items():
        (ICI / f"{nom}.json").write_text(json.dumps(plan, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf8")
    print(len(P), "scènes,", sum(o.get("frames", 0) for p in P.values() for o in p["ops"]), "images")
