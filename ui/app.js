const { invoke, Channel } = window.__TAURI__.core;
const $ = (s) => document.querySelector(s), dlg = $('#dlg');
const esc = (t) => String(t).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const icon = (n) => `<svg aria-hidden="true"><use href="#${n}"/></svg>`;

let info = {}, data = { checked: 0, apps: [], games: [] }, tab = 'all', query = '', checking = null;
const ME = 'nexashelf'; // the launcher itself, in jobs, errors and queue
const jobs = {}, errors = {}, inUse = {}, queue = []; // by app id; queue holds [id, version or null for the newest, whether it came from Update All, whether to close the app]
let running = false;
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
    if (a.pinned) return `Staying on ${esc(a.version ?? 'this version')}`;
    if (!a.version) return `Installed, version unknown${n ? `. Newest is ${esc(n.version)}` : ''}`;
    if (a.update) return `${esc(a.version)} installed, <span class="new">${esc(n.version)} is out</span>`;
    // Only a list from now can say that. One kept from before may miss a new version.
    return !n ? `${esc(a.version)} installed` : a.fresh ? `<span class="good">${esc(a.version)}, up to date</span>`
      : `${esc(a.version)} installed, ${checking ? 'checking…' : a.failed ? 'couldn’t check for a newer one' : 'not checked for a newer one'}`;
  }
  if (a.unavailable) return '';
  return n ? `Version ${esc(n.version)}, ${size(n.size)}` : checking ? 'Checking…' : a.failed ? 'Couldn’t check this one' : data.checked ? 'No download yet' : 'Not checked yet';
}
const working = (j) => `<div class="prog"><progress ${j.part == null ? '' : `value="${j.part}"`} aria-label="Progress"></progress>${esc(j.text)}</div>`;
function buttons(a) {
  if (jobs[a.id]) return working(jobs[a.id]);
  const b = (cls, act, text, label) => `<button class="${cls}" data-do="${act}" data-id="${a.id}" aria-label="${label} ${esc(a.name)}">${text}</button>`;
  const more = a.versions.length ? b('plain', 'versions', 'Versions', 'See the versions of') : '';
  const open = a.can_open ? b('ghost', 'open', 'Open', 'Open') : '';
  if (a.unavailable && !a.installed) return `<p class="why">${esc(a.unavailable)}</p>`;
  if (a.update) return b('up', 'get', 'Update', 'Update') + open + more;
  if (a.installed) return open + more || '<p class="why">Open it from the Start menu</p>';
  return newest(a) ? b('go', 'get', 'Install', 'Install') + more : '';
}
const card = (a, v, act) => `<article class="app ${a.unavailable && !a.installed ? 'off' : ''}"><img src="${esc(a.logo)}" alt=""><h3>${esc(a.name)}</h3><div class="v">${v}</div><p class="d">${esc(a.desc)}</p><div class="act" id="act-${a.id}">${act}</div>${errors[a.id] ? `<p class="err" role="alert">${esc(errors[a.id])}</p>` : ''}${inUse[a.id] && !jobs[a.id] ? `<button class="up shut" data-do="shut" data-id="${a.id}">Close and ${inUse[a.id].what}</button>` : ''}</article>`;

// The launcher's own update, above everything else.
function drawMe() {
  const m = data.launcher, b = $('#me'), j = jobs[ME], e = errors[ME];
  b.hidden = !(m?.update || j || e);
  if (b.hidden) return b.replaceChildren();
  b.innerHTML = j ? `<div class="self" id="act-${ME}">${working(j)}</div>`
    : `<p>${m.update ? `<b>${esc(info.name)} ${esc(m.newest)} is out.</b> You have ${esc(info.version)}. ` : ''}${e ? `<span class="warnt" role="alert">${esc(e)}</span>` : m.update ? `${esc(info.name)} closes for a moment to update, then opens again.` : ''}</p>
<div class="act2">${e && !held ? '<button class="plain" data-do="page" data-id="releases">Get it on GitHub</button>' : ''}${m.update ? `<button class="up" data-do="self">Update ${esc(info.name)}</button>` : ''}</div>`;
}

