"""Réglages du break dans les tables de l'atelier de Dernier Virage : ambiance, plaque, jantes, poste."""

import cartes
import matieres as _matieres
import numpy as np
import roues
from forme_break import NOM
from habitacle import STYLES

ORANGE = (.80, .20, .035)
_matieres.AMBIANCES[NOM] = {
    "interior": (.026, .026, .028), "insert": (.040, .040, .044), "surpiqure": ORANGE,
    "tableau": (.022, .022, .024), "bas": (.030, .030, .032), "ciel": (.16, .16, .165), "moquette": (.022, .022, .024),
    "ceinture": (.020, .020, .021), "deco": "carbone", "accent": (1.0, .32, .05), "chiffres": (.92, .96, 1.0),
    "insert_carte": "tissu", "etrier": (.62, .10, .015), "jante": (.050, .052, .056),
}
cartes.PLAQUES[NOM] = "CEV-048-SW"
roues.MOTIFS[NOM], roues.FACES_CLAIRES[NOM], roues.COUPES[NOM] = "sport", "rim_clair", roues.VIVE
STYLES[NOM] = {
    "moyeu": (-.38, .235, .830), "pente": 1.15, "rayon": .178, "oeil": (-.38, -.36, 1.17), "plancher": .205, "assise": .47,
    "planche": .915, "levre": .475, "vitesse": (240, 40, 10), "regime": (6000, 1000, 250, 4800), "cadran": .056, "ecart": .070,
    "dossier": (.25, .60), "pedales": 3,
}


def ecran_eteint():
    """L'écran central est vivant : le jeu y dessine. Le fichier ne porte qu'un fond sombre."""
    return np.ones((8, 8, 3)) * np.array([.010, .013, .018])


def matieres(m):
    """Matières propres au break, à côté de celles de l'atelier."""
    f = _matieres.matiere
    m["paint"] = f("paint", (.47, .115, .020), .30, .72, coat=1, normal=cartes.image("paillettes_fines", cartes.paillettes()), force=.08, tuile=.07)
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
