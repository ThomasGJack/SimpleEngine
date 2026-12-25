"""Film d'essai routier : le break part propre, passe tous les obstacles, finit crotté et se lave au gué.

Usage : python essai_routier.py CLIENT DOSSIER
Écrit DOSSIER/images.zip (plan_numéro.png, 30 images par seconde). Réglages : voir plateau.py.
La voiture roule vraiment : moteur, suspension, adhérence et saleté sont ceux du jeu.
"""
import math, sys

from plateau import Plateau, glisse, suit, tourne

with Plateau(sys.argv[1], sys.argv[2]) as p:
    arret = {"place": p.depart["position"], "lacet": math.radians(p.depart["heading_deg"])}
    p.plan("a_propre", 3.0, tourne(4.4, .50, 60, 25, [0, .0, -.2]), **arret)
    # Ville : dos-d'âne à 78 m, coussins à 38 m et 22 m.
    p.plan("b_dos_d_ane", 3.2, suit([-86.2, .45, 72.5]), 26, [-90, .5, 88], elan=6, monde=True)
    p.plan("c_suspension", 2.4, glisse([1.75, -.05, -2.3], [1.65, -.08, -1.9], [.82, -.14, -1.3], [.82, -.12, -1.3]), 26, [-90, .5, 45], elan=8)
    p.plan("d_bosses", 3.0, glisse([.6, .35, -5.6], [-.8, .30, -5.2], [0, -.05, -1], [0, -.05, -1]), 17, [-70, .5, 82])
    p.plan("e_paves", 2.8, glisse([3.4, .10, -2.6], [3.2, .05, .6], [.2, -.05, -.6], [.2, -.05, -.2]), 42, [-50, .5, 90])
    p.plan("f_saut", 2.6, suit([-22.8, .45, 49]), 52, [-28, .5, 86], elan=26, monde=True)
    # Terre, bourbier, vagues : la saleté monte.
    p.plan("g_terre", 2.8, tourne(5.2, .75, 205, 150, [0, .0, .2]), 48, [29, .5, 97], elan=10)
    p.plan("h_boue", 3.6, suit([32.6, .30, 24], -.1), 34, [29, .4, 53], elan=8, monde=True)
    p.plan("i_roue_boue", 2.4, glisse([1.75, .05, .1], [1.65, .0, -.3], [.82, -.16, -1.35], [.82, -.16, -1.35]), 30, [29, .4, 56], elan=12)
    p.plan("j_vagues", 3.0, glisse([4.2, .25, -1.8], [4.0, .15, .8], [0, -.05, -.2], [0, -.05, 0]), 30, [29, .5, 6], elan=4)
    p.plan("k_conducteur", 3.0, glisse([-.38, .62, .34], [-.38, .62, .34], [-.30, .40, -1.0], [-.30, .40, -1.0]), 38, [29, .5, -8], elan=8, plus=.8)
    p.plan("l_crottee", 3.0, tourne(4.4, .45, 70, 28, [0, -.05, -.2]), place=[29, .5, -81])
    p.plan("m_gue", 3.8, suit([20.4, .35, 34], -.1), 36, [16, .4, 68], elan=10, monde=True)
    p.plan("n_lavee", 2.6, tourne(4.8, .6, 215, 160, [0, .0, .3]), 40, [16, .5, 14], elan=4)
