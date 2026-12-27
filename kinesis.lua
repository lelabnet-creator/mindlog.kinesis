-- La configuration de Kinesis dans le bac à sable, avec les réglages d'origine.
-- Enregistrer suffit : ils prennent effet aussitôt, sans rien relancer.
--
-- Ailleurs, Kinesis lit ~/.config/kinesis/kinesis.db : « kinesis lua editer » y
-- ouvre cette configuration, « kinesis lua injecter FICHIER » y range la tienne.

kinesis.config({
  mouvement = {
    raideur = 13.0, -- vivacité du glissement d'un écran à l'autre (rad/s)
    elan = 0.18, -- part de la vitesse qui porte la vue après un lancer (s)
  },
  espace = {
    ecart = 120.0, -- vide entre deux écrans virtuels (pixels logiques)
    -- case = { 1920, 1080 }, -- taille d'un écran virtuel ; sans elle, celle de la vue
  },
  fenetres = {
    rangement = "dwindle", -- ou "master", "scrolling", "libre"
    bordure = 2,
    entre = 5, -- vide autour de chaque tuile, là où elle a une voisine
    autour = 20, -- vide entre les tuiles et le bord de l'écran
    -- L'aimantation du plan libre (DRI-3) : distance, en pixels, sous
    -- laquelle le bord d'une fenêtre glissée s'aimante au bord d'une
    -- voisine — et au-delà de laquelle une fenêtre collée s'arrache. 0
    -- l'éteint ; les autres plans n'y sont pas soumis.
    aimant = 8,
    -- Une fenêtre qui demande le clavier le reçoit ; faux, elle devient
    -- seulement urgente, comme avec `misc.focus_on_activate` d'Hyprland.
    clavier_sur_demande = false,
    active = "#73edc2",
    inactive = "#2a3134",
  },
  dwindle = {
    cote = "souris", -- où va la nouvelle fenêtre ; ou "avant", "apres"
    garder_sens = true, -- garde le sens d'un partage quand sa tuile change de forme
    partage_fin = false, -- coupe selon le quart de la tuile où est la souris
    redimension_fine = true, -- tirer un bord ne bouge que ce bord
    direction_durable = false,
    forme = 1.0, -- coupe côte à côte si la largeur dépasse la hauteur fois ce nombre
    part = 1.0, -- part de la première moitié, de 0.1 à 1.9
    part_a_la_nouvelle = false,
  },
  maitre = {
    part = 0.55, -- part de la zone maîtresse
    nouvelle = "slave", -- ou "master", "inherit"
    pres_de_l_active = "none", -- ou "before", "after"
    en_tete = false,
    orientation = "left", -- ou "top", "right", "bottom", "center"
    pile_pour_centrer = 2,
    a_defaut_de_centre = "left",
    centre_sur_l_ecran = false,
    redimension_fine = true,
    petites_parts = false,
    garder_place = false,
    activer_maitre = false,
  },
  defilant = {
    sens = "right", -- où la bande court ; ou "left", "down", "up"
    largeur = 0.5, -- largeur d'une nouvelle colonne, en part de l'écran
    largeurs = "0.333, 0.5, 0.667, 1.0", -- celles que colresize +conf et -conf parcourent
    ajustement = 1, -- 1 : la colonne active tient dans la vue ; 0 : elle se centre
    suivre_focus = 1, -- 0 : la vue ne suit jamais le focus ; 2 : elle suit toujours
    visible_min = 0.4, -- part d'une fenêtre qui doit être visible pour que le focus la suive
    plein_sur_une_colonne = true, -- une colonne seule occupe tout l'écran
    boucle_focus = true, -- le focus entre colonnes fait le tour de la bande
    boucle_echange = true, -- swapcol fait le tour de la bande
  },
  groupes = { -- les onglets
    automatique = true, -- une nouvelle fenêtre s'ouvre dans le groupe de l'active
    apres_courante = true, -- elle se met après l'onglet montré ; sinon, à la fin
    suivre_la_sortie = true, -- le clavier suit la fenêtre qui sort d'un groupe
    a_l_envoi = false, -- une fenêtre envoyée sur un écran entre dans le groupe qui y est seul
    glisser = 1, -- une fenêtre lâchée sur un groupe y entre : 0 jamais, 1 partout, 2 sur sa bande
    fondre = true, -- un groupe entier peut être lâché dans un autre
    fondre_sur_la_bande = true, -- de même, sur sa bande d'onglets
    flottante_sur_la_bande = false, -- une flottante lâchée sur la bande d'un groupe rangé y entre
    active = "#ffff0066", -- la bordure d'une fenêtre groupée ; l'alpha parle (`#rrggbbaa`)
    inactive = "#77770066",
    active_verrouillee = "#77550066", -- dans un groupe verrouillé
    inactive_verrouillee = "#ff550066",
    bande = {
      actif = true,
      cachee_si_seule = false, -- pas de bande pour un groupe d'une seule fenêtre
      hauteur = 14, -- hauteur d'un titre, sans le trait ni les écarts
      indicateur = 3, -- hauteur du trait qui dit l'onglet actif
      ecart_indicateur = 0,
      ecart_dehors = 2, -- sous la bande, et au-dessus si `ecart_du_haut`
      ecart_du_haut = true,
      ecart_entre = 2, -- entre deux onglets
      empilee = false, -- les onglets l'un au-dessus de l'autre
      titres = true,
      taille_texte = 8,
      marge_texte = 0,
      decalage_texte = 0, -- vers le haut s'il est positif
      texte = "#ffffffff",
      fonds = false, -- un fond derrière les titres, de la couleur du trait
      arrondis = 1, -- arrondi du trait
      arrondis_aux_bouts = true, -- seulement aux deux bouts de la bande
      arrondis_fonds = 2,
      arrondis_fonds_aux_bouts = true,
      active = "#ffff0066", -- le trait de l'onglet qui a le clavier
      inactive = "#77770066",
      active_verrouillee = "#ff550066",
      inactive_verrouillee = "#77550066",
      molette = true, -- la molette sur la bande change d'onglet
      fermer_au_milieu = true, -- un clic du milieu ferme la fenêtre de l'onglet
    },
  },
  fond = {
    haut = "#101214",
    bas = "#0a0c0e",
    points_lointains = "#0e1214", -- ajoutés au fond
    points_proches = "#181c1f", -- ajoutés au fond
    contour = "#73edc2", -- contour des écrans virtuels
    force_contour = 0.30,
    parallaxe = 0.45, -- vitesse de la couche lointaine (1 = comme la proche)
  },
  session = {
    -- Après un redémarrage ou un plantage, les fenêtres reviennent à leur
    -- place : leurs programmes sont relancés, à neuf (DRI-6).
    reprendre = true,
  },
  bords = {
    -- La souris posée contre un bord mène la vue à l'écran voisin ; dans un
    -- coin, à l'espace qu'on lui donne : "1", "previous", "name:web" (DRI-8).
    -- Une fenêtre tenue à la souris passe le bord avec elle (QUO-12).
    defiler = false,
    delai = 400, -- millisecondes avant de partir, et entre deux écrans
    coins = { haut_gauche = "", haut_droite = "", bas_gauche = "", bas_droite = "" },
  },
  decor = {
    arrondis = 0, -- rayon des coins arrondis des fenêtres (pixels logiques)
    puissance_arrondis = 2.0, -- courbure des coins (2 : un cercle)
    opacite_active = 1.0, -- fenêtre active ; une règle passe devant
    opacite_inactive = 1.0, -- les autres
    opacite_pleine = 1.0, -- une fenêtre en plein écran
    ombre = {
      actif = true, -- ombre portée derrière chaque fenêtre, tuilée ou flottante
      portee = 4, -- jusqu'où l'ombre dépasse (pixels logiques)
      puissance = 3.0, -- vitesse du fondu avec la distance
      decalage = { 0, 0 }, -- où elle se tient, `x y`
      echelle = 1.0, -- sa taille, comparée à celle de la fenêtre
      couleur = "#1a1a1aee", -- de la fenêtre active ; l'alpha parle
      couleur_inactive = nil, -- des autres ; nil : la même
      brut = false, -- vrai : un bord net, sans fondu
    },
    flou = {
      actif = true, -- flou derrière les fenêtres translucides (REN-1)
      taille = 8,
      passes = 1,
      luminosite = 1.0,
      contraste = 0.8916,
      bruit = 0.0117,
      vibrance = 0.1696,
      vibrance_sombre = 0.0,
      special = false,
      nouvelles_optimisations = true,
      ignore_opacite = true,
      xray = false,
      popups = false,
      popups_ignorealpha = 0.2,
      saisie = false,
      saisie_ignorealpha = 0.2,
    },
    barre = {
      actif = false, -- barres de titre au-dessus des fenêtres, comme hyprbars (REN-2)
      hauteur = 15, -- en pixels logiques
      boutons = { "fermer", "maximiser" }, -- alignés depuis le bord droit
      couleur_fond = "#33333388", -- de la bande ; l'alpha parle
      couleur_texte = "#ffffff",
      taille_texte = 10, -- du titre, en pixels logiques
      texte = true, -- la bande porte le titre de la fenêtre
      taille_bouton = 10, -- côté d'un bouton, en pixels logiques
      marge = 7, -- aux deux bouts de la bande
      marge_boutons = 5, -- entre deux boutons
    },
    -- Ce qui attire l'œil sur une fenêtre (VIV-2). Les crochets et l'onde
    -- vont avec les animations ; la lueur reste, immobile, sans elles.
    reperes = {
      crochets = true, -- se referment sur la fenêtre qui prend le clavier
      onde = true, -- part d'une fenêtre qui s'ouvre
      lueur = true, -- autour d'une fenêtre urgente, jusqu'à ce qu'on y aille
      couleur = "#73edc2",
      couleur_lueur = "#ffb020",
    },
  },
  animations = {
    -- Tout le mouvement d'un coup (VIV-3) : "calme", rien ne bouge que ce que
    -- la main mène ; "vivant", ce que disent ces réglages ; "cinema", la même
    -- chose, en prenant son temps.
    niveau = "vivant",
    actives = true,
    -- Le mouvement réduit de l'accessibilité (A11Y-1) : vrai, rien ne
    -- glisse — une fenêtre qui s'ouvre se pose aussitôt à sa place, et la
    -- caméra se pose sur son écran sans élan.
    mouvement_reduit = false,
    -- Les courbes de hl.curve, et les feuilles de hl.animation, avec les
    -- noms et les styles d'Hyprland (QUO-10) : windowsIn, windowsOut et
    -- windowsMove ; fadeIn, fadeOut, fadeSwitch et fadeShadow ; border et
    -- borderangle ; layersIn, layersOut, fadeLayersIn, fadeLayersOut,
    -- fadePopupsIn et fadePopupsOut. Styles : popin, slide, gnome.
    courbes = {},
    feuilles = {},
  },
  -- La loupe d'écran de l'accessibilité (A11Y-1) : la vue redessinée,
  -- agrandie autour du pointeur, aux étapes que `zoom_in` parcourt et que
  -- `zoom_out` déroule en sens inverse. `facteur` dit le niveau d'ouverture
  -- (1 : fermée) — Hyprland le dit par `cursor.zoom_factor`.
  zoom = {
    facteur = 1.0,
    etapes = { 150, 200, 300 }, -- grossissements, en %
    -- Le zoom du plan (ZOO-1) : reculer pour voir plusieurs écrans, chacun
    -- avec son nom ; de loin, le titre remplace le texte des fenêtres.
    plan = { 10, 25, 50, 75, 150 }, -- en %, 100 toujours compris
  },
  clavier = {
    disposition = "", -- comme "fr" ; vide, celle du système
    variante = "",
    modele = "",
    options = "",
    regles = "",
    cadence = 30, -- répétitions par seconde d'une touche tenue
    delai = 400, -- avant la première, en millisecondes
    verr_num = false,
  },
  souris = {
    suivre = false, -- la fenêtre survolée devient active
    molette_naturelle = false, -- la molette suit le contenu
    sensibilite = 0.0, -- vitesse du pointeur, de -1 à 1
    facteur_molette = 1.0, -- ce que fait défiler un cran de molette
    main_gauche = false, -- les deux boutons principaux échangés
    sans_saut = false, -- la souris reste sur son moniteur quand le clavier en change
    seuil_de_glisse = 0, -- pixels parcourus avant de déplacer plutôt que cliquer
    acceleration = "", -- "adaptive" (comme vide), "flat" ou "custom <pas> <points>"
    sans_acceleration = false, -- les pas bruts de la souris, sans vitesse ni courbe
  },
  pave = {
    molette_naturelle = false, -- les doigts traînent la vue
    facteur_molette = 1.0, -- ce que fait défiler un glissement
    tap = true, -- une brève pose d'un à trois doigts clique
    axe_x_inverse = false,
    axe_y_inverse = false,
  },
  gestes = {
    -- Les doigts qui mènent la vue, par `hl.gesture` et l'action "workspace".
    distance = 300, -- pixels d'un écran au suivant
    inverser = true, -- la vue va contre les doigts, comme s'ils la tenaient
    part_pour_changer = 0.5, -- au-delà de cette part, l'écran change
    vitesse_pour_changer = 30, -- assez vite, il change avant ; 0 : jamais
    creer = true, -- au-delà du dernier, un écran neuf
    garder_le_sens = true, -- parti d'un côté, on ne va pas de l'autre
    seuil_du_sens = 10,
    sans_fin = false, -- plusieurs écrans sans lever les doigts
    tous_les_numeros = false, -- aussi les numéros sans fenêtre
    caler_la_bande = true, -- "scroll_move" s'arrête sur une colonne
  },
  xwayland = {
    -- Vrai : les pixels X11 restent bruts, posés sur ceux de l'écran, nets.
    -- Faux : Xwayland les met à l'échelle de l'écran lui-même.
    pixels_bruts = true,
  },
  -- Ce que les écrans peuvent faire de leur balayage (AFF-5). Défauts de
  -- Hyprland : `misc:vrr` à 0, `general:allow_tearing` à faux.
  affichage = {
    -- Le vrr demandé à chaque écran : 0 jamais, 1 toujours, 2 sur une
    -- fenêtre plein écran, 3 la même quand elle dit jeu ou vidéo.
    vrr = 0,
    -- Les images d'une fenêtre plein écran qui les demandent — par le
    -- protocole `tearing-control` ou la règle `immediate` — passées sans
    -- attendre le balayage. Éteint, chaque image attend son tour.
    tearing_autorise = false,
    -- L'HDR qu'une fenêtre plein écran arme seule (AFF-6) : 0 jamais,
    -- 1 quand la fenêtre déclare une image HDR par le protocole
    -- color-management, 2 la même là où l'EDID dit HDR. Ni l'un ni l'autre
    -- n'existe encore — le protocole n'est pas servi par smithay à la
    -- révision épinglée, et Kinesis ne lit pas l'EDID — donc aucune
    -- fenêtre ne l'arme seule pour l'instant (PARITE.md). Le défaut est
    -- celui d'Hyprland 0.57.2, lu par le duel : 1.
    auto_hdr = 1,
  },
  -- Les portes des protocoles sensibles (SEC-2). Lu à la connexion de chaque
  -- client : ceux déjà là gardent leur décision, les suivants prennent la
  -- nouvelle, sans rien relancer. Chaque refus est journalisé.
  -- Valeurs : "tout_droit" ou "refuser".
  permissions = {
    capture = "tout_droit", -- zwlr_screencopy et la famille ext-image-copy-capture (PRO-2)
    clavier_virtuel = "tout_droit", -- les claviers virtuels des méthodes de saisie (PRO-1)
    pointeur_virtuel = "tout_droit", -- les pointeurs virtuels (PRO-1)
    entrees = "tout_droit", -- capture des entrées (ENT-3) : le portail InputCapture de hyprdesk la demande
  },
})

