---@meta
-- L'API de Kinesis, pour la complétion et la vérification dans l'éditeur.
-- `kinesis --types` écrit ce fichier. `kinesis` offre aussi tout ce qu'offre
-- `hl`, l'API d'Hyprland.

---Une couleur, sous la forme "#rrggbb".
---@alias kinesis.Couleur string

---Une bordure : une couleur, `#rrggbb` ou `#rrggbbaa`, ou plusieurs, jusqu'à
---dix, qui se fondent l'une dans l'autre selon un angle en degrés.
---@alias kinesis.Degrade string|{ couleurs: string[], angle?: number }

---@class kinesis.Mouvement
---Vivacité du glissement d'un écran à l'autre, en rad/s. Plus que zéro.
---@field raideur? number
---Part de la vitesse qui porte la vue après un lancer, en secondes.
---@field elan? number

---@class kinesis.Espace
---Vide entre deux écrans virtuels, en pixels logiques. Plus que zéro.
---@field ecart? number
---Taille d'un écran virtuel, en pixels logiques : largeur, hauteur. Sans elle,
---celle de la vue.
---@field case? [integer, integer]

---@class kinesis.Fenetres
---Comment les tuiles se partagent l'écran.
---@field rangement? "dwindle"|"master"|"scrolling"|"libre"
---Épaisseur de la bordure, de 0 à 255 pixels.
---@field bordure? integer
---Vide autour de chaque tuile, là où elle a une voisine, de 0 à 255 pixels.
---@field entre? integer
---Vide entre les tuiles et le bord de l'écran, de 0 à 255 pixels.
---@field autour? integer
---Distance de capture de l'aimantation du plan libre (DRI-3), de 0 à 255
---pixels : 0 l'éteint, les autres plans n'y sont pas soumis.
---@field aimant? integer
---Une fenêtre qui demande le clavier le reçoit ; faux, elle devient urgente.
---@field clavier_sur_demande? boolean
---Bordure de la fenêtre active.
---@field active? kinesis.Degrade
---Bordure des autres.
---@field inactive? kinesis.Degrade

---@class kinesis.Session
---Au redémarrage, les fenêtres reviennent à leur place, leurs programmes
---relancés (DRI-6).
---@field reprendre? boolean

---@class kinesis.Bords
---La souris posée contre un bord mène la vue à l'écran voisin (DRI-8), avec
---la fenêtre qu'elle tient.
---@field defiler? boolean
---Les millisecondes avant de partir, et entre deux écrans ; 50 au moins.
---@field delai? integer
---@field coins? kinesis.Coins

---Où mène chaque coin, dit comme un `workspace` : "1", "previous",
---"name:web", "special:magic". Vide, nulle part.
---@class kinesis.Coins
---@field haut_gauche? string
---@field haut_droite? string
---@field bas_gauche? string
---@field bas_droite? string

---@class kinesis.Fond
---@field haut? kinesis.Couleur
---@field bas? kinesis.Couleur
---Lumière ajoutée au fond par la couche lointaine.
---@field points_lointains? kinesis.Couleur
---Lumière ajoutée au fond par la couche proche.
---@field points_proches? kinesis.Couleur
---Contour des écrans virtuels.
---@field contour? kinesis.Couleur
---De 0 (invisible) à 1.
---@field force_contour? number
---Vitesse de la couche lointaine. 1 : comme la proche.
---@field parallaxe? number

---@alias kinesis.Orientation "left"|"top"|"right"|"bottom"|"center"

---Le rangement `dwindle` : chaque fenêtre coupe en deux la tuile où elle s'ouvre.
---@class kinesis.Dwindle
---Où va la nouvelle fenêtre : du côté de la souris, avant ou après.
---@field cote? "souris"|"avant"|"apres"
---Garde le sens de chaque partage, même si sa tuile change de forme.
---@field garder_sens? boolean
---Coupe selon le quart de la tuile où se trouve la souris.
---@field partage_fin? boolean
---Tirer un bord ne bouge que ce bord.
---@field redimension_fine? boolean
---Une direction choisie d'avance sert à toutes les ouvertures suivantes.
---@field direction_durable? boolean
---Coupe côte à côte si la largeur dépasse la hauteur fois ce nombre.
---@field forme? number
---La part de la première moitié, de 0,1 à 1,9. 1 partage en deux.
---@field part? number
---La part va à la nouvelle fenêtre, où qu'elle soit.
---@field part_a_la_nouvelle? boolean

