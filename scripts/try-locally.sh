#!/usr/bin/env bash
# Try the whole update flow on this computer (macOS or Linux), without GitHub:
# makes a throwaway key, publishes "Demo App" 1.0.0 to a local web server, installs it,
# publishes 1.1.0, and opens the launcher showing the update. Close the window to stop.
#
#   scripts/try-locally.sh
#
# Everything happens in a temporary folder; your real launcher data isn't touched.
set -euo pipefail

cd "$(dirname "$0")/.."
cargo build -q -p launcher -p launcher-release
REL=target/debug/launcher-release
LAUNCHER=target/debug/launcher
WORK=$(mktemp -d)
PORT=18787
BASE="http://127.0.0.1:$PORT"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) PLATFORM=macos-aarch64 ;;
  Darwin-x86_64) PLATFORM=macos-x86_64 ;;
  Linux-x86_64) PLATFORM=linux-x86_64 ;;
  Linux-aarch64) PLATFORM=linux-aarch64 ;;
  *) echo "Unsupported system"; exit 1 ;;
esac

"$REL" keygen --out "$WORK/key.txt" > "$WORK/keygen.txt"
PUBLIC_KEY=$(tail -1 "$WORK/keygen.txt")
mkdir -p "$WORK/server/latest" "$WORK/server/self"

publish() {
  local version=$1 app="$WORK/src/demo-app"
  rm -rf "$app" && mkdir -p "$app"
  cat > "$app/run.sh" <<EOF
#!/bin/sh
echo "Demo App $version ran" >> "$WORK/ran.log"
command -v osascript >/dev/null && osascript -e 'display dialog "Demo App $version is running" buttons {"OK"}' >/dev/null
EOF
  chmod +x "$app/run.sh"
  mkdir -p "$WORK/server/v$version"
  "$REL" pack "$app" "$WORK/server/v$version/demo-$version-$PLATFORM.tar.gz" > /dev/null
  "$REL" manifest --app demo --version "$version" --base-url "$BASE/v$version/" \
    --build "$PLATFORM" "$WORK/server/v$version/demo-$version-$PLATFORM.tar.gz" demo-app/run.sh \
    --notes "Demo release $version" --key-file "$WORK/key.txt" --out "$WORK/server/latest" > /dev/null
  echo "Published Demo App $version"
}

cat > "$WORK/catalog.json" <<EOF
{ "apps": [ { "id": "demo", "name": "Demo App", "tagline": "A test app", "badge": "Demo",
              "description": "Published to a local server by try-locally.sh.",
              "manifest_url": "$BASE/latest/latest.json" } ] }
EOF

(cd "$WORK/server" && exec python3 -I -m http.server "$PORT" --bind 127.0.0.1 > "$WORK/server.log" 2>&1) &
SERVER=$!
trap 'kill $SERVER 2>/dev/null' EXIT
sleep 1

export LAUNCHER_DEV_PUBLIC_KEY="$PUBLIC_KEY" LAUNCHER_DEV_CATALOG="$WORK/catalog.json" \
  LAUNCHER_DEV_DATA_DIR="$WORK/data" LAUNCHER_DEV_SELF_MANIFEST_URL="$BASE/self/latest.json"

publish 1.0.0
"$LAUNCHER" --install demo
publish 1.1.0
echo
echo "Opening the launcher: Demo App shows 1.0.0 → 1.1.0. Click Update, then Open."
echo "Files are in $WORK"
"$LAUNCHER"
