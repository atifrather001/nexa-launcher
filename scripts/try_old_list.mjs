// Opens the launcher with a list of versions from before the newest ones came out,
// for check.yml. In 0.2.0 such a list passed for the newest for up to six hours.
import { chromium } from 'playwright-core';
import { execSync, spawn } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const exe = process.argv[2], list = `${process.env.LOCALAPPDATA}/com.nexasecure.launcher/releases.json`;
const wait = (s) => new Promise((r) => setTimeout(r, s * 1000));
let bad = 0;
const ok = (what, right) => { console.log(right ? 'ok  ' : 'FAIL', what); if (!right) bad++; };
const close = async () => { for (const name of ['nexashelf.exe', 'NexaPage.exe']) try { execSync(`taskkill /F /T /IM ${name}`, { stdio: 'ignore' }); } catch {} await wait(3); };

async function open(env = {}) {
  spawn(exe, { detached: true, stdio: 'ignore', env: { ...process.env, ...env } }).unref();
  let browser, page;
  for (let i = 0; !browser; i++) {
    await wait(1);
    browser = await chromium.connectOverCDP('http://127.0.0.1:9222').catch((e) => { if (i > 30) throw e; });
  }
  while (!(page = browser.contexts()[0].pages()[0])) await wait(0.5);
  page.setDefaultTimeout(120000);
  await page.locator('#act-nexapage').waitFor();
  return page;
}
const text = (page) => page.locator('.app:has(#act-nexapage)').textContent();
const checked = (page) => page.waitForFunction(() => document.querySelector('#chk').textContent === 'Check for Updates');
const shot = async (page, name) => writeFileSync(`${name}.jpg`, await page.screenshot({ type: 'jpeg', quality: 60 }));

// NexaPage goes back a version, and may be updated again.
await close();
let page = await open();
await checked(page);
await page.click('[data-do=versions][data-id=nexapage]');
await page.locator('#dlg [data-do=back]').first().click();
await page.click('#dlg [data-do=get]');
await page.locator('.app:has(#act-nexapage)').getByText('Staying on').waitFor();
await page.click('[data-do=versions][data-id=nexapage]');
await page.click('[data-do=unpin]');
await close();

// A list from a moment ago that knows nothing of the newest versions.
const kept = JSON.parse(readFileSync(list, 'utf8')), newest = kept.apps.nexapage[0].version;
for (const versions of Object.values(kept.apps)) if (versions.length > 1) versions.shift();
writeFileSync(list, JSON.stringify({ ...kept, when: Math.floor(Date.now() / 1000) - 60 }));

page = await open({ HTTPS_PROXY: 'http://127.0.0.1:9' });
await page.waitForTimeout(500);
await checked(page);
console.log(await text(page), '|', await page.textContent('#band'));
ok('without internet it says so, and calls nothing up to date', /Couldn’t check for updates/.test(await page.textContent('#band')) && /Last checked/.test(await page.textContent('#band')) && !/up to date/.test(await page.textContent('body')));
await shot(page, 'offline');
await close();

page = await open();
await page.waitForTimeout(500);
await checked(page);
console.log(await text(page), '|', await page.textContent('#band'));
ok(`opening it finds ${newest}`, (await text(page)).includes(`${newest} is out`));
await page.click('[data-do=all]');
await page.locator('.app:has(#act-nexapage)').getByText('up to date').waitFor();
ok(`Update All installs ${newest}`, (await text(page)).includes(`${newest}, up to date`));
await close();
process.exit(bad ? 1 : 0);