function draw() {
  drawMe();
  const f = document.activeElement?.dataset, key = f?.do && `[data-do="${f.do}"][data-id="${f.id}"]`;
  $('#tabs').innerHTML = Object.entries(TABS).map(([k, [n, t]]) => `<button data-do="tab" data-id="${k}" aria-pressed="${tab === k}">${n}<b>${data.apps.filter(t).length}</b></button>`).join('');
  const other = SET.table ? 'Show as a grid' : 'Show as a table';
  $('#vw').innerHTML = icon(SET.table ? 'gr' : 'li'); $('#vw').title = other; $('#vw').setAttribute('aria-label', other);
  $('#chk').disabled = !!checking; $('#chk').textContent = checking ? 'Checking…' : 'Check for Updates';

  const have = data.apps.filter((a) => a.installed), updates = data.apps.filter((a) => a.update), failed = data.apps.filter((a) => a.failed), band = $('#band');
  const names = (apps) => apps.map((a) => esc(a.name)).join(', ');
  const last = data.checked ? `Last checked ${new Date(data.checked * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}.` : '';
  const none = failed.length && !data.apps.some((a) => a.fresh && !a.unavailable); // GitHub answered for no app at all
  const missed = none || checking ? '' : failed.length ? ` Couldn’t check ${names(failed)}.` : '';
  const silent = have.filter((a) => !a.version && !a.pinned && newest(a));
  const unsure = silent.map((a) => ` ${esc(a.name)} doesn’t say which version it is, so it isn’t updated for you. Its newest is ${esc(newest(a).version)}, under Versions.`).join('');
  const old = have.some((a) => !a.fresh);
  band.className = updates.length || none ? 'band' : 'band calm';
  band.innerHTML = `<p>${checking ? 'Checking for updates…'
    : none ? `<b>Couldn’t check for updates.</b> ${esc(failed[0].failed)} ${last}`
    : updates.length ? `<b>${updates.length} ${updates.length > 1 ? 'updates are' : 'update is'} ready:</b> ${names(updates)}.${missed}${unsure}`
    : !data.checked || old && !failed.length ? `Press Check for Updates to see the newest versions. ${last}`
    : `<b>${!have.length ? 'None of your Nexa apps are installed here yet.' : old || silent.length ? 'No updates found.' : 'Everything you have is up to date.'}</b>${missed}${unsure} ${last}`}</p>${updates.length ? `<button class="up" data-do="all" ${checking || updates.every((a) => jobs[a.id]) ? 'disabled' : ''}>Update All</button>` : ''}`;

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
  const at = a.versions.findIndex((v) => v.version === a.version);
  const button = (v, i) => {
    if (v.version === a.version) return '<span class="good">Installed</span>';
    const text = !a.installed ? 'Install' : at >= 0 && i > at ? 'Go back to this' : a.version ? 'Update to this' : 'Install this';
    return `<button class="ghost" data-do="${text === 'Go back to this' ? 'back' : 'get'}" data-id="${a.id}" data-v="${esc(v.version)}" aria-label="${text}: ${esc(a.name)} ${esc(v.version)}">${text}</button>`;
  };
  show(`<div class="hd"><h2>${esc(a.name)} versions</h2>${X}</div>
${a.pinned ? `<div class="row"><span>Staying on ${esc(a.version ?? 'this version')}. Updates are off for this app.</span><button class="go" data-do="unpin" data-id="${a.id}">Allow updates</button></div>` : ''}
${a.versions.map((v, i) => `<div class="row"><span><b>${esc(v.version)}</b>${i || !a.fresh ? '' : ' (newest)'}<small>${v.date ? `${date(v.date)}, ` : ''}${size(v.size)}</small></span>${jobs[a.id] ? '' : button(v, i)}</div>`).join('')}
<div class="btns"><button class="plain" data-do="github" data-id="${a.id}">See the releases on GitHub</button></div>`);
}
function goBack(a, version) {
  show(`<div class="hd"><h2>Go back to ${esc(a.name)} ${esc(version)}?</h2></div>
<div class="warn">An older version may not open work you saved with ${esc(a.version)}. Make a backup first.</div>
<p>${esc(a.name)} then stays on ${esc(version)} and gets no updates until you allow them again.</p>
<div class="btns"><button class="up" data-do="get" data-id="${a.id}" data-v="${esc(version)}">Go back to ${esc(version)}</button><button class="ghost" data-do="close">Keep ${esc(a.version)}</button></div>`);
}

