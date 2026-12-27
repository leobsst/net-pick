#!/bin/sh
# Builds NetPick with your development certificate, installs it in /Applications
# (macOS refuses extensions anywhere else) and opens it.
set -eu
cd "$(dirname "$0")/.."

if ! grep -qs '^DEVELOPMENT_TEAM' macos/Config/Local.xcconfig; then
  echo "Set your Apple team in macos/Config/Local.xcconfig:" >&2
  echo "  DEVELOPMENT_TEAM = XXXXXXXXXX" >&2
  exit 1
fi
if pgrep -xq NetPick; then
  echo "Quit NetPick before replacing it." >&2
  exit 1
fi

xcodebuild -quiet -project macos/NetPick.xcodeproj -scheme NetPick -configuration Debug \
  -derivedDataPath build/dev -allowProvisioningUpdates \
  CURRENT_PROJECT_VERSION="$(date +%Y%m%d.%H%M%S)" build

app=/Applications/NetPick.app
[ ! -e "$app" ] || trash "$app"
ditto build/dev/Build/Products/Debug/NetPick.app "$app"
open "$app"
