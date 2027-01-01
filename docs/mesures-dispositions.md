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

## Les îlots du plan libre (DISP-10, 2027-01-01)

Toutes les fenêtres dans un seul îlot, sans disposition ou rangées. « Ranger » : passer l'îlot à master.

| Îlot | Fenêtres | Places | Traîner | Redimensionner | Ranger |
|---|---:|---:|---:|---:|---:|
| sans | 10 | 0.1 | 0.1 | 0.1 | 1.1 |
| sans | 100 | 2.0 | 4.1 | 3.0 | 38.1 |
| sans | 1000 | 110.4 | 300.1 | 206.4 | 2555.9 |
| dwindle | 10 | 0.2 | 0.4 | 0.3 | 1.2 |
| dwindle | 100 | 2.2 | 6.0 | 4.5 | 53.6 |
| dwindle | 1000 | 112.3 | 334.2 | 231.4 | 4531.7 |
| monocle | 10 | 0.2 | 0.3 | 0.2 | 1.2 |
| monocle | 100 | 4.3 | 3.8 | 2.5 | 53.8 |
| monocle | 1000 | 312.6 | 218.5 | 116.7 | 4652.3 |

Un plan libre sans îlot coûte comme avant. À 1000 fenêtres dans le même îlot, seul « Ranger » approche une image à 144 Hz, et il n'a lieu qu'une fois.

## Un plan plein, et l'index spatial (DISP-11, 2027-01-01)

Dans le cœur, l'aimant allumé, toutes les fenêtres empilées sur un écran :

| Fenêtres | Traîner | Guides |
|---:|---:|---:|
| 10 | 0.3 | 0.2 |
| 100 | 10.8 | 1.4 |
| 500 | 213.3 | 5.9 |
| 1000 | 891.1 | 13.2 |

Dans une vraie session en mémoire, temps de processeur de la boucle par mouvement de souris, avec autant de clients (`cargo test --release -p kinesis --test essais carte::costs -- --ignored --nocapture`) :

| Fenêtres | Survoler | Mener la vue | Traîner, avant | Traîner, après |
|---:|---:|---:|---:|---:|
| 1 | 10 | 10 | 12 | 12 |
| 100 | 50 | 42 | 113 | 99 |
| 500 | 200 | 199 | 1046 | 727 |
| 1000 | 476 | 514 | 3780 | 2530 |

La carte affichée ne change rien de mesurable à ces chiffres.

**Décision : pas d'index spatial.** À 500 fenêtres, chercher celle qui est sous la souris prend 0,2 ms et l'aimant autant, sur les 6,9 ms d'une image à 144 Hz. Ce qui coûtait cher ne cherchait pas un endroit : chaque fenêtre en cherchait une autre par son numéro, d'un bout à l'autre de la liste, à chaque placement. Ces recherches passent maintenant par une table (`Kinesis::place`, `Monde::group_around`, l'instantané des événements). Traîner reste plus que proportionnel au nombre de fenêtres ; le reste n'a pas été cherché, aucun bureau n'en ayant des centaines.
