# wgpu : le second moteur de rendu

*1er janvier 2027, MLG-876 (la preuve) et MLG-877 (le moteur).*

**État : wgpu dessine tout Kinesis, au choix. GLES reste le défaut**, tant qu'une vraie session n'a pas été vue sur wgpu. Cela revient sur « GLES seul » ([HDR.md](HDR.md), P4), qui ne portait que sur le HDR.

## S'en servir

```lua
kinesis.config({ render = { backend = "wgpu" } })
```

- Le choix est lu au démarrage de la session ; changé en route, un avis dit qu'il comptera à la prochaine.
- Sans Vulkan, GLES dessine quand même, et le journal le dit : `wgpu indisponible`.
- `KINESIS_RENDU=gles` ou `wgpu` passe avant le réglage : c'est la porte de secours si l'écran reste noir.

## La même image

Les essais `moteurs` jouent six scènes sur les deux moteurs et comparent les captures : bureau décoré, échelle 1,5, onglets, zoom, atlas, globe.

**Tolérance : 2 niveaux sur 255.** Un pixel sur 10 000 peut aller jusqu'à 5 : c'est le grain du flou, qu'un arrondi change en entier. Entre deux cartes différentes, la règle des images de référence s'applique (3 niveaux, un pixel sur 1 000 au-delà).

Toute la suite d'essais passe aussi sur wgpu, duels contre Hyprland compris : `KINESIS_RENDU=wgpu cargo test -p kinesis --test essais -- --test-threads 8`.

## Mesures

RTX 3070, 2560 × 1440, flou, ombres et coins arrondis, toutes les fenêtres redessinées à chaque image. Médiane, en millisecondes.

| Fenêtres | Processeur, GLES | Processeur, wgpu | Image finie, GLES | Image finie, wgpu |
|---:|---:|---:|---:|---:|
| 1 | 1,2 | 1,2 | 2,1 | 2,2 |
| 10 | 1,9 | 1,8 | 2,6 | 3,0 |
| 50 | 3,8 | 3,3 | 4,8 | 5,3 |
| 200 | 11,6 | 9,2 | 13,7 | 14,3 |
| 1000 | 68,0 | 47,7 | 68,2 | 71,5 |

| | GLES | wgpu |
|---|---:|---:|
| Mémoire de la carte, à vide | 35 Mo | 37 Mo |
| Mémoire du programme (PSS), à vide | 168 Mo | 187 Mo |
| Démarrage, jusqu'à la première réponse | 190 à 240 ms | 250 à 265 ms |
| Images dessinées au repos | 0 | 0 |

**wgpu rend la main plus tôt, et finit un peu après** : 4 à 15 % de plus par image.

Rejouer, seul sur la machine : `cargo test -p kinesis --test essais moteurs::measures -- --ignored --nocapture`. `KINESIS_MESURES=1,10` choisit les nombres de fenêtres.

## Ce qui manque

- **Aucune vraie session n'a été affichée par wgpu.** Le noyau accepte ses images, et le bac à sable les montre. Il reste à ouvrir une session dessus.
- **Choisi par le réglage, wgpu laisse GLES ouvert un instant** : 37 Mo de mémoire de plus qu'avec la variable. La configuration se lit après l'ouverture de la carte.
- **Les tampons vidéo (NV12 et voisins) ne sont pas annoncés aux clients.** Ils passent par une image RVB.
- **La Radeon d'ici n'a pas de pilote Vulkan** (paquet `vulkan-radeon`) : Kinesis y reste en GLES. Les essais y passent, avec un pilote pris dans un dossier à part.

## Comment c'est fait

- `crates/kinesis/src/moteur.rs` : la façade. Tout le dessin passe par elle sans savoir qui répond. GLES garde exactement ses appels.
- `crates/kinesis-gpu` : le moteur. Il note les dessins et les envoie en une fois : l'image finie, des pixels relus ou une attente déclenchent l'envoi.
- `crates/kinesis/shaders` : chaque programme existe deux fois, `.frag` et `.wgsl`. **Changer l'un, c'est changer l'autre** ; les essais `moteurs` le rappellent.
- wgpu réserve par défaut de très gros blocs de mémoire : Kinesis demande les petits.

## La preuve, avant d'écrire

Essais : `crates/kinesis/src/preuve_gpu.rs`. GLES joue le client et relit le résultat.

| Question | RTX 3070 (pilote NVIDIA) | Radeon du Ryzen 9950X3D (RADV) |
|---|---|---|
| Lire le tampon d'un client sans copie ? | Oui | Oui |
| Dessiner un tampon que d'autres lisent ? | Oui, dans 6 rangements mémoire sur 6 | Oui, 5 sur 5 |
| Le noyau en fait-il une image d'écran, en 3840 × 2160 ? | Oui | Oui |
| La carte attend-elle le client d'elle-même ? | Oui : main rendue en 0,2 ms, image à 33 ms | Oui : 1,1 ms et 589 ms |
| Un tampon qui ment est-il refusé ? | Oui, 6 mensonges sur 6 | Oui, 6 sur 6 |
| Fautes à la validation Vulkan 1.4.370 ? | Aucune | Aucune |

L'attente est prouvée dans les deux sens : sans la barrière, l'image montre le client avant qu'il ait fini, et l'essai échoue.

## Ce que la preuve a appris

- **wgpu 30, pas 27.** La 27 de Frost et d'iced ne sait pas attendre une barrière venue d'ailleurs.
- **Les rangements annoncés aux clients devront être ceux de Vulkan.** NVIDIA exporte depuis GLES un rangement compressé que son Vulkan ne promet pas.
- **Un tampon au rangement non dit est refusé.** Mesa en produit encore. Le client doit alors passer par la mémoire ordinaire.
- **Certains rangements ont une taille maximale.** Le pilote AMD en choisit quand même un trop petit si on le lui laisse : ils sont écartés avant.

## Rust pur

Le pilote Vulkan se charge à l'exécution. `cargo xtask purity` passe. L'`unsafe` du partage reste dans `crates/kinesis-gpu`.

## Rejouer la preuve

```sh
cargo test -p kinesis --bin kinesis preuve_gpu -- --nocapture
```

Avec la validation, si `vulkan-validation-layers` est installé : ajouter `VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation`.
