# wgpu : la preuve, et la décision

*1er janvier 2027, MLG-876.*

**Décision : wgpu peut dessiner Kinesis. Le moteur s'écrit (MLG-877), GLES reste le défaut** tant que wgpu ne l'égale pas aux mesures. Cela revient sur « GLES seul » ([HDR.md](HDR.md), P4), qui ne portait que sur le HDR.

## Ce qui est établi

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

## Ce qui n'est pas établi

- **Rien n'a été affiché.** Le noyau accepte l'image, mais seule la session en place a le droit de la montrer. L'affichage se voit à l'étape suivante.
- La Radeon n'a pas de pilote Vulkan installé ici (paquet `vulkan-radeon`) : Kinesis y restera en GLES. Ses essais ont pris le pilote dans un dossier à part.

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
