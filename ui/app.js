const { invoke } = window.__TAURI__.core;
const $ = (s) => document.querySelector(s), dlg = $('#dlg');
const esc = (t) => String(t).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const icon = (n) => `<svg aria-hidden="true"><use href="#${n}"/></svg>`;

let info = {}, data = { checked: 0, apps: [], games: [] }, tab = 'all', query = '', checking = false, problem = '';
const SET = { every: '6', games: true, off: true, table: false };
try { Object.assign(SET, JSON.parse(localStorage.settings)); } catch {}
const keep = () => { localStorage.settings = JSON.stringify(SET); };

const date = (d) => new Date(d).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
const size = (b) => `${(b / 1e6).toFixed(1)} MB`;
const newest = (a) => a.versions[0];
const TABS = { all: ['All', () => true], inst: ['Installed', (a) => a.installed], upd: ['Updates', (a) => a.update], not: ['Not installed', (a) => !a.installed && !a.unavailable] };

function state(a) {
  const n = newest(a);
  if (a.installed) {
    if (!a.version) return `Installed, version unknown${n ? `. Newest is ${esc(n.version)}` : ''}`;
    if (a.update) return `${esc(a.version)} installed, <span class="new">${esc(n.version)} is out</span>`;
    return n ? `<span class="good">${esc(a.version)}, up to date</span>` : `${esc(a.version)} installed`;
  }
  if (a.unavailable) return '';
  return n ? `Version ${esc(n.version)}, ${size(n.size)}` : checking ? 'Checking…' : a.failed ? 'Couldn’t check this one' : data.checked ? 'No download yet' : 'Not checked yet';
}
function buttons(a) {
  const b = (cls, act, text, label) => `<button class="${cls}" data-do="${act}" data-id="${a.id}" aria-label="${label} ${esc(a.name)}">${text}</button>`;
  const more = a.versions.length ? b('plain', 'versions', 'Versions', 'See the versions of') : '';
  const open = a.can_open ? b('ghost', 'open', 'Open', 'Open') : '';
  if (a.unavailable && !a.installed) return `<p class="why">${esc(a.unavailable)}</p>`;
  if (a.update) return b('up', 'get', 'Get Update', 'Get the update for') + open + more;
  if (a.installed) return open + more || '<p class="why">Open it from the Start menu</p>';
  return newest(a) ? b('go', 'get', 'Get', 'Get') + more : '';
}
const card = (a, v, act) => `<article class="app ${a.unavailable && !a.installed ? 'off' : ''}"><img src="img/${a.id}.webp" alt=""><h3>${esc(a.name)}</h3><div class="v">${v}</div><p class="d">${esc(a.desc)}</p><div class="act">${act}</div></article>`;

