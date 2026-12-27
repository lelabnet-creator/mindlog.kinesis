# mindlog.Kinesis

> **Move through your workspace.**

Kinesis est un bureau spatial pour Linux : un compositeur Wayland où l'écran devient une fenêtre sur un espace beaucoup plus vaste. On ne change pas de bureau, on s'y déplace.

**État : premiers pas.** Kinesis tourne dans une fenêtre, ou seul sur l'écran d'une machine virtuelle, ouvre de vraies applications et glisse d'un écran virtuel à l'autre. Tout le reste est décrit ici, et détaillé en attendus vérifiables dans [docs/ATTENDUS.md](docs/ATTENDUS.md).

## Essayer

```sh
cargo xtask sandbox            # ouvre Kinesis dans une fenêtre, isolé de la session
cargo xtask sandbox --suivre   # recompile et relance à chaque enregistrement
cargo xtask msg etat           # interroge ou pilote le bac ouvert (ecran, capture, lancer…)
cargo xtask demo               # joue le cahier de tests (docs/CAHIER-DE-TESTS.md), test par test
cargo xtask comparer tuiles    # Kinesis et Hyprland côte à côte, même scénario
cargo xtask vm                 # Kinesis seul maître de l'écran, dans une machine virtuelle
hyprctl clients                # depuis un terminal ouvert dans Kinesis : comme chez Hyprland
kinesis check                  # ce qu'Hyprland refuserait dans ta configuration
scripts/verifier.sh            # format, analyse, tests, pureté
```

Pour partir d'une configuration Hyprland existante, copier [exemples/kinesis-hyprdesk.lua](exemples/kinesis-hyprdesk.lua) en `~/.config/kinesis/kinesis.lua` : elle est lue telle quelle, et les réglages propres à Kinesis restent à part.

Dans le bac : `Alt` + flèches change d'écran, `Alt` + glisser déplace la vue, `Alt` + `Origine` revient au départ, `Alt` + `Entrée` ouvre un terminal, `Alt` + `Q` ferme la fenêtre. Le bac a ses propres dossiers temporaires, effacés à la fermeture, et ne parle ni à Hyprland ni au bus D-Bus de la session.

## L'idée

Sur un bureau classique, les fenêtres s'empilent et les espaces de travail portent des numéros. Dans Kinesis, chaque activité a un **lieu** : le code au centre, la documentation à gauche, les échanges à droite, la supervision au-dessus. On retrouve une application parce qu'on se souvient d'où elle est.

Trois partis pris :

- **Spatial :** les écrans virtuels ont une position fixe sur un plan sans limites.
- **Vivant :** l'espace réagit aux gestes et montre ce qui s'y passe.
- **Utilisable huit heures par jour :** l'effet ne passe jamais avant la lecture.

## Le modèle

```
Espace (« Développement »)
└── Plan : des cases (colonne, ligne), trous permis
    └── Écran virtuel : occupe une case
        └── Fenêtres : rangées automatiquement dans leur écran
```

- **Les écrans ne bougent jamais seuls.** Le rangement automatique agit uniquement à l'intérieur d'un écran, pour préserver la mémoire spatiale.
- **La vue est une caméra.** Elle glisse librement, puis s'aimante sur l'écran le plus proche.
- **Les favoris** (Docs, Code, Design) mènent directement à un écran.

## Un espace vivant

**Tout mouvement répond à un geste ou porte une information.**

| Élément | Comportement |
|---|---|
| Fond | Plusieurs profondeurs en parallaxe, qui s'étirent avec la vitesse et s'éclairent autour du curseur |
| Fenêtres | Se matérialisent à l'ouverture, s'inclinent avec l'élan, se dissolvent à la fermeture |
| Focus | Quatre crochets lumineux qui voyagent d'une fenêtre à l'autre |
| Arrivée sur un écran | Une onde parcourt la grille |
| Notification | Une lueur traverse l'espace depuis son écran d'origine jusqu'à la vue |

Garde-fous :

- Toute animation peut être interrompue, et la frappe ne l'attend jamais.
- Une fenêtre immobile est parfaitement nette et droite.
- Chaque effet se désactive séparément.
- Trois niveaux règlent l'intensité : **Calme**, **Vivant** (par défaut) et **Cinéma**.

## Le zoom sémantique

S'éloigner ne réduit pas seulement les fenêtres : leur représentation change.

| Zoom | Ce que l'on voit |
|---|---|
| 150 % | Une seule application, en concentration |
| 100 % | L'écran virtuel, pleinement interactif |
| 75 % | L'écran et ses voisins |
| 50 % | Des aperçus simplifiés |
| 25 % | Des icônes, des titres et des indicateurs |
| 10 % | La carte complète des activités |