-- Les raccourcis. Dans le bac à sable, `Super` appartient à la session hôte :
-- Kinesis prend `Alt`.
local mod = "ALT"
local dsp = kinesis.dsp

for touche, sens in pairs({ left = "left", right = "right", up = "up", down = "down" }) do
  kinesis.bind(mod .. " + " .. touche, dsp.focus({ direction = sens }))
  kinesis.bind(mod .. " + SHIFT + " .. touche, dsp.window.move({ direction = sens }))
end
for touche, pas in pairs({ left = { -40, 0 }, right = { 40, 0 }, up = { 0, -40 }, down = { 0, 40 } }) do
  kinesis.bind(
    mod .. " + CTRL + " .. touche,
    dsp.window.resize({ x = pas[1], y = pas[2], relative = true }),
    { repeating = true }
  )
end

-- Les chiffres par leur place : la même sur tous les claviers. 1 a le code 10.
for numero = 1, 9 do
  local touche = "code:" .. (numero + 9)
  kinesis.bind(mod .. " + " .. touche, dsp.focus({ workspace = numero }))
  kinesis.bind(mod .. " + SHIFT + " .. touche, dsp.window.move({ workspace = numero }))
end
kinesis.bind(mod .. " + Home", dsp.focus({ workspace = 1 }))

