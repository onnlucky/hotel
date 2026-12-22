#!/bin/sh
# Builds the grammar and installs Hotel support in Zed (macOS, Linux). Needs
# the tree-sitter command: brew install tree-sitter-cli
# Run it again after a change here or in ../tree-sitter-hotel.
set -e
cd "$(dirname "$0")"

case "$(uname)" in
  Darwin) zed="$HOME/Library/Application Support/Zed" ;;
  *)      zed="${XDG_DATA_HOME:-$HOME/.local/share}/zed" ;;
esac
to="$zed/extensions/installed/hotel"

mkdir -p grammars
(cd ../tree-sitter-hotel && tree-sitter generate)
tree-sitter build --wasm -o grammars/hotel.wasm ../tree-sitter-hotel

mkdir -p "$to"
# -L: highlights.scm is a link to the one in ../tree-sitter-hotel
cp -RL extension.toml grammars languages "$to/"
echo "installed in $to"
