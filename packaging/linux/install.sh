#!/bin/sh
# Installs the unpacked package for the current user, without root: the programs in
# ~/.local/share/collet, commands in ~/.local/bin, a menu entry, icons and the file types.
#   ./install.sh               install, or update over an older install
#   ./install.sh --uninstall   remove; projects and ~/.config/collet stay
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
app=$data/collet
bin=$HOME/.local/bin
entry=$data/applications/Collet.desktop
mime=$data/mime/packages/collet.xml
icons=$data/icons/hicolor/512x512

refresh() {
    if command -v update-mime-database >/dev/null; then update-mime-database "$data/mime"; fi
    if command -v update-desktop-database >/dev/null; then update-desktop-database "$data/applications"; fi
}

if [ "${1:-}" = --uninstall ]; then
    rm -rf "$app"
    rm -f "$bin/collet" "$bin/collet-cli" "$bin/collet-mcp" "$entry" "$mime" "$icons/apps/collet.png" \
        "$icons/mimetypes/application-x-collet-part.png" "$icons/mimetypes/application-x-collet-assembly.png" \
        "$icons/mimetypes/application-x-collet-drawing.png"
    refresh
    echo "Collet is removed. Your projects and settings are untouched."
    exit 0
fi

[ -x "$here/collet" ] || { echo "Run this from the unpacked package" >&2; exit 1; }
[ "$here" != "$app" ] || { echo "Already installed here" >&2; exit 1; }
mkdir -p "$bin" "$data/applications" "$data/mime/packages" "$icons/apps" "$icons/mimetypes"
rm -rf "$app"
cp -r "$here" "$app"
for program in collet collet-cli collet-mcp; do ln -sf "$app/$program" "$bin/$program"; done
# In an Exec= line a quoted path escapes \ " ` $ and doubles %; sed's replacement then needs
# \ & and | escaped once more.
exec_path=$(printf '%s' "$app/collet" | sed -e 's/[\\"`$]/\\&/g' -e 's/%/%%/g' | sed -e 's/[\\&|]/\\&/g')
# The menu needs the full path: ~/.local/bin is not on every desktop's PATH. A path with a space
# is quoted, as the desktop entry format asks.
sed "s|^Exec=collet |Exec=\"$exec_path\" |" "$app/Collet.desktop" > "$entry"
cp "$app/icons/collet.png" "$icons/apps/collet.png"
for kind in part assembly drawing; do
    cp "$app/icons/collet-$kind-file-512.png" "$icons/mimetypes/application-x-collet-$kind.png"
done
{
    echo '<?xml version="1.0" encoding="UTF-8"?>'
    echo '<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">'
    for pair in part:colletprt assembly:colletasm drawing:colletdrw; do
        echo "  <mime-type type=\"application/x-collet-${pair%:*}\">"
        echo "    <comment>Collet ${pair%:*}</comment>"
        echo '    <sub-class-of type="application/zip"/>'
        echo "    <glob pattern=\"*.${pair#*:}\"/>"
        echo '  </mime-type>'
    done
    echo '</mime-info>'
} > "$mime"
refresh
echo "Collet is installed. Start it from the application menu, or run $bin/collet"
