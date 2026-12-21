# Une fenêtre GTK 4 dont le titre recopie ce qu'on tape.
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, GLib, Gtk


def ouvrir(application):
    fenetre = Gtk.ApplicationWindow(application=application, title="gtk4")
    saisie = Gtk.Entry(valign=Gtk.Align.CENTER, margin_start=40, margin_end=40)
    saisie.connect("changed", lambda s: fenetre.set_title("gtk4 " + s.get_text()))
    menu = Gio.Menu()
    menu.append("Un choix", "app.un")
    barre = Gtk.HeaderBar()
    barre.pack_end(Gtk.MenuButton(menu_model=menu, icon_name="open-menu-symbolic"))
    fenetre.set_titlebar(barre)
    fenetre.set_child(saisie)
    fenetre.present()
    saisie.grab_focus()


application = Gtk.Application(
    application_id="essai.gtk4", flags=Gio.ApplicationFlags.NON_UNIQUE
)
application.connect("activate", ouvrir)
application.run()
