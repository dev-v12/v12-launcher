// Example: checking for updates in an Electron app's main process.
// Copy launcher-updater.js into your app and adapt the constants.

const { app, BrowserWindow, dialog } = require('electron');
const { checkForUpdate, updateViaLauncher, isManagedByLauncher } = require('./launcher-updater');

const UPDATE = {
  appId: 'my-electron-app', // the id in the launcher's catalog.json
  manifestUrl: 'https://github.com/YOUR_GITHUB_USER/my-electron-app/releases/latest/download/latest.json',
  publicKey: '5Gje8YXBBFOZsGN8yo+chaHBNSz92O5e5UlT4odPDO4=', // same as apps/launcher/update-public-key.txt
};

async function checkForUpdatesAndAsk() {
  try {
    const update = await checkForUpdate({ ...UPDATE, currentVersion: app.getVersion() });
    if (!update.updateAvailable) return;
    const { response } = await dialog.showMessageBox({
      type: 'info',
      buttons: ['Restart and update', 'Later'],
      defaultId: 0,
      message: `Version ${update.version} is available`,
      detail: update.notes,
    });
    if (response !== 0) return;
    if (isManagedByLauncher() && updateViaLauncher({ appId: UPDATE.appId })) {
      app.quit(); // the launcher installs the update and reopens the app
    } else {
      dialog.showMessageBox({ message: 'Open the launcher to install this update.' });
    }
  } catch (err) {
    console.warn('Update check failed:', err);
  }
}

app.whenReady().then(() => {
  new BrowserWindow({ width: 900, height: 600 }).loadURL('about:blank');
  checkForUpdatesAndAsk();
  setInterval(checkForUpdatesAndAsk, 60 * 60 * 1000); // and every hour
});
