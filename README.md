<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/logo-dark.svg">
    <img src="assets/readme/logo-light.svg" alt="NetPick" width="340">
  </picture>
</h1>

Choose which app uses which network interface (Ethernet, Wi-Fi, VPN, USB tethering...),
and use several networks at the same time.

- One or more interfaces per app, shared by server, by connection or by priority
- Fallback interface and kill switch, per app and by default
- Choice of the default interface
- Live view of apps and the networks they use
- Speed charts, for all interfaces together or one at a time
- Updates from the app, with the notes of each new version

macOS 15 or later, Apple silicon and Intel. The app is in English and French, and follows
the language of your Mac. The Windows version is [on hold](docs/windows.md).

## Build

You need Xcode 26 or later.

```sh
scripts/bundle-macos.sh      # dist/NetPick.app, without a certificate: interface only
scripts/dev-macos.sh         # signs with your certificate, installs and opens NetPick
```

macOS only installs the network extension of an app that is signed and placed in
`/Applications`. `dev-macos.sh` takes care of both. It needs an Apple Developer Program
membership: add the account in Xcode (Settings > Accounts), then create
`macos/Config/Local.xcconfig`:

```
DEVELOPMENT_TEAM = XXXXXXXXXX
```

Xcode then creates the development certificate, the identifiers and the profiles by itself.
The first time you turn on "Rules active", macOS asks you to allow the extension in System
Settings, then to add the network configuration.

Tests: `xcodebuild test -project macos/NetPick.xcodeproj -scheme NetPick CODE_SIGNING_ALLOWED=NO`

### Translations

NetPick follows the language of the system, or else speaks English. Code, comments and
documentation are in English; everything the user reads is in English and in French.

- **macOS**: the text lives in `macos/App/Localizable.xcstrings`, with English as the source
  language. Open it in Xcode to edit a translation or add a language. Building in Xcode adds new
  strings to it.
- **Windows**: each language is a file of `src/i18n`. The code doesn't compile while a text is
  missing from one of them.

The `ci` and `release` workflows fail if a text of the macOS app isn't translated. To check it
yourself:

```sh
xcodebuild build -project macos/NetPick.xcodeproj -scheme NetPick -derivedDataPath build/check CODE_SIGNING_ALLOWED=NO
scripts/check-translations.sh build/check
```

To try a language on macOS: `open dist/NetPick.app --args -AppleLanguages '(fr)'`

## Publish a release

The version number of the app is the one of its GitHub release. It is set in a single place:
the release tag, `v` followed by three numbers.

1. Push the tag: `git tag v0.2.0 && git push origin v0.2.0`
2. The [`release`](.github/workflows/release.yml) workflow tests, builds, signs and notarizes
   version 0.2.0, then creates a **draft** GitHub release. Review it, then publish it.

You can also create the release and its tag on GitHub: the workflow then adds the files to it.
Until it finishes, the release is public without any files.

When run manually from a branch, the workflow does the same without creating a release: use
this to try out signing. The app is then numbered 0.0.0, like local builds.

NetPick installs new versions itself and shows the notes of their GitHub release: write what
changes for the user there, in Markdown. It ignores drafts, pre-releases and releases without
a signed `NetPick-<version>-macos.dmg`. The repository must be public: the app isn't signed in
to GitHub.

Without a certificate, the disk image has the `-unsigned` suffix and its network extension
can't be installed.

### Apple certificate and profiles

On [developer.apple.com/account](https://developer.apple.com/account/resources/certificates/list):

1. **Certificates**: a **Developer ID Application** certificate. Only the Account Holder can
   create it. Export it from Keychain Access, with its private key, as a `.p12` file.
2. **Identifiers**: two App IDs.
   - `app.netpick.desktop`, with the *Network Extensions* and *System Extension* capabilities
   - `app.netpick.desktop.proxy`, with the *Network Extensions* capability
3. **Profiles**: a **Developer ID** distribution profile for each of the two App IDs.

On [App Store Connect](https://appstoreconnect.apple.com/access/integrations/api) (Users and
Access > Integrations): a team key with the Developer role, for notarization. Its `.p8` file
can only be downloaded once.

These values go in a GitHub environment named `release` (Settings > Environments), limited to
the main branch and to `v*` tags. A private repository needs a paid GitHub plan to use
environments.

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE_P12` | the `.p12` file in base64: `base64 -i certificate.p12 \| pbcopy` |
| `APPLE_CERTIFICATE_PASSWORD` | password of the `.p12` file |
| `APPLE_PROFILE_APP` | profile of `app.netpick.desktop`, in base64 |
| `APPLE_PROFILE_PROXY` | profile of `app.netpick.desktop.proxy`, in base64 |
| `APPLE_API_KEY_P8` | content of the `.p8` file |
| `APPLE_API_KEY_ID` | key ID |
| `APPLE_API_ISSUER_ID` | issuer ID |

## How it works

- `macos/App`: the SwiftUI app, which runs without privileges. It stores the rules, measures
  the interfaces and controls the extension.
- `macos/Proxy`: the network extension, an `NETransparentProxyProvider` run by macOS.
- `macos/Shared`: rules, routing decisions and interface discovery, used by both.

1. macOS hands each new outgoing connection to the extension, along with its process.
2. The policy (`macos/Shared/Policy.swift`) returns the allowed interfaces, or a refusal.
   An app without a rule is handed back to macOS, unless a default interface is set.
3. Other connections are relayed from a socket bound to the chosen interface.

When a network appears or disappears, connections that no longer match the rules are closed so
that the app reconnects through the right interface.

### Updates

NetPick looks for new versions when it opens, then every 6 hours ("Check automatically" setting).
It asks `git.blam-prod.fr/netpick`, which redirects to this repository, then GitHub if that fails.

The user starts the installation. NetPick downloads the disk image and checks that the app has the
announced version and the same identifier and Apple developer as itself. It then stops the rules,
replaces itself and reopens. A local build, numbered 0.0.0, doesn't update itself.

## Limitations

- **DNS**: macOS resolves names for all apps and doesn't hand these requests to a transparent
  proxy. They follow the network chosen by macOS, even with a kill switch.
- **Kill switch**: it depends on the extension. Quitting NetPick stops it, and after a restart
  it only comes back once NetPick is open ("Open at login" setting).
- **Connections already open**: an app launched before its first rule keeps its network for
  its current connections. Relaunch it.
- **VPN**: some VPNs block all traffic through other interfaces with their own kill switch.
  A rule that bypasses such a VPN fails.
- **Local network**: rules don't apply to this traffic.
- **Unknown process**: a connection whose process can't be identified is refused as soon as
  one app has a kill switch or is blocked.
- **Speed per app**: only measured for apps relayed by NetPick.
- **Ping**: not supported, it always follows the network chosen by macOS.

## License

Copyright (c) 2026 LEOBSST, B.L.A.M. PRODUCTION

NetPick is free software, distributed under the [GNU General Public License, version 3](LICENSE.md),
without any warranty. You may use, change and share it. If you distribute it, changed or not, you
must provide its source code under the same license.
