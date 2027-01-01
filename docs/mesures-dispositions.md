# Mesures des dispositions

Coût au processeur, en microsecondes, médiane de 101 tours, chacun sur un état neuf. Machine : le poste (32 fils). Rejouable : `cargo run --release -p kinesis-core --example mesures`. Le rendu se mesure à part (`cargo xtask measure`, [mesures.md](mesures.md)).

« Places » : les boîtes de toutes les fenêtres. « Voisine » : la fenêtre à gauche de l'active. « Changer » : passer à master, ou à dwindle en partant de master.

Une image à 144 Hz dure 6 900 µs.

## Référence, avant les changements (DISP-1, 2027-01-01)

| Layout | Fenêtres | Ouvrir | Places | Voisine | Redimensionner | Changer |
|---|---:|---:|---:|---:|---:|---:|
| Dwindle | 1 | 0.1 | 0.0 | 0.0 | 0.0 | 0.0 |
| Dwindle | 10 | 0.3 | 0.2 | 0.3 | 0.3 | 0.8 |
| Dwindle | 50 | 1.5 | 0.7 | 2.2 | 2.1 | 9.5 |
| Dwindle | 100 | 4.4 | 1.5 | 5.8 | 5.7 | 31.9 |
| Dwindle | 500 | 45.8 | 6.5 | 75.3 | 142.9 | 548.5 |
| Dwindle | 1000 | 143.7 | 17.0 | 411.5 | 835.1 | 2056.8 |
| Maitre | 1 | 0.1 | 0.0 | 0.0 | 0.0 | 0.0 |
| Maitre | 10 | 0.2 | 0.2 | 0.3 | 0.1 | 1.3 |
| Maitre | 50 | 0.4 | 0.8 | 3.1 | 0.3 | 39.2 |
| Maitre | 100 | 0.6 | 1.5 | 8.2 | 0.5 | 171.7 |
| Maitre | 500 | 2.3 | 6.6 | 144.4 | 2.0 | 9317.2 |
| Maitre | 1000 | 4.2 | 17.3 | 560.3 | 4.3 | 55835.3 |
| Defilant | 1 | 0.1 | 0.0 | 0.0 | 0.0 | 0.0 |
| Defilant | 10 | 0.5 | 0.2 | 0.9 | 0.1 | 1.0 |
| Defilant | 50 | 2.9 | 1.1 | 8.0 | 1.0 | 10.7 |
| Defilant | 100 | 8.6 | 3.3 | 24.2 | 2.8 | 33.9 |
| Defilant | 500 | 171.5 | 68.0 | 363.9 | 53.0 | 565.9 |
| Defilant | 1000 | 699.4 | 274.7 | 1322.9 | 214.3 | 2047.0 |
| Monocle | 1 | 0.0 | 0.1 | 0.0 | 0.0 | 0.0 |
| Monocle | 10 | 0.0 | 0.2 | 0.1 | 0.0 | 0.9 |
| Monocle | 50 | 0.1 | 0.9 | 0.3 | 0.0 | 9.4 |
| Monocle | 100 | 0.1 | 1.6 | 0.5 | 0.0 | 31.2 |
| Monocle | 500 | 0.2 | 7.2 | 2.1 | 0.0 | 546.9 |
| Monocle | 1000 | 0.3 | 14.0 | 4.1 | 0.0 | 2028.8 |
| Libre | 1 | 0.0 | 0.0 | 0.0 | 0.1 | 0.0 |
| Libre | 10 | 0.0 | 0.1 | 0.3 | 0.1 | 0.8 |
| Libre | 50 | 0.1 | 0.3 | 1.7 | 1.8 | 9.8 |
| Libre | 100 | 0.1 | 0.6 | 4.9 | 7.3 | 34.2 |
| Libre | 500 | 0.3 | 2.5 | 71.3 | 175.8 | 600.9 |
| Libre | 1000 | 0.6 | 4.8 | 235.5 | 696.0 | 2254.4 |

| Ressorts | Une image |
|---:|---:|
| 4 | 0.0 |
| 40 | 0.1 |
| 200 | 0.6 |
| 400 | 1.1 |
| 2000 | 5.6 |
| 4000 | 11.2 |

À 100 fenêtres, aucune opération n'atteint 0,2 ms. Le seul point lent est le passage de master à dwindle à partir de 500 fenêtres : l'arbre entier est refait à chaque insertion.

## Après le changement à chaud (DISP-2, 2027-01-01)

Garder le layout quitté ne se mesure pas : à 100 fenêtres, changer prend 32 µs depuis dwindle et 168 µs depuis master, comme avant.

## Après les tailles minimales (DISP-3, 2027-01-01)

Sans fenêtre exigeante : ouvrir une fenêtre dans la bande passe de 10 à 16 µs à 100 fenêtres, et de 0,7 à 1,1 ms à 1000. Les autres gestes ne bougent pas.
