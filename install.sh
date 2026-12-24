#!/bin/sh
# Installs craft-mcp-hub (crafthub and crafthub-panel) on macOS or Linux, or updates it.
#
#   curl -fsSL https://raw.githubusercontent.com/AndrianLeah/craft-mcp-hub/main/install.sh | sh
#
# The programs go to ~/.local/bin (set CRAFTHUB_INSTALL_DIR for another folder, which an update finds
# by itself). On macOS the control panel is also installed as the app "Craft MCP Hub" in /Applications
# (or ~/Applications), where Launchpad and Spotlight find it, and the programs in that folder point
# into it. On Linux it gets an entry in the desktop's app menu, with its icon, in ~/.local/share.
set -eu

REPO="AndrianLeah/craft-mcp-hub"
HUB_DIR="${CRAFTHUB_HOME:-$HOME/.crafthub}"

# An update goes where the programs are: a folder of one's choice was noted as they were put there.
BIN_DIR="${CRAFTHUB_INSTALL_DIR:-}"
if [ -z "$BIN_DIR" ] && [ -f "$HUB_DIR/install-dir" ]; then
  BIN_DIR=$(cat "$HUB_DIR/install-dir")
  [ -d "$BIN_DIR" ] || BIN_DIR=
fi
BIN_DIR="${BIN_DIR:-$HOME/.local/bin}"

case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  *) echo "Unsupported system: $(uname -s). Build from source: https://github.com/$REPO#build-from-source" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  arm64 | aarch64) arch=aarch64 ;;
  *) echo "Unsupported processor: $(uname -m). Build from source: https://github.com/$REPO#build-from-source" >&2; exit 1 ;;
esac
# On Apple silicon, a terminal opened with Rosetta says x86_64 too.
if [ "$os" = macos ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
  arch=aarch64
fi

asset="crafthub-$os-$arch.tar.gz"
base="https://github.com/$REPO/releases/latest/download"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp" "$BIN_DIR/.crafthub.new" "$BIN_DIR/.crafthub-panel.new"' EXIT

echo "Downloading $asset..."
for file in "$asset" "$asset.sha256"; do
  if ! curl -fsSL --proto '=https' --tlsv1.2 "$base/$file" -o "$tmp/$file"; then
    echo "Could not download $base/$file" >&2
    exit 1
  fi
done

# Nothing is installed unless the download is the file the release was built with.
expected=$(awk '{ print $1; exit }' "$tmp/$asset.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp/$asset" | awk '{ print $1 }')
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')
else
  echo "Neither sha256sum nor shasum is here to check the download with; nothing was installed." >&2
  exit 1
fi
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  echo "The download does not match its checksum; nothing was installed." >&2
  exit 1
fi

tar -xzf "$tmp/$asset" -C "$tmp"

updating=no
if [ -x "$BIN_DIR/crafthub" ]; then
  updating=yes
fi
mkdir -p "$BIN_DIR"
# In full: it may have been given from this folder (not from one in CDPATH, where cd looks first).
BIN_DIR=$(CDPATH='' cd -- "$BIN_DIR" >/dev/null && pwd)
# Copied beside the ones there first: a full disk stops it here, with those still in place.
for bin in crafthub crafthub-panel; do
  if [ -f "$tmp/$bin" ]; then
    install -m 755 "$tmp/$bin" "$BIN_DIR/.$bin.new"
  fi
done
for bin in crafthub crafthub-panel; do
  if [ -f "$BIN_DIR/.$bin.new" ]; then
    # On macOS the one there may be a link into the app: this replaces the link, and doesn't write
    # through it.
    mv -f "$BIN_DIR/.$bin.new" "$BIN_DIR/$bin"
  fi
done

# The next update and uninstalling look for the programs in the usual folder: another one is noted.
if [ -n "${CRAFTHUB_INSTALL_DIR:-}" ]; then
  # As the hub makes it: for this user only.
  (umask 077 && mkdir -p "$HUB_DIR")
  printf '%s\n' "$BIN_DIR" > "$HUB_DIR/install-dir"
fi

app=no
if [ "$os" = macos ]; then
  if "$BIN_DIR/crafthub" install-app --link "$BIN_DIR"; then
    app=yes
  else
    echo "The app could not be put in Applications; the programs in $BIN_DIR work all the same." >&2
  fi
else
  if "$BIN_DIR/crafthub" install-app; then
    app=yes
  else
    echo "The control panel could not be added to the app menu; the programs in $BIN_DIR work all the same." >&2
  fi
fi

echo "Installed in $BIN_DIR: $("$BIN_DIR/crafthub" --version)"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Add it to your PATH to run it by name:  export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
echo
if [ "$updating" = yes ]; then
  echo "Servers that are running keep the previous version until they are restarted:"
  echo "       crafthub restart all    (this closes what their engines have open)"
else
  echo "Next:  crafthub setup    (adds and turns on every installed ArtCraft app)"
  if [ "$app" = yes ] && [ "$os" = macos ]; then
    echo "       Open \"Craft MCP Hub\" from Applications, Launchpad or Spotlight (or: crafthub panel)"
  elif [ "$app" = yes ]; then
    echo "       Open \"Craft MCP Hub\" from the app menu (or: crafthub panel)"
  else
    echo "       crafthub panel    (opens the control panel)"
  fi
fi