kinesis.bind(mod .. " + Return", dsp.exec_cmd(os.getenv("KINESIS_TERMINAL") or "kitty"))
kinesis.bind(mod .. " + Q", dsp.window.close())
kinesis.bind(mod .. " + V", dsp.window.float())
-- En veille (DRI-5) : l'application se ferme, son image reste. Un clic, ou
-- ALT + SHIFT + S sur elle, la relance au même endroit.
kinesis.bind(mod .. " + S", dsp.window.sleep())
kinesis.bind(mod .. " + SHIFT + S", dsp.window.wake())
kinesis.bind(mod .. " + F", dsp.window.fullscreen())
kinesis.bind(mod .. " + M", dsp.window.fullscreen({ mode = "maximized" }))
kinesis.bind(mod .. " + P", dsp.window.pin())
-- Un widget (DRI-7) : fixée à son point du plan, elle défile avec lui.
kinesis.bind(mod .. " + SHIFT + P", dsp.window.anchor({ to = "plan" }))
kinesis.bind(mod .. " + C", dsp.window.center())
kinesis.bind(mod .. " + J", dsp.layout("togglesplit"))

-- À la souris : la vue, une fenêtre, son coin.
kinesis.bind(mod .. " + mouse:272", dsp.pan(), { mouse = true })
kinesis.bind(mod .. " + SHIFT + mouse:272", dsp.window.drag(), { mouse = true })
kinesis.bind(mod .. " + mouse:273", dsp.window.resize(), { mouse = true })

