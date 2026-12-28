#!/bin/sh
# Checks that every text of the macOS app is in its string catalog, translated into
# each language. The Rust version needs no such check: it doesn't compile otherwise.
# Usage: scripts/check-translations.sh <derived data folder of an Xcode build>
set -eu
cd "$(dirname "$0")/.."

catalog=macos/App/Localizable.xcstrings
work=$(mktemp -d)
found=$work/Localizable.xcstrings
cp "$catalog" "$found"

# The compiler lists the texts it meets in .stringsdata files: Xcode adds them to the
# catalog when it builds, but xcodebuild doesn't.
find "$1" -path '*/NetPick.build/Objects-normal/*' -name '*.stringsdata' > "$work/list"
if [ ! -s "$work/list" ]; then
  echo "no build of NetPick in $1" >&2
  exit 1
fi
set --
while IFS= read -r file; do set -- "$@" --stringsdata "$file"; done < "$work/list"
xcrun xcstringstool sync "$found" "$@"

problems=$(jq -r '
  .sourceLanguage as $source
  | ([.strings[].localizations // {} | keys[]] | unique - [$source]) as $languages
  | .strings | to_entries[]
  | .key as $key | .value as $text
  | (if $text.extractionState == "stale" then "no longer used: \($key)" else empty end),
    ($languages[] as $language
      | [$text.localizations[$language] // {} | .. | .stringUnit? // empty | .state]
      | select(length == 0 or any(. != "translated"))
      | "not translated (\($language)): \($key)")
' "$found")
if [ -n "$problems" ]; then
  echo "$catalog:" >&2
  echo "$problems" >&2
  exit 1
fi