---Le rangement `master` : une grande fenêtre, et les autres en pile.
---@class kinesis.Maitre
---La part de la zone maîtresse, de 0 à 1.
---@field part? number
---Ce que devient une nouvelle fenêtre.
---@field nouvelle? "slave"|"master"|"inherit"
---Où elle va dans la pile, par rapport à la fenêtre active.
---@field pres_de_l_active? "none"|"before"|"after"
---En haut de la pile plutôt qu'en bas.
---@field en_tete? boolean
---@field orientation? kinesis.Orientation
---Au centre seulement à partir de ce nombre de fenêtres dans la pile.
---@field pile_pour_centrer? integer
---L'orientation en attendant.
---@field a_defaut_de_centre? kinesis.Orientation
---Centre sur l'écran, barres comprises.
---@field centre_sur_l_ecran? boolean
---@field redimension_fine? boolean
---Plusieurs maîtresses même s'il ne reste personne dans la pile.
---@field petites_parts? boolean
---Une fenêtre seule garde la place d'une maîtresse.
---@field garder_place? boolean
---Fermer une fenêtre active la maîtresse.
---@field activer_maitre? boolean

---Le rangement `scrolling` : des colonnes sur une bande, et la vue qui suit.
---@class kinesis.Defilant
---Dans quel sens la bande court, et où vont les nouvelles fenêtres.
---@field sens? "right"|"left"|"down"|"up"
---La largeur d'une nouvelle colonne, en part de l'écran, de 0,1 à 1.
---@field largeur? number
---Les largeurs que `colresize +conf` et `-conf` parcourent, séparées par des
---virgules, comme "0.333, 0.5, 0.667, 1.0".
---@field largeurs? string
---Comment la colonne de la fenêtre active entre dans la vue : 0 la centre,
---1 l'y fait tenir sans bouger plus qu'il faut.
---@field ajustement? 0|1|"center"|"fit"
---Si la vue suit le focus : 0 jamais, 1 si la fenêtre n'est pas assez
---visible, 2 comme 1, sans rien demander aux clics.
---@field suivre_focus? integer
---La part d'une fenêtre qui doit être visible pour que le focus la suive,
---de 0 à 1.
---@field visible_min? number
---Vrai : une colonne seule occupe tout l'écran.
---@field plein_sur_une_colonne? boolean
---Le focus entre colonnes fait le tour de la bande.
---@field boucle_focus? boolean
---`swapcol` fait le tour de la bande.
---@field boucle_echange? boolean

---Les groupes en onglets, `group` chez Hyprland.
---@class kinesis.Groupes
---Une nouvelle fenêtre s'ouvre dans le groupe de l'active.
---@field automatique? boolean
---Elle se met après l'onglet montré ; sinon, à la fin.
---@field apres_courante? boolean
---Le clavier suit la fenêtre qui sort d'un groupe.
---@field suivre_la_sortie? boolean
---Une fenêtre envoyée sur un écran entre dans le groupe qui y est seul.
---@field a_l_envoi? boolean
---Une fenêtre lâchée sur un groupe y entre : 0 jamais, 1 partout, 2 sur sa bande.
---@field glisser? 0|1|2
---Un groupe entier peut être lâché dans un autre.
---@field fondre? boolean
---De même, sur sa bande d'onglets.
---@field fondre_sur_la_bande? boolean
---Une flottante lâchée sur la bande d'un groupe rangé y entre.
---@field flottante_sur_la_bande? boolean
---La bordure d'une fenêtre groupée ; l'alpha parle (`#rrggbbaa`).
---@field active? kinesis.Degrade
---@field inactive? kinesis.Degrade
---Dans un groupe verrouillé.
---@field active_verrouillee? kinesis.Degrade
---@field inactive_verrouillee? kinesis.Degrade
---La bande d'onglets, `group:groupbar` chez Hyprland, en pixels logiques.
---@field bande? kinesis.BandeGroupe

