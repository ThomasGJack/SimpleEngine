"""Matières des voitures : une par rôle, avec les noms que le moteur connaît.

Le moteur lit couleur, relief, rugosité, métal, émission et vernis. `tuile` est la taille en
mètres d'une carte répétée ; 0 : pas de carte, UV nulles.
"""

import bpy
import cartes

# Trois ambiances : couleurs linéaires.
AMBIANCES = {
    "orvane": {
        "interior": (.036, .036, .039), "insert": (.058, .058, .063), "surpiqure": (.62, .02, .022),
        "tableau": (.030, .030, .033), "bas": (.040, .040, .044), "ciel": (.060, .060, .066), "moquette": (.030, .030, .034),
        "ceinture": (.45, .015, .018), "deco": "carbone", "accent": (1.0, .10, .07), "chiffres": (.95, .97, 1.0),
        "insert_carte": "velours", "etrier": (.72, .56, .05), "jante": (.055, .057, .062),
    },
    "molosse": {
        "interior": (.30, .115, .040), "insert": (.27, .10, .035), "surpiqure": (.78, .62, .42),
        "tableau": (.020, .019, .018), "bas": (.27, .10, .036), "ciel": (.075, .070, .064), "moquette": (.030, .024, .020),
        "ceinture": (.03, .028, .026), "deco": "alu", "accent": (1.0, .42, .06), "chiffres": (1.0, .80, .52),
        "insert_carte": "cuir", "etrier": (.045, .045, .048), "jante": (.52, .53, .55),
    },
    "lisiere": {
        "interior": (.42, .39, .345), "insert": (.33, .32, .30), "surpiqure": (.16, .20, .19),
        "tableau": (.045, .055, .058), "bas": (.36, .335, .30), "ciel": (.52, .505, .47), "moquette": (.085, .080, .074),
        "ceinture": (.12, .115, .105), "deco": "bois", "accent": (.16, .85, .78), "chiffres": (.86, .97, 1.0),
        "insert_carte": "tissu", "etrier": (.32, .33, .34), "jante": (.40, .41, .43),
    },
}


def matiere(label, color, rough, metal=0.0, alpha=1.0, glow=None, coat=0.0, normal=None, force=1.0, carte=None, tuile=0.0,
            glow_map=None):
    m = bpy.data.materials.new(label)
    m.use_nodes = True
    nt = m.node_tree
    b = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    i = b.inputs
    i["Base Color"].default_value = (*color, 1)
    i["Roughness"].default_value = rough
    i["Metallic"].default_value = metal
    i["Alpha"].default_value = alpha
    if alpha < 1:
        m.surface_render_method = "BLENDED"
    if coat:
        i["Coat Weight"].default_value = coat
        i["Coat Roughness"].default_value = .03
    if glow:
        i["Emission Color"].default_value = (*glow, 1)
        i["Emission Strength"].default_value = 1

    def tex(im):
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = im
        return t.outputs[0]

    if carte:
        nt.links.new(tex(carte), i["Base Color"])
    if normal:
        n = nt.nodes.new("ShaderNodeNormalMap")
        n.inputs[0].default_value = force
        nt.links.new(tex(normal), n.inputs[1])
        nt.links.new(n.outputs[0], i["Normal"])
    if glow_map:
        nt.links.new(tex(glow_map), i["Emission Color"])
        i["Emission Strength"].default_value = 1
    m["tuile"] = tuile
    return m


