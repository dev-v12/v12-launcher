# V12 Launcher

A desktop launcher that installs, updates and opens your apps on macOS, Windows and Linux,
whatever they're built with (Electron, Rust, anything that ships as files). Updates are published
as GitHub Releases. The launcher, and each app from inside itself, picks them up.

## How an update travels

```text
App repository                         GitHub Release v1.2.0
  git tag v1.2.0 && git push    ──▶      my-app-1.2.0-macos-aarch64.tar.gz
  GitHub Actions builds 3 OSes,          my-app-1.2.0-windows-x86_64.zip
  packs them, writes latest.json         my-app-1.2.0-linux-x86_64.tar.gz
  and signs it with your key             latest.json  +  latest.json.sig
                                                  │
              ┌───────────────────────────────────┴──────────────────────────┐
              ▼                                                              ▼
Launcher (every hour, or "Check for updates")           Your app (at start, or from a menu)
  1. GET …/releases/latest/download/latest.json(.sig)     same check, same signature
  2. checks the signature with the public key built in    "Restart and update" →
  3. newer version? downloads the build for this OS/CPU     launcher --update my-app
  4. checks its size and SHA-256 (listed in latest.json)        --wait-pid <app pid> --open
  5. unpacks it next to the current version, switches to it,
     keeps the previous one for rollback, removes older ones
```

`releases/latest/download/…` is an ordinary download from github.com, not the GitHub API, so it
isn't limited to 60 requests an hour. The repositories holding the releases must be **public**
(or the releases mirrored to a public repository), since the launcher doesn't log in.

## What's here

| Path | What it is |
|---|---|
| `apps/launcher` | The launcher: window (egui) and command line. `src/config.rs`, `catalog.json` and `update-public-key.txt` are yours to edit |
| `assets/fonts` | Archivo, Inter and Geist Mono (SIL Open Font License), bundled into the window |
| `assets/icon` | The launcher's icon for macOS, Windows and the window. Redraw it with `python3 scripts/make-icon.py` |
| `crates/launcher-core` | The update engine: signed manifests, verified downloads, safe unpacking, side-by-side installs, self-update. Rust apps use it too |
| `tools/launcher-release` | The publishing tool: makes your key, packs builds, writes and signs `latest.json` |
| `sdk/electron` | `launcher-updater.js`: the in-app update check for Electron apps, no dependencies |
| `templates/release-app.yml` | The GitHub Actions workflow to copy into each app's repository |
| `.github/workflows` | CI, and the launcher's own release workflow |
| `scripts/try-locally.sh` | The whole flow on your computer, with a local server instead of GitHub |

## Set up (once)

1. **Make your signing key.**
   ```sh
   cargo run -p launcher-release -- keygen
   ```
   - Put the printed **public** key into `apps/launcher/update-public-key.txt` (and later into
     your apps).
   - Add the **private** key (in `update-signing-key.txt`) as a GitHub Actions secret named
     `UPDATE_SIGNING_KEY`, in this repository and in every app repository.
   - Keep a copy in your password manager, then delete the file. Anyone with this key can push
     updates to your users.
