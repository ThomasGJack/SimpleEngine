"""Écrit les huit scènes d'essai et leur écran : `python3 scenes.py`, sans module en plus."""

import json
import math
from pathlib import Path

ASSETS = Path(__file__).resolve().parent / "assets"
FICHE = json.loads((ASSETS / "berline.json").read_text(encoding="utf-8"))
BOSSE = (.8, .11)  # longueur et hauteur (m) : se_vehicle::real::reference::BUMP

ESSAIS = {
    "acceleration": ("Accélérer, changer de vitesse", "Pleins gaz depuis l'arrêt, tangage réel, sans exagération"),
    "freinage": ("Freiner jusqu'à l'arrêt", "Pédale à fond depuis 100 km/h, un seul rebond"),
    "braquage": ("Braquage à basse vitesse", "Géométrie d'Ackermann vue de dessus"),
    "virages": ("Virages enchaînés à 54 km/h", "Roulis, dérive des pneus, transfert de charge"),
    "dos_dane": ("Suspension sur dos-d'âne", "Ralenti ×2, caisse transparente"),
    "mur": ("Mur à 50 km/h", "Ralenti ×20, comparé à de vrais essais de choc"),
    "poteau": ("Poteau de face à 40 km/h", "Ralenti ×20, tube d'acier de 254 mm"),
    "poteau_lateral": ("Poteau latéral à 32 km/h", "Ralenti ×20, contre la portière, à 75°"),
}
CHOCS = ("mur", "poteau", "poteau_lateral")
POINTS = 60  # barres de la courbe : une tous les 2 ms
LIGNES = {
    "acceleration": [("Vitesse", "vitesse", "km/h"), ("Régime", "regime", "tr/min"), ("Rapport", "rapport", ""), ("Accél.", "long", "g"), ("Tangage", "tangage", "°")],
    "freinage": [("Vitesse", "vitesse", "km/h"), ("Accél.", "long", "g"), ("Tangage", "tangage", "°")],
    "braquage": [("Roue intér.", "interieure", "°"), ("Roue extér.", "exterieure", "°"), ("Rayon", "rayon", "m")],
    "virages": [("Accél. lat.", "lateral", "g"), ("Roulis", "roulis", "°"), ("Dérive av.", "derive_av", "°"), ("Dérive ar.", "derive_ar", "°"), ("Lacet", "lacet", "°/s")],
    "dos_dane": [("Course av. dr.", "course_fr", "mm"), ("Course ar. dr.", "course_rr", "mm"), ("Vitesse", "vitesse", "km/h")],
}
FOND = [.345, .385, .385, 1]  # le même que dans shaders/sol.wgsl
ENCRE, GRIS, CARTE = "#101416", "#3a4043", "#f1f2ef@0.92"


def fixe(nom, demi, place):
    return {"Name": nom, "Transform3d": {"translation": place}, "RigidBody3d": {"kind": "fixed"},
            "Collider3d": {"layer": "terrain", "shape": {"box": {"half_extents": demi}}}}


def bosse(nom, modele, x0, x1, z):
    long, haut = BOSSE
    n = 32
    points = [[x, round(haut * .5 * (1 - math.cos(2 * math.pi * k / n)), 5), round(long * (k / n - .5), 4)] for x in (x0, x1) for k in range(n + 1)]
    faces = []
    for k in range(n):
        a, b = k, n + 1 + k
        faces += [[a, a + 1, b + 1], [a, b + 1, b]]
    return {"Name": nom, "Transform3d": {"translation": [0, 0, z]}, "Model3d": {"model": f"models/{modele}.glb"}, "RigidBody3d": {"kind": "fixed"},
            "Collider3d": {"layer": "terrain", "shape": {"mesh": {"vertices": points, "triangles": faces}}}}


