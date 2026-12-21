# Une fenêtre GTK 4 avec une liste dans son coin bas droit. Entrée ouvre un
# sélecteur de fichiers.
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk


def ouvrir(application):
    fenetre = Gtk.ApplicationWindow(application=application, title="parent")
    liste = Gtk.DropDown.new_from_strings([f"Choix numéro {n}" for n in range(8)])
    liste.set_valign(Gtk.Align.END)
    liste.set_halign(Gtk.Align.END)
    saisie = Gtk.Entry()
    saisie.connect(
        "activate", lambda _: Gtk.FileDialog(title="fichiers").open(fenetre, None, fini)
    )
    boite = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    boite.append(saisie)
    boite.append(Gtk.Box(vexpand=True))
    boite.append(liste)
    fenetre.set_child(boite)
    fenetre.present()
    saisie.grab_focus()


def fini(dialogue, resultat):
    try:
        dialogue.open_finish(resultat)
    except Exception:
        pass


application = Gtk.Application(
    application_id="essai.dialogue", flags=Gio.ApplicationFlags.NON_UNIQUE
)
application.connect("activate", ouvrir)
application.run()
