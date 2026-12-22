'use strict';

// The setup wizard's pages. All text from the server is placed with
// textContent, never as HTML. A secret is read from its field, sent once to
// the setup program on this machine, and cleared; it is never kept here.

const PAGES = [
  { id: 'welcome', title: 'Welcome', steps: [],
    lead: 'One program. Nothing needs to be installed before it.' },
  { id: 'folders', title: 'Folders', steps: ['folders'],
    lead: 'Where mandalia and your projects go on this computer. Each folder has a suggestion; change any you like.' },
  { id: 'preflight', title: 'System check', steps: ['preflight'], auto: true,
    lead: 'Checks only. Nothing is changed.' },
  { id: 'dependencies', title: 'Dependencies', steps: ['dependencies'], auto: true,
    lead: 'mandalia needs one thing on this computer: a container engine. Setup installs it if it is missing.' },
  { id: 'instance', title: 'Instance', steps: ['instance'],
    lead: 'How mandalia is named and reached. This step installs mandalia.' },
  { id: 'runtime', title: 'AI provider', steps: ['runtime'], optional: true, kind: 'runtime',
    lead: 'How agents sign in to a model. You can add this later.' },
  { id: 'forge', title: 'Code host', steps: ['forge'], optional: true, kind: 'forge',
    lead: 'Where projects and changes live. Local needs nothing.' },
  { id: 'options', title: 'Options', steps: ['runners', 'look'],
    lead: 'The defaults are fine.' },
  { id: 'project', title: 'First project', steps: ['project'], optional: true,
    lead: 'Optional. You can add one at any time.' },
  { id: 'finish', title: 'Finish', steps: ['prove'], auto: true,
    lead: 'Checking that everything setup did is in place.' },
];

const VERDICTS = {
  pass: 'Passed', info: 'Note', warn: 'Check this', fail: 'Failed', not_available: 'Not available',
};

let S = null;          // the latest view from the setup program
let page = 0;
let busy = false;
let ended = false;
const reviewed = new Set();
const draft = { acceptEngine: false, runtime: {}, forge: {}, folders: null };

const $ = (id) => document.getElementById(id);

function h(tag, attrs, ...kids) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === false || value === null || value === undefined) continue;
    if (key === 'class') el.className = value;
    else if (key === 'text') el.textContent = value;
    else if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else if (value === true) el.setAttribute(key, '');
    else el.setAttribute(key, value);
  }
  for (const kid of kids.flat()) {
    if (kid !== null && kid !== undefined && kid !== false) el.append(kid);
  }
  return el;
}

async function api(path, body) {
  const options = body === undefined ? {} : {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  };
  let response;
  try {
    response = await fetch(path, options);
  } catch (error) {
    throw new Error('The setup program is not answering. If its window was closed, start setup again.');
  }
  let data = {};
  try { data = await response.json(); } catch (error) { /* not JSON: the status says enough */ }
  if (!response.ok) throw new Error(data.error || 'Setup could not do that.');
  return data;
}

async function refresh() { S = await api('/api/state'); }

const step = (id) => S.state.steps.find((s) => s.id === id);
const current = () => PAGES[page];

function pageState(p) {
  if (!p.steps.length) return 'pending';
  const statuses = p.steps.map((id) => step(id).status);
  if (statuses.includes('failed')) return 'failed';
  if (statuses.every((s) => s === 'skipped')) return 'skipped';
  if (statuses.every((s) => s === 'done' || s === 'skipped')) return 'done';
  return 'pending';
}

function setAlert(text) {
  $('alert').textContent = text;
  $('alert').hidden = !text;
}

function setStatus(text) { $('status').textContent = text; }

// ------------------------------------------------------------ running work

async function waitForJob() {
  for (;;) {
    await refresh();
    renderLive();
    if (!S.job.running) return;
    await new Promise((resolve) => setTimeout(resolve, 700));
  }
}

async function runSteps(ids) {
  for (const id of ids) {
    await api('/api/run', { step: id });
    await waitForJob();
    if (step(id).status === 'failed') return false;
  }
  return true;
}

