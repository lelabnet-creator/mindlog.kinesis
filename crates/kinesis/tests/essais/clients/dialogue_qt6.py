# Une fenêtre Qt 6 avec une liste dans son coin bas droit. Entrée ouvre un
# sélecteur de fichiers.
from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QApplication,
    QComboBox,
    QFileDialog,
    QLineEdit,
    QVBoxLayout,
    QWidget,
)

application = QApplication([])
fenetre = QWidget(windowTitle="parent")
liste = QComboBox()
liste.addItems([f"Choix numéro {n}" for n in range(8)])
saisie = QLineEdit()
dialogue = QFileDialog(fenetre, "fichiers")
saisie.returnPressed.connect(dialogue.open)
rangement = QVBoxLayout(fenetre)
rangement.setContentsMargins(0, 0, 0, 0)
rangement.addWidget(saisie)
rangement.addStretch()
rangement.addWidget(liste, 0, Qt.AlignmentFlag.AlignRight)
fenetre.show()
saisie.setFocus()
application.exec()
