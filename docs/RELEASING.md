# Releasing Ruddy

Ruddy updates itself from GitHub Releases, the way Mallard does. A running copy
asks `releases/latest/download/latest.json` 8 seconds after it starts, then every
6 hours. When that names a newer version, it downloads the signed archive
quietly, checks its signature against the public key in
`src-tauri/tauri.conf.json`, and shows **Update** above the sidebar's foot. The
update goes in when you press Update (once no thread is running) or when you
quit. Settings › General turns the checks off or runs one now. Nothing is shown
when a check fails; the next one tries again.

Only a **published** release counts: GitHub's `latest` skips drafts and
pre-releases, so publishing the draft is what offers an update to everyone.

The code: `src-tauri/src/app_update.rs` (check, download, install, install at
quit), `src/lib/updates.ts` (when to check), `src/components/Updates.tsx` (the
pill and Settings rows).

## Two signatures

| Signature | What it protects | Where the key lives |
|---|---|---|
| Developer ID + notarization | The app macOS opens, from the DMG or after an update | `APPLE_*` secrets; `~/.private_keys/ruddy-developer-id.*` |
| Updater key (minisign) | The archive an installed copy downloads (`latest.json`'s `signature`) | `TAURI_SIGNING_*` secrets; `~/.private_keys/ruddy-updater.key` |

Only the updater's **public** key is in the repository. **Losing
`ruddy-updater.key` strands every installed copy:** no later release would pass
their check, and everyone would have to download Ruddy again by hand. Back up
`~/.private_keys` (and the passwords) somewhere safe.

## One-time setup

1. **Developer ID Application certificate** (done 2026-12-09, expires 2028-01-08).
   Its key and certificate are `~/.private_keys/ruddy-developer-id.key` and `.cer`.
   To renew: a new certificate signing request from that key
   (`openssl req -new -key ~/.private_keys/ruddy-developer-id.key -subj "/CN=Ruddy Developer ID/" -out ruddy.csr`),
   then Certificates › + › Developer ID Application on developer.apple.com.
2. **App Store Connect API key** for notarization (done; Developer access):
   `~/.private_keys/AuthKey_<KEYID>.p8`. The Issuer ID is shown above the keys
   at App Store Connect › Users and Access › Integrations.
3. **Updater key**:
   `npx tauri signer generate -w ~/.private_keys/ruddy-updater.key`, then put
   the contents of `ruddy-updater.key.pub` in `plugins.updater.pubkey` in
   `src-tauri/tauri.conf.json` and commit it.
4. **Secrets on GitHub**: `bash scripts/release-secrets.sh`. It makes the
   `.p12`, asks for the Issuer ID and the passwords, sets these nine secrets
   on the repository, and adds the identity to your login keychain:

   | Secret | What |
   |---|---|
   | `APPLE_CERTIFICATE` | the `.p12` (certificate, key, Apple's intermediate), base64 |
   | `APPLE_CERTIFICATE_PASSWORD` | its password |
   | `APPLE_SIGNING_IDENTITY` | `Developer ID Application: <name> (<team>)` |
   | `APPLE_TEAM_ID` | the team ID |
   | `APPLE_API_KEY` | the App Store Connect key ID |
   | `APPLE_API_ISSUER` | the Issuer ID |
   | `APPLE_API_KEY_CONTENT` | the `.p8` file's text |
   | `TAURI_SIGNING_PRIVATE_KEY` | the updater key file's text |
   | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |

5. **Dry run**: GitHub › Actions › Release › Run workflow. It builds, signs,
   notarizes and checks everything, and keeps the files on the run instead of
   a release.

## Each release

```bash
node scripts/release.mjs version 0.1.1
git commit -am "Release 0.1.1"
git tag v0.1.1
git push origin main v0.1.1
```

The tag starts `.github/workflows/release.yml` on a `macos-26` runner (the
dictation helper needs Xcode 26). `node scripts/release.mjs build` then:

- refuses a tag that differs from the version in `package.json`, `Cargo.toml`
  or `tauri.conf.json`, a build without the real dictation helper, and a
  missing key or certificate;
- builds the app and DMG, signed with the Developer ID; Tauri notarizes and
  staples the app, the script notarizes and staples the DMG;
- checks the signature, Gatekeeper's verdict (`Notarized Developer ID`), the
  staples, the helper and the microphone entitlement, and the app inside the
  updater archive;
- writes `latest.json` and makes a draft release with `ruddy_<v>_aarch64.dmg`,
  `ruddy_aarch64.dmg` (the README's link), `ruddy_<v>_aarch64.app.tar.gz`,
  its `.sig`, and `latest.json`.

Then install from the draft, open it, and check it. **Publish the draft**:
installed copies pick it up within 6 hours, or at their next start.

## When something goes wrong

| What happened | What to do |
|---|---|
| The workflow failed | Nothing is published. Delete the draft (and the tag), fix, tag again. |
| A bad release was published | `gh release edit vX.Y.Z --draft --repo Rika321/ruddy-app` at once: `latest` falls back to the previous release, whose `latest.json` names an older version. |
| Copies already updated to it | Updates never go backwards: release a fixed vX.Y.Z+1. |
| The updater key was lost | Make a new one, commit its public key, release, and tell people to download Ruddy once by hand. |

A release's files are never replaced; a fix is a new version.

## By hand, on this Mac

With the identity in your keychain (step 4) and the keys in `~/.private_keys`:

```bash
APPLE_SIGNING_IDENTITY="Developer ID Application: <name> (<team>)" \
APPLE_API_KEY=<KEYID> APPLE_API_ISSUER=<ISSUER> \
APPLE_API_KEY_PATH=~/.private_keys/AuthKey_<KEYID>.p8 \
TAURI_SIGNING_PRIVATE_KEY=~/.private_keys/ruddy-updater.key \
TAURI_SIGNING_PRIVATE_KEY_PASSWORD=<password> \
RUDDY_RELEASE=1 node scripts/release.mjs build
```

The files land in `src-tauri/target/release/bundle/release/`. Without
`RUDDY_RELEASE` and the keys, `node scripts/release.mjs build` makes a build
that is not notarized. With one Developer ID in the keychain it is signed with
that, so what macOS was told to allow Ruddy (the screen, the microphone) holds
from one build to the next; with none, or with `APPLE_SIGNING_IDENTITY=-`, it is
ad hoc, and macOS asks again after each build. `npx tauri build` by itself is
always ad hoc unless `APPLE_SIGNING_IDENTITY` is set.

v0.1.0 has no updater: people on it download the next version once by hand.
