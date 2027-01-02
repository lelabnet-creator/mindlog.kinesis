# Les dispositions de fenêtres

Ce que fait le moteur, et la règle retenue quand la spécification du 2027-01-01 et l'existant ne disent pas la même chose. Tickets MLG-872 à MLG-883 (DISP-1 à DISP-12).

## Qui fait quoi

| Rôle | Où | Ne connaît pas |
|---|---|---|
| Partager la place entre les fenêtres | `kinesis-core/src/tuiles/`, un fichier par layout | le clavier, ce qui flotte, Wayland |
| Un écran : tuiles, flottantes, plein écran, onglets, ordre du clavier | `kinesis-core/src/ecran.rs` | la caméra, Wayland |
| Le plan : écrans, cases, espaces spéciaux, univers | `kinesis-core/src/monde.rs` | le rendu, Wayland |
| Aimantation du plan libre | `kinesis-core/src/grappes.rs` | tout le reste |
| Ressorts | `kinesis-motion` | les fenêtres |
| Tailles des clients, `configure`, règles | `kinesis/src/fenetres.rs` | le partage |
| Rendu et entrées | `kinesis/src/rendu.rs`, `entrees.rs`, `gestes.rs` | le partage |

`kinesis-core` et `kinesis-motion` s'essaient sans compositeur ni carte graphique ; `purity.toml` leur interdit d'en dépendre.

## L'interface d'un layout

`tuiles::Disposition` est le trait que chaque layout remplit ; `Tuiles` ne lui parle qu'à travers lui. Un layout de plus : un fichier, une variante de `Tuiles`, un nom dans `Rangement`.