function draw() {
  const f = document.activeElement?.dataset, key = f?.do && `[data-do="${f.do}"][data-id="${f.id}"]`;
  $('#tabs').innerHTML = Object.entries(TABS).map(([k, [n, t]]) => `<button data-do="tab" data-id="${k}" aria-pressed="${tab === k}">${n}<b>${data.apps.filter(t).length}</b></button>`).join('');
  const other = SET.table ? 'Show as a grid' : 'Show as a table';
  $('#vw').innerHTML = icon(SET.table ? 'gr' : 'li'); $('#vw').title = other; $('#vw').setAttribute('aria-label', other);
  $('#chk').disabled = checking; $('#chk').textContent = checking ? 'Checking…' : 'Check for Updates';

  const updates = data.apps.filter((a) => a.update), failed = data.apps.filter((a) => a.failed), band = $('#band');
  const last = data.checked ? `Last checked ${new Date(data.checked * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}.` : '';
  const known = data.apps.some((a) => a.installed);
  const missed = failed.length ? ` Couldn’t check ${failed.map((a) => esc(a.name)).join(', ')}.` : '';
  band.className = updates.length || problem ? 'band' : 'band calm';
  band.innerHTML = `<p>${problem ? `<b>Couldn’t check for updates.</b> ${esc(problem)} ${last}`
    : updates.length ? `<b>${updates.length} ${updates.length > 1 ? 'updates are' : 'update is'} ready:</b> ${updates.map((a) => esc(a.name)).join(', ')}.${missed}`
    : checking ? 'Checking for updates…'
    : !data.checked ? 'Press Check for Updates to see the newest versions.'
    : `<b>${!known ? 'None of your Nexa apps are installed here yet.' : failed.length ? 'No updates found.' : 'Everything you have is up to date.'}</b>${missed} ${last}`}</p>`;

  const q = query.trim().toLowerCase(), hit = (a) => !q || `${a.name} ${a.desc}`.toLowerCase().includes(q);
  const runs = (a) => a.installed || !a.unavailable;
  const apps = data.apps.filter(TABS[tab][1]).filter((a) => hit(a) && (SET.off || runs(a))).sort((a, b) => runs(b) - runs(a));
  const games = tab === 'all' && SET.games ? data.games.filter(hit) : [];
  $('#out').className = SET.table ? 'list' : '';
  $('#out').innerHTML = (apps.length ? `<div class="grid">${apps.map((a) => card(a, state(a), buttons(a))).join('')}</div>`
    : games.length ? '' : `<p class="empty">${q ? 'No app matches that search.' : tab === 'upd' ? 'No updates are waiting.' : 'Nothing here yet.'}</p>`)
    + (games.length ? `<h2 class="sec">Browser games</h2><div class="grid">${games.map((g) => card(g, 'Opens in your browser', `<button class="ghost" data-do="play" data-id="${g.id}" aria-label="Play ${esc(g.name)}">Play</button>`)).join('')}</div>` : '');
  if (key) $(key)?.focus();
}

let timer;
function say(text) {
  const p = document.createElement('p'), t = $('#toast');
  p.textContent = text; t.replaceChildren(p);
  t.hidePopover(); t.showPopover(); // again, so it sits above a dialog
  clearTimeout(timer); timer = setTimeout(() => t.hidePopover(), 5000);
}
const tell = (e) => say(typeof e === 'string' ? e : 'Something went wrong. Please try again.');
const page = (name, more) => invoke('open_page', { page: name, ...more }).catch(tell);

function show(html, cls = '') {
  dlg.className = cls; dlg.innerHTML = html;
  if (!dlg.open) dlg.showModal();
  dlg.scrollTop = 0;
}
const X = '<button class="ghost" data-do="close">Close</button>';

