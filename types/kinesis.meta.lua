---@meta
-- L'API de Kinesis, pour la complétion et la vérification dans l'éditeur.
-- `kinesis --types` écrit ce fichier. `kinesis` offre aussi tout ce qu'offre
-- `hl`, l'API d'Hyprland.

---Une couleur, sous la forme "#rrggbb".
---@alias kinesis.Color string

---Une bordure : une couleur, `#rrggbb` ou `#rrggbbaa`, ou plusieurs, jusqu'à
---dix, qui se fondent l'une dans l'autre selon un angle en degrés.
---@alias kinesis.Gradient string|{ colors: string[], angle?: number }

---@class kinesis.Motion
---Vivacité du glissement d'un écran à l'autre, en rad/s. Plus que zéro.
---@field stiffness? number
---Part de la vitesse qui porte la vue après un lancer, en secondes.
---@field momentum? number

---@class kinesis.Space
---Vide entre deux écrans virtuels, en pixels logiques. Plus que zéro.
---@field gap? number
---Taille d'un écran virtuel, en pixels logiques : largeur, hauteur. Sans elle,
---celle de la vue.
---@field cell? [integer, integer]

---@class kinesis.Windows
---Comment les tuiles se partagent l'écran.
---@field layout? "dwindle"|"master"|"scrolling"|"monocle"|"free"
---Épaisseur de la bordure, de 0 à 255 pixels.
---@field border? integer
---Vide autour de chaque tuile, là où elle a une voisine, de 0 à 255 pixels.
---@field gaps_in? integer
---Vide entre les tuiles et le bord de l'écran, de 0 à 255 pixels.
---@field gaps_out? integer
---Distance de capture de l'aimantation du plan libre (DRI-3), de 0 à 255
---pixels : 0 l'éteint, les autres plans n'y sont pas soumis.
---@field snap? integer
---Une fenêtre qui demande le clavier le reçoit ; faux, elle devient urgente.
---@field focus_on_request? boolean
---Tirer le bord d'une fenêtre à la souris la redimensionne.
---@field resize_on_border? boolean
---@field respect_min_size? boolean
---@field sync_timeout? integer
---Jusqu'où autour du bord on le prend, de 0 à 255 pixels logiques.
---@field border_grab_area? integer
---Le curseur dit de quel côté le bord se tire.
---@field border_cursor? boolean
---Bordure de la fenêtre active.
---@field active? kinesis.Gradient
---Bordure des autres.
---@field inactive? kinesis.Gradient

---@class kinesis.Session
---Au redémarrage, les fenêtres reviennent à leur place, leurs programmes
---relancés (DRI-6).
---@field restore? boolean

---@class kinesis.Edges
---La souris posée contre un bord mène la vue à l'écran voisin (DRI-8), avec
---la fenêtre qu'elle tient.
---@field scroll? boolean
---Les millisecondes avant de partir, et entre deux écrans ; 50 au moins.
---@field delay? integer
---@field corners? kinesis.Corners

---Où mène chaque coin, dit comme un `workspace` : "1", "previous",
---"name:web", "special:magic". Vide, nulle part.
---@class kinesis.Corners
---@field top_left? string
---@field top_right? string
---@field bottom_left? string
---@field bottom_right? string

---@class kinesis.Background
---@field top? kinesis.Color
---@field bottom? kinesis.Color
---Lumière ajoutée au fond par la couche lointaine.
---@field far_dots? kinesis.Color
---Lumière ajoutée au fond par la couche proche.
---@field near_dots? kinesis.Color
---Contour des écrans virtuels.
---@field outline? kinesis.Color
---De 0 (invisible) à 1.
---@field outline_strength? number
---Vitesse de la couche lointaine. 1 : comme la proche.
---@field parallax? number

---@alias kinesis.Orientation "left"|"top"|"right"|"bottom"|"center"

---Le rangement `dwindle` : chaque fenêtre coupe en deux la tuile où elle s'ouvre.
---@class kinesis.Dwindle
---Où va la nouvelle fenêtre : du côté de la souris, avant ou après.
---@field side? "mouse"|"before"|"after"
---Garde le sens de chaque partage, même si sa tuile change de forme.
---@field preserve_split? boolean
---Coupe selon le quart de la tuile où se trouve la souris.
---@field smart_split? boolean
---Tirer un bord ne bouge que ce bord.
---@field smart_resizing? boolean
---Une direction choisie d'avance sert à toutes les ouvertures suivantes.
---@field permanent_direction? boolean
---Coupe côte à côte si la largeur dépasse la hauteur fois ce nombre.
---@field split_width_multiplier? number
---La part de la première moitié, de 0,1 à 1,9. 1 partage en deux.
---@field ratio? number
---La part va à la nouvelle fenêtre, où qu'elle soit.
---@field ratio_to_new? boolean
---Après `preselect`, montre où s'ouvrira la prochaine fenêtre.
---@field split_preview? boolean

