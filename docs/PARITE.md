# PARITE.md

L'état exact de la parité avec Hyprland 0.57.2, ticket par ticket : ce qui
est servi, ce qui attend autre chose, et la décision prise. Chaque écart
porte sa raison et ce qui le referait. Le critère d'un attendu qui exige ce
que seule la vraie machine (une carte, un écran, une session) peut juger
n'est pas contourné : il est dit écart, tel quel.

Les décisions attendues ici le sont avec une date et leur auteur — plus
aucune ligne « à faire » sans décision (PAR-1, la fin du lot 4).

## Affichage : HDR et couleurs (AFF-6)

Ticket : « HDR et couleurs, selon la décision de P4. *Fait quand* une vidéo
HDR s'affiche juste ; sinon, l'écart est inscrit dans `PARITE.md`. »

**La décision de P4** (`docs/HDR.md`, 21 décembre 2026, MLG-754) : « GLES
seul. Vulkan n'est pas nécessaire au HDR. » — composer dans une image
flottante 16 bits en lumière linéaire, convertir vers l'écran en une passe ;
offrir `color-management-v1` et `color-representation-v1`, dont les
interfaces Rust existent déjà dans `wayland-protocols` ; transmettre à
l'écran `HDR_OUTPUT_METADATA`, `Colorspace` et `max bpc`. Le HDR lui-même ne
peut être déclaré fait que sur un écran HDR — aucun des trois écrans de ce
poste ne l'annonce dans son EDID, et Hyprland le dit de même.

### Ce qui est servi

- **La chaîne GLES garde ce qu'on lui donne** (`surface.rs`, essais GLES sur
  la RTX 3070) : dix bits par canal se rendent et se relisent intacts,
  deux niveaux adjacents sur 1023 restent distincts
  (`dix_bits_garde_ses_niveaux`) ; le flottant 16 bits garde ses lumières
  au-delà du blanc (l'essai de P4) et se convertit vers le 8 bits d'un écran
  SDR en une passe, ses sur-blancs bornés et non repliés
  (`le_flottant_se_convertit_en_une_passe`).
- **Les formats élargis servis aux clients** (`etat.rs`, `surface.rs`) : le
  global `wl_shm` annonce les huit formats que le rendu GLES porte — les
  quatre ordres 8 bits, `Abgr2101010`/`Xbgr2101010` (RGB10_A2) et
  `Abgr16161616f`/`Xbgr16161616f` (RGBA16F). Une fenêtre cliente écrite en
  dix bits ou en flottant est acceptée et rendue telle quelle : les essais
  banc lisent au pixel les couleurs d'une fenêtre `Abgr2101010` et d'une
  fenêtre `Abgr16161616f` sur la capture 8 bits (`couleurs.rs`), ce qui
  prouve l'acceptation et la chaîne sans conversion — la valeur qu'un écran
  large lirait de ces pixels attend l'écran qui le peut (écart plus bas).
- **Le refus propre d'un format non porté** (`Argb2101010`, l'ordre que le
  GLES de smithay n'upload pas) : le client est averti à son premier tampon
  et s'arrête là, le journal le dit, Kinesis continue de composer, les
  autres fenêtres sont intactes (`an_impossible_format_is_refused_without_a_fall`,
  QUA-3).
- **La sortie DRM sonde les formats larges** (`ecran.rs`) : à la première
  image, un tampon de la taille de l'écran en `Abgr2101010` puis en
  `Abgr16161616f` est offert au moteur d'affichage en commit d'essai, et
  lâché aussitôt ; ce que la carte accepte est journalisé
  (« formats de l'écran sondés »), ce qu'elle refuse aussi, sans rien
  supposer. La règle écran `bitdepth = 10` (Hyprland `bitdepth = 10`,
  sortie en `DRM_FORMAT_XRGB2101010` chez eux) demande les dix bits : les
  tampons de l'écran sont alors créés d'abord en `Abgr2101010`, et la carte
  qui refuse retombe en 8 bits sans mentir (`depth` dans l'état dit ce
  qui court, `ten_bits_wanted` ce qui est demandé).
- **Les métadonnées HDR vers l'écran** (`ecran.rs`) : les propriétés
  `HDR_OUTPUT_METADATA` (connecteur), `COLORSPACE` (CRTC) et `max bpc`
  (connecteur) sont lues à l'ouverture (« écran pris », `hdr_metadonnees`,
  `hdr_colorspace`, `hdr_max_bpc`). Quand la décision demande l'HDR — la
  règle écran `cm = hdr` ou `hdredid`, Hyprland `configuredHDR` — le blob
  `hdr_output_metadata` UAPI est écrit à la main sur le descripteur du
  périphérique (blob créé par drm-rs, commit atomique du connecteur, la
  même voie que le flip asynchrone d'AFF-5, à l'abri des commits en vol) :
  eotf 2 (ST 2084 PQ), primaires BT2020 et blanc D65, luminances d'aménagement
  aux défauts de Hyprland (80 nits max, 0,2 nits min). Décision prise au
  ticket : **le contournement à la main rend la modification de smithay
  inutile pour cette partie** — la note de P4 disait qu'elle demanderait à
  modifier smithay ; le flip asynchrone d'AFF-5 a ouvert la voie qu'elle
  emprunte.
- **Le vœu et l'arme sont dits** (`renders` de l'état IPC) : `hdr_wanted`/
  `hdr_on` et `ten_bits_wanted`/`depth` — le même couple honnête que
  le `vrr_wanted`/`vrr_on` d'AFF-5. Au banc, sans écran, le vœu seul est
  dit ; l'essai le montre (`the_cm_rule_of_the_screen_asks_for_hdr`,
  `the_bitdepth_rule_asks_for_ten_bits`).