def creer(name, paint, relief_pneu, plaque, ecran):
    """Toutes les matières d'une voiture, par rôle."""
    a = AMBIANCES[name]
    im = cartes.image
    cuir, grain = im("cuir_relief", cartes.cuir()), im("grain_relief", cartes.grain())
    velours = im("velours_relief", cartes.velours())
    insert = {"velours": velours, "cuir": cuir}.get(a["insert_carte"]) or im("tissu_relief", cartes.tissu())
    m = matiere
    if a["deco"] == "carbone":
        color, bump = cartes.carbone()
        deco = m("carbone", (.02, .02, .02), .32, 0, coat=1, carte=im("carbone", color, True),
                 normal=im("carbone_relief", bump), force=.45, tuile=.034)
    elif a["deco"] == "bois":
        color, bump = cartes.bois()
        deco = m("bois", (.2, .1, .05), .45, 0, carte=im("bois", color, True), normal=im("bois_relief", bump), force=.5, tuile=.30)
    else:
        deco = m("alu_brosse", (.60, .60, .61), .34, 1, normal=im("alu_relief", cartes.alu()), force=.14, tuile=.08)
    return {
        "paint": m("paint", paint, .36, .5, coat=1, normal=im("paillettes_relief", cartes.paillettes()), force=.10, tuile=.09),
        "glass": m("glass", (.010, .014, .014), .02, 0, .24),
        "glass_noir": m("glass_sombre", (.006, .008, .009), .03, 0, .62),
        "verre": m("glass_optique", (.10, .11, .12), .02, 0, .08),
        "verre_rouge": m("glass_rouge", (.22, .004, .006), .04, 0, .55),
        "verre_fume": m("glass_fume", (.05, .003, .004), .04, 0, .60),
        "trim": m("plastic", (.017, .017, .018), .55, normal=grain, force=.7, tuile=.05),
        "laque": m("plastic_laque", (.006, .006, .007), .10),
        "joint": m("rubber_joint", (.010, .010, .010), .75),
        "well": m("passage_de_roue", (.006, .006, .006), .95),
        "chrome": m("chrome", (.72, .73, .75), .08, 1),
        "miroir": m("miroir", (.86, .87, .88), .015, 1),
        "metal": m("metal_usine", (.38, .38, .39), .36, 1),
        "sombre": m("metal_sombre", (.05, .05, .053), .38, .8),
        "reflecteur": m("reflecteur", (.80, .81, .83), .12, 1),
        "optique": m("optique", (.012, .013, .015), .22, .2),
        "lamp": m("light_front", (.34, .36, .39), .08, .4, 1, (.90, .95, 1)),
        "lentille": m("light_front_lentille", (.035, .040, .048), .03, 0, 1, (.95, .97, 1), coat=1),
        "tail": m("light_rear", (.13, .003, .004), .18, 0, 1, (1, .020, .012)),
        "catadioptre": m("catadioptre", (.30, .006, .008), .12),
        "ambre": m("light_indicator", (.42, .15, .02), .18, 0, 1, (1, .30, .012)),
        "recul": m("light_reverse", (.62, .63, .64), .14, 0, 1, (1, .97, .90)),
        "seat": m("interior", a["interior"], .46, normal=cuir, force=.55, tuile=.045),
        "insert": m("interior_insert", a["insert"], .80 if a["insert_carte"] != "cuir" else .5, normal=insert,
                    force=.9, tuile=.045 if a["insert_carte"] == "cuir" else .05),
        "surpiqure": m("interior_surpiqure", a["surpiqure"], .7),
        "tableau": m("interior_tableau", a["tableau"], .60, normal=cuir, force=.5, tuile=.045),
        "bas": m("interior_bas", a["bas"], .55, normal=cuir, force=.5, tuile=.045),
        "ciel": m("interior_ciel", a["ciel"], .95, normal=velours, force=.6, tuile=.10),
        "moquette": m("interior_moquette", a["moquette"], 1, normal=velours, force=1.0, tuile=.07),
        "ceinture": m("interior_ceinture", a["ceinture"], .65),
        "deco": deco,
        "satin": m("metal_satine", (.55, .55, .56), .28, 1),
        "cadran": m("cadran_fond", (.008, .008, .009), .45),
        "chiffre": m("cadran_blanc", tuple(.5 * c for c in a["chiffres"]), .5, glow=a["chiffres"]),
        "accent": m("cadran_accent", tuple(.4 * c for c in a["accent"]), .5, glow=a["accent"]),
        "rouge_mat": m("bouton_rouge", (.45, .015, .015), .4),
        "verre_lampe": m("plafonnier", (.70, .70, .68), .35),
        "rouge": m("cadran_rouge", (.4, .01, .01), .5, glow=(1, .03, .02)),
        "ecran": m("ecran", (.004, .004, .005), .08, glow=(1, 1, 1), glow_map=ecran),
        "plate": m("plaque", (.75, .75, .72), .40, carte=plaque),
        "tyre": m("rubber", (.016, .016, .017), .86, normal=relief_pneu, force=1.0),
        "rim": m("jante", a["jante"], .26, .9, coat=1),
        "rim_clair": m("jante_usinee", (.62, .63, .65), .18, 1),
        "disc": m("disque", (.42, .41, .40), .30, 1),
        "caliper": m("etrier", a["etrier"], .30, .1, coat=1),
    }
