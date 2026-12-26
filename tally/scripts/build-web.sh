#!/bin/sh
# Tally for the browser, in web/dist: a folder any static host can serve at
# the root of a site.
#
#   scripts/build-web.sh [dev] [--serve]     # --serve: http://localhost:8790
#
# Needs wasm-bindgen's CLI at the version in Cargo.lock (put into .tools when
# it is not there) and a clang that can make wasm, which Apple's can't:
# `brew install llvm`, or CC_wasm32_unknown_unknown. `wasm-opt` is used when
# it is there.
set -eu
cd "$(dirname "$0")/.."
PROFILE=release SERVE=
for arg in "$@"; do
    case "$arg" in
        dev) PROFILE=dev ;;
        --serve) SERVE=1 ;;
        *) echo "usage: scripts/build-web.sh [dev] [--serve]" >&2; exit 2 ;;
    esac
done
TARGET=wasm32-unknown-unknown OUT=web/dist
LLVM=/opt/homebrew/opt/llvm/bin
if [ -z "${CC_wasm32_unknown_unknown:-}" ] && [ -x "$LLVM/clang" ]; then
    export CC_wasm32_unknown_unknown="$LLVM/clang" AR_wasm32_unknown_unknown="$LLVM/llvm-ar"
fi
# Against a checkout of the kit when there is one (Cargo.toml).
LOCAL=; [ -f kit.local.toml ] && LOCAL="--config kit.local.toml"

VERSION=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)
BINDGEN=.tools/bin/wasm-bindgen
if [ "$("$BINDGEN" --version 2>/dev/null | awk '{print $2}')" != "$VERSION" ]; then
    cargo install wasm-bindgen-cli --version "$VERSION" --root .tools --locked --force
fi

# One crate of GPUI's opens with a nightly attribute; getrandom asks the page
# only when told to.
RUSTFLAGS="${RUSTFLAGS:-} --cfg getrandom_backend=\"wasm_js\"" RUSTC_BOOTSTRAP=wasm_thread \
    cargo rustc --lib --crate-type cdylib --target "$TARGET" --profile "$PROFILE" $LOCAL
BUILT=$PROFILE; [ "$PROFILE" = dev ] && BUILT=debug
META=$(cargo metadata --format-version 1 --filter-platform "$TARGET" $LOCAL)
ask() { printf '%s' "$META" | python3 -I -c "import json,os,sys; m=json.load(sys.stdin); print($1)"; }

rm -rf "$OUT"; mkdir -p "$OUT/assets"
"$BINDGEN" --target web --no-typescript --out-dir "$OUT/pkg" "$(ask 'm["target_directory"]')/$TARGET/$BUILT/tally.wasm"
WASM=$OUT/pkg/tally_bg.wasm
if [ "$PROFILE" = release ] && command -v wasm-opt >/dev/null; then
    wasm-opt -Oz --enable-threads --enable-bulk-memory --enable-mutable-globals --enable-nontrapping-float-to-int \
        --enable-sign-ext --enable-reference-types --enable-multivalue "$WASM" -o "$WASM.opt" && mv "$WASM.opt" "$WASM"
fi
# The kit's icons, which a browser fetches.
cp -R "$(ask 'next(os.path.dirname(p["manifest_path"]) for p in m["packages"] if p["name"]=="gpui-kit-assets")')/assets/." "$OUT/assets/"
BUILD=$(date +%s)
sed "s/const BUILD = \"dev\"/const BUILD = \"$BUILD\"/" web/index.html > "$OUT/index.html"
SNIPPETS=$(cd "$OUT" && find pkg/snippets -name '*.js' | sed 's/.*/"&", /' | tr -d '\n')
sed -e "s/const BUILD = \"dev\"/const BUILD = \"$BUILD\"/" \
    -e "s|const FILES = \[\]|const FILES = [$SNIPPETS\"pkg/tally.js?v=$BUILD\", \"pkg/tally_bg.wasm?v=$BUILD\"]|" web/service-worker.js > "$OUT/service-worker.js"
echo "$OUT: $(du -h "$WASM" | cut -f1 | tr -d ' ') ($(gzip -c "$WASM" | wc -c | awk '{printf "%.1f MB", $1/1048576}') compressed)"
[ -z "$SERVE" ] || exec python3 -m http.server -b 127.0.0.1 -d "$OUT" 8790