async function work(label, task) {
  if (busy || ended) return;
  busy = true;
  setAlert('');
  setStatus(label);
  for (const id of ['next', 'back', 'skip']) $(id).disabled = true;
  // A task may answer with the page to show next.
  let then;
  try {
    then = await task();
  } catch (error) {
    setAlert(error.message);
  }
  if (!ended) {
    try { await refresh(); } catch (error) { setAlert(error.message); }
  }
  busy = false;
  setStatus('');
  render();
  if (typeof then === 'number') go(then);
}

function go(index) {
  page = Math.max(0, Math.min(PAGES.length - 1, index));
  setAlert('');
  render();
  $('title').focus();
  const p = current();
  if (p.auto && (pageState(p) !== 'done' || p.id === 'finish')) {
    work('Checking', async () => { await runSteps(p.steps); });
  }
}

// ------------------------------------------------------------ page parts

function checksList(ids) {
  const items = ids.flatMap((id) => step(id).checks);
  if (!items.length) return null;
  return h('ul', { class: 'checks' }, items.map((check) => h('li', {},
    h('span', { class: 'name', text: check.title }),
    h('span', { class: `pill ${check.verdict}`, text: VERDICTS[check.verdict] || check.verdict }),
    h('span', { class: 'detail', text: check.detail }),
    check.fix ? h('span', { class: 'fix', text: check.fix }) : null,
  )));
}

function field(id, label, attrs, hint) {
  return h('div', { class: 'field' },
    h('label', { for: id, text: label }),
    h('input', { id, ...attrs, 'aria-describedby': hint ? `${id}-hint` : null }),
    hint ? h('p', { class: 'hint', id: `${id}-hint`, text: hint }) : null);
}

function choiceField(id, label, current, choices) {
  return h('div', { class: 'field' },
    h('label', { for: id, text: label }),
    h('select', { id }, choices.map(([value, text]) =>
      h('option', { value, text, selected: value === current }))));
}

function tick(id, label, checked, onchange) {
  return h('div', { class: 'check-row' },
    h('input', { type: 'checkbox', id, checked, onchange }),
    h('label', { for: id, text: label }));
}

function logBox() {
  const lines = S.job.log;
  if (!lines.length && !S.job.error) return null;
  const text = lines.concat(S.job.error ? [S.job.error] : []).join('\n');
  return h('pre', { class: 'log', id: 'log', 'aria-label': 'Progress', tabindex: '0', text });
}

function probeSentence(probe) {
  if (!probe) return '';
  if (probe.result !== 'proven') return probe.reason;
  let text = 'Accepted by the provider';
  if (probe.identity) text += ` as ${probe.identity}`;
  if (probe.reach && probe.reach.length) text += `. Can use ${probe.reach.length} models, including ${probe.reach.slice(0, 3).join(', ')}`;
  if (probe.note) text += `. ${probe.note}`;
  return `${text}.`;
}

// ------------------------------------------------------------ pages