---Le rangement `master` : une grande fenêtre, et les autres en pile.
---@class kinesis.Master
---La part de la zone maîtresse, de 0 à 1.
---@field ratio? number
---Ce que devient une nouvelle fenêtre.
---@field new_status? "slave"|"master"|"inherit"
---Où elle va dans la pile, par rapport à la fenêtre active.
---@field new_near_active? "none"|"before"|"after"
---En haut de la pile plutôt qu'en bas.
---@field new_on_top? boolean
---@field orientation? kinesis.Orientation
---Au centre seulement à partir de ce nombre de fenêtres dans la pile.
---@field center_min_stack? integer
---L'orientation en attendant.
---@field center_fallback? kinesis.Orientation
---Centre sur l'écran, barres comprises.
---@field center_on_screen? boolean
---@field smart_resizing? boolean
---Plusieurs maîtresses même s'il ne reste personne dans la pile.
---@field allow_small_split? boolean
---Une fenêtre seule garde la place d'une maîtresse.
---@field keep_position? boolean
---Fermer une fenêtre active la maîtresse.
---@field focus_master_on_close? boolean

---Le rangement `scrolling` : des colonnes sur une bande, et la vue qui suit.
---@class kinesis.Scrolling
---Dans quel sens la bande court, et où vont les nouvelles fenêtres.
---@field direction? "right"|"left"|"down"|"up"
---La largeur d'une nouvelle colonne, en part de l'écran, de 0,1 à 1, ou en
---pixels, comme "800px".
---@field column_width? number|string
---Les largeurs que `colresize +conf` et `-conf` parcourent, séparées par des
---virgules, comme "0.333, 0.5, 800px, 1.0".
---@field column_widths? string
---Comment la colonne de la fenêtre active entre dans la vue : 0 la centre,
---1 l'y fait tenir sans bouger plus qu'il faut, 2 fait de même si une
---voisine tient à côté d'elle, et la centre sinon.
---@field fit_method? 0|1|2|"center"|"fit"|"smart"
---Si la vue suit le focus : 0 jamais, 1 si la fenêtre n'est pas assez
---visible, 2 comme 1, sans rien demander aux clics.
---@field follow_focus? integer
---La part d'une fenêtre qui doit être visible pour que le focus la suive,
---de 0 à 1.
---@field follow_min_visible? number
---Vrai : une colonne seule occupe tout l'écran.
---@field fullscreen_on_one_column? boolean
---Le focus entre colonnes fait le tour de la bande.
---@field wrap_focus? boolean
---`swapcol` fait le tour de la bande.
---@field wrap_swap? boolean
---Combien de pixels des colonnes voisines restent visibles au bord.
---@field adjacent_preview? number

---Le rangement `monocle` : une fenêtre à la fois.
---@class kinesis.Monocle
---Après la dernière fenêtre, la première.
---@field wrap? boolean
---Comment une fenêtre prend la place d'une autre. La durée est celle de
---l'animation `monocle` : 160 ms, sauf si `hl.animation` en dit une autre.
---@field transition? "fade"|"slide"|"scale"|"none"
---Dit quelle fenêtre on voit, et parmi combien, quand elle change.
---@field indicator? boolean
---Combien de temps il reste, en millisecondes.
---@field indicator_timeout? integer

---Le rangement `free`, le plan libre. `windows.snap` dit de combien une
---fenêtre doit s'approcher pour s'aimanter.
---@class kinesis.Free
---Une fenêtre aimantée ne lâche que quand la souris s'en éloigne d'autant, de
---0 à 255 pixels de l'écran ; jamais moins que `windows.snap`.
---@field detach_distance? integer
---Le milieu d'une fenêtre attire celui d'une autre, et la vue le sien.
---@field snap_to_centers? boolean
---Les bords de la vue attirent, et son milieu.
---@field snap_to_view? boolean
---Le pas d'une grille qui attire le coin des fenêtres, en pixels logiques :
---0, aucune.
---@field grid? integer
---Des traits montrent sur quoi la fenêtre qu'on traîne s'aligne.
---@field guides? boolean
---Les touches qui font taire l'aimant tant qu'on les tient, comme "CTRL" ou
---"CTRL SHIFT" ; vide, aucune.
---@field bypass? string
---Où s'ouvre une fenêtre : au milieu de la vue, contre la fenêtre active,
---dans la première place libre, sous la souris, ou là où son programme en a
---eu une la dernière fois. Chaque fois à côté de ce qu'elle couvrirait.
---`island` l'ouvre contre l'active et dans son îlot.
---@field placement? "center"|"near"|"free"|"pointer"|"last"|"island"
---Quand le cadre et le nom d'un îlot se voient : jamais, tant qu'on le tient
---et un moment après y avoir touché, tant que la fenêtre active en est, ou
---toujours.
---@field island_frame? "never"|"touched"|"active"|"always"
---La carte du plan, dans un coin de la vue (DISP-11).
---@field minimap? kinesis.Minimap