def scene(essai):
    out = [
        {"Name": "Ciel", "Environment": {"time_of_day": 10.5, "day_length": 0, "weather": "clear", "season": "summer", "wind": [0, 0], "gusts": 0}},
        {"Name": "Sol", "Transform3d": {"translation": [0, 0, 0]}, "Model3d": {"model": "models/sol.glb"},
         "Material3d": {"roughness": .85, "shader": "shaders/sol.wgsl"}},
        {"Name": "Horizon", "Transform3d": {"translation": [0, 0, 0]}, "Model3d": {"model": "models/horizon.glb"},
         "Material3d": {"shading": "unlit", "base_color": FOND}},
        fixe("Sol dur", [1200, 1, 1200], [0, -1, 0]),
        {"Name": "Berline", "Transform3d": {"translation": [0, .5, 0]}, "Model3d": {"model": "models/berline.glb"},
         "Vehicle": {"type_name": "berline", "seats": 5, "params": {"real_car": FICHE}},
         "VehicleState": {"position": [0, .5, 0], "velocity": [0, 0, 0]}, "Seats": {"occupants": [None] * 5}, "VehicleEquipment": {}},
        {"Name": "Caméra", "Transform3d": {"translation": [6, 1, 0]}, "Camera3d": {"fov": 35, "near": .05, "far": 1500}},
        {"Name": "Jeu", "Data": {"essai": essai}, "Script": {"path": "scripts/essai.luau"}},
    ]
    if essai == "dos_dane":
        out += [bosse("Dos-d'âne", "dos_dane", -1.5, 1.5, -12), bosse("Bosse à droite", "bosse_droite", .25, 1.5, -30)]
    if essai in CHOCS:
        beton = {"base_color": [.62, .61, .58, 1], "roughness": .9}
        acier = {"base_color": [.93, .55, .08, 1], "roughness": .45, "metallic": .3}
        fixe_par = {"RigidBody3d": {"kind": "fixed"}}
        if essai == "mur":
            out.append({"Name": "Mur", "Transform3d": {"translation": [0, 1, -12], "scale": [5, 2, 1.2]}, "Model3d": {"model": "@cube"}, "Material3d": beton, **fixe_par,
                        "Collider3d": {"layer": "building", "shape": {"box": {"half_extents": [.5, .5, .5]}}}})
        else:
            place = [0, 1.25, -12] if essai == "poteau" else [-1.7, 1.25, -.35]
            out.append({"Name": "Poteau", "Transform3d": {"translation": place, "scale": [.254, 2.5, .254]}, "Model3d": {"model": "@cylindre"}, "Material3d": acier, **fixe_par,
                        "Collider3d": {"layer": "building", "shape": {"cylinder": {"half_height": .5, "radius": .5}}}})
    if essai == "virages":
        for k in range(8):
            for s in (-1, 1):
                out.append({"Name": "Cône", "Transform3d": {"translation": [s * 3.4 - 1.2 * k * k * .35, 0, -8 - 6 * k]}, "Model3d": {"model": "models/cone.glb"}})
    entities = [{"id": k + 1, "components": c} for k, c in enumerate(out)]
    return {"version": 1, "entities": entities}


def texte(t, size, color=ENCRE, **reste):
    return {"type": "text", "text": t, "size": size, "color": color, **reste}


def rang(*children, **reste):
    return {"type": "panel", "direction": "row", "align": "center", "gap": 6, **reste, "children": list(children)}


def roue(i):
    """Charge d'une roue : barre rouge si elle est surchargée, bleue si elle est allégée."""
    barres = [{"type": "bar", "bind": f"Jeu.Data.charge_{i}", "max": 7000, "width": 74, "height": 12, "color": c, "visible_if": f"Jeu.Data.etat_{i} == {e}"}
              for e, c in (("lourde", "#d9430d"), ("normale", "#33393c"), ("legere", "#2f6fb5"))]
    return {"type": "panel", "gap": 4, "align": "center", "width": 78, "children": [*barres, texte("{}", 20, bind=f"Jeu.Data.charge_{i}")]}


