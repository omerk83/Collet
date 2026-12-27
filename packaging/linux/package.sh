#!/usr/bin/env bash
# Runs inside the build container (build.sh): tests if asked, builds the programs, and packs them
# with OpenCASCADE, a sample, the manual and the licences. The source is read only.
set -euo pipefail

export OCCT_ROOT=/opt/occt
mkdir -p "$HOME"
if [ "$RUN_TESTS" = 1 ]; then
    echo "== Test"
    # No debug information: with it the test programs need tens of GB more.
    COLLET_REQUIRE_KERNELS=occt CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
        LD_LIBRARY_PATH="$OCCT_ROOT/lib" \
        timeout "$STEP_LIMIT" cargo test --locked --workspace --quiet
fi

echo "== Build"
# The programs look for OpenCASCADE in lib/ beside themselves. --disable-new-dtags makes this an
# RPATH, which also serves the libraries' own dependencies on each other.
CARGO_ENCODED_RUSTFLAGS=$(printf '%s\037%s' '-Clink-arg=-Wl,--disable-new-dtags' '-Clink-arg=-Wl,-rpath,$ORIGIN/lib') \
    timeout "$STEP_LIMIT" cargo build --locked --release \
    -p collet-app -p collet-cli -p collet-mcp -p collet-pilot -p collet-plugin-host
built=$CARGO_TARGET_DIR/release
programs="collet collet-cli collet-mcp collet-pilot collet-plugin-mass-properties"

name=collet-$LABEL-linux-x86_64
work=$(mktemp -d)
out=$work/$name
mkdir -p "$out/lib" "$out/plugins/mass-properties" "$out/tests/pilot" "$out/docs" "$out/samples" \
    "$out/licenses/opencascade" "$out/licenses/appimage-runtime" "$out/icons"
for program in $programs; do
    cp "$built/$program" "$out/"
    strip "$out/$program"
done
# The OpenCASCADE libraries the programs load, and no more, under the names they ask for.
for program in $programs; do
    LD_LIBRARY_PATH="$OCCT_ROOT/lib" ldd "$out/$program"
done | awk -v root="$OCCT_ROOT/" 'index($3, root) == 1 {print $1, $3}' | sort -u |
    while read -r soname path; do cp -L "$path" "$out/lib/$soname"; done
ls "$out/lib/"libTKernel.so.* > /dev/null

cp plugins/mass-properties/plugin.json "$out/plugins/mass-properties/"
cp tests/pilot/*.md "$out/tests/pilot/"
cp -r docs/manual docs/mcp.md docs/local-models.md docs/writing-tools.md docs/building.md docs/tool-examples "$out/docs/"
if [ -f "docs/release-notes-$VERSION.md" ]; then cp "docs/release-notes-$VERSION.md" "$out/RELEASE-NOTES.md"; fi
cp LICENSE THIRD_PARTY_LICENSES.md crates/collet-sketch/fonts/LICENSE-Liberation.txt "$out/"
cp "$OCCT_ROOT"/licenses/* "$out/licenses/opencascade/"
# The AppImage runtime links libfuse (LGPL-2.1, the text OpenCASCADE's folder also holds).
cp /opt/appimage/LICENSE "$out/licenses/appimage-runtime/"
cp "$OCCT_ROOT/licenses/LICENSE_LGPL_21.txt" "$out/licenses/appimage-runtime/"
timeout "$STEP_LIMIT" cargo run --locked -q -p xtask -- licenses "$out/licenses/rust" x86_64-unknown-linux-gnu
cp packaging/linux/README.txt packaging/linux/install.sh packaging/linux/Collet.desktop "$out/"
cp assets/branding/collet-app-icon-512.png "$out/icons/collet.png"
for kind in part assembly drawing; do cp "assets/branding/collet-$kind-file-512.png" "$out/icons/"; done

# The sample must build with what is in the package, or it is not worth shipping.
"$out/collet-cli" new "$out/samples/plate"
"$out/collet-cli" run samples/plate.json --project "$out/samples/plate" > /dev/null
"$out/collet-cli" rebuild --project "$out/samples/plate" > "$work/rebuild.json"
if grep -q '"status": "error"' "$work/rebuild.json"; then cat "$work/rebuild.json"; exit 1; fi
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"package","version":"1"}}}' |
    timeout 60s "$out/collet-mcp" --project "$out/samples/plate" > "$work/mcp.json"
grep -q '"serverInfo"' "$work/mcp.json"
# What those runs wrote for themselves; Collet makes it again when the sample is used.
rm -rf "$out/samples/plate/.git" "$out/samples/plate/.collet"

echo "== Pack"
rm -f "/out/$name.tar.gz" "/out/Collet-$LABEL-x86_64.AppImage"
tar -C "$work" --owner=0 --group=0 -czf "/out/$name.tar.gz" "$name"
appdir=$work/AppDir
mkdir -p "$appdir/usr/lib"
cp -r "$out" "$appdir/usr/lib/collet"
rm "$appdir/usr/lib/collet/install.sh" "$appdir/usr/lib/collet/Collet.desktop"
cp packaging/linux/AppRun "$appdir/AppRun"
cp packaging/linux/Collet.desktop "$appdir/"
cp "$out/icons/collet.png" "$appdir/collet.png"
chmod 755 "$appdir/AppRun"
mksquashfs "$appdir" "$work/app.squashfs" -root-owned -noappend -comp zstd -quiet -no-progress
cat /opt/appimage/runtime "$work/app.squashfs" > "/out/Collet-$LABEL-x86_64.AppImage"
chmod 755 "/out/Collet-$LABEL-x86_64.AppImage"
(cd /out && sha256sum "$name.tar.gz" "Collet-$LABEL-x86_64.AppImage" > SHA256SUMS-linux.txt && cat SHA256SUMS-linux.txt)
rm -rf "$work"
