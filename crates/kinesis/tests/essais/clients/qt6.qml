// Une fenêtre Qt 6 dont le titre recopie ce qu'on tape.
import QtQuick
import QtQuick.Controls

ApplicationWindow {
    visible: true
    title: "qt6 " + saisie.text

    TextField {
        id: saisie
        anchors.centerIn: parent
        width: 300
        focus: true
    }
}
