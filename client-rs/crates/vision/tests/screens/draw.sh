#!/bin/bash
# Draws the screens of the benchmark, and writes down where each word is.
# Only for changing them: the pictures are in the repository.
#   draw.sh                     with `chrome` on the PATH, or Chrome of Flatpak
set -euo pipefail
cd "$(dirname "$0")"
CHROME=(chrome)
command -v chrome >/dev/null || CHROME=(flatpak run "--filesystem=$PWD" com.google.Chrome)
PROFILE="$(mktemp -d -p "$PWD" .profile.XXXX)"
trap 'rm -rf "$PROFILE"' EXIT
for name in files code settings; do
    common=(--headless --disable-gpu --hide-scrollbars --force-device-scale-factor=1 --window-size=1920,1080 "--user-data-dir=$PROFILE")
    "${CHROME[@]}" "${common[@]}" "--screenshot=$PWD/$name.png" "file://$PWD/screens.html#$name" 2>/dev/null
    "${CHROME[@]}" "${common[@]}" --dump-dom "file://$PWD/screens.html#$name" 2>/dev/null | sed -n '/<pre id="words"/,/<\/pre>/p' | sed 's/<[^>]*>//g; s/&lt;/</g; s/&gt;/>/g; s/&amp;/\&/g' | grep . >"$name.txt"
done