Le titre et l'identité des applications sont fournis par Wayland. Des informations plus fines, comme l'état d'un terminal ou le nombre de messages, demanderont une intégration dédiée.

## Interactions prévues

| Geste | Action |
|---|---|
| `Super` + souris | Parcourir l'espace |
| `Super` + molette | Zoomer |
| `Super` + flèches | Fenêtre suivante, puis écran voisin une fois au bord |
| `Super` + `Maj` + flèches | Déplacer la fenêtre |
| `Super` + `Espace` | Palette de commandes |
| `Super` + `Tab` | Carte globale |
| `Super` + `F` | Concentration sur une application |
| `Super` + `P` | Garder une fenêtre dans le champ de vision |

La touche principale est configurable. En développement, Kinesis tourne dans une fenêtre et utilise `Alt`.

## Composants

- **Atlas :** la carte interactive de l'espace, avec miniatures en direct.
- **Pulse :** les événements et notifications directionnelles.
- **Command :** le lanceur et les commandes.
- **Focus :** la gestion de l'attention.
- **Orbit :** un menu radial autour du curseur.

Ils apparaissent au besoin, puis libèrent l'écran.

## Identité visuelle

- **Matières :** graphite et verre fumé, profondeur discrète.
- **Formes :** angles biseautés, contours fins.
- **Couleurs :** vert menthe pour le focus et la sélection, orange réservé aux alertes. Ce sont les teintes de la maquette ; elles viendront d'un thème modifiable.
- **Typographie :** géométrique, lisible, technique.

## Architecture prévue

Tout est en Rust, sans bibliothèque C liée (`cargo xtask purity`) : seuls les pilotes graphiques sont chargés à l'exécution. Le compositeur s'appuie sur [Smithay](https://github.com/Smithay/smithay), figé sur un commit, dont un fork remplacera les dépendances C.

| Crate | Rôle |
|---|---|
| `kinesis-core` | Plan, caméra, navigation, rangement ; sans dépendance à Wayland |
| `kinesis-motion` | Ressorts, ondes, élan ; testable seul |
| `kinesis-ipc` | Pilotage par socket Unix |
| `kinesis-config` | Configuration Lua, réglages dans Turso Database (à venir) |
| `kinesis-hypr` | Compatibilité Hyprland, pour hyprdesk (à venir) |
| `kinesis` | Protocoles Wayland, rendu, shaders, entrées |

La caméra possède dès le départ une position `x, y, z`. Les fenêtres restent sur le plan `z = 0` ; la troisième dimension prépare une éventuelle évolution vers la réalité étendue.

### Rendu : 100 % GLES

Le rendu passe exclusivement par le moteur GLES de Smithay : un seul contexte GL, des shaders en GLSL, et les textures des fenêtres importées par EGL en `dmabuf`, sans copie. Pas de Vulkan ni de `wgpu` dans le chemin de rendu ; si iced est adopté un jour pour les superpositions, ce sera sa variante CPU (tiny-skia), rendue dans une texture GL. Chaque effet reste un shader 2D isolé dans un module fin, pour qu'une future bascule soit mécanique.

Vulkan ne reviendrait que sur deux signaux : un chemin de rendu sanctionné — wgpu devra d'abord savoir importer les dmabufs ([gfx-rs/wgpu #2320](https://github.com/gfx-rs/wgpu/issues/2320), suivi dans [Smithay #928](https://github.com/Smithay/smithay/issues/928)) — ou un besoin réel : HDR, réalité étendue (OpenXR est Vulkan-first). Cible de pilotes : Mesa d'abord (Intel, AMD), NVIDIA ensuite.

## Feuille de route

- [ ] **1. Socle et mouvement :** Kinesis dans une fenêtre, fond vivant, vraies applications, déplacement entre trois écrans virtuels.
- [ ] **2. Écrans et fenêtres :** rangement automatique animé, navigation complète au clavier.
- [ ] **3. Zoom et Atlas :** zoom sémantique et carte en direct.
- [ ] **4. Session réelle :** démarrage sans bureau hôte, plusieurs moniteurs, applications X11, verrouillage.
- [ ] **5. Composants :** Pulse, Command, Focus et niveau Cinéma, puis Orbit et la réalité étendue.

L'étape 1 est décisive : si se déplacer n'est pas un plaisir, la sensation sera retravaillée avant toute nouvelle fonction.

## Inspirations

[driftwm](https://github.com/malbiruk/driftwm) explore déjà le bureau sur plan infini, avec élan, favoris et une vue par moniteur. Kinesis s'en inspire et s'en écarte par ses écrans virtuels aimantés, son rangement automatique, son zoom sémantique et son espace réactif.

## Licence

GPL-3.0-or-later. Tout code repris d'un autre projet conservera ses mentions d'auteur et sera listé dans `CREDITS.md`.
