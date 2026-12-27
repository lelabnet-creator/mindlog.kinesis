#!/bin/sh
# Pose l'entrée de session « hyprdesk sur Kinesis » (QUO-2), à côté de celles
# qui existent, sans en toucher aucune. À lancer soi-même :
#
#   cargo build --release -p kinesis -p hyprctl
#   sudo session/installer.sh            # pose
#   sudo session/installer.sh --retirer  # retire tout ce qui a été posé
#
# RACINE pose ailleurs que dans / : c'est ce que fait l'essai.
set -eu
ici=$(cd "$(dirname "$0")" && pwd)
racine=${RACINE:-}
programmes=${PROGRAMMES:-$ici/../target/release}
dossier=$racine/usr/lib/kinesis
entree=$racine/usr/share/wayland-sessions/kinesis-hyprdesk.desktop
portails=$racine/usr/share/xdg-desktop-portal/kinesis-portals.conf

if [ "${1:-}" = --retirer ]; then
	rm -f "$entree" "$portails" \
		"$dossier/kinesis" "$dossier/hyprctl" "$dossier/kinesis-hyprdesk"
	[ ! -d "$dossier" ] || rmdir "$dossier"
	echo "Kinesis est retiré de l'écran de connexion."
	exit
fi

for nom in kinesis hyprctl; do
	[ -x "$programmes/$nom" ] || {
		echo "$programmes/$nom manque : cargo build --release -p kinesis -p hyprctl" >&2
		exit 1
	}
done
install -Dm755 -t "$dossier" "$programmes/kinesis" "$programmes/hyprctl" "$ici/kinesis-hyprdesk"
install -Dm644 "$ici/kinesis-portals.conf" "$portails"
# En dernier : l'entrée ne paraît que si le reste est là.
install -Dm644 "$ici/kinesis-hyprdesk.desktop" "$entree"
echo "« hyprdesk sur Kinesis » est dans l'écran de connexion."
