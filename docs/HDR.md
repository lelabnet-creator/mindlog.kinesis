# HDR : décision de la preuve P4

*21 décembre 2026, MLG-754. Depuis le 1er janvier 2027, wgpu vient en second moteur, pour d'autres raisons que le HDR : [WGPU.md](WGPU.md).*

**Décision : GLES seul. Vulkan n'est pas nécessaire au HDR.** Le HDR lui-même vient au lot des écrans (AFF-6), et ne pourra y être déclaré fait que sur un écran HDR.

## Ce qui est établi

| Question | Constat |
|---|---|
| GLES garde-t-il des lumières au-delà du blanc ? | Oui. Un essai dessine 4 fois le blanc en flottant 16 bits et le relit intact sur la RTX 3070 (`gles_garde_les_lumieres_au_dela_du_blanc`). |
| Smithay sait-il gérer les couleurs ? | Non. Ni protocole `color-management`, ni métadonnées HDR vers l'écran. Les formats 10 et 16 bits existent. |
| Est-ce en chemin chez eux ? | Une proposition ouverte depuis 2023 ([#1143](https://github.com/Smithay/smithay/pull/1143)), toujours à l'état de brouillon. |
| Et Vulkan ? | Un moteur est proposé depuis septembre 2026 ([#2165](https://github.com/Smithay/smithay/pull/2165)), décrit par son auteur comme un tout premier jet. |
| Les écrans d'ici ? | Aucun des trois n'annonce le HDR dans son EDID : ROG PG279Q, PX7 Prime, XENEON EDGE. Hyprland dit de même. |

## Ce que Kinesis devra écrire

1. Composer dans une image flottante 16 bits en lumière linéaire, puis convertir vers l'écran en une passe.
2. Offrir `color-management-v1` et `color-representation-v1`, dont les interfaces Rust existent déjà dans `wayland-protocols`.
3. Transmettre à l'écran `HDR_OUTPUT_METADATA`, `Colorspace` et `max bpc`. Smithay ne laisse pas passer ces propriétés : c'est la seule partie qui demande de le modifier.

Les deux premiers points s'essaient en mémoire, sans écran HDR. Le troisième, non.

## Ce qui ferait changer d'avis

Une conversion trop lente en GLES aux mesures de P5, ou un moteur Vulkan fusionné dans Smithay et plus rapide.