---@class kinesis.BandeGroupe
---@field actif? boolean
---Pas de bande pour un groupe d'une seule fenêtre.
---@field cachee_si_seule? boolean
---Hauteur d'un titre, sans le trait ni les écarts.
---@field hauteur? integer
---Hauteur du trait qui dit l'onglet actif.
---@field indicateur? integer
---@field ecart_indicateur? integer
---Sous la bande, et au-dessus si `ecart_du_haut`.
---@field ecart_dehors? integer
---@field ecart_du_haut? boolean
---Entre deux onglets.
---@field ecart_entre? integer
---Les onglets l'un au-dessus de l'autre.
---@field empilee? boolean
---@field titres? boolean
---@field taille_texte? integer
---@field marge_texte? integer
---Vers le haut s'il est positif.
---@field decalage_texte? integer
---@field texte? string
---Absente, celle de l'onglet actif.
---@field texte_inactive? string
---@field texte_active_verrouillee? string
---@field texte_inactive_verrouillee? string
---Un fond derrière les titres, de la couleur du trait.
---@field fonds? boolean
---Arrondi du trait.
---@field arrondis? integer
---Seulement aux deux bouts de la bande.
---@field arrondis_aux_bouts? boolean
---@field arrondis_fonds? integer
---@field arrondis_fonds_aux_bouts? boolean
---Le trait de l'onglet qui a le clavier.
---@field active? string
---@field inactive? string
---@field active_verrouillee? string
---@field inactive_verrouillee? string
---La molette sur la bande change d'onglet.
---@field molette? boolean
---Un clic du milieu ferme la fenêtre de l'onglet.
---@field fermer_au_milieu? boolean

---Vide, un texte laisse le choix à XKB.
---@class kinesis.Clavier
---Comme "fr", ou "fr,us" pour en avoir deux.
---@field disposition? string
---@field variante? string
---@field modele? string
---@field options? string
---@field regles? string
---Répétitions par seconde d'une touche tenue.
---@field cadence? integer
---Le temps avant la première répétition, en millisecondes.
---@field delai? integer
---Verrouillage numérique au démarrage.
---@field verr_num? boolean

---@class kinesis.Souris
---La fenêtre survolée devient active.
---@field suivre? boolean
---La molette suit le contenu : un cran vers le bas fait défiler vers le haut.
---@field molette_naturelle? boolean
---La vitesse du pointeur, de -1 (lent) à 1 (rapide).
---@field sensibilite? number
---Ce que fait défiler un cran de molette ; 1 en est un.
---@field facteur_molette? number
---Les deux boutons principaux sont échangés.
---@field main_gauche? boolean
---La souris reste sur son moniteur quand une action mène à un autre.
---@field sans_saut? boolean
---Pixels parcourus, un bouton tenu, avant de déplacer plutôt que cliquer.
---@field seuil_de_glisse? integer
---"adaptive", la courbe de libinput (comme vide), "flat", ou "custom" suivi
---de son pas et de ses points.
---@field acceleration? string
---Les pas bruts de la souris, sans vitesse ni courbe.
---@field sans_acceleration? boolean

---Les doigts qui mènent la vue, par `hl.gesture` et l'action "workspace".
---@class kinesis.Gestes
---Pixels parcourus d'un écran au suivant.
---@field distance? integer
---La vue va contre les doigts, comme s'ils la tenaient.
---@field inverser? boolean
---La part de la distance au-delà de laquelle l'écran change.
---@field part_pour_changer? number
---La vitesse qui le change avant ; 0, aucune.
---@field vitesse_pour_changer? integer
---Au-delà du dernier écran, un neuf s'ouvre.
---@field creer? boolean
---Partis d'un côté, les doigts ne vont pas de l'autre.
---@field garder_le_sens? boolean
---@field seuil_du_sens? integer
---Plusieurs écrans sans lever les doigts.
---@field sans_fin? boolean
---Aussi les numéros sans fenêtre.
---@field tous_les_numeros? boolean
---La bande de colonnes s'arrête sur une colonne.
---@field caler_la_bande? boolean

---Les pavés tactiles, avant qu'une règle `hl.device` n'en dispose autrement.
---@class kinesis.Pave
---Les doigts traînent la vue : un glissement vers le bas fait défiler vers le haut.
---@field molette_naturelle? boolean
---Ce que fait défiler un glissement sur le pavé.
---@field facteur_molette? number
---Une brève pose d'un à trois doigts clique.
---@field tap? boolean
---@field axe_x_inverse? boolean
---@field axe_y_inverse? boolean