-- La loupe d'accessibilité (A11Y-1) : grossir l'écran autour du pointeur,
-- étape par étape, puis revenir à 100 %.
kinesis.bind(mod .. " + Z", dsp.zoom_in())
kinesis.bind(mod .. " + SHIFT + Z", dsp.zoom_out())

-- Le zoom du plan (ZOO-1), par la place des touches : `-` recule, `=`
-- s'approche, `0` revient à 100 %. De loin, un clic mène à ce qu'il touche.
kinesis.bind(mod .. " + code:20", dsp.scale("out"))
kinesis.bind(mod .. " + code:21", dsp.scale("in"))
kinesis.bind(mod .. " + code:19", dsp.scale(100))
-- L'atlas (ZOO-2) : tous les écrans d'un coup. On y porte une fenêtre à la
-- souris vers un autre écran, ou vers une place libre.
kinesis.bind(mod .. " + A", dsp.atlas())

-- Un programme retient la souris (un jeu, une machine virtuelle) : la
-- libérer. Un clic dans sa fenêtre la lui rend (QUO-11).
kinesis.bind(mod .. " + Escape", dsp.release_pointer())

-- Un favori de lieu (DRI-4) : SHIFT garde ce qu'on regarde, sans SHIFT on y
-- revient, chaque fenêtre à sa place. Autant de noms que de touches.
kinesis.bind(mod .. " + SHIFT + B", dsp.bookmark.save("favori"))
kinesis.bind(mod .. " + B", dsp.bookmark.go("favori"))