const bodies = {
  welcome() {
    return [
      h('p', { text: 'Setup will:' }),
      h('ol', { class: 'plan' },
        h('li', { text: 'Check this computer. That changes nothing.' }),
        h('li', { text: 'Install a container engine if none is found. That needs administrator rights and may need one restart. Setup shows each action before it runs, and carries on by itself after a restart.' }),
        h('li', { text: 'Ask where mandalia and your projects should go. Every folder has a suggestion.' }),
        h('li', { text: 'Put mandalia in the folder you chose and add that folder to your PATH.' }),
        h('li', {}, 'Create your instance in ', h('code', { text: S.instance_dir }), ': its configuration and its credential store.'),
        h('li', { text: 'Test each credential you enter with its provider before storing it.' })),
      h('h2', { text: 'What this version cannot do yet' }),
      h('p', { text: 'The mandalia kernel, the part that runs agents and merges their work, has not been built. Setup prepares everything the kernel will need and says plainly where it stops.' }),
      h('p', { class: 'hint', text: 'Everything setup makes is recorded. Running mandalia uninstall removes it and lists each credential to revoke.' }),
    ];
  },

  folders() {
    const d = folderDraft();
    const parts = [h('h2', { text: 'Application' })];
    if (S.installed) {
      parts.push(h('p', {}, 'mandalia is installed in ', h('code', { text: S.install_dir }), '.'));
      parts.push(h('p', { class: 'hint', text: 'To move it, uninstall it, then run setup again and choose the new folder. Your instance and its credentials are kept.' }));
    } else {
      parts.push(pathField('folder-install', 'Install mandalia in', d.install,
        'Setup puts mandalia in a folder named mandalia inside the folder you choose.',
        (value) => { d.install = value; $('install-target').textContent = installTarget(value); },
        () => chooseFolder('Where should mandalia be installed?', d.install, (path) => { d.install = path; })));
      parts.push(h('p', { class: 'hint' }, 'It will be installed in ', h('code', { id: 'install-target', text: installTarget(d.install) }), '.'));
    }
    parts.push(h('h2', { text: 'New projects' }));
    parts.push(pathField('folder-projects', 'Put new projects in', d.projects,
      'One folder for each project, so you can open them with any editor.',
      (value) => { d.projects = value; },
      () => chooseFolder('Where should new projects go?', d.projects, (path) => { d.projects = path; })));
    parts.push(h('h2', { text: 'Projects you already have' }));
    parts.push(h('p', { class: 'hint', text: 'Optional. Add the folder of each project you want mandalia to work on. Setup notes where each one is and changes nothing in it.' }));
    if (d.repositories.length) {
      parts.push(h('ul', { class: 'folder-rows' }, d.repositories.map((path, index) => h('li', {},
        h('code', { text: path }),
        h('button', { type: 'button', class: 'quiet', text: 'Remove', 'aria-label': `Remove ${path}`,
          onclick: () => { d.repositories.splice(index, 1); render(); $('add-project').focus(); } })))));
    }
    parts.push(h('button', { type: 'button', id: 'add-project', text: 'Add a project folder',
      onclick: () => chooseFolder('Which folder holds the project?', d.repositories[d.repositories.length - 1] || d.projects, (path) => {
        if (!d.repositories.includes(path)) d.repositories.push(path);
      }) }));
    if (step('folders').status !== 'pending') {
      parts.push(h('h2', { text: 'Result' }));
      parts.push(checksList(['folders']));
    }
    return parts;
  },

  preflight() { return [checksList(['preflight'])]; },

  dependencies() {
    const dep = S.state.dependency;
    const parts = [checksList(['dependencies'])];
    if (dep && dep.plan.length && pageState(current()) !== 'done') {
      parts.push(h('h2', { text: dep.state === 'stopped' ? `Start ${dep.name}` : `Install ${dep.name}` }));
      parts.push(h('p', { text: 'Setup will do this, in this order:' }));
      parts.push(h('ol', { class: 'plan' }, dep.plan_text.map((text) => h('li', { text }))));
      if (dep.needs_terms) {
        parts.push(h('p', {}, `${dep.licence_note} `,
          h('a', { href: dep.licence_url, target: '_blank', rel: 'noopener noreferrer', text: `Read the ${dep.name} licence` }), '.'));
        parts.push(tick('accept-engine', `I have read and accept the ${dep.name} licence.`, draft.acceptEngine,
          (event) => { draft.acceptEngine = event.target.checked; }));
      }
      parts.push(h('p', { class: 'hint', text: `Installed ${dep.name} yourself in the meantime? ` },
        h('button', { type: 'button', class: 'quiet', text: 'Check again',
          onclick: () => work('Checking', async () => { await runSteps(['dependencies']); }) })));
    }
    parts.push(logBox());
    return parts;
  },

  instance() {
    const a = S.state.answers.instance;
    const port = a.listen.split(':').pop();
    return [
      h('p', {}, 'mandalia will be in ', h('code', { text: S.install_dir }), ', and new projects in ', h('code', { text: S.projects_dir }), '. To change either, go back to the Folders page before installing.'),
      field('instance-name', 'Instance name', { type: 'text', value: a.name, autocomplete: 'off', spellcheck: 'false' },
        'Lower-case letters, digits and hyphens. It names the instance folder.'),
      field('instance-port', 'Port', { type: 'number', value: port, min: '1024', max: '65535' },
        'mandalia will listen on this machine only (127.0.0.1).'),
      field('instance-parallel', 'Agent steps at once', { type: 'number', value: String(a.parallel_steps), min: '1', max: '16' }),
      tick('instance-login', 'Start mandalia when I sign in', a.start_at_login, null),
      reviewed.has('instance') ? h('h2', { text: 'Result' }) : null,
      reviewed.has('instance') ? checksList(['instance']) : null,
    ];
  },

  runtime() { return credentialPage('runtime'); },
  forge() { return credentialPage('forge'); },

  options() {
    const a = S.state.answers;
    return [
      field('runner-capacity', 'Built-in runner capacity', { type: 'number', value: String(a.runner.capacity), min: '1', max: '64' },
        'How much work the runner on this machine takes on at once, in weight units.'),
      h('h3', { text: 'Make it yours' }),
      field('look-name', 'What should mandalia call you?', { type: 'text', value: a.look.name, maxlength: '40', autocomplete: 'off' },
        'Used only to greet you. Kept on this computer, in your own settings file. You can leave it empty.'),
      choiceField('look-colours', 'Colours', a.look.colours, [
        ['pink-and-cream', 'Pink and cream'], ['gold-and-rose', 'Gold and rose'],
        ['strawberries-and-cream', 'Strawberries and cream'], ['sage-and-cream', 'Sage and cream'],
        ['plum-and-blush', 'Plum and blush'], ['linen-and-ink', 'Linen and ink']]),
      choiceField('look-light', 'Light', a.look.light, [
        ['system', 'Follow my computer'], ['day', 'By day'], ['lamplight', 'By lamplight']]),
      choiceField('look-typefaces', 'Typefaces', a.look.typefaces, [
        ['averia', 'Soft and bookish'], ['alegreya', 'Calligraphic'], ['clear', 'Clearest to read'],
        ['round', 'Round and friendly'], ['system', "My computer's own"]]),
      choiceField('look-text-size', 'Size of the words', a.look.text_size, [
        ['small', 'Small'], ['regular', 'Regular'], ['large', 'Large'], ['largest', 'Largest']]),
    ];
  },

  project() {
    return [
      field('project-url', 'Repository address', { type: 'text', value: S.state.answers.project.url, placeholder: 'https://github.com/me/my-app.git', autocomplete: 'off', spellcheck: 'false' },
        'A project that lives on a code host. Noted in the configuration; it is added to the kernel when there is one. Projects already on this computer are added on the Folders page.'),
    ];
  },

  finish() {
    const parts = [checksList(['prove'])];
    if (S.credentials.length) {
      parts.push(h('h2', { text: 'Credentials stored' }));
      parts.push(h('ul', { class: 'plan' }, S.credentials.map((c) => h('li', {},
        h('code', { text: c.name }), ` (fingerprint ${c.fingerprint}). To revoke: ${c.revoke_hint}`))));
    }
    if (pageState(current()) === 'done') {
      parts.push(h('h2', { text: 'Next' }));
      parts.push(h('ul', { class: 'plan' },
        h('li', {}, 'The report is in ', h('code', { text: S.report_path }), '.'),
        h('li', {}, 'In a new terminal, ', h('code', { text: 'mandalia doctor' }), ' checks this install again.'),
        h('li', {}, h('code', { text: 'mandalia uninstall' }), ' removes everything setup installed.')));
    }
    return parts;
  },
};