---Les fenêtres X11, par Xwayland.
---@class kinesis.Xwayland
---Vrai : les pixels X11 restent bruts, posés sur ceux de l'écran, et nets.
---@field pixels_bruts? boolean

---Ce que les écrans peuvent faire de leur balayage : le taux de
---rafraîchissement variable, et les images sans attente des jeux.
---@class kinesis.Affichage
---Le vrr demandé à chaque écran : 0 jamais, 1 toujours, 2 sur une fenêtre
---plein écran, 3 la même quand elle dit jeu ou vidéo.
---@field vrr? integer
---Les images d'une fenêtre plein écran qui les demandent — par le
---protocole `tearing-control` ou la règle `immediate` — passées sans
---attendre le balayage. Éteint, chaque image attend son tour.
---@field tearing_autorise? boolean
---L'HDR qu'une fenêtre plein écran arme seule (AFF-6) : 0 jamais,
---1 quand la fenêtre déclare une image HDR par le protocole
---color-management, 2 la même là où l'EDID dit HDR. Ni l'un ni l'autre
---n'existe encore (PARITE.md) : aucune fenêtre ne l'arme seule.
---@field auto_hdr? integer

---Ce qu'une permission dit : tout accordé, ou refusé et journalisé.
---@alias kinesis.Portee "tout_droit"|"refuser"

---Les portes des protocoles sensibles (SEC-2) : ce qu'un client peut demander.
---Lu à la connexion de chaque client, et chaque refus est journalisé. Les
---défauts suivent Hyprland, dont la maîtrise des permissions est éteinte.
---@class kinesis.Permissions
---La capture des écrans et des fenêtres : `zwlr_screencopy` et la famille
---`ext-image-copy-capture`. Refusée, elle tue proprement le client qui
---insiste, et le journal dit qui.
---@field capture? kinesis.Portee
---Les claviers virtuels des méthodes de saisie ; les clients refusés ne les
---voient pas.
---@field clavier_virtuel? kinesis.Portee
---Les pointeurs virtuels ; les clients refusés ne les voient pas.
---@field pointeur_virtuel? kinesis.Portee
---La capture des entrées (`hyprland_input_capture`) : jamais servi, décision
---wlr/gtk ; "tout_droit" n'ouvre rien, chaque demande est refusée et dite.
---@field entrees? kinesis.Portee

---Le rangement `libre` (DRI-1) : pas de tuile — chaque fenêtre garde une boîte
---absolue sur le plan, posée où elle est créée ou déposée ; rien ne la replace,
---et l'écran reste le cadre de la vue. Passer d'un rangement à l'autre ne perd
---aucune position.

---L'habillage des fenêtres : arrondis, opacité, ombre.
---@class kinesis.Decor
---Rayon des coins arrondis, en pixels logiques.
---@field arrondis? integer
---Courbure des coins : 2 dessine un cercle, davantage un carré.
---@field puissance_arrondis? number
---Opacité de la fenêtre active ; une règle passe devant.
---@field opacite_active? number
---Opacité des autres.
---@field opacite_inactive? number
---Opacité d'une fenêtre en plein écran.
---@field opacite_pleine? number
---L'ombre portée derrière chaque fenêtre.
---@field ombre? kinesis.Ombre
---Le flou derrière les fenêtres translucides ; à venir (REN-1).
---@field flou? kinesis.Flou
---La barre de titre au-dessus des fenêtres (REN-2).
---@field barre? kinesis.Barre
---Ce qui attire l'œil sur une fenêtre (VIV-2).
---@field reperes? kinesis.Reperes

---@class kinesis.Reperes
---Des crochets se referment sur la fenêtre qui prend le clavier.
---@field crochets? boolean
---Une onde part de la fenêtre qui s'ouvre.
---@field onde? boolean
---Une lueur reste autour d'une fenêtre urgente.
---@field lueur? boolean
---Celle des crochets et de l'onde.
---@field couleur? kinesis.Couleur
---@field couleur_lueur? kinesis.Couleur