---La carte du plan libre : toutes ses fenêtres, l'active en couleur, les
---îlots, et ce que chaque moniteur en voit. Un clic y mène la vue.
---@class kinesis.Minimap
---Quand elle se voit : jamais, pendant que la vue se déplace et un moment
---après, ou toujours. `kinesis.dsp.minimap` l'ouvre et la ferme aussi.
---@field show? "never"|"moving"|"always"
---@field corner? "top_left"|"top_right"|"bottom_left"|"bottom_right"
---Sa largeur, de 80 à 800 pixels logiques ; sa hauteur suit la vue.
---@field size? integer

---Les groupes en onglets, `group` chez Hyprland.
---@class kinesis.Groups
---Une nouvelle fenêtre s'ouvre dans le groupe de l'active.
---@field auto_group? boolean
---Elle se met après l'onglet montré ; sinon, à la fin.
---@field insert_after_current? boolean
---Le clavier suit la fenêtre qui sort d'un groupe.
---@field focus_removed_window? boolean
---Une fenêtre envoyée sur un écran entre dans le groupe qui y est seul.
---@field group_on_move? boolean
---Une fenêtre lâchée sur un groupe y entre : 0 jamais, 1 partout, 2 sur sa bande.
---@field drag_into? 0|1|2
---Un groupe entier peut être lâché dans un autre.
---@field merge? boolean
---De même, sur sa bande d'onglets.
---@field merge_on_bar? boolean
---Une flottante lâchée sur la bande d'un groupe rangé y entre.
---@field floating_into_bar? boolean
---La bordure d'une fenêtre groupée ; l'alpha parle (`#rrggbbaa`).
---@field active? kinesis.Gradient
---@field inactive? kinesis.Gradient
---Dans un groupe verrouillé.
---@field active_locked? kinesis.Gradient
---@field inactive_locked? kinesis.Gradient
---La bande d'onglets, `group:groupbar` chez Hyprland, en pixels logiques.
---@field bar? kinesis.GroupBar

---@class kinesis.GroupBar
---@field enabled? boolean
---Pas de bande pour un groupe d'une seule fenêtre.
---@field hide_single? boolean
---Hauteur d'un titre, sans le trait ni les écarts.
---@field height? integer
---Hauteur du trait qui dit l'onglet actif.
---@field indicator? integer
---@field indicator_gap? integer
---Sous la bande, et au-dessus si `gap_above`.
---@field gaps_out? integer
---@field gap_above? boolean
---Entre deux onglets.
---@field gaps_in? integer
---Les onglets l'un au-dessus de l'autre.
---@field stacked? boolean
---@field titles? boolean
---@field text_size? integer
---@field text_padding? integer
---Vers le haut s'il est positif.
---@field text_offset? integer
---@field text_color? string
---Absente, celle de l'onglet actif.
---@field text_color_inactive? string
---@field text_color_active_locked? string
---@field text_color_inactive_locked? string
---Un fond derrière les titres, de la couleur du trait.
---@field fill? boolean
---Arrondi du trait.
---@field rounding? integer
---Seulement aux deux bouts de la bande.
---@field round_ends_only? boolean
---@field fill_rounding? integer
---@field fill_round_ends_only? boolean
---Le trait de l'onglet qui a le clavier.
---@field active? string
---@field inactive? string
---@field active_locked? string
---@field inactive_locked? string
---La molette sur la bande change d'onglet.
---@field scroll? boolean
---Un clic du milieu ferme la fenêtre de l'onglet.
---@field middle_click_close? boolean

---Vide, un texte laisse le choix à XKB.
---@class kinesis.Keyboard
---Comme "fr", ou "fr,us" pour en avoir deux.
---@field layout? string
---@field variant? string
---@field model? string
---@field options? string
---@field rules? string
---Répétitions par seconde d'une touche tenue.
---@field repeat_rate? integer
---Le temps avant la première répétition, en millisecondes.
---@field repeat_delay? integer
---Verrouillage numérique au démarrage.
---@field numlock? boolean

