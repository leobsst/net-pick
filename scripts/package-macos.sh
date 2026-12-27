#!/bin/sh
# Signs NetPick.app, puts it in a disk image and has Apple notarize it.
# Usage: scripts/package-macos.sh <NetPick.app> <output.dmg>
#
#   CODESIGN_IDENTITY  "Developer ID Application" certificate (name or fingerprint).
#                      If missing: unsigned image, for testing.
#   PROFILE_APP        "Developer ID" profile of the app (.provisionprofile)
#   PROFILE_PROXY      "Developer ID" profile of the network extension
#   NOTARY_KEY         path of the App Store Connect key (.p8)
#   NOTARY_KEY_ID      key ID
#   NOTARY_ISSUER      issuer ID
set -eu
app=$1 dmg=$2
config=$(cd "$(dirname "$0")/../macos/Config" && pwd)
identity=${CODESIGN_IDENTITY:-}
work=$(mktemp -d)

# read_plist <file> <key>
read_plist() { plutil -extract "$2" raw -o - "$1"; }

# sign <bundle> <profile> <entitlements>
sign() {
  profile="$work/profile.plist" rights="$work/rights.plist"
  security cms -D -i "$2" -o "$profile"
  team=$(read_plist "$profile" TeamIdentifier.0)
  id=$(read_plist "$1/Contents/Info.plist" CFBundleIdentifier)

  # An entitlement missing from the profile gets through signing and notarization,
  # but macOS then kills the app at launch: check it here.
  allowed=$(read_plist "$profile" 'Entitlements.com\.apple\.application-identifier')
  if [ "$allowed" != "$team.$id" ]; then
    echo "profile $2 is for $allowed, not for $team.$id" >&2
    exit 1
  fi
  if ! plutil -extract 'Entitlements.com\.apple\.developer\.networking\.networkextension' json -o - "$profile" |
    grep -q '"app-proxy-provider-systemextension"'; then
    echo "profile $2 doesn't allow Network Extensions, or isn't a Developer ID profile" >&2
    exit 1
  fi

  # With a Developer ID certificate, Apple expects this variant of the network entitlement.
  sed "s/\$(NETPICK_GROUP)/$team.app.netpick/" "$3" > "$rights"
  plutil -replace 'com\.apple\.developer\.networking\.networkextension' \
    -json '["app-proxy-provider-systemextension"]' "$rights"
  plutil -insert 'com\.apple\.application-identifier' -string "$team.$id" "$rights"
  plutil -insert 'com\.apple\.developer\.team-identifier' -string "$team" "$rights"

  cp "$2" "$1/Contents/embedded.provisionprofile"
  codesign --force --options runtime --timestamp --entitlements "$rights" --sign "$identity" "$1"
}

if [ -n "$identity" ]; then
  # Checked before signing, so that a missing value doesn't show up at the last step.
  : "${PROFILE_APP:?}" "${PROFILE_PROXY:?}" "${NOTARY_KEY:?}" "${NOTARY_KEY_ID:?}" "${NOTARY_ISSUER:?}"
  proxy=$(echo "$app"/Contents/Library/SystemExtensions/*.systemextension)
  # Built without a team, the extension doesn't have its service prefix yet.
  security cms -D -i "$PROFILE_PROXY" -o "$work/proxy.plist"
  plutil -replace NetworkExtension.NEMachServiceName \
    -string "$(read_plist "$work/proxy.plist" TeamIdentifier.0).app.netpick.proxy" "$proxy/Contents/Info.plist"
  # From the inside out: the app's signature seals the signed extension.
  sign "$proxy" "$PROFILE_PROXY" "$config/Proxy.entitlements"
  sign "$app" "$PROFILE_APP" "$config/App.entitlements"
fi
codesign --verify --strict --deep "$app"

staging="$work/dmg"
mkdir "$staging"
ditto "$app" "$staging/NetPick.app"
ln -s /Applications "$staging/Applications"
mkdir -p "$(dirname "$dmg")"
hdiutil create -quiet -volname NetPick -srcfolder "$staging" -format UDZO -ov "$dmg"

if [ -z "$identity" ]; then
  echo "$dmg (unsigned)"
  exit 0
fi

codesign --timestamp --sign "$identity" "$dmg"
set -- --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
# notarytool can succeed even though Apple rejected the file: only the status counts.
result=$(xcrun notarytool submit "$dmg" "$@" --wait --timeout 45m --output-format json)
if [ "$(printf '%s' "$result" | plutil -extract status raw -o - -)" != Accepted ]; then
  echo "notarization rejected: $result" >&2
  xcrun notarytool log "$(printf '%s' "$result" | plutil -extract id raw -o - -)" "$@" >&2
  exit 1
fi
xcrun stapler staple "$dmg"
# The check macOS will run on the user's Mac.
spctl --assess --type open --context context:primary-signature --verbose "$dmg"
echo "$dmg"