function versions(a) {
  show(`<div class="hd"><h2>${esc(a.name)} versions</h2>${X}</div>${a.versions.map((v, i) => `<div class="row"><span><b>${esc(v.version)}</b>${i ? '' : ' (newest)'}<small>${v.date ? `${date(v.date)}, ` : ''}${size(v.size)}</small></span>${v.version === a.version ? '<span class="good">Installed</span>' : ''}<button class="ghost" data-do="get" data-id="${a.id}" data-v="${esc(v.version)}" aria-label="See ${esc(a.name)} ${esc(v.version)} on GitHub">On GitHub</button></div>`).join('')}`);
}
function about() {
  const details = `${info.name}  ${info.version}\nSystem  ${info.system}\nTauri  ${info.tauri}\nWeb view  ${info.webview}`;
  show(`<svg class="ic" aria-hidden="true"><use href="#logo"/></svg><h2>${esc(info.name)}</h2><p>Version ${esc(info.version)}</p>
<button class="go" id="self">Check for Updates</button><p id="selfsays" role="status"></p>
<p class="by">An App by NexaSecure Cloud and AI</p>
<p>Shows all your Nexa apps in one window, opens them, and tells you when a newer version is out. For Mac and Windows.</p>
<div class="btns"><button class="ghost" data-do="page" data-id="github">GitHub</button><button class="ghost" data-do="page" data-id="issue">Report issue</button><button class="ghost" id="lic">License</button></div>
<pre>${esc(details)}</pre><button class="plain" id="copy">Copy details</button>
<div class="co"><img src="img/company.webp" alt="NexaSecureAI: Intelligence, Innovation, Impact"></div>
<small>© 2026 NexaSecure Cloud and AI Inc.</small><small>Free and open source under the MIT License.</small><small>Built with Tauri, ureq and other open-source software (MIT or Apache 2.0).</small>
<div class="btns">${X}</div>`, 'about');
  $('#self').onclick = checkSelf;
  $('#lic').onclick = () => {
    show(`<div class="hd"><h2>License</h2><button class="ghost" id="back">Back</button></div><pre class="lic">${esc(info.license)}</pre>`, 'about');
    $('#back').onclick = about;
  };
  $('#copy').onclick = () => navigator.clipboard.writeText(details).then(() => say('Details copied.'), () => say('Couldn’t copy. Select the text instead.'));
}
async function checkSelf() {
  const b = $('#self'), out = $('#selfsays');
  b.disabled = true; out.textContent = 'Checking…';
  try {
    const r = await invoke('check_launcher');
    out.innerHTML = r.update ? `Version ${esc(r.newest)} is out. <button class="plain" data-do="page" data-id="releases">Get it on GitHub</button>`
      : r.newest ? 'You have the newest version.' : `No release of ${esc(info.name)} has been published yet.`;
  } catch (e) { out.textContent = e; }
  b.disabled = false;
}
function settings() {
  const box = (k, t, d) => `<label class="row" for="s-${k}"><span>${t}<small>${d}</small></span><input type="checkbox" id="s-${k}" ${SET[k] ? 'checked' : ''}></label>`;
  show(`<div class="hd"><h2>Settings</h2>${X}</div>
<div class="row"><span><label for="s-every">Look for updates</label><small>It only looks. Nothing is downloaded or installed.</small></span><select id="s-every">${[['6', 'Every 6 hours'], ['24', 'Once a day'], ['0', 'Only when I ask']].map(([v, t]) => `<option value="${v}" ${SET.every === v ? 'selected' : ''}>${t}</option>`).join('')}</select></div>
${box('table', 'Show apps as a table', 'One app to a line')}${box('games', 'Show browser games', 'They open in your browser')}${box('off', 'Show apps that can’t run here', 'They appear greyed out at the end')}`);
  for (const k of ['table', 'games', 'off']) $(`#s-${k}`).onchange = (e) => { SET[k] = e.target.checked; keep(); draw(); };
  $('#s-every').onchange = (e) => { SET.every = e.target.value; keep(); due(); };
}

async function check(asked) {
  if (checking) return;
  checking = true; problem = ''; draw();
  try {
    data = await invoke('check');
    const n = data.apps.filter((a) => a.update).length;
    if (asked) say(n ? `${n} ${n > 1 ? 'updates are' : 'update is'} ready.` : 'Check finished. No new updates.');
  } catch (e) { problem = typeof e === 'string' ? e : 'Please try again.'; }
  checking = false; draw();
}
// GitHub limits how often anyone may ask, so a failed check also waits its turn.
let tried = 0;
function due() {
  const hours = +SET.every, last = Math.max(tried, data.checked * 1000);
  if (hours && Date.now() - last > hours * 36e5) { tried = Date.now(); check(); }
}

document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-do]');
  if (!b) return;
  const { do: act, id, v } = b.dataset, a = data.apps.find((x) => x.id === id);
  ({
    tab() { tab = id; draw(); },
    get() { page('version', { id, version: v ?? newest(a).version }); },
    versions() { versions(a); },
    open() { invoke('open_app', { id }).catch(tell); },
    play() { page('game', { id }); },
    page() { page(id); },
    close() { dlg.close(); },
  })[act]();
});
$('#chk').onclick = () => check(true);
$('#abt').onclick = about;
$('#set').onclick = settings;
$('#vw').onclick = () => { SET.table = !SET.table; keep(); draw(); };
$('#q').oninput = (e) => { query = e.target.value; draw(); };
// Apps can be installed or removed while the window is in the background.
addEventListener('focus', async () => { if (!checking) { data = await invoke('show'); draw(); } });

(async () => {
  [info, data] = await Promise.all([invoke('about'), invoke('show')]);
  document.title = $('#name').textContent = info.name;
  draw(); due(); setInterval(due, 6e5);
})();
