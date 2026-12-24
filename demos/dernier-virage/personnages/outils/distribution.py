"""Fiches des personnages de Dernier Virage : tous inventés.

`taille` (m), `carrure` et `ventre` de 0 à 1, `visage` : réglages de 0 à 1 (0,5 = moyen), voir
`corps.visage`. Ajouter une fiche ici suffit pour créer un personnage.
"""

PERSONNAGES = {
    # Joueur par défaut : l'organisateur du rassemblement.
    "malo": dict(
        taille=1.80, carrure=0.35, peau="#d9a583", yeux="#5d7a86", barbe=0.35, rides=0.15,
        cheveux=("court", "#3b2618"), visage=dict(machoire=0.6, nez=0.5, arcade=0.6),
        haut=("blouson", "#4a2d1c"), dessous="#d6d3cb", bas=("jean", "#2f4460"),
        chaussures=("bottes", "#3a2517", "#1c1a18"),
    ),
    # Mécanicienne.
    "ines": dict(
        femme=True, taille=1.68, carrure=0.2, peau="#b9805a", yeux="#3b2415",
        cheveux=("queue", "#1d1410"), visage=dict(joues=0.6, nez=0.4),
        haut=("combinaison", "#8f2f22", "#e2ddd2"), bas=("combinaison", "#8f2f22"),
        chaussures=("bottes", "#26211d", "#141312"), gants="#2a2a2c",
    ),
    # Pilote de drift.
    "kenzo": dict(
        taille=1.74, carrure=0.1, peau="#c99368", yeux="#2d1c12", barbe=0.0,
        cheveux=("meche", "#15110f"), visage=dict(machoire=0.35, nez=0.35, joues=0.55),
        haut=("sweat", "#26292e", "#d8792e"), motif="virage", bas=("cargo", "#4b4a3c"),
        chaussures=("baskets", "#c9c4b8", "#efece4"), accessoires=[("casque_audio", "#1b1c1f")],
    ),
    # Photographe.
    "lea": dict(
        femme=True, taille=1.71, carrure=0.0, peau="#eabf9f", yeux="#4c6b4a",
        cheveux=("long", "#8a4a22"), visage=dict(levres=0.6, nez=0.45),
        haut=("doudoune", "#2f5d5a"), bas=("slim", "#20242c"),
        chaussures=("baskets", "#7a2f2a", "#efece4"),
    ),
    # Patron de la station-service.
    "bastien": dict(
        taille=1.77, carrure=0.8, ventre=0.9, peau="#cf9a78", yeux="#54452f", barbe=0.95, rides=0.8,
        cheveux=("court", "#8b8279"), visage=dict(machoire=0.8, nez=0.8, joues=0.8, arcade=0.7),
        haut=("chemise", "#9c3227", "#1f1c1b"), bas=("chino", "#5b4a36"),
        chaussures=("bottes", "#5a3a20", "#26201a"), accessoires=[("casquette", "#23382c")],
    ),
    # Copilote.
    "awa": dict(
        femme=True, taille=1.75, carrure=0.15, peau="#6b4430", yeux="#24150d",
        cheveux=("mi-long", "#120d0b"), visage=dict(levres=0.85, joues=0.6, nez=0.55),
        haut=("tshirt", "#e4b23c", "#26292e"), motif="bandes", bas=("jean", "#1f2c40"),
        chaussures=("baskets", "#e6e1d6", "#c9c4b8"),
    ),
    # Collectionneur.
    "henri": dict(
        taille=1.72, carrure=0.1, ventre=0.35, peau="#e0b295", yeux="#5f7688", barbe=0.25, rides=1.0,
        cheveux=("court", "#c3beb6"), visage=dict(machoire=0.4, nez=0.85, joues=0.3, bosse=0.8),
        haut=("gilet", "#6a5a3a", "#d9d4c7"), bas=("chino", "#3b3f46"),
        chaussures=("baskets", "#4a3627", "#d9d2c2"), accessoires=[("lunettes", "#1a1512")],
    ),
    # Habitué des nuits en montagne.
    "tariq": dict(
        taille=1.86, carrure=0.7, peau="#8a5a3c", yeux="#2a1a10", barbe=0.85, rides=0.2,
        cheveux=("court", "#14100e"), visage=dict(machoire=0.75, levres=0.65, arcade=0.6),
        haut=("tshirt", "#2b2d33", "#c9c2b2"), motif="eclair", tatouage=True, bas=("jogging", "#3a3d44"),
        chaussures=("baskets", "#22252b", "#d8d3c6"), accessoires=[("bonnet", "#7a3a2a")],
    ),
}
