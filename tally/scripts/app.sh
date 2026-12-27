# What the other scripts here share: the app's names, and where the kit is.
# Sourced from the app's folder.

NAME="Tally"                       # as people see it
LIB=tally                            # the library in Cargo.toml (a dash becomes _)
WEB_ID=tally                         # the page waits for data-<WEB_ID>-ready (src/desktop.rs)
BUNDLE_ID=com.functionofq.tally      # iPhone and iPad
ANDROID_PACKAGE=com.functionofq.tally # Android (letters, digits, dots and _)

# The kit's folder, wherever cargo took it from: its checkout of the pinned
# tag, or a kit of your own (`scripts/kit local`). The build scripts, the
# page and the phones' shells are in it.
kit_dir() {
    local local_kit=()
    [ -f kit.local.toml ] && local_kit=(--config kit.local.toml)
    command cargo metadata --format-version 1 ${local_kit[@]+"${local_kit[@]}"} | python3 -I -c '
import json, os, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == "gpui-base":
        kit = os.path.dirname(os.path.dirname(p["manifest_path"]))
        if os.path.exists(kit + "/scripts/lib/phone.sh"):
            print(kit)
            sys.exit()
sys.exit("the kit did not come from dotts-kit: check [patch.crates-io] in Cargo.toml")'
}
