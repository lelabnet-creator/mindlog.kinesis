//! The tests of Kinesis, without opening anything on screen.

mod abonnement;
mod accessibilite;
mod affichage;
mod animations;
mod applications;
mod banc;
mod barres;
mod bords;
/// The blocking D-Bus calls of Kinesis, for the portals.
#[path = "../../src/bus.rs"]
#[allow(dead_code)]
mod bus;
mod capture;
mod configuration;
mod confirmation;
mod couleurs;
mod declarations;
mod decor;
mod defilement;
mod dialogues;
mod doctor;
mod domaines;
mod espace;
mod evenements;
mod favoris;
mod feuilles;
mod gestes;
mod grappes;
mod groupes;
mod hyprctl;
mod hyprctlbinaire;
mod hyprdesk;
mod lettres;
mod libre;
mod lua;
mod moniteurs;
mod navigation;
mod nettete;
mod onglets;
mod oracle;
mod portail;
mod protocoles;
mod raccourcis;
mod rangement;
mod regles;
mod reprise;
mod saisie;
mod sondage;
mod stockage;
mod synco;
mod tearing;
mod veille;
mod verification;
mod widgets;
mod x11;
mod zoomnet;