function credentialPage(kind) {
  const all = S.options.filter((o) => o.kind === kind);
  const options = all.filter((o) => o.mode !== 'none');
  const accounts = kind === 'runtime' ? S.state.answers.runtime_account : S.state.answers.forge;
  const d = draft[kind];
  const chosen = options.find((o) => o.id === d.option) || null;
  const parts = [];

  for (const option of all.filter((o) => o.mode === 'none')) {
    parts.push(h('div', { class: 'card' },
      h('strong', { text: option.label }),
      h('p', { class: 'hint', text: option.summary })));
  }

  for (const account of accounts) {
    const option = S.options.find((o) => o.id === account.option);
    const stored = S.credentials.find((c) => c.kind === kind && c.account === account.id);
    parts.push(h('div', { class: 'card' },
      h('div', { class: 'row' },
        h('strong', { text: `${option ? option.label : account.option} (${account.id})` }),
        h('button', { type: 'button', class: 'quiet', text: 'Remove',
          'aria-label': `Remove ${account.id}`,
          onclick: () => work('Removing', async () => { await api('/api/credential/remove', { kind, account: account.id }); }) })),
      h('p', { class: 'hint', text: option && !secretOf(option)
        ? 'You sign in after setup, in mandalia itself.'
        : stored
          ? `${probeSentence(stored.last_probe)} Fingerprint ${stored.fingerprint}.`
          : 'Its credential is not in the store. Remove it and add it again.' })));
  }

  parts.push(h('h2', { text: kind === 'runtime' ? 'Add a provider' : 'Add a code host' }));
  parts.push(h('fieldset', {},
    h('legend', { class: 'sr', text: 'Choose one' }),
    options.map((o) => h('div', { class: 'choice' },
      h('input', { type: 'radio', name: `${kind}-option`, id: `opt-${o.id}`, checked: chosen === o,
        onchange: () => { d.option = o.id; d.accept = false; render(); $(`opt-${o.id}`).focus(); } }),
      h('div', {},
        h('label', { for: `opt-${o.id}`, text: o.recommended ? `${o.label} (recommended)` : o.label }),
        h('p', { class: 'hint', text: o.summary }))))));

  if (chosen && chosen.not_yet) {
    parts.push(h('p', { text: chosen.not_yet }));
  } else if (chosen) {
    const secret = secretOf(chosen);
    if (chosen.how_to) parts.push(h('p', { text: chosen.how_to }));
    if (chosen.terms) {
      if (chosen.terms.note) parts.push(h('p', { text: chosen.terms.note }));
      parts.push(h('p', { class: 'hint' }, 'The terms: ', h('code', { text: chosen.terms.link })));
      if (chosen.terms.note) {
        parts.push(tick(`${kind}-accept`, 'I understand, and this is my decision.', !!d.accept,
          (event) => { d.accept = event.target.checked; }));
      }
    }
    parts.push(field(`${kind}-account`, 'Name for this account',
      { type: 'text', value: d.account || (kind === 'runtime' ? 'main' : chosen.adapter), autocomplete: 'off', spellcheck: 'false',
        oninput: (event) => { d.account = event.target.value; } },
      'Lower-case letters, digits and hyphens.'));
    if (secret) {
      parts.push(field(`${kind}-secret`, secret.label,
        { type: 'password', autocomplete: 'off', spellcheck: 'false' },
        'Sent only to the setup program on this computer, which tests it with the provider. It is never shown again.'));
    }
    parts.push(h('button', { type: 'button', text: secret ? 'Test and save' : 'Add', onclick: () => saveCredential(kind, chosen) }));
  }
  for (const note of S.notes.filter((n) => n.kind === kind)) parts.push(h('p', { class: 'hint', text: note.text }));
  return parts;
}