def ecran_choc(essai):
    """La boîte noire : chiffres du choc et courbe de décélération qui se dessine."""
    titre, sous = ESSAIS[essai]
    carte = {"absolute": True, "background": CARTE, "radius": 6}
    lignes = [rang(texte(nom, 20, GRIS, width=168), {"type": "panel", "direction": "row", "align": "center", "justify": "end", "gap": 5, "width": 150, "children": [
                  texte("[b]{}[/b]", 28, rich=True, bind=f"Jeu.Data.{cle}"), *([texte(unite, 18, GRIS)] if unite else [])]})
              for nom, cle, unite in (("Vitesse du choc", "choc_vitesse", "km/h"), ("Décélération", "choc_pic", "g"), ("atteinte après", "choc_instant", "ms"),
                                      ("Durée du choc", "choc_duree", "ms"), ("Tôle enfoncée", "choc_creux", "cm"), ("Rebond", "choc_rebond", "%"))]
    barres = [{"type": "bar", "bind": f"Jeu.Data.g_{i}", "max": 50, "width": 5, "height": 150, "color": "#d9430d"} for i in range(POINTS)]
    return {"version": 1, "name": essai, "hud": True, "overlay": True, "root": {"type": "panel", "children": [
        {"type": "panel", **carte, "left": 36, "top": 30, "padding": [10, 18, 12, 18], "gap": 4, "children": [texte(f"[b]{titre}[/b]", 36, rich=True), texte(sous, 21, GRIS)]},
        {"type": "panel", **carte, "right": 36, "top": 30, "padding": [12, 14, 12, 16], "gap": 8, "children": lignes},
        {"type": "panel", **carte, "right": 36, "bottom": 28, "padding": [10, 14, 12, 14], "gap": 8, "children": [
            texte("Décélération : 50 g en haut, 120 ms de gauche à droite", 18, GRIS), {"type": "panel", "direction": "row", "gap": 1, "children": barres}]},
        {"type": "panel", **carte, "left": 36, "bottom": 28, "padding": [10, 18, 10, 18], "children": [texte("{}", 23, bind="Jeu.Data.phrase")]},
        {"type": "panel", **carte, "left": 36, "bottom": 84, "padding": [8, 18, 8, 18], "visible_if": "Jeu.Data.aide", "children": [
            texte("1 à 8 : essais   R : recommencer   V : ralenti   Z Q S D : prendre le volant   Tab : cacher", 14, GRIS)]},
    ]}}


def ecran(essai):
    if essai in CHOCS:
        return ecran_choc(essai)
    titre, sous = ESSAIS[essai]
    lignes = [rang(texte(nom, 21, GRIS, width=122), {"type": "panel", "direction": "row", "align": "center", "justify": "end", "gap": 5, "width": 150, "children": [
                  texte("[b]{}[/b]", 30, rich=True, bind=f"Jeu.Data.{cle}"), *([texte(unite, 18, GRIS)] if unite else [])]})
              for nom, cle, unite in LIGNES[essai]]
    caisse = {"type": "panel", "width": 34, "height": 104, "radius": 12, "background": "#33393c@0.25", "children": []}
    carte = {"absolute": True, "background": CARTE, "radius": 6}
    return {"version": 1, "name": essai, "hud": True, "overlay": True, "root": {"type": "panel", "children": [
        {"type": "panel", **carte, "left": 36, "top": 30, "padding": [10, 18, 12, 18], "gap": 4, "children": [texte(f"[b]{titre}[/b]", 36, rich=True), texte(sous, 21, GRIS)]},
        {"type": "panel", **carte, "right": 36, "top": 30, "padding": [12, 12, 12, 16], "gap": 8, "children": lignes},
        {"type": "panel", **carte, "right": 36, "bottom": 28, "padding": [10, 14, 12, 14], "gap": 8, "children": [
            texte("Charge par roue (N)", 20, GRIS),
            rang({"type": "panel", "gap": 22, "children": [roue("fl"), roue("rl")]}, caisse, {"type": "panel", "gap": 22, "children": [roue("fr"), roue("rr")]}, gap=8)]},
        {"type": "panel", **carte, "left": 36, "bottom": 28, "padding": [10, 18, 10, 18], "children": [texte("{}", 23, bind="Jeu.Data.phrase")]},
        {"type": "panel", **carte, "left": 36, "bottom": 84, "padding": [8, 18, 8, 18], "visible_if": "Jeu.Data.aide", "children": [
            texte("1 à 8 : essais   R : recommencer   V : ralenti   X : transparence   F4 : flèches   Z Q S D : prendre le volant   Tab : cacher", 14, GRIS)]},
    ]}}


if __name__ == "__main__":
    for essai in ESSAIS:
        (ASSETS / "scenes" / f"{essai}.sescene").write_text(json.dumps(scene(essai), ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        (ASSETS / "ui" / f"{essai}.seui").write_text(json.dumps(ecran(essai), ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