2. **Name your launcher.**
   - In `apps/launcher/src/config.rs`, set `PRODUCT_NAME`, `FOLDER_NAME` and
     `LAUNCHER_MANIFEST_URL` (this repository's `releases/latest/download/latest.json`).
   - In `packaging/macos/Info.plist`, set the name and bundle identifier.
   - Never change `FOLDER_NAME` after release: apps use it to find the launcher.
3. **List your apps** in `apps/launcher/catalog.json`: an `id` (lowercase, digits, `-`), a name,
   a description, and the app's `…/releases/latest/download/latest.json` address. Optional:
   `tagline` (the line under the name), `color` (`#rrggbb`, for the icon tile, version and the
   name's last word) and `badge` (a short label beside the name, such as `Official`):
   ```json
   { "id": "sound-studio", "name": "Sound Studio", "tagline": "Record, edit and mix audio",
     "description": "Multitrack recording with live effects.", "color": "#3FD6B8", "badge": "Official",
     "manifest_url": "https://github.com/YOU/sound-studio/releases/latest/download/latest.json" }
   ```
4. **Release the launcher.** Push this repository to GitHub, then tag the version from
   `Cargo.toml`:
   ```sh
   git tag v0.1.0 && git push origin v0.1.0
   ```
   `.github/workflows/release.yml` builds all three systems and publishes the release. People
   download the launcher from that release page. After that, it updates itself.

Adding an app later means editing `catalog.json` and releasing a new launcher version.

## Publish an app update

1. Copy `templates/release-app.yml` into the app's repository as `.github/workflows/release.yml`.
2. Edit the lines marked `EDIT`. These are the app id and, for each platform, the build command,
   what it produces, and the program to start. The template is set up for Electron and explains
   the Rust variant.
3. Add the `UPDATE_SIGNING_KEY` secret to the app's repository.
4. To release: raise the version in the app (`package.json` or `Cargo.toml`), then
   ```sh
   git tag v1.2.0 && git push origin v1.2.0
   ```

Rules the launcher relies on:

- **Platforms:** `macos-aarch64`, `macos-x86_64`, `macos-universal`, `windows-x86_64`,
  `windows-aarch64`, `linux-x86_64`, `linux-aarch64`.
- **Archives:** `.tar.gz` on macOS and Linux (it keeps symlinks and executable bits, which
  `.app` bundles and Electron need), `.zip` on Windows.
- **`exec`:** the program to start, as a path inside the archive, e.g.
  `My App.app/Contents/MacOS/My App`.
- **Versions:** semantic versions (`1.2.0`, `1.3.0-beta.1`). The launcher never installs an
  older version over a newer one.

To publish by hand instead of from CI:

```sh
launcher-release pack "dist/mac-arm64/My App.app" out/my-app-1.2.0-macos-aarch64.tar.gz
launcher-release pack dist/win-unpacked out/my-app-1.2.0-windows-x86_64.zip --name my-app
launcher-release manifest --app my-app --version 1.2.0 \
  --base-url https://github.com/YOU/my-app/releases/download/v1.2.0/ \
  --build macos-aarch64 out/my-app-1.2.0-macos-aarch64.tar.gz "My App.app/Contents/MacOS/My App" \
  --build windows-x86_64 out/my-app-1.2.0-windows-x86_64.zip "my-app/My App.exe" \
  --key-file update-signing-key.txt --out out
# then upload everything in out/ to the GitHub release v1.2.0
```

## Update checks inside your apps

Apps installed by the launcher shouldn't replace their own files. They check for updates
themselves, then ask the launcher to install the update and reopen them.

**Electron.** Copy `sdk/electron/launcher-updater.js` into the app; `sdk/electron/example-main.js`
shows the whole thing:

```js
const update = await checkForUpdate({ appId, manifestUrl, publicKey, currentVersion: app.getVersion() });
if (update.updateAvailable && isManagedByLauncher() && updateViaLauncher({ appId })) app.quit();
```

**Rust.** Depend on the engine:
`launcher-core = { git = "https://github.com/dev-v12/v12-launcher" }`.
`crates/launcher-core/examples/in_app_update.rs` shows the check. A copy the launcher installed
hands the update to the launcher; a copy shipped on its own replaces itself with
`self_update::apply`.

## Try it locally

```sh
scripts/try-locally.sh
```

This builds everything, makes a throwaway key and serves a demo app from `127.0.0.1`. It
installs 1.0.0, publishes 1.1.0, and opens the launcher showing the update. It uses a temporary
folder, not your real launcher data.

Debug builds (`cargo run`) read these variables, for testing; release builds ignore them:
`LAUNCHER_DEV_PUBLIC_KEY`, `LAUNCHER_DEV_CATALOG` (a catalog.json path), `LAUNCHER_DEV_DATA_DIR`,
`LAUNCHER_DEV_SELF_MANIFEST_URL` and `LAUNCHER_DEV_VERSION`. Only debug builds accept
`http://127.0.0.1` links.

## Command line

```text
launcher                              open the window
launcher --list                       installed and latest versions of every app
launcher --install <app>              install or update an app
launcher --update <app> [--wait-pid <pid>] [--open]
launcher --open <app> [-- <args>…]
launcher --rollback <app>             back to the version before
launcher --uninstall <app>
launcher --self-update
```

Apps are kept in `~/Library/Application Support/<FOLDER_NAME>/apps` (macOS),
`%LOCALAPPDATA%\<FOLDER_NAME>\apps` (Windows) and `~/.local/share/<FOLDER_NAME>/apps` (Linux).
No administrator password is needed.

## Security

- **Signatures.** `latest.json` is signed with your Ed25519 key. The launcher and apps check the
  signature against the public key built into them before reading anything in the file. Someone
  who controls the server, the network or the GitHub account still can't push an update
  without the private key.
- **Downloads.** Each build's SHA-256 and size are inside the signed file, so a changed
  download is refused before it is unpacked.
- **Wrong app.** `latest.json` names its app, so a genuine file for one app can't be served as
  another.
- **Paths.** `exec` and every archive entry must stay inside the install folder.
- **Old releases.** A signature proves who made a file, not that it's the newest. Someone who
  serves an old signed file can only keep users on an old version: the launcher never goes
  back to an older version by itself.
- **Changing the key.** Release a launcher version, signed with the old key, that contains the
  new public key. Once users have it, sign with the new key.

## Signing your programs

People download the launcher with a browser, so macOS Gatekeeper and Windows SmartScreen check
it:

- **macOS:** add your Developer ID certificate and Apple ID secrets (listed at the top of
  `.github/workflows/release.yml`) and the workflow signs and notarizes the launcher.
- **Windows:** sign `launcher.exe` with a code-signing certificate or Azure Trusted Signing, at
  the marked step.

Apps the launcher downloads aren't marked as downloaded from the internet. Still, sign them as
well (electron-builder does this when given its certificate secrets).

## Not built yet

- Resuming interrupted downloads, and delta updates (each update downloads the whole build).
- Shortcuts for installed apps in the Start menu, Applications folder or app menu.
- Tray icon, system notifications, starting at login.
- A signed online app list, so apps can be added without releasing the launcher.