// The one value a person pastes, or nothing where the program signs in itself.
function secretOf(option) {
  return option.login.kind === 'secret' ? option.login.fields[0] : null;
}

function saveCredential(kind, option) {
  const secret = secretOf(option);
  const secretField = secret && $(`${kind}-secret`);
  // Asked before the field is read, so a pasted value is not lost over a tick box.
  if (option.terms && option.terms.note && !draft[kind].accept) {
    setAlert('Read the note for this option and accept it first.');
    return;
  }
  const value = secret ? secretField.value : '';
  const account = $(`${kind}-account`).value.trim();
  if (secret) secretField.value = '';
  if (secret && !value.trim()) { setAlert(`Enter the ${secret.label.toLowerCase()} first.`); secretField.focus(); return; }
  work(secret ? 'Testing with the provider' : 'Adding the account', async () => {
    const result = await api('/api/credential', {
      kind, account, option: option.id, accept_terms: !!draft[kind].accept, value,
    });
    if (!result.stored) throw new Error(result.message);
    draft[kind] = {};
  });
}

// ------------------------------------------------------------ folders

// What the person has typed or chosen on the Folders page, kept while they
// move between pages.
function folderDraft() {
  if (!draft.folders) {
    const f = S.state.answers.folders;
    draft.folders = {
      install: f.install || S.default_install,
      projects: f.projects || S.default_projects,
      repositories: f.repositories.slice(),
    };
  }
  return draft.folders;
}