// Windows asks for an OK for each app that is installed for everyone on the PC,
// so those come last, and they can be left out.
async function updateAll() {
  await check();
  const m = data.launcher, too = () => { if (m.update && m.fresh) addMe(true); };
  const updates = data.apps.filter((a) => a.update && a.fresh && !jobs[a.id]), asks = updates.filter((a) => a.for_everyone), rest = updates.filter((a) => !a.for_everyone);
  const start = (apps) => { apps.forEach((a) => add(a, newest(a).version, true)); too(); };
  if (!asks.length) return start(updates);
  const many = asks.length > 1;
  show(`<div class="hd"><h2>Windows will ask for your OK</h2></div>
<p>${asks.map((a) => esc(a.name)).join(', ')} ${many ? 'are' : 'is'} installed for everyone on this PC, so Windows asks before ${many ? 'each one changes' : 'it changes'}. That’s ${many ? `${asks.length} questions` : 'one question'}.</p>
<p>It says the publisher is unknown, because the apps aren’t signed yet. The launcher checks each file against GitHub first.</p>
<div class="btns"><button class="up" id="every">Update ${updates.length > 1 ? `all ${updates.length}` : 'it'}</button>${rest.length ? `<button class="ghost" id="rest">Only the ${rest.length > 1 ? `${rest.length} that don’t ask` : 'one that doesn’t ask'}</button>` : ''}<button class="ghost" data-do="close">Not now</button></div>`);
  $('#every').onclick = () => { dlg.close(); start([...rest, ...asks]); };
  if (rest.length) $('#rest').onclick = () => { dlg.close(); start(rest); };
}