---@class kinesis.Mouse
---La fenêtre survolée devient active.
---@field follow? boolean
---La molette suit le contenu : un cran vers le bas fait défiler vers le haut.
---@field natural_scroll? boolean
---La vitesse du pointeur, de -1 (lent) à 1 (rapide).
---@field sensitivity? number
---Ce que fait défiler un cran de molette ; 1 en est un.
---@field scroll_factor? number
---Les deux boutons principaux sont échangés.
---@field left_handed? boolean
---La souris reste sur son moniteur quand une action mène à un autre.
---@field no_warps? boolean
---Pixels parcourus, un bouton tenu, avant de déplacer plutôt que cliquer.
---@field drag_threshold? integer
---"adaptive", la courbe de libinput (comme vide), "flat", ou "custom" suivi
---de son pas et de ses points.
---@field acceleration? string
---Les pas bruts de la souris, sans vitesse ni courbe.
---@field no_acceleration? boolean

---Les doigts qui mènent la vue, par `hl.gesture` et l'action "workspace".
---@class kinesis.Gestures
---Pixels parcourus d'un écran au suivant.
---@field distance? integer
---La vue va contre les doigts, comme s'ils la tenaient.
---@field invert? boolean
---La part de la distance au-delà de laquelle l'écran change.
---@field switch_ratio? number
---La vitesse qui le change avant ; 0, aucune.
---@field switch_speed? integer
---Au-delà du dernier écran, un neuf s'ouvre.
---@field create_new? boolean
---Partis d'un côté, les doigts ne vont pas de l'autre.
---@field lock_direction? boolean
---@field lock_threshold? integer
---Plusieurs écrans sans lever les doigts.
---@field endless? boolean
---Aussi les numéros sans fenêtre.
---@field all_numbers? boolean
---La bande de colonnes s'arrête sur une colonne.
---@field snap_to_columns? boolean
---La vitesse de la vue sous trois doigts, sur le plan infini : à 1, tout le
---pavé vaut une vue ; à 0, ils ne la mènent pas.
---@field plane_speed? number

---Les pavés tactiles, avant qu'une règle `hl.device` n'en dispose autrement.
---@class kinesis.Touchpad
---Les doigts traînent la vue : un glissement vers le bas fait défiler vers le haut.
---@field natural_scroll? boolean
---Ce que fait défiler un glissement sur le pavé.
---@field scroll_factor? number
---Une brève pose d'un à trois doigts clique.
---@field tap? boolean
---@field flip_x? boolean
---@field flip_y? boolean

---L'écran tactile.
---@class kinesis.Touchscreen
---@field enabled? boolean
---Le moniteur que couvre sa dalle, par son nom ; `[[Auto]]` le trouve : celui
---intégré à la machine, sinon le premier.
---@field output? string
---Comment la dalle est tournée, comme le `transform` d'un moniteur ; 0, avec
---son moniteur.
---@field transform? integer

---Les fenêtres X11, par Xwayland.
---@class kinesis.Xwayland
---Vrai : les pixels X11 restent bruts, posés sur ceux de l'écran, et nets.
---@field raw_pixels? boolean

---Ce que les écrans peuvent faire de leur balayage : le taux de
---rafraîchissement variable, et les images sans attente des jeux.
---@class kinesis.Display
---Le vrr demandé à chaque écran : 0 jamais, 1 toujours, 2 sur une fenêtre
---plein écran, 3 la même quand elle dit jeu ou vidéo.
---@field vrr? integer
---Les images d'une fenêtre plein écran qui les demandent — par le
---protocole `tearing-control` ou la règle `immediate` — passées sans
---attendre le balayage. Éteint, chaque image attend son tour.
---@field allow_tearing? boolean
---L'HDR qu'une fenêtre plein écran arme seule (AFF-6) : 0 jamais,
---1 quand la fenêtre déclare une image HDR par le protocole
---color-management, 2 la même là où l'EDID dit HDR. Ni l'un ni l'autre
---n'existe encore (PARITE.md) : aucune fenêtre ne l'arme seule.
---@field auto_hdr? integer

---Qui dessine.
---@class kinesis.Render
---`gles`, ou `wgpu` sur Vulkan. Lu au démarrage ; sans Vulkan, GLES dessine.
---@field backend? "gles"|"wgpu"

---Ce qu'une permission dit : tout accordé, ou refusé et journalisé.
---@alias kinesis.Access "allow"|"deny"

