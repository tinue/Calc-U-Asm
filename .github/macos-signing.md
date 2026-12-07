# macOS signing and notarization

The `build-macos` job of [`workflows/release.yml`](workflows/release.yml):

1. Developer-ID-signs `cuasm` with the **hardened runtime**.
2. Notarizes the loose binary, so the `.tar.gz` passes Gatekeeper online (a tarball cannot carry a stapled ticket).
3. Builds a **Distribution `.pkg`** ([`scripts/macos-pkg.sh`](scripts/macos-pkg.sh)) that installs `cuasm` to
   `/usr/local/bin` (all users) or `~/.local/bin` (current user, added to `~/.zshrc`), signs it with **Developer ID
   Installer**, then **notarizes and staples** it.

Team ID `7Q3QN9AV9J`, the same Developer ID certificates as Sharp-Data-Exchange and Calc-U-1600. Package identifier
`ch.erzberger.cuasm`.

## Repository secrets

| Secret | Contents | Set by |
|---|---|---|
| `APPLE_CERT_APPLICATION_P12_BASE64` | base64 of the Developer ID Application `.p12` | `renew-certs apply` |
| `APPLE_CERT_INSTALLER_P12_BASE64` | base64 of the Developer ID Installer `.p12` | `renew-certs apply` |
| `APPLE_CERT_P12_PASSWORD` | the `.p12` export password (one for both) | `renew-certs apply` |
| `APPLE_API_KEY_P8_BASE64` | base64 of the App Store Connect API key `AuthKey_XXXXXXXXXX.p8` | by hand |
| `APPLE_API_KEY_ID` | the key's ID, e.g. `ABCDE12345` | by hand |
| `APPLE_API_ISSUER_ID` | the issuer UUID | by hand |

**Once for this repository**, in its root:

```sh
renew-certs status     # the Developer ID identities in the keychain, and what this repo has (nothing yet)
renew-certs apply      # exports both certificates, sets the three APPLE_CERT_* secrets
```

`apply` takes the latest G2 identity of each type from the keychain, the pair the other projects use; macOS asks for
the keychain password twice per certificate.

Then the notarization key, the same App Store Connect API key as Sharp-Data-Exchange (role Developer), from where
the `.p8` is kept (macOS `base64` does not wrap lines):

```sh
gh secret set APPLE_API_KEY_P8_BASE64 < <(base64 -i AuthKey_XXXXXXXXXX.p8)
printf %s 'ABCDE12345'                           | gh secret set APPLE_API_KEY_ID
printf %s '69a6de7f-1a2b-3c4d-5e6f-70a1b2c3d4e5' | gh secret set APPLE_API_ISSUER_ID
```

A new key: App Store Connect → *Users and Access* → *Integrations* → *App Store Connect API* → *Team Keys* →
**Generate API Key**, role **Developer**; the `.p8` downloads once only, so keep a backup. Key ID and Issuer ID are
on the same page. If notarization fails with a licensing error, accept the pending Program License Agreement in the
developer portal; a brand-new key can take a few minutes before `notarytool` accepts it.

## Rotating

Developer ID certificates from the G2 Sub-CA are valid about 13 months. Each year: new certificates in the developer
portal (`renew-certs guide`), then `renew-certs apply` here, as in every repository with a `certs:` section in its
`release.yaml`. `renew-certs status` shows what CI has and when it expires. The API key does not expire.

## Local dry run (no secrets)

```sh
cargo build --release --target aarch64-apple-darwin
.github/scripts/macos-pkg.sh target/aarch64-apple-darwin/release/cuasm 0.0.0 /tmp/cuasm-test.pkg
pkgutil --expand-full /tmp/cuasm-test.pkg /tmp/cuasm-test-expand   # the payload and the postinstall script
```

Without `INSTALLER_IDENTITY` the script writes an **unsigned** `.pkg`: enough to inspect it, not installable on
other Macs.