---La barre de titre d'une fenêtre, comme le module hyprbars de Hyprland la
---dessine ; éteinte, les fenêtres gardent leur allure d'avant.
---@class kinesis.Barre
---@field actif? boolean
---Hauteur de la bande, en pixels logiques.
---@field hauteur? integer
---Les boutons, alignés depuis le bord droit : `fermer`, `maximiser`.
---@field boutons? string[]
---Couleur de fond de la bande ; l'alpha parle (`#rrggbbaa`).
---@field couleur_fond? string
---Couleur du texte du titre.
---@field couleur_texte? string
---Taille du texte du titre, en pixels logiques.
---@field taille_texte? integer
---Faux, la bande ne porte pas le titre de la fenêtre.
---@field texte? boolean
---Côté d'un bouton, en pixels logiques.
---@field taille_bouton? integer
---Marge aux deux bouts de la bande.
---@field marge? integer
---Marge entre deux boutons.
---@field marge_boutons? integer

---L'ombre d'une fenêtre, comme Hyprland la dessine.
---@class kinesis.Ombre
---@field actif? boolean
---Jusqu'où l'ombre dépasse, en pixels logiques.
---@field portee? integer
---Vitesse du fondu avec la distance.
---@field puissance? number
---Où elle se tient, `{ x, y }`.
---@field decalage? integer[]
---Sa taille, comparée à celle de la fenêtre.
---@field echelle? number
---De la fenêtre active ; l'alpha parle (`#rrggbbaa`).
---@field couleur? string
---Des autres ; absent, la même.
---@field couleur_inactive? string
---Vrai : un bord net, sans fondu.
---@field brut? boolean

---Le flou de ce qui se trouve derrière une fenêtre translucide.
---@class kinesis.Flou
---@field actif? boolean
---@field taille? integer
---@field passes? integer
---@field luminosite? number
---@field contraste? number
---@field bruit? number
---@field vibrance? number
---@field vibrance_sombre? number
---@field special? boolean
---@field nouvelles_optimisations? boolean
---@field ignore_opacite? boolean
---@field xray? boolean
---@field popups? boolean
---@field popups_ignorealpha? number
---@field saisie? boolean
---@field saisie_ignorealpha? number

---Les animations déclarées : les courbes de `hl.curve`, les feuilles de
---`hl.animation`. Les fenêtres ne sont pas animées encore (REN-1).
---@class kinesis.Animations
---Tout le mouvement d'un coup (VIV-3) : `calme` n'en laisse aucun que la main
---ne mène, `cinema` prend son temps.
---@field niveau? "calme"|"vivant"|"cinema"
---@field actives? boolean
---@field mouvement_reduit? boolean
---@field courbes? table<string, kinesis.Courbe>
---@field feuilles? table<string, kinesis.Feuille>

---La loupe d'écran de l'accessibilité (A11Y-1) : la vue redessinée,
---agrandie autour du pointeur, aux étapes qu'un raccourci parcourt.
---@class kinesis.Zoom
---@field facteur? number
---@field etapes? number[]
---@field plan? number[]

---Une courbe : une bézier, dite par ses deux points de contrôle, ou un
---ressort, dit par sa raideur, son frein et sa masse.
---@class kinesis.Courbe
---`{ bezier = { { x, y }, { x, y } } }` ou `{ ressort = { raideur = ..., frein = ..., masse = ... } }`.
---@field bezier? number[][]
---@field ressort? { raideur: number, frein: number, masse: number }

---Une feuille de l'arbre des animations de Hyprland.
---@class kinesis.Feuille
---@field actif? boolean
---@field vitesse? number
---@field courbe? string
---@field style? string

---@class kinesis.Reglages
---@field mouvement? kinesis.Mouvement
---@field espace? kinesis.Espace
---@field fenetres? kinesis.Fenetres
---@field dwindle? kinesis.Dwindle
---@field maitre? kinesis.Maitre
---@field defilant? kinesis.Defilant
---@field groupes? kinesis.Groupes
---@field fond? kinesis.Fond
---@field session? kinesis.Session
---@field bords? kinesis.Bords
---@field decor? kinesis.Decor
---@field animations? kinesis.Animations
---@field zoom? kinesis.Zoom
---@field clavier? kinesis.Clavier
---@field souris? kinesis.Souris
---@field pave? kinesis.Pave
---@field gestes? kinesis.Gestes
---@field xwayland? kinesis.Xwayland
---@field affichage? kinesis.Affichage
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
---`zoom.etapes`, puis rien. La loupe suit le pointeur.
---@return HL.Dispatcher
function kinesis.dsp.zoom_in() end