const separator = () => (S.os === 'windows' ? '\\' : '/');
const trimFolder = (text) => {
  const trimmed = text.trim().replace(/[\\/]+$/, '');
  // A bare drive such as C: keeps its slash.
  return /^[A-Za-z]:$/.test(trimmed) || trimmed === '' ? trimmed + separator() : trimmed;
};
const sameFolder = (a, b) => (S.os === 'windows'
  ? trimFolder(a).toLowerCase() === trimFolder(b).toLowerCase()
  : trimFolder(a) === trimFolder(b));

// The folder mandalia ends up in: the chosen one if it is already named
// mandalia, else a folder of that name inside it. The setup program decides;
// this only shows the same answer while the person types.
function installTarget(text) {
  const folder = trimFolder(text);
  const last = folder.split(/[\\/]/).pop().toLowerCase();
  if (last === 'mandalia') return folder;
  return folder.endsWith(separator()) ? `${folder}mandalia` : `${folder}${separator()}mandalia`;
}

function pathField(id, label, value, hint, oninput, onbrowse) {
  return h('div', { class: 'field' },
    h('label', { for: id, text: label }),
    h('div', { class: 'path-row' },
      h('input', { id, type: 'text', value, autocomplete: 'off', spellcheck: 'false',
        'aria-describedby': `${id}-hint`, oninput: (event) => oninput(event.target.value) }),
      h('button', { type: 'button', text: 'Browse', 'aria-label': `Browse for: ${label}`, onclick: onbrowse })),
    h('p', { class: 'hint', id: `${id}-hint`, text: hint }));
}

let choosing = null;   // the folder chooser while it is open

async function showFolder(path) {
  let listing;
  try {
    listing = await api('/api/folders', { path });
  } catch (error) {
    $('chooser-note').textContent = error.message;
    return;
  }
  choosing.path = listing.path;
  $('chooser-path').textContent = listing.path;
  $('chooser-note').textContent = listing.note
    || (listing.more ? 'This folder holds more folders than the list shows. Type the folder on the page instead.' : '');
  $('chooser-places').replaceChildren(...listing.places.map((place) => h('button',
    { type: 'button', class: 'quiet', text: place.label, onclick: () => showFolder(place.path) })));
  const rows = [];
  if (listing.parent) {
    rows.push(h('li', {}, h('button', { type: 'button', text: '\u2191 Up one folder',
      'aria-label': `Up one folder, to ${listing.parent}`, onclick: () => showFolder(listing.parent) })));
  }
  for (const name of listing.folders) {
    const inside = listing.path.endsWith('/') || listing.path.endsWith('\\')
      ? `${listing.path}${name}` : `${listing.path}${separator()}${name}`;
    rows.push(h('li', {}, h('button', { type: 'button', text: name,
      'aria-label': `Open ${name}`, onclick: () => showFolder(inside) })));
  }
  if (!listing.folders.length) rows.push(h('li', { class: 'empty', text: 'No folders inside this one.' }));
  $('chooser-list').replaceChildren(...rows);
  $('chooser-list').scrollTop = 0;
}

