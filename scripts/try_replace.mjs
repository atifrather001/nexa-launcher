// Sets up the old launcher, then looks for the same things in the new one, for check.yml.
//   node try_replace.mjs old|new
import { chromium } from 'playwright-core';
import { writeFileSync } from 'node:fs';

const [, , which] = process.argv;
let browser;
for (let i = 0; !browser; i++) {
  await new Promise((r) => setTimeout(r, 1000));
  browser = await chromium.connectOverCDP('http://127.0.0.1:9222').catch((e) => { if (i > 60) throw e; });
}
let page;
while (!(page = browser.contexts()[0].pages()[0])) await new Promise((r) => setTimeout(r, 500));
page.setDefaultTimeout(120000);
let bad = 0;
const ok = (what, right) => { console.log(right ? 'ok  ' : 'FAIL', what); if (!right) bad++; };
const kept = () => page.locator('#act-nexapage').evaluate((b) => b.closest('.app, tr').textContent);

await page.locator('[data-do=versions][data-id=nexapage]').waitFor();
if (which === 'old') {
  await page.click('[data-do=versions][data-id=nexapage]');
  await page.locator('#dlg [data-do=get]').nth(1).click();
  await page.locator('.app:has(#act-nexapage)').getByText('Staying on').waitFor();
  await page.click('#set');
  await page.check('#s-table');
  await page.selectOption('#s-every', '24');
  await page.click('#dlg [data-do=close]');
  await page.waitForTimeout(3000);
}
console.log(await page.textContent('#name'), '|', await kept());
ok('the name is right', (await page.textContent('#name')) === (which === 'old' ? 'Nexa Launcher' : 'NexaShelf'));
ok('NexaPage stays on its older version', /Staying on/.test(await kept()));
await page.click('#set');
ok('settings are kept', (await page.isChecked('#s-table')) && (await page.inputValue('#s-every')) === '24');
await page.click('#dlg [data-do=close]');
writeFileSync(`${which}.jpg`, await page.screenshot({ type: 'jpeg', quality: 60 }));
if (which === 'new') await browser.close();
process.exit(bad ? 1 : 0);   // the old one stays open, as it would for someone installing the new one