---Rétrécit la vue d'une étape de la loupe, jusqu'à la fermer (100 %).
---@return HL.Dispatcher
function kinesis.dsp.zoom_out() end

---Recule du plan ou s'en approche d'une étape de `zoom.plan` (ZOO-1), ou va
---à ce pourcentage. De loin, un clic mène à la fenêtre ou à l'écran touché.
---@param niveau "in"|"out"|number
---@return HL.Dispatcher
function kinesis.dsp.scale(niveau) end

---Ouvre l'atlas (ZOO-2), tous les écrans d'un coup, ou le ferme sur l'écran
---actif. Une fenêtre s'y porte à la souris vers un autre écran.
---@return HL.Dispatcher
function kinesis.dsp.atlas() end

---Libère la souris du programme qui la retient, un jeu ou une machine
---virtuelle (QUO-11). Un clic dans sa fenêtre la lui rend.
---@return HL.Dispatcher
function kinesis.dsp.release_pointer() end

---Les favoris de lieu (DRI-4). Un favori nomme aussi son espace de travail :
---`hyprctl workspaces` le montre, et `workspace = "name:…"` y mène.
kinesis.dsp.bookmark = {}

---Garde l'écran actif sous ce nom : ses fenêtres à leur place, sa case et le
---niveau de la loupe. Un écran n'a qu'un favori : le dernier l'emporte.
---@param nom string
---@return HL.Dispatcher
function kinesis.dsp.bookmark.save(nom) end

---Retourne à ce favori et lui rend sa vue : les fenêtres parties y reviennent
---à leur place, celles qui sont venues depuis y restent.
---@param nom string
---@return HL.Dispatcher
function kinesis.dsp.bookmark.go(nom) end

---Oublie ce favori, et le nom qu'il donnait à son espace.
---@param nom string
---@return HL.Dispatcher
function kinesis.dsp.bookmark.forget(nom) end

---Les gestes de fenêtre : ceux de `hl.dsp.window`, et la veille (DRI-5).
kinesis.dsp.window = hl.dsp.window

---Met une fenêtre en veille (DRI-5) : son programme se ferme, sa dernière
---image reste à sa place. Un clic dessus le relance au même endroit. Un
---programme qui refuse de se fermer reste ouvert.
---@param cible? { window: string }
---@return HL.Dispatcher
function kinesis.dsp.window.sleep(cible) end

---Relance le programme d'une fenêtre en veille : l'active, ou celle que
---désigne `class:` ou `title:`.
---@param cible? { window: string }
---@return HL.Dispatcher
function kinesis.dsp.window.wake(cible) end

---Fixe une fenêtre (DRI-7) : `"plan"`, à son point du plan, qu'elle suit
---quand la vue défile ; `"screen"`, à l'écran, comme `pin` ; `"none"` la rend
---à l'écran virtuel actif. Une tuile quitte sa case sans bouger. La règle de
---fenêtre `anchor = "plan"` (ou `"screen"`) fait de même à l'ouverture, pour
---une fenêtre flottante.
---@param ancre { to: "plan"|"screen"|"none", window?: string }
---@return HL.Dispatcher
function kinesis.dsp.window.anchor(ancre) end

---Lit une autre configuration, celle d'Hyprland par exemple, comme si elle
---était écrite ici (QUO-19). Ses modules se cherchent à côté d'elle ; `~` est
---le dossier de l'utilisateur. Un enregistrement de l'un de ses fichiers
---recharge la configuration.
---
---Dans `kinesis.db`, cette configuration est rangée avec celle qui la lit : ses
---fichiers ne sont plus regardés ensuite.
---@param fichier string
function kinesis.include(fichier) end

---Change des réglages. Ceux qu'on ne nomme pas gardent leur valeur.
---@param reglages kinesis.Reglages
function kinesis.config(reglages) end

---La valeur d'un réglage, ou d'un groupe : `"mouvement.raideur"`, `"fond"`.
---@param chemin string
---@return any
function kinesis.get_config(chemin) end
