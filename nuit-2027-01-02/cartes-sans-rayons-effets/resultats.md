# Cartes sans rayons : ce que coûte chaque effet en moyen

État : terminé. Médiane des passages valides, passage 0 (shaders) exclu.

| Mesure | Chiffre | Médiane | Min à max | Passages | Écart |
|---|---|---|---|---|---|
| lac-tout | carte graphique (ms) | 13.32 | 13.32 à 13.32 | 1 |  |
| lac-tout | processeur (ms) | 3.03 | 3.03 à 3.03 | 1 |  |
| lac-tout | scène (ms) | 5.015 | 5.015 à 5.015 | 1 |  |
| lac-tout | Lueur (ms) | 0.9735 | 0.9735 à 0.9735 | 1 |  |
| lac-tout | sonde de reflets (ms) | 0.347 | 0.347 à 0.347 | 1 |  |
| lac-tout | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-tout | ombres (ms) | 1.235 | 1.235 à 1.235 | 1 |  |
| lac-tout | nuages (ms) | 3.119 | 3.119 à 3.119 | 1 |  |
| lac-tout | éclairage écran (ms) | 0.119 | 0.119 à 0.119 | 1 |  |
| lac-tout | exposition et bloom (ms) | 0.067 | 0.067 à 0.067 | 1 |  |
| lac-tout | composition (ms) | 0.082 | 0.082 à 0.082 | 1 |  |
| lac-tout | brouillard (ms) | 0.119 | 0.119 à 0.119 | 1 |  |
| lac-tout | passe tardive (ms) | 0.022 | 0.022 à 0.022 | 1 |  |
| lac-tout | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 |  |
| lac-tout | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 |  |
| lac-sans-shadows | carte graphique (ms) | 12.05 | 12.05 à 12.05 | 1 | -9.5 % contre lac-tout |
| lac-sans-shadows | processeur (ms) | 2.6 | 2.6 à 2.6 | 1 | -14.2 % contre lac-tout |
| lac-sans-shadows | scène (ms) | 4.872 | 4.872 à 4.872 | 1 | -2.9 % contre lac-tout |
| lac-sans-shadows | Lueur (ms) | 0.9815 | 0.9815 à 0.9815 | 1 | +0.8 % contre lac-tout |
| lac-sans-shadows | sonde de reflets (ms) | 0.315 | 0.315 à 0.315 | 1 | -9.2 % contre lac-tout |
| lac-sans-shadows | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-shadows | ombres (ms) | 0.001 | 0.001 à 0.001 | 1 | -99.9 % contre lac-tout |
| lac-sans-shadows | nuages (ms) | 3.161 | 3.161 à 3.161 | 1 | +1.3 % contre lac-tout |
| lac-sans-shadows | éclairage écran (ms) | 0.181 | 0.181 à 0.181 | 1 | +52.1 % contre lac-tout |
| lac-sans-shadows | exposition et bloom (ms) | 0.066 | 0.066 à 0.066 | 1 | -1.5 % contre lac-tout |
| lac-sans-shadows | composition (ms) | 0.086 | 0.086 à 0.086 | 1 | +4.9 % contre lac-tout |
| lac-sans-shadows | brouillard (ms) | 0.123 | 0.123 à 0.123 | 1 | +3.4 % contre lac-tout |
| lac-sans-shadows | passe tardive (ms) | 0.022 | 0.022 à 0.022 | 1 | +0.0 % contre lac-tout |
| lac-sans-shadows | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-shadows | ombre des nuages (ms) | 0.026 | 0.026 à 0.026 | 1 | +8.3 % contre lac-tout |
| lac-sans-lueur | carte graphique (ms) | 12.93 | 12.93 à 12.93 | 1 | -2.9 % contre lac-tout |
| lac-sans-lueur | processeur (ms) | 2.82 | 2.82 à 2.82 | 1 | -6.9 % contre lac-tout |
| lac-sans-lueur | scène (ms) | 4.991 | 4.991 à 4.991 | 1 | -0.5 % contre lac-tout |
| lac-sans-lueur | Lueur (ms) | 0.001 | 0.001 à 0.001 | 1 | -99.9 % contre lac-tout |
| lac-sans-lueur | sonde de reflets (ms) | 0.358 | 0.358 à 0.358 | 1 | +3.2 % contre lac-tout |
| lac-sans-lueur | sondes GI (ms) | 1.589 | 1.589 à 1.589 | 1 |  |
| lac-sans-lueur | ombres (ms) | 1.227 | 1.227 à 1.227 | 1 | -0.6 % contre lac-tout |
| lac-sans-lueur | nuages (ms) | 3.107 | 3.107 à 3.107 | 1 | -0.4 % contre lac-tout |
| lac-sans-lueur | éclairage écran (ms) | 0.121 | 0.121 à 0.121 | 1 | +1.7 % contre lac-tout |
| lac-sans-lueur | exposition et bloom (ms) | 0.071 | 0.071 à 0.071 | 1 | +6.0 % contre lac-tout |
| lac-sans-lueur | composition (ms) | 0.08 | 0.08 à 0.08 | 1 | -2.4 % contre lac-tout |
| lac-sans-lueur | brouillard (ms) | 0.118 | 0.118 à 0.118 | 1 | -0.8 % contre lac-tout |
| lac-sans-lueur | passe tardive (ms) | 0.023 | 0.023 à 0.023 | 1 | +4.5 % contre lac-tout |
| lac-sans-lueur | Maille (ms) | 0 | 0 à 0 | 1 | -100.0 % contre lac-tout |
| lac-sans-lueur | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 | +0.0 % contre lac-tout |
| lac-sans-gi | carte graphique (ms) | 13.3 | 13.3 à 13.3 | 1 | -0.2 % contre lac-tout |
| lac-sans-gi | processeur (ms) | 2.99 | 2.99 à 2.99 | 1 | -1.3 % contre lac-tout |
| lac-sans-gi | scène (ms) | 5.009 | 5.009 à 5.009 | 1 | -0.1 % contre lac-tout |
| lac-sans-gi | Lueur (ms) | 0.9695 | 0.9695 à 0.9695 | 1 | -0.4 % contre lac-tout |
| lac-sans-gi | sonde de reflets (ms) | 0.351 | 0.351 à 0.351 | 1 | +1.2 % contre lac-tout |
| lac-sans-gi | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-gi | ombres (ms) | 1.22 | 1.22 à 1.22 | 1 | -1.2 % contre lac-tout |
| lac-sans-gi | nuages (ms) | 3.118 | 3.118 à 3.118 | 1 | -0.0 % contre lac-tout |
| lac-sans-gi | éclairage écran (ms) | 0.121 | 0.121 à 0.121 | 1 | +1.7 % contre lac-tout |
| lac-sans-gi | exposition et bloom (ms) | 0.067 | 0.067 à 0.067 | 1 | +0.0 % contre lac-tout |
| lac-sans-gi | composition (ms) | 0.082 | 0.082 à 0.082 | 1 | +0.0 % contre lac-tout |
| lac-sans-gi | brouillard (ms) | 0.119 | 0.119 à 0.119 | 1 | +0.0 % contre lac-tout |
| lac-sans-gi | passe tardive (ms) | 0.024 | 0.024 à 0.024 | 1 | +9.1 % contre lac-tout |
| lac-sans-gi | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-gi | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 | +0.0 % contre lac-tout |
| lac-sans-reflections | carte graphique (ms) | 12.89 | 12.89 à 12.89 | 1 | -3.2 % contre lac-tout |
| lac-sans-reflections | processeur (ms) | 2.74 | 2.74 à 2.74 | 1 | -9.6 % contre lac-tout |
| lac-sans-reflections | scène (ms) | 4.925 | 4.925 à 4.925 | 1 | -1.8 % contre lac-tout |
| lac-sans-reflections | Lueur (ms) | 0.9815 | 0.9815 à 0.9815 | 1 | +0.8 % contre lac-tout |
| lac-sans-reflections | sonde de reflets (ms) | 0 | 0 à 0 | 1 | -100.0 % contre lac-tout |
| lac-sans-reflections | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-reflections | ombres (ms) | 1.221 | 1.221 à 1.221 | 1 | -1.1 % contre lac-tout |
| lac-sans-reflections | nuages (ms) | 3.132 | 3.132 à 3.132 | 1 | +0.4 % contre lac-tout |
| lac-sans-reflections | éclairage écran (ms) | 0.119 | 0.119 à 0.119 | 1 | +0.0 % contre lac-tout |
| lac-sans-reflections | exposition et bloom (ms) | 0.064 | 0.064 à 0.064 | 1 | -4.5 % contre lac-tout |
| lac-sans-reflections | composition (ms) | 0.084 | 0.084 à 0.084 | 1 | +2.4 % contre lac-tout |
| lac-sans-reflections | brouillard (ms) | 0.119 | 0.119 à 0.119 | 1 | +0.0 % contre lac-tout |
| lac-sans-reflections | passe tardive (ms) | 0.022 | 0.022 à 0.022 | 1 | +0.0 % contre lac-tout |
| lac-sans-reflections | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-reflections | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 | +0.0 % contre lac-tout |
| lac-sans-myriade | carte graphique (ms) | 12.57 | 12.57 à 12.57 | 1 | -5.6 % contre lac-tout |
| lac-sans-myriade | processeur (ms) | 2.87 | 2.87 à 2.87 | 1 | -5.3 % contre lac-tout |
| lac-sans-myriade | scène (ms) | 4.267 | 4.267 à 4.267 | 1 | -14.9 % contre lac-tout |
| lac-sans-myriade | Lueur (ms) | 0.977 | 0.977 à 0.977 | 1 | +0.4 % contre lac-tout |
| lac-sans-myriade | sonde de reflets (ms) | 0.355 | 0.355 à 0.355 | 1 | +2.3 % contre lac-tout |
| lac-sans-myriade | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-myriade | ombres (ms) | 1.221 | 1.221 à 1.221 | 1 | -1.1 % contre lac-tout |
| lac-sans-myriade | nuages (ms) | 3.136 | 3.136 à 3.136 | 1 | +0.5 % contre lac-tout |
| lac-sans-myriade | éclairage écran (ms) | 0.119 | 0.119 à 0.119 | 1 | +0.0 % contre lac-tout |
| lac-sans-myriade | exposition et bloom (ms) | 0.064 | 0.064 à 0.064 | 1 | -4.5 % contre lac-tout |
| lac-sans-myriade | composition (ms) | 0.084 | 0.084 à 0.084 | 1 | +2.4 % contre lac-tout |
| lac-sans-myriade | brouillard (ms) | 0.123 | 0.123 à 0.123 | 1 | +3.4 % contre lac-tout |
| lac-sans-myriade | passe tardive (ms) | 0.023 | 0.023 à 0.023 | 1 | +4.5 % contre lac-tout |
| lac-sans-myriade | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-myriade | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 | +0.0 % contre lac-tout |
| lac-sans-ssao | carte graphique (ms) | 13.25 | 13.25 à 13.25 | 1 | -0.5 % contre lac-tout |
| lac-sans-ssao | processeur (ms) | 3 | 3 à 3 | 1 | -1.0 % contre lac-tout |
| lac-sans-ssao | scène (ms) | 5.024 | 5.024 à 5.024 | 1 | +0.2 % contre lac-tout |
| lac-sans-ssao | Lueur (ms) | 0.963 | 0.963 à 0.963 | 1 | -1.1 % contre lac-tout |
| lac-sans-ssao | sonde de reflets (ms) | 0.354 | 0.354 à 0.354 | 1 | +2.0 % contre lac-tout |
| lac-sans-ssao | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-ssao | ombres (ms) | 1.231 | 1.231 à 1.231 | 1 | -0.3 % contre lac-tout |
| lac-sans-ssao | nuages (ms) | 3.113 | 3.113 à 3.113 | 1 | -0.2 % contre lac-tout |
| lac-sans-ssao | éclairage écran (ms) | 0.114 | 0.114 à 0.114 | 1 | -4.2 % contre lac-tout |
| lac-sans-ssao | exposition et bloom (ms) | 0.071 | 0.071 à 0.071 | 1 | +6.0 % contre lac-tout |
| lac-sans-ssao | composition (ms) | 0.081 | 0.081 à 0.081 | 1 | -1.2 % contre lac-tout |
| lac-sans-ssao | brouillard (ms) | 0.121 | 0.121 à 0.121 | 1 | +1.7 % contre lac-tout |
| lac-sans-ssao | passe tardive (ms) | 0.021 | 0.021 à 0.021 | 1 | -4.5 % contre lac-tout |
| lac-sans-ssao | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-ssao | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 | +0.0 % contre lac-tout |
| lac-sans-contact-shadows | carte graphique (ms) | 13.24 | 13.24 à 13.24 | 1 | -0.6 % contre lac-tout |
| lac-sans-contact-shadows | processeur (ms) | 2.98 | 2.98 à 2.98 | 1 | -1.7 % contre lac-tout |
| lac-sans-contact-shadows | scène (ms) | 4.986 | 4.986 à 4.986 | 1 | -0.6 % contre lac-tout |
| lac-sans-contact-shadows | Lueur (ms) | 0.9665 | 0.9665 à 0.9665 | 1 | -0.7 % contre lac-tout |
| lac-sans-contact-shadows | sonde de reflets (ms) | 0.348 | 0.348 à 0.348 | 1 | +0.3 % contre lac-tout |
| lac-sans-contact-shadows | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-contact-shadows | ombres (ms) | 1.225 | 1.225 à 1.225 | 1 | -0.8 % contre lac-tout |
| lac-sans-contact-shadows | nuages (ms) | 3.108 | 3.108 à 3.108 | 1 | -0.4 % contre lac-tout |
| lac-sans-contact-shadows | éclairage écran (ms) | 0.097 | 0.097 à 0.097 | 1 | -18.5 % contre lac-tout |
| lac-sans-contact-shadows | exposition et bloom (ms) | 0.064 | 0.064 à 0.064 | 1 | -4.5 % contre lac-tout |
| lac-sans-contact-shadows | composition (ms) | 0.081 | 0.081 à 0.081 | 1 | -1.2 % contre lac-tout |
| lac-sans-contact-shadows | brouillard (ms) | 0.121 | 0.121 à 0.121 | 1 | +1.7 % contre lac-tout |
| lac-sans-contact-shadows | passe tardive (ms) | 0.021 | 0.021 à 0.021 | 1 | -4.5 % contre lac-tout |
| lac-sans-contact-shadows | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-contact-shadows | ombre des nuages (ms) | 0.026 | 0.026 à 0.026 | 1 | +8.3 % contre lac-tout |
| lac-sans-bloom | carte graphique (ms) | 13.32 | 13.32 à 13.32 | 1 | +0.0 % contre lac-tout |
| lac-sans-bloom | processeur (ms) | 2.93 | 2.93 à 2.93 | 1 | -3.3 % contre lac-tout |
| lac-sans-bloom | scène (ms) | 5.018 | 5.018 à 5.018 | 1 | +0.1 % contre lac-tout |
| lac-sans-bloom | Lueur (ms) | 0.9755 | 0.9755 à 0.9755 | 1 | +0.2 % contre lac-tout |
| lac-sans-bloom | sonde de reflets (ms) | 0.349 | 0.349 à 0.349 | 1 | +0.6 % contre lac-tout |
| lac-sans-bloom | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| lac-sans-bloom | ombres (ms) | 1.24 | 1.24 à 1.24 | 1 | +0.4 % contre lac-tout |
| lac-sans-bloom | nuages (ms) | 3.147 | 3.147 à 3.147 | 1 | +0.9 % contre lac-tout |
| lac-sans-bloom | éclairage écran (ms) | 0.125 | 0.125 à 0.125 | 1 | +5.0 % contre lac-tout |
| lac-sans-bloom | exposition et bloom (ms) | 0.018 | 0.018 à 0.018 | 1 | -73.1 % contre lac-tout |
| lac-sans-bloom | composition (ms) | 0.083 | 0.083 à 0.083 | 1 | +1.2 % contre lac-tout |
| lac-sans-bloom | brouillard (ms) | 0.125 | 0.125 à 0.125 | 1 | +5.0 % contre lac-tout |
| lac-sans-bloom | passe tardive (ms) | 0.021 | 0.021 à 0.021 | 1 | -4.5 % contre lac-tout |
| lac-sans-bloom | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre lac-tout |
| lac-sans-bloom | ombre des nuages (ms) | 0.024 | 0.024 à 0.024 | 1 | +0.0 % contre lac-tout |
| parking-tout | carte graphique (ms) | 12.21 | 12.21 à 12.21 | 1 |  |
| parking-tout | processeur (ms) | 4.97 | 4.97 à 4.97 | 1 |  |
| parking-tout | scène (ms) | 8.713 | 8.713 à 8.713 | 1 |  |
| parking-tout | Lueur (ms) | 0.6795 | 0.6795 à 0.6795 | 1 |  |
| parking-tout | sonde de reflets (ms) | 0.18 | 0.18 à 0.18 | 1 |  |
| parking-tout | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-tout | ombres (ms) | 0.297 | 0.297 à 0.297 | 1 |  |
| parking-tout | nuages (ms) | 0.497 | 0.497 à 0.497 | 1 |  |
| parking-tout | éclairage écran (ms) | 0.166 | 0.166 à 0.166 | 1 |  |
| parking-tout | exposition et bloom (ms) | 0.074 | 0.074 à 0.074 | 1 |  |
| parking-tout | composition (ms) | 0.081 | 0.081 à 0.081 | 1 |  |
| parking-tout | brouillard (ms) | 0.084 | 0.084 à 0.084 | 1 |  |
| parking-tout | passe tardive (ms) | 0.043 | 0.043 à 0.043 | 1 |  |
| parking-tout | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 |  |
| parking-tout | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 |  |
| parking-sans-shadows | carte graphique (ms) | 10.83 | 10.83 à 10.83 | 1 | -11.3 % contre parking-tout |
| parking-sans-shadows | processeur (ms) | 4.21 | 4.21 à 4.21 | 1 | -15.3 % contre parking-tout |
| parking-sans-shadows | scène (ms) | 7.711 | 7.711 à 7.711 | 1 | -11.5 % contre parking-tout |
| parking-sans-shadows | Lueur (ms) | 0.6785 | 0.6785 à 0.6785 | 1 | -0.1 % contre parking-tout |
| parking-sans-shadows | sonde de reflets (ms) | 0.163 | 0.163 à 0.163 | 1 | -9.4 % contre parking-tout |
| parking-sans-shadows | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-shadows | ombres (ms) | 0 | 0 à 0 | 1 | -100.0 % contre parking-tout |
| parking-sans-shadows | nuages (ms) | 0.491 | 0.491 à 0.491 | 1 | -1.2 % contre parking-tout |
| parking-sans-shadows | éclairage écran (ms) | 0.173 | 0.173 à 0.173 | 1 | +4.2 % contre parking-tout |
| parking-sans-shadows | exposition et bloom (ms) | 0.077 | 0.077 à 0.077 | 1 | +4.1 % contre parking-tout |
| parking-sans-shadows | composition (ms) | 0.08 | 0.08 à 0.08 | 1 | -1.2 % contre parking-tout |
| parking-sans-shadows | brouillard (ms) | 0.081 | 0.081 à 0.081 | 1 | -3.6 % contre parking-tout |
| parking-sans-shadows | passe tardive (ms) | 0.049 | 0.049 à 0.049 | 1 | +14.0 % contre parking-tout |
| parking-sans-shadows | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-shadows | ombre des nuages (ms) | 0.019 | 0.019 à 0.019 | 1 | -5.0 % contre parking-tout |
| parking-sans-lueur | carte graphique (ms) | 9.6 | 9.6 à 9.6 | 1 | -21.4 % contre parking-tout |
| parking-sans-lueur | processeur (ms) | 4.81 | 4.81 à 4.81 | 1 | -3.2 % contre parking-tout |
| parking-sans-lueur | scène (ms) | 7.291 | 7.291 à 7.291 | 1 | -16.3 % contre parking-tout |
| parking-sans-lueur | Lueur (ms) | 0.001 | 0.001 à 0.001 | 1 | -99.9 % contre parking-tout |
| parking-sans-lueur | sonde de reflets (ms) | 0.18 | 0.18 à 0.18 | 1 | +0.0 % contre parking-tout |
| parking-sans-lueur | sondes GI (ms) | 0.296 | 0.296 à 0.296 | 1 |  |
| parking-sans-lueur | ombres (ms) | 0.299 | 0.299 à 0.299 | 1 | +0.7 % contre parking-tout |
| parking-sans-lueur | nuages (ms) | 0.497 | 0.497 à 0.497 | 1 | +0.0 % contre parking-tout |
| parking-sans-lueur | éclairage écran (ms) | 0.175 | 0.175 à 0.175 | 1 | +5.4 % contre parking-tout |
| parking-sans-lueur | exposition et bloom (ms) | 0.07 | 0.07 à 0.07 | 1 | -5.4 % contre parking-tout |
| parking-sans-lueur | composition (ms) | 0.085 | 0.085 à 0.085 | 1 | +4.9 % contre parking-tout |
| parking-sans-lueur | brouillard (ms) | 0.081 | 0.081 à 0.081 | 1 | -3.6 % contre parking-tout |
| parking-sans-lueur | passe tardive (ms) | 0.05 | 0.05 à 0.05 | 1 | +16.3 % contre parking-tout |
| parking-sans-lueur | Maille (ms) | 0 | 0 à 0 | 1 | -100.0 % contre parking-tout |
| parking-sans-lueur | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 | +0.0 % contre parking-tout |
| parking-sans-gi | carte graphique (ms) | 12.22 | 12.22 à 12.22 | 1 | +0.1 % contre parking-tout |
| parking-sans-gi | processeur (ms) | 4.96 | 4.96 à 4.96 | 1 | -0.2 % contre parking-tout |
| parking-sans-gi | scène (ms) | 8.728 | 8.728 à 8.728 | 1 | +0.2 % contre parking-tout |
| parking-sans-gi | Lueur (ms) | 0.675 | 0.675 à 0.675 | 1 | -0.7 % contre parking-tout |
| parking-sans-gi | sonde de reflets (ms) | 0.181 | 0.181 à 0.181 | 1 | +0.6 % contre parking-tout |
| parking-sans-gi | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-gi | ombres (ms) | 0.3 | 0.3 à 0.3 | 1 | +1.0 % contre parking-tout |
| parking-sans-gi | nuages (ms) | 0.497 | 0.497 à 0.497 | 1 | +0.0 % contre parking-tout |
| parking-sans-gi | éclairage écran (ms) | 0.166 | 0.166 à 0.166 | 1 | +0.0 % contre parking-tout |
| parking-sans-gi | exposition et bloom (ms) | 0.066 | 0.066 à 0.066 | 1 | -10.8 % contre parking-tout |
| parking-sans-gi | composition (ms) | 0.083 | 0.083 à 0.083 | 1 | +2.5 % contre parking-tout |
| parking-sans-gi | brouillard (ms) | 0.081 | 0.081 à 0.081 | 1 | -3.6 % contre parking-tout |
| parking-sans-gi | passe tardive (ms) | 0.05 | 0.05 à 0.05 | 1 | +16.3 % contre parking-tout |
| parking-sans-gi | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-gi | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 | +0.0 % contre parking-tout |
| parking-sans-reflections | carte graphique (ms) | 12.02 | 12.02 à 12.02 | 1 | -1.6 % contre parking-tout |
| parking-sans-reflections | processeur (ms) | 4.5 | 4.5 à 4.5 | 1 | -9.5 % contre parking-tout |
| parking-sans-reflections | scène (ms) | 8.717 | 8.717 à 8.717 | 1 | +0.0 % contre parking-tout |
| parking-sans-reflections | Lueur (ms) | 0.673 | 0.673 à 0.673 | 1 | -1.0 % contre parking-tout |
| parking-sans-reflections | sonde de reflets (ms) | 0 | 0 à 0 | 1 | -100.0 % contre parking-tout |
| parking-sans-reflections | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-reflections | ombres (ms) | 0.3 | 0.3 à 0.3 | 1 | +1.0 % contre parking-tout |
| parking-sans-reflections | nuages (ms) | 0.498 | 0.498 à 0.498 | 1 | +0.2 % contre parking-tout |
| parking-sans-reflections | éclairage écran (ms) | 0.166 | 0.166 à 0.166 | 1 | +0.0 % contre parking-tout |
| parking-sans-reflections | exposition et bloom (ms) | 0.065 | 0.065 à 0.065 | 1 | -12.2 % contre parking-tout |
| parking-sans-reflections | composition (ms) | 0.08 | 0.08 à 0.08 | 1 | -1.2 % contre parking-tout |
| parking-sans-reflections | brouillard (ms) | 0.083 | 0.083 à 0.083 | 1 | -1.2 % contre parking-tout |
| parking-sans-reflections | passe tardive (ms) | 0.05 | 0.05 à 0.05 | 1 | +16.3 % contre parking-tout |
| parking-sans-reflections | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-reflections | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 | +0.0 % contre parking-tout |
| parking-sans-myriade | carte graphique (ms) | 8.51 | 8.51 à 8.51 | 1 | -30.3 % contre parking-tout |
| parking-sans-myriade | processeur (ms) | 4.26 | 4.26 à 4.26 | 1 | -14.3 % contre parking-tout |
| parking-sans-myriade | scène (ms) | 5.335 | 5.335 à 5.335 | 1 | -38.8 % contre parking-tout |
| parking-sans-myriade | Lueur (ms) | 0.6735 | 0.6735 à 0.6735 | 1 | -0.9 % contre parking-tout |
| parking-sans-myriade | sonde de reflets (ms) | 0.179 | 0.179 à 0.179 | 1 | -0.6 % contre parking-tout |
| parking-sans-myriade | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-myriade | ombres (ms) | 0.274 | 0.274 à 0.274 | 1 | -7.7 % contre parking-tout |
| parking-sans-myriade | nuages (ms) | 0.5 | 0.5 à 0.5 | 1 | +0.6 % contre parking-tout |
| parking-sans-myriade | éclairage écran (ms) | 0.164 | 0.164 à 0.164 | 1 | -1.2 % contre parking-tout |
| parking-sans-myriade | exposition et bloom (ms) | 0.066 | 0.066 à 0.066 | 1 | -10.8 % contre parking-tout |
| parking-sans-myriade | composition (ms) | 0.08 | 0.08 à 0.08 | 1 | -1.2 % contre parking-tout |
| parking-sans-myriade | brouillard (ms) | 0.081 | 0.081 à 0.081 | 1 | -3.6 % contre parking-tout |
| parking-sans-myriade | passe tardive (ms) | 0.046 | 0.046 à 0.046 | 1 | +7.0 % contre parking-tout |
| parking-sans-myriade | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-myriade | ombre des nuages (ms) | 0.019 | 0.019 à 0.019 | 1 | -5.0 % contre parking-tout |
| parking-sans-ssao | carte graphique (ms) | 12.28 | 12.28 à 12.28 | 1 | +0.6 % contre parking-tout |
| parking-sans-ssao | processeur (ms) | 5.07 | 5.07 à 5.07 | 1 | +2.0 % contre parking-tout |
| parking-sans-ssao | scène (ms) | 8.799 | 8.799 à 8.799 | 1 | +1.0 % contre parking-tout |
| parking-sans-ssao | Lueur (ms) | 0.679 | 0.679 à 0.679 | 1 | -0.1 % contre parking-tout |
| parking-sans-ssao | sonde de reflets (ms) | 0.183 | 0.183 à 0.183 | 1 | +1.7 % contre parking-tout |
| parking-sans-ssao | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-ssao | ombres (ms) | 0.298 | 0.298 à 0.298 | 1 | +0.3 % contre parking-tout |
| parking-sans-ssao | nuages (ms) | 0.502 | 0.502 à 0.502 | 1 | +1.0 % contre parking-tout |
| parking-sans-ssao | éclairage écran (ms) | 0.175 | 0.175 à 0.175 | 1 | +5.4 % contre parking-tout |
| parking-sans-ssao | exposition et bloom (ms) | 0.07 | 0.07 à 0.07 | 1 | -5.4 % contre parking-tout |
| parking-sans-ssao | composition (ms) | 0.081 | 0.081 à 0.081 | 1 | +0.0 % contre parking-tout |
| parking-sans-ssao | brouillard (ms) | 0.085 | 0.085 à 0.085 | 1 | +1.2 % contre parking-tout |
| parking-sans-ssao | passe tardive (ms) | 0.048 | 0.048 à 0.048 | 1 | +11.6 % contre parking-tout |
| parking-sans-ssao | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-ssao | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 | +0.0 % contre parking-tout |
| parking-sans-contact-shadows | carte graphique (ms) | 12.22 | 12.22 à 12.22 | 1 | +0.1 % contre parking-tout |
| parking-sans-contact-shadows | processeur (ms) | 4.94 | 4.94 à 4.94 | 1 | -0.6 % contre parking-tout |
| parking-sans-contact-shadows | scène (ms) | 8.793 | 8.793 à 8.793 | 1 | +0.9 % contre parking-tout |
| parking-sans-contact-shadows | Lueur (ms) | 0.674 | 0.674 à 0.674 | 1 | -0.8 % contre parking-tout |
| parking-sans-contact-shadows | sonde de reflets (ms) | 0.181 | 0.181 à 0.181 | 1 | +0.6 % contre parking-tout |
| parking-sans-contact-shadows | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-contact-shadows | ombres (ms) | 0.307 | 0.307 à 0.307 | 1 | +3.4 % contre parking-tout |
| parking-sans-contact-shadows | nuages (ms) | 0.496 | 0.496 à 0.496 | 1 | -0.2 % contre parking-tout |
| parking-sans-contact-shadows | éclairage écran (ms) | 0.091 | 0.091 à 0.091 | 1 | -45.2 % contre parking-tout |
| parking-sans-contact-shadows | exposition et bloom (ms) | 0.066 | 0.066 à 0.066 | 1 | -10.8 % contre parking-tout |
| parking-sans-contact-shadows | composition (ms) | 0.085 | 0.085 à 0.085 | 1 | +4.9 % contre parking-tout |
| parking-sans-contact-shadows | brouillard (ms) | 0.089 | 0.089 à 0.089 | 1 | +6.0 % contre parking-tout |
| parking-sans-contact-shadows | passe tardive (ms) | 0.051 | 0.051 à 0.051 | 1 | +18.6 % contre parking-tout |
| parking-sans-contact-shadows | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-contact-shadows | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 | +0.0 % contre parking-tout |
| parking-sans-bloom | carte graphique (ms) | 12.1 | 12.1 à 12.1 | 1 | -0.9 % contre parking-tout |
| parking-sans-bloom | processeur (ms) | 4.83 | 4.83 à 4.83 | 1 | -2.8 % contre parking-tout |
| parking-sans-bloom | scène (ms) | 8.66 | 8.66 à 8.66 | 1 | -0.6 % contre parking-tout |
| parking-sans-bloom | Lueur (ms) | 0.674 | 0.674 à 0.674 | 1 | -0.8 % contre parking-tout |
| parking-sans-bloom | sonde de reflets (ms) | 0.18 | 0.18 à 0.18 | 1 | +0.0 % contre parking-tout |
| parking-sans-bloom | sondes GI (ms) | 0 | 0 à 0 | 1 |  |
| parking-sans-bloom | ombres (ms) | 0.299 | 0.299 à 0.299 | 1 | +0.7 % contre parking-tout |
| parking-sans-bloom | nuages (ms) | 0.497 | 0.497 à 0.497 | 1 | +0.0 % contre parking-tout |
| parking-sans-bloom | éclairage écran (ms) | 0.167 | 0.167 à 0.167 | 1 | +0.6 % contre parking-tout |
| parking-sans-bloom | exposition et bloom (ms) | 0.02 | 0.02 à 0.02 | 1 | -73.0 % contre parking-tout |
| parking-sans-bloom | composition (ms) | 0.088 | 0.088 à 0.088 | 1 | +8.6 % contre parking-tout |
| parking-sans-bloom | brouillard (ms) | 0.085 | 0.085 à 0.085 | 1 | +1.2 % contre parking-tout |
| parking-sans-bloom | passe tardive (ms) | 0.047 | 0.047 à 0.047 | 1 | +9.3 % contre parking-tout |
| parking-sans-bloom | Maille (ms) | 0.001 | 0.001 à 0.001 | 1 | +0.0 % contre parking-tout |
| parking-sans-bloom | ombre des nuages (ms) | 0.02 | 0.02 à 0.02 | 1 | +0.0 % contre parking-tout |

Passages écartés :
- lac-sans-shadows n° 0 : mémoire de la carte ralentie pendant 18% du passage
- lac-sans-gi n° 0 : mémoire de la carte ralentie pendant 17% du passage
- lac-sans-myriade n° 0 : mémoire de la carte ralentie pendant 17% du passage
- lac-sans-reflections n° 1 : mémoire de la carte ralentie pendant 15% du passage
- lac-sans-gi n° 1 : mémoire de la carte ralentie pendant 15% du passage
- lac-sans-lueur n° 1 : mémoire de la carte ralentie pendant 14% du passage
- lac-tout n° 1 : mémoire de la carte ralentie pendant 15% du passage
