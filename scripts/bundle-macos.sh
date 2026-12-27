#!/bin/sh
# Builds dist/NetPick.app for Apple silicon and Intel, without a certificate.
# VERSION: release number, 0.0.0 if missing.
# BUILD_NUMBER: macOS only replaces an installed network extension when this
# number changes.
set -eu
cd "$(dirname "$0")/.."

xcodebuild -quiet -project macos/NetPick.xcodeproj -target NetPick -configuration Release \
  ARCHS="arm64 x86_64" ONLY_ACTIVE_ARCH=NO CURRENT_PROJECT_VERSION="${BUILD_NUMBER:-1}" \
  ${VERSION:+"MARKETING_VERSION=$VERSION"} \
  CODE_SIGNING_ALLOWED=NO SYMROOT="$PWD/build" OBJROOT="$PWD/build/obj" build

app=dist/NetPick.app
mkdir -p dist
[ ! -e "$app" ] || trash "$app"
ditto build/Release/NetPick.app "$app"
# Ad-hoc signature: the interface opens, but macOS refuses to install the extension.
# To distribute the app: scripts/package-macos.sh
codesign --force --sign - "$app"/Contents/Library/SystemExtensions/*.systemextension
codesign --force --sign - "$app"
echo "$app"
