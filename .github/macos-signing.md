# macOS signing and notarization

The `build-macos` job of [`workflows/release.yml`](workflows/release.yml) does these steps:

1. It signs `cuasm` with the **Developer ID Application** certificate and the **hardened runtime**.
2. It notarizes the loose binary, so the `.tar.gz` passes Gatekeeper online. A tarball cannot carry a stapled
   ticket.
3. It builds a **distribution `.pkg`** with [`scripts/macos-pkg.sh`](scripts/macos-pkg.sh). The package installs
   `cuasm` to `/usr/local/bin` for all users, or to `~/.local/bin` for the current user. For the current user, it
   also adds `~/.local/bin` to the `PATH` in `~/.zshrc`.
4. It signs the package with the **Developer ID Installer** certificate. Then it notarizes and staples the package.

The team ID is `7Q3QN9AV9J`. The Developer ID certificates are the same as those of Sharp-Data-Exchange and
Calc-U-1600. The package identifier is `ch.erzberger.cuasm`.

## Repository secrets

| Secret | Content | Set by |
|---|---|---|
| `APPLE_CERT_APPLICATION_P12_BASE64` | The base64 of the Developer ID Application `.p12` file. | `renew-certs apply` |
| `APPLE_CERT_INSTALLER_P12_BASE64` | The base64 of the Developer ID Installer `.p12` file. | `renew-certs apply` |
| `APPLE_CERT_P12_PASSWORD` | The export password of the `.p12` files. Both files use the same password. | `renew-certs apply` |
| `APPLE_API_KEY_P8_BASE64` | The base64 of the App Store Connect API key `AuthKey_XXXXXXXXXX.p8`. | by hand |
| `APPLE_API_KEY_ID` | The ID of the key, for example `ABCDE12345`. | by hand |
| `APPLE_API_ISSUER_ID` | The issuer UUID. | by hand |

## Set up the secrets once

Run these commands in the root of the repository:

```sh
renew-certs status     # shows the Developer ID identities in the keychain, and what this repo has (nothing yet)
renew-certs apply      # exports both certificates and sets the three APPLE_CERT_* secrets
```

`apply` takes the latest G2 identity of each type from the keychain. That is the pair that the other projects use.
macOS asks for the keychain password twice for each certificate.

Then set the notarization key. Use the same App Store Connect API key as Sharp-Data-Exchange, with the role
Developer. Run these commands in the folder where you keep the `.p8` file. The macOS `base64` does not wrap lines.

```sh
gh secret set APPLE_API_KEY_P8_BASE64 < <(base64 -i AuthKey_XXXXXXXXXX.p8)
printf %s 'ABCDE12345'                           | gh secret set APPLE_API_KEY_ID
printf %s '69a6de7f-1a2b-3c4d-5e6f-70a1b2c3d4e5' | gh secret set APPLE_API_ISSUER_ID
```

### Create a new API key

1. In App Store Connect, open **Users and Access** > **Integrations** > **App Store Connect API** > **Team Keys**.
2. Click **Generate API Key** and choose the role **Developer**.
3. Download the `.p8` file and keep a backup. App Store Connect lets you download it only once.
4. Copy the key ID and the issuer ID from the same page.

If notarization fails with a licensing error, accept the pending Program License Agreement in the developer portal.
A new key can take a few minutes before `notarytool` accepts it.

## Rotate the certificates every year

Developer ID certificates from the G2 Sub-CA are valid for about 13 months. Rotate them each year:

1. Create new certificates in the developer portal. `renew-certs guide` lists the steps.
2. Run `renew-certs apply` in this repository. Run it in every other repository that has a `certs:` section in its
   `release.yaml` too.

`renew-certs status` shows the certificates that CI has and when they expire. The API key does not expire.

## Test the package locally without secrets

```sh
cargo build --release --target aarch64-apple-darwin
.github/scripts/macos-pkg.sh target/aarch64-apple-darwin/release/cuasm 0.0.0 /tmp/cuasm-test.pkg
pkgutil --expand-full /tmp/cuasm-test.pkg /tmp/cuasm-test-expand   # shows the payload and the postinstall script
```

Without `INSTALLER_IDENTITY`, the script writes an **unsigned** `.pkg`. You can inspect it, but other Macs cannot
install it.
