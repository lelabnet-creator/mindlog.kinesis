# Un champ de texte GTK 4, à une place connue : la scène QUO-8 du cahier.
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk


def ouvrir(application):
    fenetre = Gtk.ApplicationWindow(
        application=application, title="champ", decorated=False
    )
    saisie = Gtk.Entry(
        valign=Gtk.Align.START, margin_top=60, margin_start=40, margin_end=40
    )
    saisie.connect("changed", lambda s: fenetre.set_title("champ " + s.get_text()))
    fenetre.set_child(saisie)
    fenetre.present()
    saisie.grab_focus()


application = Gtk.Application(
    application_id="essai.champ", flags=Gio.ApplicationFlags.NON_UNIQUE
)
application.connect("activate", ouvrir)
application.run()
