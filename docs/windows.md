# Windows version (on hold)

The Rust code at the root (`src/`, `Cargo.toml`, `build.rs`) contains the Windows version:
a GPUI interface and a Wintun virtual adapter. It was also the first macOS version, since
replaced by `macos/`.

```sh
cargo build --release --target x86_64-pc-windows-msvc    # or aarch64-pc-windows-msvc
```

## Translations

The app is in English and French, and follows the display language of Windows. Each language is
a file of `src/i18n`, which fills the `Texts` structure. To add one, copy `en.rs`, translate it,
then declare it in `mod.rs` (`Language`, `from_tag` and `texts`). The compiler points out any
missing text.

## Signing

Signing goes through [Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/quickstart):
the key stays with Microsoft, so there is no certificate file or secret to store.

1. Create an Artifact Signing account, have your identity validated, then create a **Public Trust** certificate profile.
2. Create an app registration in Entra ID and give it the **Artifact Signing Certificate
   Profile Signer** role on the signing account.
3. Add GitHub federated credentials to it. For a repository created after July 15, 2026, the
   subject contains numeric IDs. This command prints it:

   ```sh
   gh api repos/OWNER/REPOSITORY --jq '"repo:\(.owner.login)@\(.owner.id)/\(.name)@\(.id):environment:release"'
   ```

| Variable (not a secret) | Value |
| --- | --- |
| `AZURE_CLIENT_ID` | ID of the app registration |
| `AZURE_TENANT_ID` | ID of the Entra tenant |
| `AZURE_SUBSCRIPTION_ID` | ID of the subscription |
| `AZURE_SIGNING_ENDPOINT` | depends on the region, for example `https://weu.codesigning.azure.net` |
| `AZURE_SIGNING_ACCOUNT` | name of the Artifact Signing account |
| `AZURE_SIGNING_PROFILE` | name of the certificate profile |

## Jobs to add back to `release.yml`

`netpick.exe` still takes its version number from `Cargo.toml`. Before adding these jobs back,
make `build.rs` read it from the release tag, like the macOS app.

```yaml
  build-windows:
    runs-on: windows-2025
    permissions:
      contents: read
    strategy:
      matrix:
        include:
          - { target: x86_64-pc-windows-msvc, name: windows-x64 }
          - { target: aarch64-pc-windows-msvc, name: windows-arm64 }
    env:
      RUSTUP_TOOLCHAIN: stable
      TARGET: ${{ matrix.target }}
      NAME: ${{ matrix.name }}
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
        with:
          persist-credentials: false
      - run: rustup toolchain install stable --profile minimal --target "$TARGET"
      - run: |
          cargo build --release --locked --target "$TARGET"
          mkdir out
          cp "target/$TARGET/release/netpick.exe" "out/NetPick-$NAME.exe"
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: build-${{ matrix.name }}
          path: out/
          if-no-files-found: error
          retention-days: 1

  sign-windows:
    needs: build-windows
    # The signing action only runs on Windows x64. It also signs the ARM64 executable.
    runs-on: windows-2025
    environment: release
    permissions:
      id-token: write # passwordless sign-in to Azure (OIDC)
    steps:
      - uses: actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333 # v8.0.2
        with:
          pattern: build-windows-*
          merge-multiple: true
          path: out
      - uses: azure/login@dd104cccd42cbd608de2c6d3d0c5822097a29b4e # v3.1.1
        with:
          client-id: ${{ vars.AZURE_CLIENT_ID }}
          tenant-id: ${{ vars.AZURE_TENANT_ID }}
          subscription-id: ${{ vars.AZURE_SUBSCRIPTION_ID }}
      - uses: azure/artifact-signing-action@c7ab2a863ab5f9a846ddb8265964877ef296ee82 # v2.0.0
        with:
          endpoint: ${{ vars.AZURE_SIGNING_ENDPOINT }}
          signing-account-name: ${{ vars.AZURE_SIGNING_ACCOUNT }}
          certificate-profile-name: ${{ vars.AZURE_SIGNING_PROFILE }}
          files-folder: ${{ github.workspace }}\out
          files-folder-filter: exe
          file-digest: SHA256
          timestamp-rfc3161: http://timestamp.acs.microsoft.com
          timestamp-digest: SHA256
          description: NetPick
          cache-dependencies: false
      - name: Check signatures
        shell: pwsh
        run: |
          foreach ($exe in Get-ChildItem out -Filter *.exe) {
            $signature = Get-AuthenticodeSignature $exe.FullName
            if ($signature.Status -ne 'Valid' -or -not $signature.TimeStamperCertificate) {
              throw "$($exe.Name): $($signature.Status) $($signature.StatusMessage)"
            }
          }
      - uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2
        with:
          name: NetPick-windows
          path: out/
          if-no-files-found: error
```