// Opens the chooser at `start` and gives the chosen folder to `done`.
function chooseFolder(title, start, done) {
  if (busy || ended) return;
  const opener = document.activeElement;
  choosing = { path: '', done, opener };
  $('chooser-title').textContent = title;
  $('chooser-list').replaceChildren();
  $('chooser').showModal();
  $('chooser-path').focus();
  showFolder(start || '');
}

function closeChooser(chosen) {
  const was = choosing;
  choosing = null;
  $('chooser').close();
  if (!was) return;
  if (chosen && was.path) {
    was.done(was.path);
    setAlert('');
    render();
  }
  const back = was.opener && was.opener.id ? $(was.opener.id) : null;
  if (back) back.focus();
}

// ------------------------------------------------------------ answers

function collect() {
  const answers = JSON.parse(JSON.stringify(S.state.answers));
  const value = (id) => $(id).value.trim();
  switch (current().id) {
    case 'folders': {
      const d = folderDraft();
      if (!S.installed) answers.folders.install = sameFolder(d.install, S.default_install) ? '' : trimFolder(d.install);
      answers.folders.projects = sameFolder(d.projects, S.default_projects) ? '' : trimFolder(d.projects);
      answers.folders.repositories = d.repositories.slice();
      break;
    }
    case 'instance':
      answers.instance.name = value('instance-name');
      answers.instance.listen = `127.0.0.1:${value('instance-port')}`;
      answers.instance.parallel_steps = Number(value('instance-parallel'));
      answers.instance.start_at_login = $('instance-login').checked;
      break;
    case 'options':
      answers.runner.capacity = Number(value('runner-capacity'));
      answers.look.name = value('look-name');
      answers.look.colours = value('look-colours');
      answers.look.light = value('look-light');
      answers.look.typefaces = value('look-typefaces');
      answers.look.text_size = value('look-text-size');
      break;
    case 'project':
      answers.project.url = value('project-url');
      break;
    default:
  }
  return answers;
}

async function saveAndRun() {
  const p = current();
  await api('/api/answers', collect());
  return runSteps(p.steps);
}

// ------------------------------------------------------------ buttons

function nextLabel() {
  const p = current();
  const state = pageState(p);
  const dep = S.state.dependency;
  if (p.id === 'welcome') return 'Start';
  if (p.id === 'finish') return state === 'done' ? 'Close setup' : 'Check again';
  if (p.id === 'dependencies' && state !== 'done' && dep && dep.plan.length) {
    return dep.state === 'stopped' ? `Start ${dep.name}` : `Install ${dep.name}`;
  }
  if (p.auto) return state === 'done' ? 'Continue' : 'Check again';
  if (p.id === 'instance' && !reviewed.has('instance')) return 'Install mandalia';
  return 'Continue';
}

function onNext() {
  const p = current();
  const state = pageState(p);
  const dep = S.state.dependency;
  switch (p.id) {
    case 'welcome':
      return go(page + 1);
    case 'preflight':
      return state === 'done' ? go(page + 1) : work('Checking', async () => { await runSteps(p.steps); });
    case 'dependencies':
      if (state === 'done') return go(page + 1);
      if (!dep || !dep.plan.length) return work('Checking', async () => { await runSteps(p.steps); });
      if (dep.needs_terms && !draft.acceptEngine) {
        setAlert(`Tick the box to accept the ${dep.name} licence first. Or install it yourself and press Check again.`);
        return $('accept-engine').focus();
      }
      return work('Working. Watch for a prompt from Windows.', async () => {
        await api('/api/install', { accept_terms: draft.acceptEngine });
        await waitForJob();
        if (S.job.error) throw new Error(S.job.error);
      });
    case 'instance': {
      const changed = JSON.stringify(collect()) !== JSON.stringify(S.state.answers);
      if (state === 'done' && reviewed.has('instance') && !changed) return go(page + 1);
      return work('Installing', async () => { await saveAndRun(); reviewed.add('instance'); });
    }
    case 'runtime':
    case 'forge':
      return work('Checking', async () => ((await runSteps(p.steps)) ? page + 1 : undefined));
    case 'folders':
      return work('Checking the folders', async () => ((await saveAndRun()) ? page + 1 : undefined));
    case 'options':
    case 'project':
      return work('Saving', async () => ((await saveAndRun()) ? page + 1 : undefined));
    case 'finish':
      if (state !== 'done') return work('Checking', async () => { await runSteps(p.steps); });
      return work('Closing', async () => { await api('/api/finish', {}); ended = true; });
    default:
      return undefined;
  }
}