- **Les réglages du corpus** : `render.cm_auto_hdr` (Hyprland
  `render:cm_auto_hdr`) est pris et porté par `display.auto_hdr`
  (`kinesis.lua`, `types/kinesis.meta.lua`) ; les règles écran `cm` et
  `bitdepth` sont servies (`hl.workspace_rule`, formes dans
  `champs.txt`), avec leurs neuf modes de Hyprland (`NCMType`) ; les
  champs voisins sans effet (`sdr_eotf`, `sdrbrightness`, `sdrsaturation`,
  `icc`, `supports_wide_color`, `supports_hdr`) sont acceptés où ils se
  présentent et restent visibles dans la règle qui les dite. Les clés de
  `hl.config` restées sans objet (`render.use_fp16`, `render.cm_enabled`,
  `render.fp16_sdr_tf`, `render.non_shader_cm*`, `render.ctm_animation`,
  `render.icc_vcgt_enabled`, `experimental.*`, `quirks.*`) sont acceptées
  par `kinesis check` et attendent en attente PAR-1 — chaque décision le
  dit ci-dessous.
- **Le corpus réel ne porte rien de tout cela** : la configuration de
  l'utilisateur (`~/.config/hypr`, 933 lignes) ne contient aucune clé de
  couleur — pas de `cm`, de `bitdepth`, d'`experimental` ni de `render.cm*`.
  Rien à accepter d'elle pour ce ticket ; l'acceptation est prouvée par les
  essais au-dessus, sur la surface de réglages réelle de Hyprland 0.57.2
  (le `hl.meta.lua` livré, d'où viennent `cles.txt` et `champs.txt`).

### Ce qui reste en écart, et pourquoi

1. **Le critère littéral du ticket — une vidéo HDR s'affiche juste —
   attend un écran HDR.** Aucun écran branché ici ne l'annonce (ROG PG279Q,
   PX7 Prime, XENEON EDGE ; la décision P4 le notait déjà). Ce qui attend
   l'écran : la lecture réelle des pixels larges par le moteur d'affichage,
   la bascule du mode (le driver qui prend le metadata peut changer le mode
   du connecteur), et le jugement à l'œil. La chaîne complète est branchée :
   règle → décision → blob → commit, refus honnête partout.
