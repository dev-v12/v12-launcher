'use strict';
// In-app update checks for Electron apps, using the same signed latest.json as the launcher.
//
//   const { checkForUpdate, updateViaLauncher } = require('./launcher-updater');
//
// checkForUpdate() downloads latest.json and latest.json.sig, checks the Ed25519 signature
// against your public key, and says whether a newer version has a build for this computer.
// updateViaLauncher() asks the launcher to install it, wait for this app to quit, and reopen
// it; quit the app right after it returns true.
//
// No dependencies: Node's own fetch and crypto (Electron 22 or newer).

const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');

/** FOLDER_NAME in apps/launcher/src/config.rs. */
const DEFAULT_LAUNCHER_FOLDER = 'V12Launcher';

/** The build keys this computer can run, best first (same order as the launcher). */
function buildKeys(platform = process.platform, arch = process.arch) {
  if (platform === 'darwin') {
    return arch === 'arm64' ? ['macos-aarch64', 'macos-universal', 'macos-x86_64'] : ['macos-x86_64', 'macos-universal'];
  }
  if (platform === 'win32') return arch === 'arm64' ? ['windows-aarch64', 'windows-x86_64'] : ['windows-x86_64'];
  if (platform === 'linux') return arch === 'arm64' ? ['linux-aarch64'] : ['linux-x86_64'];
  return [];
}

async function fetchBytes(url, max) {
  const allowed = url.startsWith('https://') || /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?\//.test(url);
  if (!allowed) throw new Error(`${url} isn't an https:// link`);
  const res = await fetch(url, { redirect: 'follow' });
  if (!res.ok) throw new Error(`${url} answered HTTP ${res.status}`);
  const bytes = Buffer.from(await res.arrayBuffer());
  if (bytes.length > max) throw new Error(`${url} is larger than expected`);
  return bytes;
}

/** Whether `signatureBase64` is your key's Ed25519 signature over exactly `bytes`. */
function verifySignature(bytes, signatureBase64, publicKeyBase64) {
  const raw = Buffer.from(publicKeyBase64.trim(), 'base64');
  if (raw.length !== 32) throw new Error('the public key is not a base64 Ed25519 key');
  const key = crypto.createPublicKey({ key: { kty: 'OKP', crv: 'Ed25519', x: raw.toString('base64url') }, format: 'jwk' });
  const signature = Buffer.from(signatureBase64.trim(), 'base64');
  return signature.length === 64 && crypto.verify(null, bytes, key, signature);
}

/** Semantic-version order: -1, 0 or 1. Build metadata (+…) is ignored. */
function compareVersions(a, b) {
  const parse = (v) => {
    const [core, pre] = String(v).replace(/^v/, '').split('+')[0].split(/-(.*)/s);
    return { nums: core.split('.').map((n) => parseInt(n, 10) || 0), pre: pre ? pre.split('.') : [] };
  };
  const x = parse(a);
  const y = parse(b);
  for (let i = 0; i < 3; i++) {
    if ((x.nums[i] || 0) !== (y.nums[i] || 0)) return (x.nums[i] || 0) > (y.nums[i] || 0) ? 1 : -1;
  }
  if (!x.pre.length || !y.pre.length) return x.pre.length === y.pre.length ? 0 : x.pre.length ? -1 : 1;
  for (let i = 0; i < Math.max(x.pre.length, y.pre.length); i++) {
    const p = x.pre[i];
    const q = y.pre[i];
    if (p === undefined) return -1;
    if (q === undefined) return 1;
    const pn = /^\d+$/.test(p);
    const qn = /^\d+$/.test(q);
    if (pn && qn && +p !== +q) return +p > +q ? 1 : -1;
    if (pn !== qn) return pn ? -1 : 1;
    if (p !== q) return p > q ? 1 : -1;
  }
  return 0;
}

/**
 * @param {{appId: string, manifestUrl: string, publicKey: string, currentVersion: string}} options
 * @returns {Promise<{updateAvailable: boolean, version: string, notes: string, manifest: object}>}
 */
async function checkForUpdate({ appId, manifestUrl, publicKey, currentVersion }) {
  const bytes = await fetchBytes(manifestUrl, 1 << 20);
  const signature = (await fetchBytes(`${manifestUrl}.sig`, 1024)).toString('utf8');
  if (!verifySignature(bytes, signature, publicKey)) {
    throw new Error("the update's signature doesn't match your public key");
  }
  const manifest = JSON.parse(bytes.toString('utf8'));
  if (manifest.app !== appId) throw new Error(`latest.json is for "${manifest.app}", not "${appId}"`);
  const hasBuild = buildKeys().some((k) => manifest.platforms && manifest.platforms[k]);
  return {
    updateAvailable: hasBuild && compareVersions(manifest.version, currentVersion) > 0,
    version: manifest.version,
    notes: manifest.notes || '',
    manifest,
  };
}

function launcherDataDir(folderName = DEFAULT_LAUNCHER_FOLDER) {
  const base =
    process.platform === 'darwin'
      ? path.join(os.homedir(), 'Library', 'Application Support')
      : process.platform === 'win32'
        ? process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local')
        : process.env.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share');
  return path.join(base, folderName);
}

/** The launcher's executable, or null when it isn't installed. */
function findLauncher({ launcherFolder = DEFAULT_LAUNCHER_FOLDER, dataDir } = {}) {
  if (process.env.LAUNCHER_EXE && fs.existsSync(process.env.LAUNCHER_EXE)) return process.env.LAUNCHER_EXE;
  try {
    const info = JSON.parse(fs.readFileSync(path.join(dataDir || launcherDataDir(launcherFolder), 'launcher.json'), 'utf8'));
    return info.exe && fs.existsSync(info.exe) ? info.exe : null;
  } catch {
    return null;
  }
}

/** Whether the launcher installed this copy of the app (it runs from the launcher's apps folder). */
function isManagedByLauncher({ launcherFolder = DEFAULT_LAUNCHER_FOLDER, dataDir } = {}) {
  try {
    const apps = fs.realpathSync(path.join(dataDir || launcherDataDir(launcherFolder), 'apps'));
    return fs.realpathSync(process.execPath).startsWith(apps + path.sep);
  } catch {
    return false;
  }
}

/**
 * Asks the launcher to update `appId` and reopen it once this process has quit.
 * Returns false when the launcher can't be found. Quit the app right after `true`.
 */
function updateViaLauncher({ appId, launcherFolder, dataDir } = {}) {
  const exe = findLauncher({ launcherFolder, dataDir });
  if (!exe) return false;
  const child = spawn(exe, ['--update', appId, '--wait-pid', String(process.pid), '--open'], {
    detached: true,
    stdio: 'ignore',
  });
  child.unref();
  return true;
}

module.exports = { checkForUpdate, updateViaLauncher, findLauncher, isManagedByLauncher, verifySignature, compareVersions, buildKeys };
