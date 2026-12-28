"""Réglages du break dans les tables de l'atelier de Dernier Virage : ambiance, plaque, jantes, poste."""

import cartes
import matieres as _matieres
import numpy as np
import roues
import sellerie_break
from forme_break import NOM
from habitacle import STYLES

ORANGE = (.80, .20, .035)
_matieres.AMBIANCES[NOM] = {
    "interior": (.098, .090, .081), "insert": (.125, .115, .103), "surpiqure": ORANGE,
    "tableau": (.078, .072, .066), "bas": (.108, .099, .089), "ciel": (.52, .51, .49), "moquette": (.150, .145, .138),
    "ceinture": (.026, .026, .027), "deco": "alu", "accent": (1.0, .32, .05), "chiffres": (.92, .96, 1.0),
    "insert_carte": "tissu", "etrier": (.62, .10, .015), "jante": (.050, .052, .056),
}
cartes.PLAQUES[NOM] = "CEV-048-SW"
roues.MOTIFS[NOM], roues.FACES_CLAIRES[NOM], roues.COUPES[NOM] = "sport", "rim_clair", roues.VIVE
STYLES[NOM] = {
    "moyeu": (-.38, .235, .830), "pente": 1.15, "rayon": .178, "oeil": (-.38, -.36, 1.17), "plancher": .205, "assise": .47,
    "planche": .915, "levre": .475, "vitesse": (240, 40, 10), "regime": (6000, 1000, 250, 4800), "cadran": .056, "ecart": .070,
    "dossier": (.25, .60), "pedales": 3, "afficheur": True,
}


def ecran_eteint():
    """L'écran central est vivant : le jeu y dessine. Le fichier ne porte qu'un fond sombre."""
    return np.ones((8, 8, 3)) * np.array([.010, .013, .018])


def paillettes():
    """Vernis métallisé : chaque paillette penche au hasard, une sur huit nettement plus que les autres."""
    rng = np.random.default_rng(48)
    a, k = rng.random((512, 512)) * 2 * np.pi, np.abs(rng.normal(0, .10, (512, 512)))
    k[rng.random((512, 512)) < .12] *= 3.5
    n = np.dstack([np.cos(a) * k, np.sin(a) * k, np.ones_like(k)])
    return n / np.linalg.norm(n, axis=2, keepdims=True) * .5 + .5


def matieres(m):
    """Matières propres au break, à côté de celles de l'atelier."""
    f = _matieres.matiere
    # Le vernis porte les reflets nets ; dessous, les paillettes étalent la lumière. Une base trop lisse
    # doublerait chaque reflet d'un second bord, haché par les paillettes.
    m["paint"] = f("paint", (.60, .155, .030), .40, .92, coat=1, normal=cartes.image("paillettes_fines", paillettes()), force=.22, tuile=.09)
    im = cartes.image
    cuir, matelas = im("cuir_fin", sellerie_break.carte_cuir()), im("matelas_cretes", sellerie_break.carte_matelas())
    a = _matieres.AMBIANCES[NOM]
    m["seat"] = f("interior", a["interior"], .44, normal=cuir, force=.55, tuile=.085)
    m["tableau"] = f("interior_tableau", a["tableau"], .58, normal=cuir, force=.60, tuile=.085)
    m["bas"] = f("interior_bas", a["bas"], .55, normal=cuir, force=.50, tuile=.085)
    m["insert"] = f("interior_insert", a["insert"], .82, normal=matelas, force=.85, tuile=.13)
    m["perfore"] = f("interior_perfore", a["interior"], .50, normal=im("cuir_perfore", sellerie_break.carte_perfore()), force=.8, tuile=.034)
    m["deco"] = f("alu_brosse", (.115, .115, .120), .38, 1, normal=im("alu_relief", cartes.alu()), force=.16, tuile=.08)
    m["surpiqure"] = f("interior_surpiqure", (.95, .30, .06), .55)
    # Fond des jours de tôle : la teinte de la caisse à l'ombre. Un noir pur se hacherait en pointillés de loin.
    m["jour"] = f("jour_de_tole", (.075, .018, .005), .95)
    m["chiffre_mat"] = f("etrier_nom", (.80, .80, .78), .45)
    m["fonte"] = f("fonte", (.115, .112, .108), .62, .75)
    m["alu"] = f("alu_coule", (.46, .46, .47), .44, .95)
    m["acier"] = f("acier_poli", (.56, .56, .57), .20, 1)
    m["laiton"] = f("bronze", (.46, .30, .11), .30, 1)
    m["caoutchouc"] = f("rubber_durite", (.014, .014, .015), .70)
    m["ressort"] = f("ressort", (.55, .12, .02), .35, .2, coat=1)
    m["noir_epoxy"] = f("epoxy_noir", (.018, .018, .020), .42, .1)
    m["inox"] = f("inox", (.50, .49, .47), .26, 1)
    m["bleu"] = f("plastic_bleu", (.02, .10, .42), .35)
    m["jaune"] = f("plastic_jaune", (.72, .42, .02), .4)
    m["dessous"] = f("sous_caisse", (.085, .086, .090), .72)
    m["ecran_noir"] = f("dalle", (.004, .004, .005), .08, coat=1)