function add(a, version, all, close) {
  if (jobs[a.id]) return;
  if (closing) return say(`${info.name} is updating itself. Try again once it has opened.`);
  delete errors[a.id]; delete inUse[a.id];
  jobs[a.id] = { text: 'Waiting its turn', part: 0 };
  queue.push([a.id, version, all, close]);
  draw(); next();
}
// It closes the window, so it waits until nothing else is left to do.
function addMe(all) {
  if (jobs[ME]) return;
  delete errors[ME];
  jobs[ME] = { text: 'Waiting for the apps', part: 0 };
  queue.push([ME, null, all]);
  draw(); next();
}
let held = false; // Update All left the launcher itself for later
let closing = false; // the launcher is updating itself, so nothing else can start
async function updateMe(all) {
  const step = (text, part) => { jobs[ME] = { text, part }; const e = $(`#act-${ME}`); if (e) e.innerHTML = working(jobs[ME]); };
  const left = all ? data.apps.filter((a) => errors[a.id]) : [];
  held = left.length > 0; closing = !held;
  try {
    // Closing would take away what the person still has to read or press.
    if (left.length) throw `Not updated yet, because ${left.map((a) => a.name).join(', ')} needs you first. ${info.name} closes when it updates.`;
    step('Looking for the newest version');
    data = await invoke('check', { id: ME, full: true });
    const m = data.launcher, progress = new Channel();
    if (m.failed) throw `Couldn’t look for the newest version, so nothing was changed. ${m.failed}`;
    if (m.update) {
      progress.onmessage = (s) => { if (s.downloading == null) step('Putting it in place'); else step(`Downloading ${(s.downloading / 1e6).toFixed(1)} of ${size(m.size)}`, s.downloading / m.size); };
      step('Starting the download', 0);
      await invoke('update_launcher', { version: m.newest, progress });
      return step(`Opening ${info.name} ${m.newest}`);
    }
    say(`You have the newest ${info.name}.`);
  } catch (e) { errors[ME] = typeof e === 'string' ? e : 'Something went wrong. Please try again.'; }
  closing = false;
  delete jobs[ME]; running = false; draw(); next();
}
async function next() {
  if (running || !queue.length) return;
  if (queue[0][0] === ME && queue.length > 1) queue.push(queue.shift());
  running = true;
  if (queue[0][0] === ME) return updateMe(queue.shift()[2]);
  let [id, version, all, close] = queue.shift(), a = data.apps.find((x) => x.id === id), total;
  if (!a) { delete jobs[id]; running = false; draw(); return next(); } // no longer in the list
  const step = (text, part) => { jobs[id] = { text, part }; const e = $(`#act-${id}`); if (e) e.innerHTML = working(jobs[id]); };
  const progress = new Channel();
  progress.onmessage = (s) => {
    if (!jobs[id]) return;
    if (s === 'closing') step(`Asking ${a.name} to close`);
    else if (s === 'asking') step('Waiting for your OK in Windows');
    else if (s === 'placing') step('Installing');
    else step(`Downloading ${(s.downloading / 1e6).toFixed(1)} of ${size(total)}`, s.downloading / total);
  };
  try {
    if (!version) {
      step('Looking for the newest version');
      data = await invoke('check', { id, full: true });
      a = data.apps.find((x) => x.id === id);
      if (!a) throw 'It isn’t in the list any more.';
      if (a.failed) throw `Couldn’t look for the newest version, so nothing was changed. ${a.failed}`;
      version = newest(a)?.version;
      if (!version) throw 'There’s no download for this computer any more.';
    }
    total = a.versions.find((v) => v.version === version).size;
    step('Starting the download', 0);
    const got = await invoke('install_app', { id, version, close: !!close, progress });
    if (got === 'installed') say(`${a.name} ${version} is installed.`);
    else if (got.inuse) {
      const { by, open } = got.inuse, at = a.versions.findIndex((v) => v.version === a.version), to = a.versions.findIndex((v) => v.version === version);
      inUse[id] = { version: to ? version : null, what: at >= 0 && to > at ? 'Go Back' : 'Update' };
      errors[id] = [
        open ? `${a.name} is open, so nothing was changed. Save your work first. The button asks ${a.name} to quit.`
          : `${by} is using ${a.name} in the background, so nothing was changed.`,
        by && `If you close it, ${by} may lose its connection to ${a.name} until you open ${by} again.`,
      ].filter(Boolean).join(' ');
    } else {
      errors[id] = `Windows didn’t get your OK, so ${a.name} is still on ${a.version ?? 'the version it had'}. Nothing was changed.`;
      // One no ends the questions from Update All.
      const asks = ([other, , too]) => all && too && data.apps.find((x) => x.id === other)?.for_everyone;
      for (const [other] of queue.filter(asks)) {
        delete jobs[other];
        errors[other] = `Not updated, because Windows didn’t get your OK for ${a.name}. Press Update when you’re ready.`;
      }
      queue.splice(0, queue.length, ...queue.filter((x) => !asks(x)));
    }
  } catch (e) { errors[id] = typeof e === 'string' ? e : 'Something went wrong. Please try again.'; }
  delete jobs[id];
  try { data = await invoke('show'); } catch {}
  running = false; draw(); next();
}