2. **Le protocole color-management n'est pas servi.** Smithay à la révision
   épinglée (0316804) ne porte ni `xx-color-management-v4` ni
   `color-management-v1` : pas de module `src/wayland/color_management`, pas
   de métadonnées HDR dans son API de surface. La proposition amont
   ([PR #1143](https://github.com/Smithay/smithay/pull/1143), ouverte en
   2023) est toujours un brouillon ; Hyprland 0.57.2 sert
   `wp_color_manager_v1` en entier (il annonce ses primaires, fonctions de
   transfert et descriptions d'image dans `src/protocols/ColorManagement.cpp`).
   Les interfaces Rust du protocole existent dans `wayland-protocols` 0.32
   (`wp::color_management::v1`, `wp::color_representation::v1`, feature
   `staging`) — le service à la main à la manière de `tearing-control`
   (AFF-5) est possible mais ne montre rien sans le côté rendu : smithay ne
   sait pas convertir un espace de couleurs à l'autre, et c'est le côté
   rendu qui décide de la valeur. Décision : **servir le protocole quand
   smithay saura convertir** — un service à moitié mentirait aux clients
   (ils croiseraient l'annonce d'une gestion des couleurs qui n'existe pas).
   Le point d'accroche est posé dans le code : `rendu.rs::image_hdr` lit
   aujourd'hui rien (aucun client ne peut décrire son image) et dira la
   description d'image d'une surface quand un smithay la portera ;
   `render.cm_auto_hdr` (`display.auto_hdr`) attend cette déclaration pour
   armer l'HDR d'un plein écran seul (`cm_auto_hdr_is_taken_and_arms_nothing`
   montre l'état honnête).
3. **`Colorspace` et `max bpc` sont lus, non écrits.** La propriété
   `COLORSPACE` du CRTC prend une valeur propre au driver (énumérée dans la
   propriété elle-même) : la bonne valeur se lit sur un écran qui accepte le
   metadata, pas avant. `max bpc` idem — écrire sa borne sans l'écran qui
   la juge est un pari, pas une décision.
4. **Les luminances du blob sont celles des défauts de Hyprland** (80/0,2
   nits, `max_cll`/`max_fall` à 0) : celles du vrai écran viennent de son
   EDID (Kinesis n'en lit pas encore) ou de la description d'image du
   client (protocole en écart 2). Sur l'écran HDR réel, l'une ou l'autre
   porte remplira le blob.
5. **`render.use_fp16` sans objet.** Chez Hyprland le réglage demande un
   tampon interne flottant pour la composition ; Kinesis compose
   directement dans le tampon de sortie et garde le flottant quand l'écran
   en prend un (sondage `Abgr16161616f`). Le réglage est accepté (attente
   PAR-1) et sans effet : il n'y a pas de second tampon à demander flottant.
6. **La chaîne nichée (`hote.rs`) suit la même décision** (`demander_profondeur`
   : dix bits quand une règle le demande, les dmabuf exportés portent le
   format), mais elle ne se joue pas au banc : l'hôte qui refuse le format
   large ne montre rien de la fenêtre. Écart joué sur la vraie session,
   avec l'utilisateur.

#
## Fenêtres : groupes en onglets et espace spécial (FEN-3, REN-2 bis)

**Servi** : groupes (toggle/into/out/cycle/swap/lock/auto-group — sémantique
prise à l'oracle), un groupe de N compte pour un occupant ; espace spécial
`special:magic` par écran (créé à la volée, `activespecial` avant/après le
focus selon le chemin, détruit s'il se vide de lui-même, survit caché vide) ;
barre d'onglets rendue copie pixel de l'oracle (21 px, cellules égales,
actif/inactif/verrouillé) ; clic d'onglet montre le membre et donne le
clavier. Le duel hyprctl passe **sans** la tolérance des 21 px : l'écart
FEN-3 du duel est refermé.

### Écarts restants, avec décision

1. **Un groupe flotte, se déplace et change d'espace d'un bloc** (QUO-9),
   comme sous Hyprland. Seul refus : épingler une fenêtre groupée. La vue
   tient des fenêtres, pas des groupes. **Décision : écart ouvert.**
2. **La sortie et la dissolution d'un groupe** rendent les mêmes places
   qu'Hyprland (QUO-9) : `groups_against_hyprland` compare places, onglets,
   mode et fenêtre active, en `dwindle` et en `master`. Le défilant n'y est
   pas : son propre duel a encore des écarts de vue (RAN-2).
3. **Les réglages `group.*`** ont leur effet (QUO-9), sauf `blur`, les
   familles et graisses de police, les dégradés à plusieurs couleurs et les
   `rounding_power` de la bande. **Décision : police unique (QUA-6) ; le
   reste, écart ouvert.** Cette police a les lettres latines et 87 signes
   courants (QUO-29) ; toute autre écriture y est une case vide, là où
   Hyprland prend une police du système.
4. **Les gestes sur la bande** (QUO-9) : molette, clic du milieu, onglet
   tiré, fenêtre lâchée sur un groupe. Écrits d'après le code d'Hyprland,
   jugés chez nous seulement : le banc ne pilote pas la souris de l'oracle.

## Entrées (ENT-1)

**Servi** : classification evdev (clavier/souris/pavé tactile MT),
`hl.device` par appareil, dispositions par clavier qui parle, hot-plug
inotify, pavé deux doigts + taps, gestes à deux doigts et plus
(`hl.gesture`, QUO-4), transmis aussi au client par `pointer-gestures`.
Écran tactile : chaque doigt va à la surface qu'il touche (`wl_touch`), et
`input.touchdevice.*` dit quel moniteur la dalle couvre et son sens.
Raccourcis : accords, `long_press`, `click`, `drag`, `transparent`.

### Écarts restants, avec décision

1. **Gestes** (`hl.gesture`, QUO-4). Seul l'écran suit les doigts pas à
   pas ; l'espace spécial, le plein écran, le flottant et la fermeture
   agissent au seuil, avec leur animation ordinaire, et se défont si les
   doigts s'arrêtent court. Reconnaître un geste est de nous (libinput n'est
   pas là) : seuils réglés sur un pavé fabriqué par le noyau, pas encore sur
   un vrai. `workspace_swipe_touch*` (écran tactile) et `close_max_timeout`
   sont sans effet. **Décision : acceptés**, à revoir à l'usage.
   **Raccourcis :** `switch:`, `dont_inhibit`, `allow_input_capture` et
   `device` restent sans effet.
2. **Souris :** `accel_profile`, `sensitivity` et `force_no_accel` donnent les
   nombres de libinput (QUO-5). Le trackpoint et le pavé tactile, qui ont
   chez elle des courbes à eux, n'ont que `sensitivity`, linéaire ;
   `scroll_points` est sans effet. **Décision : acceptés**, faute de
   matériel pour en juger.
3. **Les ~20 champs `hl.device` sans équivalent evdev brut** (`scroll_points`,
   `active_area_*`, `rotation`…) : acceptés, avis « sans effet ». **Décision :
   ils restent acceptés sans effet** — leur effet chez Hyprland passe par
   libinput, que le projet remplace ; chacun est nommé dans l'avis.
4. **Écran tactile.** `input.touchdevice.transform = 0` suit la rotation du
   moniteur, là où Hyprland laisse la dalle droite. Une bande de titre, un
   plan reculé et un menu à fermer du dehors se jouent à la souris, par le
   premier doigt. `xdg_toplevel.move` au doigt, les gestes au bord de
   l'écran, `output` par `hl.device` et les tablettes à stylo restent sans
   effet. **Décision : acceptés**, à revoir à l'usage.
5. **Un seul siège** : répétition et verr.num suivent le clavier qui parle.
   **Décision : accepté** — deux claviers simultanés à dispositions
   différentes est un cas que le banc ne peut même pas construire.

## Saisie de texte (ENT-2)

**Servi** : text-input v3 + input-method v2, compose kbvm (´+e → é), arbitrage
IM/Kinesis.

### Écarts restants, avec décision

1. **fcitx5 en GTK/Qt/Electron** se joue au poste (fcitx5 absent de la
   machine — un substitut répond à son nom ; les clients de test parlent le
   même contrat et passent). **Décision : jugé au poste à la reprise** ;
   rien de plus à coder tant que le poste ne dit pas le contraire.
2. **Les fenêtres de candidats IM** (`zwp_input_popup_surface_v2`) sont
   gardées mais non dessinées. **Décision : dessinées au lot 5** (même
   chemin de rendu que les menus, `parent_geometry` existe).
3. **Les IM imposant leur keymap** ne sont pas re-décodés. **Décision :
   accepté** — fcitx5 n'en envoie pas ; le cas attend un IM réel au poste.

## Verrouillage et secours (SEC-1, SÛR-1)

**Servi** : verrou qui survit à la mort de hyprlock (noir plein, saisie
bloquée, reprise par un second verrou), surfaces de verrou rendues,
secours systemd (rapport de plantage daté, relance, garde anti-boucle,
console tty2).

### Écarts restants, avec décision

1. **Le pointeur est livré à la surface du verrou** depuis QUO-3 (clics et
   molette compris) ; les boutons du vrai hyprlock répondent (QUO-7).
2. **Pas de watchdog `sd_notify`** (la surveillance est la relance sur
   échec + la garde). **Décision : refusé pour l'instant** — un watchdog
   tuerait un compositeur sain suspendu (AFF-1) ; à reprendre si un
   blocage réel sans panique se manifeste.
3. **tty2 est bash direct, sans pile PAM.** **Décision : accepté** — la
   console de secours n'authentifie rien (elle est root par amorce, hors
   session graphique).
4. **Le retour vers Hyprland** se joue chez l'utilisateur (sa console d'un
   autre VT reste le vrai secours). **Décision : documenté au poste** —
   la VM n'a pas de second Hyprland à rendre.

## XWayland (X11-1)

**Servi** : Xwayland lancé dans tous les modes, fenêtres X11 comme les
autres, presse-papiers et sélection primaire deux sens, glisser deux sens
(QUO-6), force_zero_scaling, session DRM essayée. Chaque écran virtuel est,
pour X11, l'écran de Xwayland : ses coordonnées partent de son coin. Menus,
bulles et lanceurs X11 (`override-redirect`) dessinés au-dessus des fenêtres,
cliquables, sur tous les écrans (QUO-21).

### Écarts restants, avec décision

1. **Steam** n'est pas jouable en essai automatisé. **Décision : écart
   littéral assumé, à jouer au poste.** Une application Java (Swing), elle,
   est essayée : tuile, menu, choix à la souris.
2. **Les menus X11 ne paraissent pas dans `hyprctl clients`**, où Hyprland
   les liste ; **décoration serveur X11 non dessinée**
   (bordure Kinesis seulement) ; **`xwayland.enabled`,
   `create_abstract_socket`, `use_nearest_neighbor` sans effet** ;
   **`X11Wm::new_selection` ne flush pas** (contourné par roundtrip).
   **Décisions :** décoration serveur refusée (le décor
   Kinesis est celui du lot) ; les trois champs restent acceptés sans
   effet (les défauts d'Hyprland les laissent off) ; le flush est noté
   P6 (notre fork de smithay le fermera).

## Moniteurs (AFF-2, QUO-20)

**Servi, au banc** : plusieurs écrans, échelle, rotation, miroir, branchement ;
chaque espace garde son écran ; focus, déplacement et échange d'espaces d'un
écran à l'autre, comparés à Hyprland.

### Écart restant, avec décision

1. **Une seule carte à la fois** : la session prend la première qui a un écran
   branché, et allume tous les siens (QUO-23). **Décision : accepté** ; le
   poste a ses écrans sur une seule carte.
2. **D'une règle `hl.monitor`, `mirror`, `modeline`, un nom `desc:` et
   l'échelle `auto`** (1 au lieu d'un choix selon la taille) ne sont pas
   servis en session. **Décision : à revoir à l'usage** (QUO-15).
3. **Un miroir ne montre pas les couches** de l'écran qu'il copie, et les avis
   de Kinesis ne s'affichent que sur le premier écran. **Décision : accepté.**
4. **Une action qui change de moniteur pose la souris au milieu** du nouveau ;
   Hyprland la pose sur la fenêtre visée. **Décision : accepté.**

### Les couleurs d'un écran (QUO-27)

`wlr-gamma-control` répond et refuse comme Hyprland : un seul programme à la
fois par écran, une table d'une autre taille est une faute du client, l'écran
reprend ses couleurs quand le programme se ferme ou tombe. La carte applique la
table (`GAMMA_LUT`) ; le changement attend au plus un balayage.

1. **Une carte sans table** (machine virtuelle, fenêtre du bac) : Hyprland
   refuse, Kinesis dessine la teinte par une passe de plus. Une fenêtre en plein
   écran n'y passe donc plus telle quelle. **Décision : écart voulu.**
2. **`hyprsunset` ne marche pas** : il parle `hyprland-ctm-control`, un
   protocole privé d'Hyprland. `wlsunset` et `gammastep` font la même chose par
   le protocole commun. **Décision : accepté**, tant que rien ne le demande.

## Fenêtres urgentes (VIV-2)

**Servi et essayé** contre Hyprland : `misc.focus_on_activate`, la règle du
même nom, `suppress_event`, le jeton sans geste, `urgent_or_last`.

1. **Un jeton vaut s'il cite la dernière entrée du clavier ou de la souris, ou
   plus tard** ; Hyprland accepte aussi un geste plus ancien du même client.
   **Décision : accepté.**
2. **`ext-workspace` ne dit pas l'état urgent** d'un espace ; `has_urgent` et
   l'évènement `urgent` le disent. **Décision : à revoir à l'usage** (QUO-15).

## Zoom du plan (ZOO-1)

Un ajout à nous, sans équivalent dans Hyprland. Écarts connus :

1. **Hors de 100 %, le flou s'éteint**, sous les fenêtres et sous les
   couches. **Décision : accepté**, il revient avec 100 %.
2. **À 150 %, le texte est agrandi**, pas redessiné par les programmes.
   **Décision : accepté.**
3. **Un seul moniteur recule à la fois**, celui de la souris.
   **Décision : accepté.**
4. **Dans l'atlas (ZOO-2)**, une fenêtre épinglée, en veille ou en
   superposition (`special`) ne se porte pas d'un écran à l'autre comme les
   autres : épinglée ou en veille, un clic y mène ; d'un espace `special`,
   elle rejoint l'écran où on la pose. Une flottante posée sur un autre écran
   s'y centre. **Décision : à revoir à l'usage** (QUO-15).

## Un univers par moniteur

Un ajout à nous : `hl.workspace_rule` prend `universe`, `workspaces` et `columns`
pour un moniteur (`m[DP-4]`, ou `m[*]` pour tous). Sans cette règle, rien ne
change. Écarts connus, une fois la règle posée :

1. **Chaque moniteur compte ses écrans à partir de 1.** Le raccourci `ALT + 3`
   mène au troisième du moniteur actif, là où Hyprland va à l'écran 3 où qu'il
   soit. Le numéro que lisent les programmes reste unique (101, 102… sur le
   deuxième moniteur), et `localId` donne l'autre. **Décision : accepté.**
2. **Un écran au-delà du nombre voulu se ferme**, ses fenêtres rejoignent le
   dernier. **Décision : accepté.**
3. **`universe = "pan"` n'a pas d'écrans, mais un seul plan sans bords.** Les
   numéros y sont des lieux, là où la grille aurait ses écrans : `hyprctl
   workspaces`, le socket d'événements et `ext-workspace` continuent de dire des
   espaces, et une fenêtre est dans celui dont elle est le plus près. Toutes les
   fenêtres flottent, quel que soit `layout` ; aller ailleurs met fin à un plein
   écran ; un favori n'y garde que le lieu, pas la place de chaque fenêtre.
   Passer de la grille au plan, ou l'inverse, ne change le numéro d'aucune
   fenêtre. **Décision : accepté.**
4. **Sur ce plan, les doigts ont un sens sans qu'on l'écrive** (MLG-852) :
   trois doigts mènent la vue partout, avec leur élan ; pincer à trois, ou à
   deux hors d'une fenêtre, recule du plan autour de la souris et s'arrête à
   100 %. Un `hl.gesture` posé pour les mêmes doigts et le même sens passe
   avant ; sinon, le programme sous la souris n'entend rien de ces gestes.
   L'action `"workspace"` y mène la vue de la même façon, à la vitesse
   `gestures.plane_speed` et non selon `gestures.distance`.
   **Décision : accepté.**
5. **Sur ce plan, la vue va à la fenêtre demandée** (MLG-858) : par un raccourci,
   la barre, son numéro ou la fermeture d'une autre, celle qui ne se voit pas
   entière prend le milieu de la vue. Une fenêtre déjà entière ne fait rien
   bouger, ni celle que la main désigne. `window.center` mène la vue à la
   fenêtre, là où Hyprland déplace la fenêtre : ses voisines restent autour
   d'elle. Amenée d'un autre moniteur, même à la souris, une fenêtre se pose à
   côté de celles qu'elle couvrirait (MLG-859). **Décision : accepté.**
6. **Ce plan est nu** (MLG-860) : ni cadre d'écran, ni carte, ni grille, de près
   comme de loin. Seuls les lieux que l'on a posés y disent leur nom, de loin
   (`kinesis.dsp.workspace.set_here`, ou `bookmark.save`, qui pose et nomme).
   Le raccourci de `window.drag` mène la vue quand il n'y a pas de fenêtre sous
   la souris, là où Hyprland ne fait rien ; de loin, le bouton gauche seul le
   fait aussi. Une carte existe depuis (DISP-11, `free.minimap`) : elle est
   éteinte tant qu'on ne la demande pas. **Décision : accepté.**
7. **Une fenêtre qui ne flotte qu'à cause de ce plan** prend une tuile en
   arrivant sur un écran qui en a (MLG-864). Une fenêtre flottante par une
   règle, par nature ou par choix le reste partout. **Décision : accepté.**

## Changer de layout (DISP-2)

1. **Un layout que l'on quitte est gardé, et revient tel quel** : arbre, parts,
   colonnes, places du plan libre. Hyprland le refait à neuf à chaque changement.
   La première fois, l'ordre est le sien. **Décision : accepté** (spécification
   du 2027-01-01).
2. **Revenir sur le plan libre rend les places qu'on y avait laissées**, et non
   celles des tuiles du moment, comme jusque-là (DRI-1). Seule la première
   conversion garde la boîte des tuiles. **Décision : accepté.**
3. **Une fenêtre flottante par choix ou par règle le reste** en quittant le plan
   libre ; elle prenait une tuile. **Décision : accepté.**
4. **`kinesis.dsp.workspace.layout` change un seul écran**, l'emporte sur les
   règles d'écran et tient après un redémarrage. `hl.dsp.layout` les change tous,
   comme Hyprland. **Décision : accepté.**

## Tailles minimales des tuiles (DISP-3)

1. **Une tuile respecte la taille minimale de sa fenêtre.** Hyprland l'ignore :
   le programme déborde ou se coupe. Tant qu'aucun minimum n'est en jeu, le
   partage est le même au pixel. `windows.respect_min_size = false` l'éteint.
   **Décision : accepté** (spécification du 2027-01-01).
2. **`misc.size_limits_tiled` reste sans effet.** **Décision : accepté**,
   l'option ci-dessus en tient lieu pour le minimum.

## Tuiles qui changent ensemble (DISP-4)

1. **Les tuiles attendent la nouvelle image des autres, 150 ms au plus**, puis
   partent dans la même image. Hyprland laisse chaque programme à son heure.
   `windows.sync_timeout = 0` fait de même. **Décision : accepté**
   (spécification du 2027-01-01).

## Messages des layouts (DISP-7)

1. **Kinesis en comprend de plus qu'Hyprland** : `balance`, `resetratios`,
   `weight`, les largeurs en pixels (`800px`) et `fit_method = "smart"`.
   Hyprland les refuse. **Décision : accepté**, rien de ce qu'Hyprland
   comprend ne change de sens.
2. **Après `preselect`, l'endroit choisi se voit.** Hyprland ne montre rien.
   `dwindle.split_preview = false` fait de même. **Décision : accepté.**

## Monocle (DISP-8)

1. **Une fenêtre prend la place d'une autre en fondu, et une étiquette dit
   laquelle on voit.** Hyprland change d'un coup et ne dit rien.
   `monocle.transition = "none"` et `monocle.indicator = false` font de même.
   **Décision : accepté.**
2. **Kinesis comprend en plus** `focus N`, `focus last`, et `noloop` après
   `cyclenext` et `cycleprev`. **Décision : accepté**, rien de ce
   qu'Hyprland comprend ne change de sens.
3. **L'étiquette ne montre pas l'icône du programme.** Kinesis ne lit pas les
   icônes. **Décision : écart gardé**, le titre suffit à reconnaître la
   fenêtre.

## Second moteur de rendu (DISP-6)

1. **wgpu n'annonce pas les tampons vidéo NV12 et voisins** aux clients, que
   GLES et Hyprland servent. Ils donnent alors une image RVB. GLES, le défaut,
   ne change pas. **Décision : accepté** tant que wgpu est au choix.

## Protocoles restants (PRO-3)

**Servi et essayé** : presentation-time, relative-pointer, pointer-warp,
fifo, commit-timing (timer calloop), alpha-modifier (vérifié au pixel),
pointer-constraints (verrou + confinement), security-context, drm-lease
(refus propre au banc).

### Écarts restants, avec décision

1. **`commit_timing_state`** n'existe dans aucune version publiée de
   commit-timing v1 : **l'essai juge le contrat réel** (tenue jusqu'à
   l'heure, présentation ≥) — décision : rien à faire.
2. **`drm-lease` en réel** attend une vraie carte qui loue (le banc
   logiciel n'a rien à louer ; virtio-gpu ne sait pas). **Décision :
   mesuré à la session réelle**, avec l'utilisateur.
3. **pointer-warp : le numéro de série d'entrée n'est pas vérifié**
   (smithay ne l'expose pas au handler). **Décision : accepté** — honoré
   sous le focus + position dedans, documenté.
4. **L'échappatoire des contraintes** : `kinesis.dsp.release_pointer`,
   sur `ALT + Échap`, libère la souris jusqu'au clic suivant dans la
   fenêtre (QUO-11). **Décision : ajout à nous**, Hyprland n'en a pas.
5. **Les protocoles hyprland-*** : hyprdesk n'en lie aucun (grep sources
   et binaires). **Décision : rien à implémenter** — la voie portails
   wlr/gtk actée couvre (DEPENDANCES-HYPRLAND §2), essayée avec Firefox et
   OBS (QUO-16). Écart : le portail wlr ne partage pas de zone.

## Accessibilité (A11Y-1)

**Servi et essayé** : zoom d'écran (étapes, plus proche pixel, le point
sous le pointeur ne bouge pas, avis annoncé), mouvement réduit
(animations coupées, caméra directe), focus annoncé (foreign-toplevel +
états corrigés).

### Écarts restants, avec décision

1. **Orca suit le focus** se joue au poste (AT-SPI va aux applications ;
   le bus de session du bac est absent à dessein). **Décision : jugé au
   poste à la reprise**, tout ce que Kinesis fournit est servi et prouvé.
2. **Les fenêtres de candidats** sont dessinées et placées comme sous
   Hyprland (QUO-8), sauf sous le verrou, où rien d'une autre application
   ne se montre. **Décision : accepté.**
3. **Sous les couches** (QUO-20), `hl.layer_rule` floute comme Hyprland
   (`blur`, `ignore_alpha`, `xray`) ; `blur_popups`, `dim_around`, `order`,
   `above_lock` et `no_screen_share` restent sans effet. **Pour les
   fenêtres : variantes non-Kawase, `xray`, flou des popups et
   `input_methods`, `special`, `proportional`** : réglages tenus, passes
   non dessinées. **Décision : le noyau Kawase porté est celui de
   Hyprland 0.57 ; les variantes attendent un besoin réel mesuré**
   (personne dans le corpus ne les règle) — noté identique.
4. **L'ondulation du flou amortit un peu plus fort chez nous** sur les
   transitions raides (pire ~23 niveaux). **Décision : écart accepté et
   écrit** — shaders, offsets et passes identiques ; la source du
   lissage supplémentaire n'est pas cernée, le critère « flou qui se
   voit et ne coûte pas » est tenu.
5. **Les fermetures, les fondus, `border` et `borderangle`** s'animent et
   se comparent à Hyprland, styles compris (QUO-10). `fadeDim`,
   `fadeDpms`, `fadeGlow`, `shadowangle`, `glowangle`, `zoomFactor` et
   `monitorAdded` restent sans effet ; `workspaces*` est le ressort de la
   caméra. **Décision : écart ouvert.**
6. **La souris traverse les coins arrondis** et touche ce qu'on y voit
   (QUO-11) ; Hyprland la garde sur la fenêtre. **Décision : écart voulu.**
7. **`cursor.zoom_factor`** est mappé et sert de loupe : **servi**.
8. **Les fenêtres translucides par leur seul tampon (opacité 1) ne
   déclenchent pas le flou** : **décision : accepté** — Hyprland lui-même
   déclenche sur l'opacité annoncée ; le cas attend un client qui
   l'annonce.

## Réglages acceptés sans effet (récapitulatif des décisions)

- **Couleurs** : `render.use_fp16` (pas de second tampon à demander),
  `render.cm_enabled`, `render.fp16_sdr_tf`, `render.non_shader_cm*`,
  `render.ctm_animation`, `render.icc_vcgt_enabled` (le protocole attend
  smithay — écart 2 de la section couleurs), `experimental.*`, `quirks.*`.
  **Décision : acceptés, sans effet, datés** — chacun nomme le smithay
  qui les porterait.
- **Entrées** : les ~20 champs `hl.device` sans équivalent evdev brut
  (décision ENT-1 ci-dessus).
- **XWayland** : `enabled`, `create_abstract_socket`,
  `use_nearest_neighbor` (décision X11-1 ci-dessus).

## Ce qui se juge chez l'utilisateur (recapitulatif)

- **NVIDIA réel** : dix cycles de veille (AFF-1), sans scintillement
  (AFF-3), compteur de composition à zéro (AFF-4), un jeu qui arme VRR
  seul (AFF-5) — `cargo xtask session` depuis une console.
- **Un écran HDR branché** : la vidéo juste (AFF-6).
- **Orca au poste** : le focus suivi (A11Y-1).
- **Steam et une application Java** : XWayland en vraie grandeur (X11-1).

## Ce qui ferait changer quelque chose

- Un écran HDR branché : le critère littéral se joue, les luminances se
  remplissent, `Colorspace`/`max bpc` s'écrivent, la valeur des pixels
  larges se lit.
- Smithay qui porte `color-management-v1` (PR #1143 fusionnée ou notre
  service à la main accompagné d'un chemin de conversion) : `image_hdr`
  prend sa source, `cm_auto_hdr` arme, `render.cm_enabled` et
  `experimental.wp_cm_1_2` trouvent leur objet.
- Un moteur Vulkan chez smithay (PR #2165) : la décision P4 le prévoit —
  ce serait aux mesures de P5 de le vouloir.
