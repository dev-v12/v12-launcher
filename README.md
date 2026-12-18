# V12 Launcher

V12 Launcher installs, updates and opens V12 apps on your computer. Pick an app, click
**Install**, and the launcher tells you whenever a new version is out, of your apps and of
itself.

## Apps

| App | What it is |
|---|---|
| [QuantView](https://github.com/dev-v12/quant-view-releases) | Order-flow trading for CME futures: replay market-by-order data and practise trading. Every order is simulated. |

## Download

Get the latest version from the [Releases page](https://github.com/dev-v12/v12-launcher/releases/latest):

| Computer | File | Needs |
|---|---|---|
| Mac with Apple Silicon (M1 or later) | `launcher-<version>-macos-….tar.gz` | macOS 11 or later |
| Windows PC | `launcher-<version>-windows-x86_64.zip` | Windows 10 or 11, 64-bit |

The `latest.json` files on that page are for the launcher's own update checks; you don't need
them.

## Install

**Mac**

1. Open the downloaded file. It unpacks to **V12 Launcher**; drag it into **Applications**.
2. Open it. The first time, macOS says it can't check the app for malicious software, because
   the launcher isn't notarized by Apple yet. Click **Done**, then open **System Settings →
   Privacy & Security**, scroll down and click **Open Anyway** next to V12 Launcher.

**Windows**

1. Unzip the downloaded file and put `launcher.exe` wherever you like, for example in a
   `V12 Launcher` folder in your user folder.
2. Open it. The first time, Windows may show "Windows protected your PC", because the launcher
   isn't signed with a code-signing certificate yet. Click **More info**, then **Run anyway**.

You only see these warnings once. Apps the launcher installs open without them.

## Using it

- **Apps** lists everything you can install. **Updates** shows what has a newer version:
  click **Update**, or **Update all**.
- The launcher checks for updates every hour and when you click the refresh button. In
  **Settings** you can check more or less often, or turn on **Install updates automatically**.
- When a new version of the launcher itself is ready, it shows a **Restart** button.
- Each app's **…** menu can take it back to the version before an update, or uninstall it.
- No administrator password is needed: apps are installed for your user only, in
  `~/Library/Application Support/V12Launcher/apps` (Mac) or
  `%LOCALAPPDATA%\V12Launcher\apps` (Windows).

It also works from a terminal. On a Mac the program is
`/Applications/V12 Launcher.app/Contents/MacOS/launcher`; on Windows it is `launcher.exe`.

```text
launcher --list                  installed and latest versions of every app
launcher --install <app>         install or update an app (for example quant-view)
launcher --open <app>            open an app
launcher --rollback <app>        go back to the version before
launcher --uninstall <app>       remove an app
launcher --self-update           update the launcher
```

## Removing the launcher

Uninstall your apps first (each app's **…** menu → **Uninstall**), then:

- **Mac:** move **V12 Launcher** from Applications to the Bin, and delete the folder
  `~/Library/Application Support/V12Launcher`.
- **Windows:** delete `launcher.exe` and the folder `%LOCALAPPDATA%\V12Launcher`.

## How updates are kept safe

- **Signed.** Every release comes with a list of its files that is signed with V12's private
  key. The launcher checks that signature against the key built into it, and ignores any
  release that isn't signed by V12, even one served from this page.
- **Checked.** The signed list holds each download's size and SHA-256 checksum, so a changed or
  damaged download is refused before it is unpacked.
- **Contained.** An app's files can only be unpacked inside that app's own folder.
- **Never backwards.** The launcher never replaces an app with an older version by itself.

## Credits

The launcher's window uses the Archivo, Inter and Geist Mono fonts, under the SIL Open Font
License.