function onSkip() {
  const p = current();
  work('Skipping', async () => {
    for (const id of p.steps) await api('/api/skip', { step: id });
    return page + 1;
  });
}

// ------------------------------------------------------------ rendering

const MARKS = { done: '\u2713', failed: '!', skipped: '\u2013', pending: '\u2022' };
const STATE_WORDS = { done: 'done', failed: 'needs attention', skipped: 'skipped', pending: 'not done yet' };

function renderNav() {
  $('nav').replaceChildren(...PAGES.map((p, index) => {
    const state = pageState(p);
    return h('li', { class: state, 'aria-current': index === page ? 'step' : null },
      h('span', { class: 'mark', 'aria-hidden': 'true', text: MARKS[state] }),
      h('span', { text: p.title }),
      p.steps.length ? h('span', { class: 'sr', text: `, ${STATE_WORDS[state]}` }) : null);
  }));
}

function renderChanges() {
  const items = S.changes.length ? S.changes : ['Nothing yet.'];
  $('changes').replaceChildren(...items.map((text) => h('li', { text })));
}

/// Refreshes what changes while a step runs, without rebuilding a form.
function renderLive() {
  renderNav();
  renderChanges();
  const p = current();
  if (p.auto) $('body').replaceChildren(...bodies[p.id]().filter(Boolean));
  const log = $('log');
  if (log) log.scrollTop = log.scrollHeight;
}

function render() {
  const p = current();
  document.title = `${p.title} - mandalia setup`;
  $('version').textContent = `version ${S.version}`;
  $('banner').hidden = !S.sandbox;
  $('banner').textContent = S.sandbox
    ? 'Test root. Everything is written inside the test folder, and nothing is installed on this computer.'
    : '';
  renderNav();
  renderChanges();
  if (ended) {
    $('title').textContent = 'Setup has ended';
    $('lead').textContent = 'You can close this window.';
    $('body').replaceChildren(h('p', {}, 'The report is in ', h('code', { text: S.report_path }), '.'));
    for (const id of ['next', 'back', 'skip']) $(id).hidden = true;
    return;
  }
  $('title').textContent = p.title;
  $('lead').textContent = p.lead;
  $('body').replaceChildren(...bodies[p.id]().filter(Boolean));
  $('next').textContent = nextLabel();
  $('next').disabled = busy;
  $('back').disabled = busy;
  $('back').hidden = page === 0;
  $('skip').disabled = busy;
  $('skip').hidden = !(p.optional && pageState(p) === 'pending');
}

function firstOpenPage() {
  if (S.state.steps.every((s) => s.status === 'pending')) return 0;
  const index = PAGES.findIndex((p) => p.steps.length && !['done', 'skipped'].includes(pageState(p)));
  return index === -1 ? PAGES.length - 1 : index;
}

async function start() {
  $('next').addEventListener('click', onNext);
  $('back').addEventListener('click', () => { if (!busy) go(page - 1); });
  $('skip').addEventListener('click', onSkip);
  $('chooser-ok').addEventListener('click', () => closeChooser(true));
  $('chooser-cancel').addEventListener('click', () => closeChooser(false));
  // Escape closes the chooser without choosing.
  $('chooser').addEventListener('cancel', (event) => { event.preventDefault(); closeChooser(false); });
  try {
    await refresh();
  } catch (error) {
    setAlert(error.message);
    return;
  }
  go(firstOpenPage());
}

start();