---Les portes des protocoles sensibles (SEC-2) : ce qu'un client peut demander.
---Lu à la connexion de chaque client, et chaque refus est journalisé. Les
---défauts suivent Hyprland, dont la maîtrise des permissions est éteinte.
---@class kinesis.Permissions
---La capture des écrans et des fenêtres : `zwlr_screencopy` et la famille
---`ext-image-copy-capture`. Refusée, elle tue proprement le client qui
---insiste, et le journal dit qui.
---@field capture? kinesis.Access
---Les claviers virtuels des méthodes de saisie ; les clients refusés ne les
---voient pas.
---@field virtual_keyboard? kinesis.Access
---Les pointeurs virtuels ; les clients refusés ne les voient pas.
---@field virtual_pointer? kinesis.Access
---La capture des entrées (`hyprland_input_capture`) : jamais servi, décision
---wlr/gtk ; "allow" n'ouvre rien, chaque demande est refusée et dite.
---@field input_capture? kinesis.Access

---Le rangement `free` (DRI-1) : pas de tuile — chaque fenêtre garde une boîte
---absolue sur le plan, posée où elle est créée ou déposée ; rien ne la replace,
---et l'écran reste le cadre de la vue. Passer d'un rangement à l'autre ne perd
---aucune position.

---L'habillage des fenêtres : arrondis, opacité, ombre.
---@class kinesis.Decoration
---Rayon des coins arrondis, en pixels logiques.
---@field rounding? integer
---Courbure des coins : 2 dessine un cercle, davantage un carré.
---@field rounding_power? number
---Opacité de la fenêtre active ; une règle passe devant.
---@field active_opacity? number
---Opacité des autres.
---@field inactive_opacity? number
---Opacité d'une fenêtre en plein écran.
---@field fullscreen_opacity? number
---L'ombre portée derrière chaque fenêtre.
---@field shadow? kinesis.Shadow
---Le flou derrière les fenêtres translucides ; à venir (REN-1).
---@field blur? kinesis.Blur
---La barre de titre au-dessus des fenêtres (REN-2).
---@field title_bar? kinesis.TitleBar
---Ce qui attire l'œil sur une fenêtre (VIV-2).
---@field highlights? kinesis.Highlights

---@class kinesis.Highlights
---Des crochets se referment sur la fenêtre qui prend le clavier.
---@field brackets? boolean
---Une onde part de la fenêtre qui s'ouvre.
---@field ripple? boolean
---Une lueur reste autour d'une fenêtre urgente.
---@field glow? boolean
---Celle des crochets et de l'onde.
---@field color? kinesis.Color
---@field glow_color? kinesis.Color

---La barre de titre d'une fenêtre, comme le module hyprbars de Hyprland la
---dessine ; éteinte, les fenêtres gardent leur allure d'avant.
---@class kinesis.TitleBar
---@field enabled? boolean
---Hauteur de la bande, en pixels logiques.
---@field height? integer
---Les boutons, alignés depuis leur bord.
---@field buttons? ("close"|"maximize"|"fullscreen"|"minimize")[]
---Leur bord.
---@field buttons_side? "left"|"right"
---Une pastille et son signe, le signe seul, ou les feux de macOS.
---@field button_style? "disc"|"symbol"|"lights"
---Ce que lance le bouton `minimize` ; vide, il n'est pas montré.
---@field minimize_command? string
---Couleur de fond de la bande ; l'alpha parle (`#rrggbbaa`).
---@field background_color? string
---Couleur du texte du titre.
---@field text_color? string
---Taille du texte du titre, en pixels logiques.
---@field text_size? integer
---Faux, la bande ne porte pas le titre de la fenêtre.
---@field title? boolean
---Où se tient le titre.
---@field title_align? "left"|"center"
---Côté d'un bouton, en pixels logiques.
---@field button_size? integer
---Marge aux deux bouts de la bande.
---@field padding? integer
---Marge entre deux boutons.
---@field button_padding? integer

---L'ombre d'une fenêtre, comme Hyprland la dessine.
---@class kinesis.Shadow
---@field enabled? boolean
---Jusqu'où l'ombre dépasse, en pixels logiques.
---@field range? integer
---Vitesse du fondu avec la distance.
---@field power? number
---Où elle se tient, `{ x, y }`.
---@field offset? integer[]
---Sa taille, comparée à celle de la fenêtre.
---@field scale? number
---De la fenêtre active ; l'alpha parle (`#rrggbbaa`).
---@field color? string
---Des autres ; absent, la même.
---@field color_inactive? string
---Vrai : un bord net, sans fondu.
---@field sharp? boolean

