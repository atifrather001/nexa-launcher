// NexaShelf updating itself for real, from one test build to the next, on Windows or a
// Mac. The new version comes from a folder that stands in for its GitHub page.
//   node scripts/try_self_update.mjs <old> <new>
// Windows: both setups. It installs, so only on a throwaway PC. BAD_SETUP is bad_setup's .exe.
// Mac: the old .app, a copy in a temporary folder, and the new .dmg. Both builds have
// another identifier than the real NexaShelf, so that one and its settings stay as they are.
import { execFileSync, execSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, join } from 'node:path';

const win = process.platform === 'win32', [, , OLD, NEW] = process.argv;
const FROM = process.env.FROM, TO = process.env.TO, ID = process.env.LAUNCHER_BUNDLE ?? 'com.nexasecure.launcher';
if (!win && (!ID.endsWith('.test') || OLD.startsWith('/Applications'))) throw 'This has to be a test build, outside Applications.';
const wait = (s) => new Promise((r) => setTimeout(r, s * 1000));
let bad = 0;
const ok = (what, right, more = '') => { console.log(right ? 'ok  ' : 'FAIL', what, right ? '' : JSON.stringify(more)); if (!right) bad++; };
const run = (cmd) => { try { return execSync(cmd, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim(); } catch { return ''; } };

const T = fs.mkdtempSync(join(tmpdir(), 'nexashelf-self-')), does = join(T, 'do.js'), says = join(T, 'says.json');
const env = { ...process.env, LAUNCHER_RELEASES: T, LAUNCHER_DO: does, LAUNCHER_SAYS: says };
const kept = win ? join(process.env.LOCALAPPDATA, ID) : join(homedir(), 'Library/Caches', ID);

/// Offers this file as the new version.
function offer(file, digest) {
  const name = win ? `NexaShelf-${TO}-Windows-x64-Setup.exe` : `NexaShelf-${TO}-macOS-universal.dmg`, bytes = fs.readFileSync(file);
  fs.writeFileSync(join(T, name), bytes);
  digest ??= createHash('sha256').update(bytes).digest('hex');
  const page = 'https://github.com/atifrather001/nexashelf/releases';
  fs.writeFileSync(join(T, 'latest'), TO);
  fs.writeFileSync(join(T, 'releases.json'), JSON.stringify([{ tag_name: `v${TO}`, html_url: `${page}/tag/v${TO}`, draft: false, prerelease: false, published_at: '2026-12-30T00:00:00Z',
    assets: [{ name, size: bytes.length, digest: `sha256:${digest}`, browser_download_url: `${page}/download/v${TO}/${name}` }] }]));
}
/// What runs in the window, about every second. `more` can press things.
const script = (more = '') => fs.writeFileSync(does, `(() => { ${more}; return { version: info.version, out: data.launcher.update, table: SET.table, busy: !!jobs[ME] || !!checking, error: errors[ME] ?? null, says: $('#toast').textContent, asks: dlg.open ? $('#dlg h2').textContent : null, bar: !$('#me').hidden, every: SET.every }; })()`);
const asked = `NexaShelf ${TO} is out`;
const press = `if (!window.pressed && !checking && data.launcher.update) { window.pressed = 1; $('#me [data-do=self]').click(); }`;
async function until(what, right, seconds = 90) {
  let last;
  for (let i = 0; i < seconds * 2; i++) {
    await wait(0.5);
    try { last = JSON.parse(fs.readFileSync(says, 'utf8')); } catch { continue; }
    if (last && right(last)) { ok(what, true); return last; }
  }
  ok(what, false, last);
  return last ?? {};
}

let place, program;
if (win) {
  execFileSync(OLD, ['/S']);
  place = program = run(`powershell -NoProfile -Command "(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\NexaShelf').DisplayIcon"`).replaceAll('"', '');
} else {
  place = fs.realpathSync(OLD);
  program = join(place, 'Contents/MacOS/nexashelf');
}
console.log('Installed at', place);
const listed = () => run(win ? `powershell -NoProfile -Command "(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\NexaShelf').DisplayVersion"`
  : `plutil -extract CFBundleShortVersionString raw "${place}/Contents/Info.plist"`);
const sum = () => createHash('sha256').update(fs.readFileSync(program)).digest('hex'), first = sum();
/// The running copies of this one NexaShelf, never of another one.
const pids = () => (win ? run(`powershell -NoProfile -Command "(Get-Process nexashelf -ErrorAction Ignore).Id"`) : run(`pgrep -f "^(/private)?${place.replace(/^\/private/, '')}/Contents/MacOS/"`)).split(/\s+/).filter(Boolean);
const open = (more = {}) => { fs.rmSync(says, { force: true }); spawn(program, { detached: true, stdio: 'ignore', env: { ...env, ...more } }).unref(); };
const quit = async () => { for (const p of pids()) try { process.kill(+p, 'SIGKILL'); } catch {} await wait(2); };

// 1. A setting, and a download that isn't what GitHub has.
offer(NEW, '0'.repeat(64));
script(`if (!SET.table) $('#vw').click()`);
open();
await until('the old version finds the new one by itself', (s) => s.version === FROM && s.out && s.table && !s.busy);
// It asks each time it opens. "Later" holds until the next time, and the bar stays.
await until('it asks about the new version', (s) => s.asks === asked);
script(`if (dlg.open) $('#dlg [data-do=close]').click()`);
await until('"Later" closes the question and leaves the bar', (s) => !s.asks && s.bar);
script(`if (!window.again && !checking) { window.again = 1; check(true); }`);
await wait(4);
await until('looking again does not ask again', (s) => !s.busy && s.out && !s.asks);
await wait(3); // the web view writes settings to disk a moment later
await quit();
script(); open();
await until('it asks again the next time it opens', (s) => s.asks === asked);
script(`if (SET.every !== '0') { SET.every = '0'; keep(); }`);
await until('set to look only when asked', (s) => s.every === '0');
await wait(3); await quit();
script(); open();
await until('it opens with that setting', (s) => s.every === '0');
await wait(6);
await until('and then it asks nothing', (s) => s.every === '0' && !s.asks && !s.busy);
script(`if (SET.every !== '6') { SET.every = '6'; keep(); due(); }`);
await until('looking when it opens again', (s) => s.every === '6' && s.out);
await wait(3);
script(press);
await until('a changed download is refused', (s) => /doesn't match/.test(s.error));
ok('and the old version just goes on', pids().length === 1 && sum() === first, pids());
await quit();

// 2. New versions that go wrong.
if (win) {
  for (const [how, why] of [['fails', /code 5/], ['garbage', /doesn't start/]]) {
    offer(process.env.BAD_SETUP);
    script(press.replace('if (', 'if (!info.ended && '));
    open({ BAD_PLACE: place, BAD_HOW: how, BAD_VERSION: TO });
    const s = await until(`a setup that ${how}: the old version opens again and says so`, (s) => s.version === FROM && why.test(s.error));
    console.log('    ', s.error);
    ok('it was put back whole', sum() === first);
    ok('and it does not ask right after that', !s.asks && s.bar, s);
    await quit();
  }
  // Cut off in the middle: both programs that were at work are gone.
  offer(process.env.BAD_SETUP);
  open({ BAD_PLACE: place, BAD_HOW: 'hangs' });
  let there = '';
  for (let i = 0; i < 60 && !/Setup/.test(there); i++) { await wait(1); there = run('tasklist /FO CSV /NH | findstr /I "nexashelf"'); }
  run('taskkill /F /IM nexashelf-update.exe'); run(`taskkill /F /IM NexaShelf-${TO}-Windows-x64-Setup.exe`);
  await wait(2);
  ok('cut off during the setup, nothing is changed', sum() === first && pids().length === 0, [there, pids()]);
  script(); open();
  const s = await until('opened by hand, it says that the update stopped', (s) => s.version === FROM && /stopped before it was finished/.test(s.error));
  console.log('    ', s.error);
  await quit();
} else {
  for (const [how, does] of [['does not start', 'exit 3'], ['hangs', 'sleep 40']]) {
    const folder = join(T, how), inside = join(folder, 'NexaShelf.app/Contents');
    fs.mkdirSync(join(inside, 'MacOS'), { recursive: true });
    fs.copyFileSync(join(place, 'Contents/Info.plist'), join(inside, 'Info.plist'));
    fs.writeFileSync(join(inside, 'MacOS/nexashelf'), `#!/bin/sh\n${does}\n`, { mode: 0o755 });
    execFileSync('/usr/bin/hdiutil', ['create', '-quiet', '-srcfolder', folder, '-volname', 'Test', join(T, `${how}.dmg`)]);
    offer(join(T, `${how}.dmg`));
    script(press); open();
    if (how === 'hangs') {
      await wait(12);
      await quit(); // cut off while the new version is being checked
      ok('cut off, nothing is changed', sum() === first && listed() === FROM);
      run(`hdiutil detach -force "${join(kept, 'update/opened')}"`);
    } else {
      const s = await until(`a new version that ${how} is refused`, (s) => s.version === FROM && /doesn't start/.test(s.error));
      console.log('    ', s.error);
      ok('and the old version just goes on', pids().length === 1 && sum() === first);
      await quit();
    }
  }
}

// 3. The real thing.
offer(NEW); // from the question this time
const yes = `if (!window.pressed && dlg.open) { window.pressed = 1; $('#dlg [data-do=self]').click(); }`;
const shortcut = win && join(run('powershell -NoProfile -Command "[Environment]::GetFolderPath(\'Desktop\')"'), 'NexaShelf.lnk');
if (win) { console.log('    a shortcut on the desktop:', fs.existsSync(shortcut)); fs.rmSync(shortcut, { force: true }); }
script(yes); open();
const started = Date.now();
if (!win) {
  // macOS opens the new one, which then knows nothing of this test.
  const [old] = await (async () => { for (;;) { await wait(1); const p = pids(); if (p.length) return p; } })();
  let now = [];
  for (let i = 0; i < 90 && !(now.length && !now.includes(old)); i++) { await wait(1); now = pids(); }
  ok('the old one closed and the new one opened', now.length === 1 && now[0] !== old, [old, now]);
  await wait(8);
  ok('and it stays open', pids().join() === now.join(), pids());
  script(); await quit(); open();
}
const s = await until(`it runs as ${TO}`, (s) => s.version === TO && !s.out && !s.busy);
if (win) { console.log('     after', ((Date.now() - started) / 1000).toFixed(), 'seconds:', s.says); ok('it says so', s.says === `NexaShelf is now ${TO}.`, s.says); }
ok('and asks nothing', !s.asks, s.asks);
ok('the settings are still there', s.table === true, s);
ok('no error is left', s.error === null, s.error);
ok('the system lists the new version', listed() === TO, listed());
ok('one NexaShelf runs', pids().length === 1, pids());
if (win) {
  ok('a shortcut that was removed stays away', !fs.existsSync(shortcut));
  ok('the Start menu has it', fs.existsSync(join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs/NexaShelf.lnk')));
}
await wait(12);
ok('nothing is left of the update', !fs.existsSync(join(kept, 'update')) && !(win ? run('tasklist | findstr /I nexashelf-update') : ''), run(win ? `dir /b "${join(kept, 'update')}"` : `ls "${join(kept, 'update')}"`));
if (!win) ok('no other copy is left beside it', fs.readdirSync(join(place, '..')).filter((n) => /NexaShelf/.test(n)).length === 1, fs.readdirSync(join(place, '..')));
await quit();
if (!win) for (const d of ['Caches', 'WebKit', 'Application Support']) fs.rmSync(join(homedir(), 'Library', d, ID), { recursive: true, force: true });
fs.rmSync(T, { recursive: true, force: true });
console.log(bad ? `${bad} went wrong` : 'All passed');
process.exit(bad ? 1 : 0);