function about() {
  const details = `${info.name}  ${info.version}\nSystem  ${info.system}\nTauri  ${info.tauri}\nWeb view  ${info.webview}`;
  show(`<img class="ic" src="img/launcher.webp" alt=""><h2>${esc(info.name)}</h2><p>Version ${esc(info.version)}</p>
<button class="go" id="self">Check for Updates</button><p id="selfsays" role="status"></p>
<p class="by">An App by NexaSecure Cloud and AI</p>
<p>Installs, opens and updates all your Nexa apps from one window, on Mac and Windows.</p>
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
    data = await invoke('check', { id: ME, full: true });
    const m = data.launcher;
    out.innerHTML = m.failed ? esc(m.failed) : m.update ? `Version ${esc(m.newest)} is out. <button class="up" data-do="self">Update ${esc(info.name)}</button>`
      : m.newest ? 'You have the newest version.' : `No release of ${esc(info.name)} has been published yet.`;
    draw();
  } catch (e) { out.textContent = e; }
  b.disabled = false;
}
function settings() {
  const box = (k, t, d) => `<label class="row" for="s-${k}"><span>${t}<small>${d}</small></span><input type="checkbox" id="s-${k}" ${SET[k] ? 'checked' : ''}></label>`;
  show(`<div class="hd"><h2>Settings</h2>${X}</div>
<div class="row"><span><label for="s-every">Look for updates</label><small>It only looks. Nothing is installed until you say so.</small></span><select id="s-every">${[['6', 'When it opens, then every 6 hours'], ['24', 'When it opens, then once a day'], ['0', 'Only when I ask']].map(([v, t]) => `<option value="${v}" ${SET.every === v ? 'selected' : ''}>${t}</option>`).join('')}</select></div>
${box('table', 'Show apps as a table', 'One app to a line')}${box('games', 'Show browser games', 'They open in your browser')}${box('off', 'Show apps that can’t run here', 'They appear greyed out at the end')}`);
  for (const k of ['table', 'games', 'off']) $(`#s-${k}`).onchange = (e) => { SET[k] = e.target.checked; keep(); draw(); };
  $('#s-every').onchange = (e) => { SET.every = e.target.value; keep(); due(); };
}

// Asks GitHub about every app. If a check is running already, this waits for that one.
function check(asked) {
  checking ??= invoke('check', { id: null, full: !!asked }).then((d) => {
    data = d;
    const n = data.apps.filter((a) => a.update).length;
    if (asked && !data.apps.some((a) => a.failed)) say(n ? `${n} ${n > 1 ? 'updates are' : 'update is'} ready.` : data.launcher.update ? `${info.name} ${data.launcher.newest} is out.` : 'Check finished. No new updates.');
  }, tell).finally(() => { checking = null; draw(); });
  draw();
  return checking;
}
// Always once when the launcher opens, whatever was found before that.
let tried = 0;
let opening = true; // until the first check that gets an answer, which asks about a new launcher
function due() {
  if (!+SET.every || Date.now() - tried < SET.every * 36e5) return;
  tried = Date.now();
  check().then(() => {
    if (data.apps.some((a) => a.failed)) tried = 0; // then it looks again in ten minutes
    if (opening && data.launcher?.fresh) { opening = false; offer(); }
  });
}
// Asked once each time the launcher opens. After that the bar at the top is enough.
function offer() {
  const m = data.launcher;
  if (!m.update || jobs[ME]) return;
  if (dlg.open) return dlg.addEventListener('close', offer, { once: true });
  // The title has the focus, so a key pressed for something else doesn't start it.
  show(`<img class="ic" src="img/launcher.webp" alt=""><h2 tabindex="-1" autofocus>${esc(info.name)} ${esc(m.newest)} is out</h2>
<p>You have ${esc(info.version)}. Do you want to update to the latest version?</p>
<p class="why">${esc(info.name)} closes for a moment, then opens again. Your settings stay.</p>
<div class="btns"><button class="up" data-do="self">Update now</button><button class="ghost" data-do="close">Later</button></div>`, 'about');
}

document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-do]');
  if (!b) return;
  const { do: act, id, v } = b.dataset, a = data.apps.find((x) => x.id === id);
  ({
    tab() { tab = id; draw(); },
    get() { dlg.close(); add(a, v ?? null); },
    all() { updateAll(); },
    self() { dlg.close(); addMe(); },
    back() { goBack(a, v); },
    shut() { add(a, inUse[id].version, false, true); },
    unpin() { invoke('unpin', { id }).then(() => invoke('show')).then((d) => { data = d; dlg.close(); draw(); }).catch(tell); },
    github() { page('version', { id, version: newest(a).version }); },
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
window.__TAURI__.event.listen('wait', () => say('An app is being put in place. You can close the launcher in a moment.'));
// Apps can be installed or removed while the window is in the background.
addEventListener('focus', async () => { if (!checking) { const d = await invoke('show'); if (!checking) { data = d; draw(); } } });

(async () => {
  [info, data] = await Promise.all([invoke('about'), invoke('show')]);
  document.title = $('#name').textContent = info.name;
  opening = !info.ended?.error; // it just tried, and the bar says what went wrong
  if (info.ended?.error) errors[ME] = `${info.name} is still on ${info.version}, because the update to ${info.ended.version} didn’t work. ${info.ended.error}`;
  else if (info.ended) say(`${info.name} is now ${info.version}.`);
  draw(); due(); setInterval(due, 6e5);
})();