---Le flou de ce qui se trouve derrière une fenêtre translucide.
---@class kinesis.Blur
---@field enabled? boolean
---@field size? integer
---@field passes? integer
---@field brightness? number
---@field contrast? number
---@field noise? number
---@field vibrancy? number
---@field vibrancy_darkness? number
---@field special? boolean
---@field new_optimizations? boolean
---@field ignore_opacity? boolean
---@field xray? boolean
---@field popups? boolean
---@field popups_ignorealpha? number
---@field input_methods? boolean
---@field input_methods_ignorealpha? number

---Les animations déclarées : les courbes de `hl.curve`, les feuilles de
---`hl.animation`. Les fenêtres ne sont pas animées encore (REN-1).
---@class kinesis.Animations
---Tout le mouvement d'un coup (VIV-3) : `calm` n'en laisse aucun que la main
---ne mène, `cinema` prend son temps.
---@field level? "calm"|"lively"|"cinema"
---@field enabled? boolean
---@field reduced_motion? boolean
---@field curves? table<string, kinesis.Curve>
---@field leaves? table<string, kinesis.Leaf>

---La loupe d'écran de l'accessibilité (A11Y-1) : la vue redessinée,
---agrandie autour du pointeur, aux étapes qu'un raccourci parcourt.
---@class kinesis.Zoom
---@field factor? number
---@field steps? number[]
---@field plane? number[]

---Une courbe : une bézier, dite par ses deux points de contrôle, ou un
---ressort, dit par sa raideur, son frein et sa masse.
---@class kinesis.Curve
---`{ bezier = { { x, y }, { x, y } } }` ou `{ spring = { stiffness = ..., dampening = ..., mass = ... } }`.
---@field bezier? number[][]
---@field spring? { stiffness: number, dampening: number, mass: number }

---Une feuille de l'arbre des animations de Hyprland.
---@class kinesis.Leaf
---@field enabled? boolean
---@field speed? number
---@field curve? string
---@field style? string

---@class kinesis.Settings
---@field motion? kinesis.Motion
---@field space? kinesis.Space
---@field windows? kinesis.Windows
---@field dwindle? kinesis.Dwindle
---@field master? kinesis.Master
---@field scrolling? kinesis.Scrolling
---@field monocle? kinesis.Monocle
---@field free? kinesis.Free
---@field groups? kinesis.Groups
---@field background? kinesis.Background
---@field session? kinesis.Session
---@field edges? kinesis.Edges
---@field decoration? kinesis.Decoration
---@field animations? kinesis.Animations
---@field zoom? kinesis.Zoom
---@field keyboard? kinesis.Keyboard
---@field mouse? kinesis.Mouse
---@field touchpad? kinesis.Touchpad
---@field touchscreen? kinesis.Touchscreen
---@field gestures? kinesis.Gestures
---@field xwayland? kinesis.Xwayland
---@field display? kinesis.Display
---@field render? kinesis.Render
---@field permissions? kinesis.Permissions

---@class kinesis.API : HL.API
kinesis = {}

---@class kinesis.Actions : HL.DspNamespace
kinesis.dsp = {}

---Fait glisser la vue tant que le bouton de la souris est tenu. À donner à
---`kinesis.bind` avec l'option `mouse = true`.
---@return HL.Dispatcher
function kinesis.dsp.pan() end

---Grossit la vue d'une étape de la loupe d'accessibilité (A11Y-1) :
---`zoom.steps`, puis rien. La loupe suit le pointeur.
---@return HL.Dispatcher
function kinesis.dsp.zoom_in() end

---Rétrécit la vue d'une étape de la loupe, jusqu'à la fermer (100 %).
---@return HL.Dispatcher
function kinesis.dsp.zoom_out() end

---Recule du plan ou s'en approche d'une étape de `zoom.plane` (ZOO-1), ou va
---à ce pourcentage. De loin, un clic mène à la fenêtre ou à l'écran touché.
---`{ by = 1.1 }` grossit d'autant autour de la souris, sur un plan sans bords,
---et s'arrête à 100 % au passage ; ailleurs, c'est une étape.
---@param level "in"|"out"|number|{ by: number }
---@return HL.Dispatcher
function kinesis.dsp.scale(level) end

---Ouvre l'atlas (ZOO-2), tous les écrans d'un coup, ou le ferme sur l'écran
---actif. Une fenêtre s'y porte à la souris vers un autre écran.
---@return HL.Dispatcher
function kinesis.dsp.atlas() end

