#!/bin/sh
# Build the live editor for the browser: the hotel VM in wasm (rustvm/wasm), its JavaScript host
# (hotel.js), the editor page and the modules, into rustvm/target/web. Serve that directory with any
# static http server, e.g. python3 -m http.server -d rustvm/target/web 8018
# It also writes rustvm/target/web/hotel.html: the same page as one file (about 2 MB) that needs no
# server and nothing from the network (single.py; the first build fetches CodeMirror from esm.sh).
#
# For working on it, ./tl rustvm/web/dev.tl serves the build and builds again when a source
# changes; the page then offers to reload (the green button).
#
# Needs the wasm32-unknown-unknown target (rustup target add wasm32-unknown-unknown) and a built tl
# (to compile the editor ahead, so the page does not compile it every time it loads).
set -e
cd "$(dirname "$0")"
web=$(pwd)
hotel=$(cd ../.. && pwd)
out="$web/../target/web"
mkdir -p "$out"

# rustup's cargo, which has the wasm target (Homebrew's rust does not)
cargo=cargo
for c in "$HOME/.cargo/bin/cargo" /opt/homebrew/opt/rustup/bin/cargo; do [ -x "$c" ] && cargo=$c && break; done
(cd ../wasm && PATH="$(dirname "$cargo"):$PATH" "$cargo" build --release --target wasm32-unknown-unknown)
cp ../wasm/target/wasm32-unknown-unknown/release/hotel_wasm.wasm "$out/hotel.wasm"

# the editor, compiled ahead
tmp=$(mktemp -d)
cp "$hotel/modules/live/server.tl" "$tmp/server.tl"
# (what it says only when it fails: tlcompiler writes its errors to stdout)
if ! said=$(cd "$tmp" && TL_MODULE_PATH="$hotel/modules" "$hotel/tl" "$hotel/tlcompiler" server.tl 2>&1); then
    echo "modules/live/server.tl: $said" >&2
    exit 1
fi

# the modules, in one file: per file the length of its path, the path, the length of its data,
# the data (lengths as 4 bytes, little endian); see hotel.js
python3 - "$hotel" "$tmp" "$web" "$out/modules.bin" <<'PY'
import os, struct, sys
hotel, tmp, web, out = sys.argv[1:]
files = []
mods = os.path.join(hotel, "modules")
for f in sorted(os.listdir(mods)):
    if f.endswith((".tlb", ".tl", ".txt")):
        files.append(("/modules/" + f, os.path.join(mods, f)))
for f in sorted(os.listdir(os.path.join(mods, "live"))):
    if f.endswith(".tl"):
        files.append(("/modules/live/" + f, os.path.join(mods, "live", f)))
files.append(("/modules/live/server.tlb", os.path.join(tmp, "server.tlb")))
files.append(("/modules/live/start.tl", os.path.join(web, "start.tl")))
with open(out, "wb") as o:
    for path, src in files:
        data = open(src, "rb").read()
        p = path.encode()
        o.write(struct.pack("<I", len(p)) + p + struct.pack("<I", len(data)) + data)
print("modules.bin:", len(files), "files", os.path.getsize(out), "bytes")
PY
rm -rf "$tmp"

# the page: the editor's, told to use the VM in the page instead of a server
cp "$web/hotel.js" "$hotel/modules/live/edits.js" "$hotel/modules/live/graphics.js" "$out/"
sed 's|<script src="graphics.js"></script>|<script src="hotel.js"></script>\n<script>window.HOTEL_WASM = true</script>\n<script src="graphics.js"></script>|' "$hotel/modules/live/index.html" > "$out/index.html"
grep -q HOTEL_WASM "$out/index.html"

# the same page as one file, hotel.html, that needs no server and nothing from the network: the
# scripts inline, CodeMirror's modules as data: urls in the import map (fetched once from esm.sh, the
# versions the page pins, kept in rustvm/target/web-vendor), and the wasm and the modules gzipped
# in base64, unpacked by the browser (DecompressionStream)
# (not for dev.tl: HOTEL_WEB_QUICK=1)
if [ -z "$HOTEL_WEB_QUICK" ]; then
    python3 "$web/single.py" "$out" "$web/../target/web-vendor"
    ls -la "$out"
fi