| Demandé | Dans le code |
|---|---|
| `add_window` | `open` (neuve), `receive` (venue d'ailleurs), `adopt` (déjà là sous un autre layout) |
| `remove_window` | `close` |
| `focus_window`, `update_viewport` | `focus`, avec sa raison : la bande défilante suit, ou non |
| `move_window`, `resize_window`, `swap_windows` | `move_window`, `resize`, `swap` |
| `compute_geometry` | `redistribute`, puis `tiles` et `content` |
| `handle_command` | `handle_message` |
| `hit_test` | `Tuiles::closest`, `Ecran::placements` |
| `snapshot`, `restore` | l'état est une valeur : `Clone`, et `serde` pour la session |

Le plan libre n'est pas un `Disposition` : ses fenêtres flottent, chacune avec sa boîte, et c'est l'écran qui les tient.

## Changer de layout

Chaque écran garde les layouts qu'il a eus, chacun tel qu'il l'a laissé (`Ecran::change_layout`).

1. Le layout quitté est mis de côté entier : arbre, parts, colonnes, ordre, ou boîtes du plan libre.
2. Celui où l'on revient est remis à jour : les fenêtres parties en sortent, les nouvelles y entrent.
3. Le clavier ne change pas de fenêtre ; la bande défilante montre celle qui l'a.
4. Un changement de taille d'écran pendant l'absence est suivi.

La première fois, le layout se fait de ce qui se voit :

| De | Vers | Ordre |
|---|---|---|
| tuiles | tuiles | celui du layout quitté, comme Hyprland |
| tuiles | plan libre | chaque fenêtre garde la boîte de sa tuile, au pixel |
| plan libre | dwindle | l'ordre de lecture, chacune au plus près de sa place |
| plan libre | master, scrolling, monocle | l'ordre de lecture : par rangées, puis de gauche à droite |

Une fenêtre qui flotte par choix ou par règle n'y prend aucune part : elle flotte partout, à la même boîte. Revenue sur le plan libre, une fenêtre qui n'y était pas se pose à côté de celles qu'elle couvrirait.

`hl.dsp.layout({ name = … })` change tous les écrans, comme sous Hyprland. `kinesis.dsp.workspace.layout({ name = … })` n'en change qu'un, l'emporte sur les règles, et tient après un redémarrage.

En rangée, en grille et sur un globe, le plan libre s'arrête aux bords de son écran : au-delà, c'est le voisin. La vue se cale sur l'écran, une fenêtre sans place à côté des autres s'ouvre par-dessus, décalée, et celle qui sort pour l'essentiel y revient (MLG-891). Sur le plan sans bords, ou sans univers, il continue partout.

La position de la vue sur le plan libre revient avec lui. Le zoom du plan tient au moniteur : il ne dépend d'aucun layout.

## Tailles minimales

Une tuile n'est jamais plus petite que ce que sa fenêtre demande (`tuiles/minimums.rs`).

1. Le layout partage d'abord sans regarder les minimums. Si chaque fenêtre a ce qu'il lui faut, rien ne change : c'est le partage d'Hyprland, au pixel.
2. Sinon il partage de nouveau. Celles qui manquent de place la prennent aux autres, chacune donnant selon ce qu'elle a de trop.
3. Si les minimums ne tiennent pas ensemble, chaque fenêtre reçoit une part proportionnelle au sien. Aucune ne sort de l'écran ni n'en couvre une autre.

| Layout | Ce qui cède |
|---|---|
| dwindle | l'autre moitié de chaque coupe, jusqu'à la racine ; le sens des coupes ne change pas |
| master | la zone maîtresse ou la pile ; dans une colonne, les autres fenêtres |
| scrolling | personne en largeur : la bande s'allonge, une colonne s'arrêtant à la largeur de l'écran ; en hauteur, les autres rangées |
| monocle, plan libre | rien à faire |

Le minimum est celui de la règle `min_size` de la fenêtre, sinon celui que son programme annonce. La barre de titre s'y ajoute. Un groupe compte pour son membre le plus exigeant. Les autres fenêtres gardent alors au moins 200 px, sinon 120, sinon 48 : le premier de ces planchers qui laisse à chacune son minimum.

Les parts choisies à la main restent sous le minimum : elles reviennent dès qu'il y a la place. Un bord tiré jusqu'à un minimum s'y arrête, et repart aussitôt dans l'autre sens.

`windows.respect_min_size = false` rend le partage d'Hyprland.

## Les tuiles changent ensemble

Un nouveau partage donne une nouvelle taille à plusieurs fenêtres, et chaque programme redessine à son rythme (`transactions.rs`).

1. Les tailles partent aussitôt aux programmes. À l'écran, rien ne bouge encore.
2. L'image d'un programme déjà prêt est retenue.
3. Au dernier prêt, toutes les tuiles partent dans la même image, animées si les animations le sont.
4. Après `windows.sync_timeout` (150 ms), on part sans ceux qui manquent. Leur ancienne image s'étire, et on ne les attend plus tant qu'ils n'ont pas répondu.

Rien ne bloque : une image reçue ou une minuterie met fin à l'attente, et Kinesis continue de répondre et de dessiner. Un changement demandé pendant l'attente s'y ajoute, sans repousser l'échéance. L'état (`hyprctl`, socket) dit tout de suite où vont les fenêtres ; `waiting` dit qu'elles s'attendent.

N'attendent personne : une fenêtre qui s'ouvre, une fenêtre flottante qui choisit sa taille, un bord tiré à la main (il suit la main), une fenêtre X11.

`windows.sync_timeout = 0` laisse chacun partir à son heure, comme Hyprland.

## Ce qu'on demande à un layout

Par `hl.dsp.layout("…")`, en plus des messages d'Hyprland :

| Layout | Message | Effet |
|---|---|---|
| dwindle | `balance` | toutes les fenêtres prennent la même surface |
| dwindle | `resetratios` | chaque coupe revient à `dwindle.ratio` |
| master | `weight +0.2`, `weight exact 1.5`, `weight reset` | la part de la fenêtre active dans sa colonne, 1 étant la moyenne ; jamais moins de 0,2 |
| scrolling | `colresize 800px`, `colresize +50px` | une largeur en pixels, écarts compris ; elle reste la même sur un autre écran |
| monocle | `focus 3`, `focus -1` | la troisième fenêtre, la dernière |
| monocle | `focus last` | la fenêtre vue juste avant |
| monocle | `cyclenext noloop`, `cycleprev noloop` | s'arrête au bout de la liste ; `monocle.wrap = false` en fait la règle |

Après `preselect`, un voile montre la place de la prochaine fenêtre : celle qu'elle prendra, calculée en l'ouvrant pour de faux. `preselect none` y renonce, `dwindle.split_preview = false` ne montre rien.

`scrolling.fit_method` dit comment la colonne active entre dans la vue :

| Valeur | La colonne active |
|---|---|
| `"fit"` (défaut) | vient jusqu'au bord d'où elle arrive, sans bouger plus : les modes « minimal » et « edge » de la spécification |
| `"center"` | se centre toujours |
| `"smart"` | se centre si aucune voisine ne tient à côté d'elle, sans montrer de vide au bout de la bande |

`scrolling.adjacent_preview` garde visibles, au bord, autant de pixels des colonnes voisines. Une colonne aussi large que l'écran leur cède cette place. À 0, le défaut, rien ne change.

En monocle, `monocle.transition` dit comment une fenêtre prend la place d'une autre :

| Valeur | La fenêtre qui arrive |
|---|---|
| `"fade"` (défaut) | apparaît par-dessus l'autre |
| `"slide"` | apparaît en glissant du côté où elle est dans la liste |
| `"scale"` | apparaît en grandissant un peu |
| `"none"` | est là tout de suite |

L'ancienne reste dessous, entière, jusqu'au bout : le fond ne se voit jamais entre les deux. La durée est celle de l'animation `monocle`, 160 ms, que `hl.animation({ leaf = "monocle", … })` change ; elle n'hérite pas de `global`. Sans animations, tout est immédiat.

Une étiquette, « 03 / 07 — titre », dit en bas de l'écran actif quelle fenêtre on voit. Elle vient quand la fenêtre change ou quand on choisit `monocle`, reste `monocle.indicator_timeout` millisecondes, et s'efface seule. Avec une seule fenêtre elle ne vient pas. `monocle.indicator = false` s'en passe. Elle ne montre pas l'icône du programme : Kinesis ne lit pas encore les icônes.

Sur le plan libre, une fenêtre traînée à moins de `windows.snap` pixels (12) s'aimante :

| À quoi | Réglage |
|---|---|
| aux bords d'une autre fenêtre, à l'écart des tuiles ou bord à bord | toujours |
| au milieu d'une autre fenêtre | `free.snap_to_centers` |
| aux bords de la vue, avec ou sans l'écart des tuiles, et à son milieu | `free.snap_to_view` |
| à une grille, quand rien d'autre n'attire | `free.grid`, le pas en pixels ; 0, aucune |

Une fois prise, elle ne lâche que si la souris s'éloigne de `free.detach_distance` pixels (20) : une main qui hésite entre les deux ne la fait pas trembler. Les distances se comptent sur l'écran, même de près. Ce qu'on ne voit pas n'attire rien. Une fenêtre déjà collée qu'on reprend en main suit la souris tout de suite, comme avant, et sa voisine reste.

`free.bypass`, Ctrl par défaut, fait taire l'aimant tant qu'on tient la touche. `free.guides` montre par des traits sur quoi la fenêtre s'aligne.

`free.placement` dit où s'ouvre une fenêtre :

| Valeur | Place |
|---|---|
| `"center"` (défaut) | au milieu de la vue |
| `"near"` | contre la fenêtre active |
| `"free"` | la première place libre de la vue, en lisant par rangées |
| `"pointer"` | sous la souris |
| `"last"` | là où le programme a eu sa dernière fenêtre, si on y voit ; gardé d'une session à l'autre |

Chaque fois, elle se met à côté de ce qu'elle couvrirait, de préférence là où on la voit entière. Une règle qui dit sa place, une fenêtre parente ou le plein écran passent avant.

## Les îlots du plan libre

Un îlot est un groupe spatial : des fenêtres qui vont ensemble, sous un nom, où qu'elles soient sur le plan (`kinesis-core/src/ecran/ilots.rs`). Le mot « groupe » reste aux onglets, comme chez Hyprland.

| | Onglets (`group`) | Aimant | Îlot (`island`) |
|---|---|---|---|
| Ce qui le fait | une commande | deux bords qui se touchent | une commande |
| Ce qui le défait | une commande | un geste assez franc | une commande, ou sa dernière fenêtre qui part |
| Les fenêtres | à la même place, une seule visible | collées | n'importe où |
| Une session à l'autre | oui | rien à garder | oui |

Aimanter ne groupe pas, grouper n'aimante pas. `hl.dsp.window.drag()` traîne une fenêtre d'un îlot seule ; `kinesis.dsp.island.drag()` traîne l'îlot entier, qui s'aimante par son cadre.

Par `kinesis.dsp.island.…`, sur l'îlot nommé par `name`, sinon celui de la fenêtre active :

| Commande | Effet |
|---|---|
| `create({ name, from })` | un îlot de la fenêtre active, des fenêtres aimantées à elle (`snapped`) ou de celles qu'on voit (`visible`) |
| `join`, `leave` | la fenêtre y entre, en sort |
| `rename({ to })`, `dissolve()` | change son nom ; le défait sans bouger ses fenêtres |
| `color({ color })` | sa couleur, `#rrggbb` ; sans rien, la suivante de la palette |
| `move`, `resize`, `center` | le tout ensemble |
| `layout({ layout })` | range ses fenêtres dans son cadre |
| `focus` | y mène le clavier et la vue |
| `save`, `restore`, `forget` | garde l'îlot tel qu'il est, le refait, l'oublie |

**Rangé**, un îlot partage son cadre comme un écran sa place : mêmes layouts, mêmes réglages, mêmes messages `hl.dsp.layout("…")`, mêmes gestes pour tirer un bord ou déplacer une fenêtre. Seul l'écart du bord de l'écran (`gaps_out`) n'y est pas. Traîner l'une de ses fenêtres traîne l'îlot ; `leave` l'en sort. `layout = "free"` rend à chacune sa place et sa taille d'avant.

Une bande défilante ne montre que les colonnes qui tiennent entières dans le cadre, et la fenêtre active : Kinesis ne coupe pas une fenêtre au bord d'un îlot.

**Gardé** par `save`, un îlot revient avec ses fenêtres, ou avec d'autres du même programme si elles ont été fermées. Il ne lance rien : celles qui manquent laissent leur place.

Une fenêtre envoyée sur un autre écran quitte son îlot. Un écran qui change de disposition garde ses îlots de côté, et les retrouve au retour du plan libre.

`free.placement = "island"` ouvre une fenêtre contre l'active et dans son îlot. `free.island_frame` dit quand le cadre et le nom se voient : `"always"` (défaut), `"touched"`, tant qu'on le tient et un moment après y avoir touché, `"active"` ou `"never"`. Le cadre passe sous les fenêtres, le nom par-dessus, et garde sa taille de loin.

**Le nom est une poignée**, de près comme de loin : le glisser déplace l'îlot, un clic y mène (en entier, sur le plan sans bords), un clic droit émet l'événement `island>>edit,<nom>`, que le bureau attend pour le renommer. Seul un globe vu de loin n'a pas de poignées. Un îlot qui dépasse de l'écran garde son nom sous la barre, à portée de main.

`hyprctl islands` donne ceux de l'écran actif en JSON : nom, couleur, disposition, adresses de leurs fenêtres.

## La carte du plan

Une petite carte du plan libre, dans un coin de la vue (`crates/kinesis/src/carte.rs`) : toutes les fenêtres, même loin de la vue, l'active en couleur, celles qui dorment plus sombres, le cadre des îlots, ce que la vue montre en clair et ce que montrent les autres moniteurs du même plan.

Le plan est nu (MLG-860) : la carte est **éteinte par défaut**. `free.minimap.show = "moving"` la montre pendant que la vue se déplace et 1,2 s après ; `"always"`, toujours. `kinesis.dsp.minimap()` l'ouvre et la ferme. Il n'y en a pas sur des tuiles, sous un plein écran, ni de loin : reculé, le plan est sa propre carte.

Un clic y mène la vue ; sur une fenêtre, il lui donne aussi le clavier. Garder le bouton enfoncé mène la vue sous la main, et l'échelle de la carte ne bouge pas pendant ce temps. Ce que la carte couvre n'entend rien : ni survol, ni clic, ni raccourci de souris. Un doigt fait comme la souris, pas un stylet.

Une fenêtre y mesure au moins deux pixels, et n'a de bord qu'à partir de sept. La carte est une seule image, refaite quand ce qu'elle montre change ; une seule est gardée par moniteur.

## Commandes, raccourcis, gestes

Tout se demande par une action, et une action se donne à une touche (`kinesis.bind`), aux doigts (`hl.gesture`, par une fonction), à un programme (`hyprctl dispatch`, `hyprctl eval`) ou à un événement.

| Action | Raccourci livré |
|---|---|
| `kinesis.dsp.workspace.layout({ name })` : la disposition de cet écran ; `next`, `prev`, `default` | `Alt + Ctrl + L`, la suivante |
| `hl.dsp.layout("…")` : ce que la disposition sait faire (tableau plus haut) | `Alt + J`, l'autre sens de la coupe ; les autres en exemple dans `kinesis.lua` |
| `kinesis.dsp.island.create({ from = "snapped" })` | `Alt + I` |
| `kinesis.dsp.island.dissolve()` | `Alt + Maj + I` |
| `kinesis.dsp.island.layout({ layout = "next" })` | `Alt + Ctrl + I` |
| `kinesis.dsp.island.drag()` | `Alt + Ctrl + Maj +` bouton gauche |
| `kinesis.dsp.minimap()` | `Alt + N` |

Pour lire : `kinesis state` et l'abonnement natif disent la disposition de l'écran actif (`layout`), ses îlots (`islands`) et si la carte se voit (`minimap`). L'abonné apprend un changement de disposition sans rien demander ; un îlot ou la carte, avec l'état suivant. En Lua : `kinesis.get_islands()`, et `tiled_layout` de `hl.get_active_workspace()`.

## La spécification, point par point

Ce que demandait « KINESIS — Window Layout Engine », et ce qu'il en est. Ce qui n'est pas dans ce tableau est fait comme demandé.

| Demande | État |
|---|---|
| Valeurs par défaut : `master_ratio` 0,60, `smart_split` vrai, `adjacent_preview` 24 | celles d'Hyprland restent (0,55, faux, 0) ; ce sont des réglages |
| Arborescence `src/layout/` | le dossier reste `tuiles/`, avec l'interface commune |
| Index spatial (R-tree, quadtree) | mesuré, pas fait : voir [mesures-dispositions.md](mesures-dispositions.md) |
| Cache de miniatures | la carte montre des rectangles, pas l'image des fenêtres ; l'atlas montre les vraies |
| Carte `auto` | éteinte par défaut : le plan nu est un choix (MLG-860) |
| Icône dans l'étiquette de monocle | non : Kinesis ne lit pas encore les icônes |
| Monocle : choisir dans une vue d'ensemble | pas de vue propre à monocle ; `focus N`, `focus last` et le parcours y mènent |
| Zoom gardé par disposition | non : il tient au moniteur ; la position de la vue revient |
| Un îlot rangé en bande défilante | ses colonnes ne sont pas coupées au cadre : celles qui n'y tiennent pas entières se cachent |
| Un îlot traîné à la souris | reste sur son moniteur, et ne pousse pas la vue au bord |
| Plusieurs moniteurs sur un même plan | oui pour les écrans d'une grille ; le plan sans bord (`pan`) est un par moniteur |
| Changer de moteur de rendu en cours de session | non : un avis dit que ce sera à la prochaine |

Restent à juger par une main et des yeux : les écrans HDR et 240 Hz, un vrai pavé tactile, la sensation de l'aimant et des gestes, et une session entière affichée par wgpu.

## Choix

- **Valeurs par défaut.** Celles d'Hyprland, que les duels vérifient : `master.ratio = 0.55`, `dwindle.smart_split = false`. Les valeurs de la spécification (0,60, `true`) sont des réglages.
- **Noms.** Le dossier reste `tuiles/`, les identifiants en français, les noms publics en anglais.
- **Mesures.** `cargo run --release -p kinesis-core --example mesures` ; les chiffres sont dans [mesures-dispositions.md](mesures-dispositions.md).