---Ouvre la carte du plan libre (DISP-11), ou la ferme : `toggle` par défaut,
---`set` et `unset` sinon. Elle reste ouverte jusqu'à ce qu'on la ferme, quoi
---que dise `free.minimap.show`.
---@param table? { action?: "toggle"|"set"|"unset" }
---@return fun()
function kinesis.dsp.minimap(table) end

kinesis.dsp.workspace = hl.dsp.workspace

---Va à l'écran voisin dans l'univers du moniteur, ou y porte la fenêtre
---active. Sur un globe, on en fait le tour ; ailleurs, le bord arrête.
---@param options { direction: "left"|"right"|"up"|"down", with_window?: boolean }
---@return HL.Dispatcher
function kinesis.dsp.workspace.beside(options) end

---Change la disposition de cet écran seul, l'actif si `workspace` manque. Il
---retrouve ce qu'il y avait laissé : arbre, parts, colonnes, places du plan
---libre. `next` et `prev` en font le tour, `default` rend celle de la
---configuration. Gardé au redémarrage.
---@param options { name: "dwindle"|"master"|"scrolling"|"monocle"|"free"|"next"|"prev"|"default", workspace?: HL.WorkspaceSelector|integer|string }
---@return HL.Dispatcher
function kinesis.dsp.workspace.layout(options) end

---Pose ce numéro ici, sur le plan sans bords : y aller ramène à cette vue,
---après un redémarrage aussi. `action = "unset"` lui rend sa place d'origine.
---@param options { workspace: HL.WorkspaceSelector|integer|string, action?: "set"|"unset" }
---@return HL.Dispatcher
function kinesis.dsp.workspace.set_here(options) end

---Libère la souris du programme qui la retient, un jeu ou une machine
---virtuelle (QUO-11). Un clic dans sa fenêtre la lui rend.
---@return HL.Dispatcher
function kinesis.dsp.release_pointer() end

---Les favoris de lieu (DRI-4). Un favori nomme aussi son espace de travail :
---`hyprctl workspaces` le montre, et `workspace = "name:…"` y mène.
kinesis.dsp.bookmark = {}

---Garde l'écran actif sous ce nom : ses fenêtres à leur place, sa case et le
---niveau de la loupe. Un écran n'a qu'un favori : le dernier l'emporte.
---@param name string
---@return HL.Dispatcher
function kinesis.dsp.bookmark.save(name) end

---Retourne à ce favori et lui rend sa vue : les fenêtres parties y reviennent
---à leur place, celles qui sont venues depuis y restent.
---@param name string
---@return HL.Dispatcher
function kinesis.dsp.bookmark.go(name) end

---Oublie ce favori, et le nom qu'il donnait à son espace.
---@param name string
---@return HL.Dispatcher
function kinesis.dsp.bookmark.forget(name) end

---Les îlots du plan libre (DISP-10) : des fenêtres qui vont ensemble, sous un
---nom, où qu'elles soient. Ni des onglets, ni des fenêtres aimantées : on fait
---un îlot, et il reste, d'une session à l'autre. Une fenêtre n'est que d'un
---îlot ; vide, il disparaît. Sans `name`, c'est celui de la fenêtre active.
kinesis.dsp.island = {}

---Fait un îlot de la fenêtre active (`active`, le défaut), de celles qui lui
---sont aimantées aussi (`snapped`), ou de toutes celles qu'on voit (`visible`).
---Sans nom, il prend le premier libre : « îlot 1 », « îlot 2 »… Sans couleur
---(`#rrggbb`), la première qu'aucun autre n'a.
---@param options? string|{ name?: string, color?: string, from?: "active"|"snapped"|"visible", window?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.create(options) end

---La fenêtre entre dans cet îlot, et quitte le sien.
---@param options string|{ name: string, window?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.join(options) end

---La fenêtre quitte son îlot.
---@param options? { window?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.leave(options) end

---@param options { to: string, name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.rename(options) end

---Sa couleur de référence, `#rrggbb` : celle de son cadre, de son nom et de
---sa place sur la carte. `next`, ou rien : la suivante de la palette.
---@param options? { color?: string|"next", name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.color(options) end

---Il n'y a plus d'îlot ; ses fenêtres restent où elles sont.
---@param options? string|{ name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.dissolve(options) end

---Pose l'îlot à cette place de l'écran, ou le pousse d'autant (`relative`).
---@param options { x: number, y: number, relative?: boolean, name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.move(options) end

---Donne cette taille à l'îlot, ou l'agrandit d'autant (`relative`) : ses
---fenêtres suivent en proportion, ou se partagent le cadre s'il les range.
---@param options { x: number, y: number, relative?: boolean, name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.resize(options) end

---Met l'îlot au milieu de ce qu'on voit.
---@param options? string|{ name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.center(options) end

---Range les fenêtres de l'îlot dans son cadre, comme un écran les siennes.
---`free` leur rend la place et la taille d'avant ; `next` et `prev` font le
---tour des dispositions.
---@param options { layout: "dwindle"|"master"|"scrolling"|"monocle"|"free"|"next"|"prev", name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.layout(options) end

---Donne le clavier à la dernière fenêtre active de l'îlot, et y mène la vue.
---Sur le plan sans bords, d'assez loin pour le voir en entier.
---@param options string|{ name: string }
---@return HL.Dispatcher
function kinesis.dsp.island.focus(options) end

---Garde l'îlot tel qu'il est, sous son nom, d'une session à l'autre.
---@param options? string|{ name?: string }
---@return HL.Dispatcher
function kinesis.dsp.island.save(options) end

---Refait l'îlot gardé sous ce nom, sur l'écran actif. Une fenêtre fermée
---depuis est remplacée par une autre du même programme, s'il y en a une.
---@param options string|{ name: string }
---@return HL.Dispatcher
function kinesis.dsp.island.restore(options) end

---Oublie l'îlot gardé sous ce nom.
---@param options string|{ name: string }
---@return HL.Dispatcher
function kinesis.dsp.island.forget(options) end

---Traîne tout l'îlot de la fenêtre sous la souris. À donner à `kinesis.bind`
---avec l'option `mouse = true`.
---@return HL.Dispatcher
function kinesis.dsp.island.drag() end

---Les gestes de fenêtre : ceux de `hl.dsp.window`, et la veille (DRI-5).
kinesis.dsp.window = hl.dsp.window

---Met une fenêtre en veille (DRI-5) : son programme se ferme, sa dernière
---image reste à sa place. Un clic dessus le relance au même endroit. Un
---programme qui refuse de se fermer reste ouvert.
---@param target? { window: string }
---@return HL.Dispatcher
function kinesis.dsp.window.sleep(target) end

---Relance le programme d'une fenêtre en veille : l'active, ou celle que
---désigne `class:` ou `title:`.
---@param target? { window: string }
---@return HL.Dispatcher
function kinesis.dsp.window.wake(target) end

---Fixe une fenêtre (DRI-7) : `"plane"`, à son point du plan, qu'elle suit
---quand la vue défile ; `"screen"`, à l'écran, comme `pin` ; `"none"` la rend
---à l'écran virtuel actif. Une tuile quitte sa case sans bouger. La règle de
---fenêtre `anchor = "plane"` (ou `"screen"`) fait de même à l'ouverture, pour
---une fenêtre flottante.
---@param anchor { to: "plane"|"screen"|"none", window?: string }
---@return HL.Dispatcher
function kinesis.dsp.window.anchor(anchor) end

---Lit une autre configuration, celle d'Hyprland par exemple, comme si elle
---était écrite ici (QUO-19). Ses modules se cherchent à côté d'elle ; `~` est
---le dossier de l'utilisateur. Un enregistrement de l'un de ses fichiers
---recharge la configuration.
---
---Dans `kinesis.db`, cette configuration est rangée avec celle qui la lit : ses
---fichiers ne sont plus regardés ensuite.
---@param file string
function kinesis.include(file) end

---Les procédures de `kinesis.db` (QUO-31), par leur nom : `proc.open("kitty")`.
---Celles d'un autre programme sont derrière le nom de son domaine :
---`proc.desktop.open()`. Une procédure voit de même celles de son domaine par
---leur nom court, et les tiennes par `proc.kinesis`. Changée, elle l'est pour
---tous ceux qui l'appellent. `kinesis proc list` les montre toutes.
---@type table<string, fun(...): any>
proc = {}

---Change des réglages. Ceux qu'on ne nomme pas gardent leur valeur.
---@param settings kinesis.Settings
function kinesis.config(settings) end

---La valeur d'un réglage, ou d'un groupe : `"motion.stiffness"`, `"background"`.
---@param path string
---@return any
function kinesis.get_config(path) end

---@class kinesis.Island
---@field name string
---@field color string `#rrggbb`
---@field layout "dwindle"|"master"|"scrolling"|"monocle"|"free"
---@field active boolean la fenêtre active en est
---@field windows string[] leurs adresses
---@field x number sur le plan
---@field y number
---@field width number
---@field height number

---Les îlots de l'écran actif.
---@return kinesis.Island[]
function kinesis.get_islands() end
