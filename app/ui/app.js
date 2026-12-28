'use strict';

const TEXTS = {
  es: {
    title: 'Esto es lo que hay en tu equipo',
    lede: 'Antes de proponerte nada, comprobamos si ya tienes WSL y qué entornos hay.',
    readOnly: 'Esta versión consulta el equipo y puede copiar todos los entornos en la unidad que elijas. No instala ni borra nada.',
    distros: 'Entornos de Linux',
    again: 'Comprobar de nuevo',
    busy: 'Comprobando tu equipo…',
    failed: 'No se pudo comprobar el equipo. Vuelve a intentarlo.',
    windowsUnknown: 'No se pudo leer la versión de Windows',
    wslAbsent: 'No está instalado',
    wslUnknown: 'No se pudo comprobar, o es una versión demasiado antigua',
    version: (v) => `Instalado, versión ${v}`,
    versionUnknown: 'Instalado, versión desconocida',
    build: (b) => `compilación ${b}`,
    isDefault: 'Predeterminado',
    states: { Running: 'En marcha', Stopped: 'Detenido' },
    nextNoWsl: 'Para trabajar con Linux habrá que instalar WSL y crear un entorno.',
    nextEmpty: 'WSL está listo, pero todavía no hay ningún entorno. Podrás crear uno.',
    nextSome: 'Podrás completar uno de estos entornos o crear otro sin tocar los que ya tienes.',
    nextUnknown: 'No se pudieron leer los entornos, así que no se propone ningún cambio.',
    backupTitle: 'Respaldar todos los entornos',
    backupOpen: 'Preparar la copia',
    backupBack: 'Volver',
    driveLegend: 'Elige la unidad donde guardar la copia',
    driveFree: (bytes) => `${bytes} libres`,
    recommended: 'Recomendada',
    holdsDistros: 'Aquí están tus entornos',
    drivesUnknown: 'No se pudo leer en qué unidad están tus entornos, así que ninguna va marcada como recomendada. Elige la que prefieras.',
    planning: 'Preparando la copia… Puede tardar unos dos minutos.',
    planningCancel: 'Cancelar la preparación',
    between: 'Preparando el siguiente paso…',
    previewTitle: 'Esto es lo que hará la copia:',
    folder: 'Carpeta nueva',
    resultFolder: 'Carpeta',
    freeSpace: 'Espacio libre en la unidad',
    distroSize: (bytes) => `ocupará unos ${bytes}`,
    stoppedWarning: 'Todos los entornos se detendrán y el trabajo sin guardar se perderá.',
    notImportedWarning: 'Cada copia se comprueba, pero eso no garantiza que se pueda restaurar.',
    privacyWarning: 'Quien pueda leer esa carpeta podrá leer todos los archivos de las copias, incluidas tus claves.',
    aclAlways: 'Las copias que hace Windows no guardan los «permisos extra» (ACL) que algunas carpetas tienen: permisos añadidos además de los normales. Los archivos, sus dueños y los permisos normales sí se conservan.',
    aclLogs: (n) =>
      n === 1
        ? 'tiene 1 permiso extra (ACL), solo en los registros del sistema; la copia no lo guarda.'
        : `tiene ${n} permisos extra (ACL), solo en los registros del sistema; la copia no los guarda.`,
    aclElsewhere: (n) =>
      n === 1
        ? 'tiene 1 permiso extra (ACL) fuera de los registros del sistema, y la copia no lo guarda.'
        : `tiene ${n} permisos extra (ACL) fuera de los registros del sistema, y la copia no los guarda.`,
    aclUnknown: () => 'no se pudo comprobar si tiene permisos extra (ACL).',
    confirmSave: 'He guardado mi trabajo',
    backupStart: 'Empezar la copia',
    exporting: (name) => `Copiando ${name}…`,
    checking: (name) => `Comprobando la copia de ${name}…`,
    written: (bytes, total) => `${bytes} de unos ${total} (total estimado)`,
    backupCancel: 'Cancelar la copia',
    closeWarning: 'Cancela la copia antes de cerrar la ventana.',
    resultDone: 'La copia terminó bien.',
    resultCancelled: 'La copia se canceló.',
    resultFailed: 'La copia no terminó.',
    resultCopied: 'Copiados:',
    resultMissing: 'Sin copia:',
    cleanupFailed: 'No se pudo borrar un archivo parcial:',
    problemOf: (distro) => `Problema con ${distro}:`,
    wslSaid: (text) => `WSL respondió: ${text}`,
    elapsed: (s) => (s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`),
  },
  en: {
    title: 'This is what your computer has',
    lede: 'Before suggesting anything, we check whether you already have WSL and which environments exist.',
    readOnly: 'This version looks at the computer and can copy all the environments to the drive you choose. It does not install or delete anything.',
    distros: 'Linux environments',
    again: 'Check again',
    busy: 'Checking your computer…',
    failed: 'The computer could not be checked. Try again.',
    windowsUnknown: 'The Windows version could not be read',
    wslAbsent: 'Not installed',
    wslUnknown: 'It could not be checked, or the version is too old',
    version: (v) => `Installed, version ${v}`,
    versionUnknown: 'Installed, unknown version',
    build: (b) => `build ${b}`,
    isDefault: 'Default',
    states: { Running: 'Running', Stopped: 'Stopped' },
    nextNoWsl: 'To work with Linux, WSL has to be installed and an environment created.',
    nextEmpty: 'WSL is ready, but there are no environments yet. You will be able to create one.',
    nextSome: 'You will be able to complete one of these environments or create another without touching the ones you have.',
    nextUnknown: 'The environments could not be read, so no change is suggested.',
    backupTitle: 'Back up all environments',
    backupOpen: 'Prepare the backup',
    backupBack: 'Go back',
    driveLegend: 'Choose the drive to save the copy to',
    driveFree: (bytes) => `${bytes} free`,
    recommended: 'Recommended',
    holdsDistros: 'Your environments live here',
    drivesUnknown: 'The drive of your environments could not be read, so none is marked as recommended. Choose the one you prefer.',
    planning: 'Preparing the backup… It can take about two minutes.',
    planningCancel: 'Cancel the preparation',
    between: 'Preparing the next step…',
    previewTitle: 'This is what the backup will do:',
    folder: 'New folder',
    resultFolder: 'Folder',
    freeSpace: 'Free space on the drive',
    distroSize: (bytes) => `will take about ${bytes}`,
    stoppedWarning: 'Every environment will stop and unsaved work will be lost.',
    notImportedWarning: 'Each copy is checked, but that does not prove it can be restored.',
    privacyWarning: 'Anyone who can read that folder can read every file in the copies, keys included.',
    aclAlways: 'The copies Windows makes do not keep the extra permissions (ACLs) some folders carry: permissions added on top of the normal ones. File contents, owners and normal permissions are kept.',
    aclLogs: (n) =>
      n === 1
        ? 'has 1 extra permission (ACL), only in its system logs; the copy will not keep it.'
        : `has ${n} extra permissions (ACLs), only in its system logs; the copy will not keep them.`,
    aclElsewhere: (n) =>
      n === 1
        ? 'has 1 extra permission (ACL) outside the system logs, and the copy will not keep it.'
        : `has ${n} extra permissions (ACLs) outside the system logs, and the copy will not keep them.`,
    aclUnknown: () => 'it could not be checked whether it has extra permissions (ACLs).',
    confirmSave: 'I have saved my work',
    backupStart: 'Start the backup',
    exporting: (name) => `Copying ${name}…`,
    checking: (name) => `Checking the copy of ${name}…`,
    written: (bytes, total) => `${bytes} of about ${total} (estimated total)`,
    backupCancel: 'Cancel the backup',
    closeWarning: 'Cancel the backup before closing the window.',
    resultDone: 'The backup finished well.',
    resultCancelled: 'The backup was cancelled.',
    resultFailed: 'The backup did not finish.',
    resultCopied: 'Copied:',
    resultMissing: 'No copy:',
    cleanupFailed: 'A partial file could not be removed:',
    problemOf: (distro) => `Problem with ${distro}:`,
    wslSaid: (text) => `WSL answered: ${text}`,
    elapsed: (s) => (s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`),
  },
};

/** Plain words for every code the backup can answer with (V7): [Spanish, English]. */
const ERRORS = {
  'program-inside-wsl': ['Este programa está dentro de un entorno de Linux. Copia su carpeta a Windows antes de hacer la copia de seguridad.', 'This program is inside a Linux environment. Copy its folder to Windows before backing up.'],
  'refused': ['La petición no viene de esta página.', 'The request does not come from this page.'],
  'busy': ['Ya hay algo en marcha. Espera o cancela.', 'Something is already running. Wait or cancel.'],
  'no-preview': ['Primero elige una unidad y prepara la copia.', 'First choose a drive and prepare the backup.'],
  'no-drive': ['Esa unidad no está disponible.', 'That drive is not available.'],
  'confirm-missing': ['Marca la casilla para confirmar que guardaste tu trabajo.', 'Tick the box to confirm you saved your work.'],
  'authorization-stale': ['Lo que se iba a copiar cambió desde que lo preparaste. Prepáralo de nuevo.', 'What would be copied changed since you prepared it. Prepare it again.'],
  'internal-error': ['Algo falló dentro del programa. Vuelve a intentarlo.', 'Something failed inside the program. Try again.'],
  'no-connection': ['La página no pudo hablar con el programa. Vuelve a intentarlo.', 'The page could not talk to the program. Try again.'],
  'parent-missing': ['La carpeta elegida no tiene encima una carpeta que exista. Elige otra.', 'The chosen folder has no existing folder above it. Choose another.'],
  'inside-wsl': ['La copia no puede ejecutarse desde dentro de un entorno: detendría todos.', 'The backup cannot run from inside an environment: it would stop all of them.'],
  'destination-inside-wsl': ['La carpeta está dentro de un entorno de Linux. Elige una carpeta de Windows.', 'The folder is inside a Linux environment. Choose a Windows folder.'],
  'invalid-path': ['La carpeta debe ser una ruta absoluta de Windows.', 'The folder must be an absolute Windows path.'],
  'destination-exists': ['Esa carpeta ya existe. La copia necesita una carpeta nueva.', 'That folder already exists. The backup needs a new folder.'],
  'registry-unreadable': ['No se pudieron leer los entornos registrados.', 'The registered environments could not be read.'],
  'no-distros': ['No hay entornos que copiar.', 'There are no environments to copy.'],
  'bad-name': ['El nombre de un entorno no sirve para un archivo. Renómbralo primero.', 'An environment name cannot become a file name. Rename it first.'],
  'name-collision': ['Dos entornos tienen el mismo nombre. Renombra uno.', 'Two environments have the same name. Rename one.'],
  'disk-size-unknown': ['No se pudo medir el tamaño de un entorno.', 'The size of an environment could not be measured.'],
  'space-unknown': ['No se pudo saber el espacio libre de la unidad.', 'The free space of the drive could not be read.'],
  'not-enough-space': ['No hay espacio suficiente en la unidad.', 'There is not enough space on the drive.'],
  'distro-changed': ['Un entorno cambió mientras se copiaba. Se detuvo antes de tocarlo.', 'An environment changed while copying. It stopped before touching it.'],
  'target-exists': ['Ya existe un archivo donde iba la copia.', 'A file already exists where the copy would go.'],
  'export-failed': ['La copia de un entorno falló.', 'The copy of an environment failed.'],
  'tar-empty': ['La copia salió vacía. Inténtalo de nuevo.', 'The copy came out empty. Try again.'],
  'tar-truncated': ['La copia salió incompleta. Inténtalo de nuevo.', 'The copy came out incomplete. Try again.'],
  'tar-corrupt': ['La copia salió dañada. Inténtalo de nuevo.', 'The copy came out damaged. Try again.'],
  'tar-missing-etc': ['La copia no parece completa.', 'The copy does not look complete.'],
  'tar-missing': ['No se pudo leer la copia.', 'The copy could not be read.'],
  'tar-unreadable': ['No se pudo leer la copia.', 'The copy could not be read.'],
  'copy-unopenable': ['No se pudo asegurar la copia en el disco.', 'The copy could not be secured to disk.'],
  'copy-unsynced': ['No se pudo asegurar la copia en el disco.', 'The copy could not be secured to disk.'],
  'rename-failed': ['No se pudo terminar el archivo de la copia.', 'The copy file could not be finished.'],
  'manifest-unwritable': ['Las copias se hicieron, pero no se pudo escribir la lista final. Mira la carpeta.', 'The copies were made, but the final list could not be written. Check the folder.'],
};

const $ = (id) => document.getElementById(id);
let lang = navigator.language.toLowerCase().startsWith('es') ? 'es' : 'en';
let state = { kind: 'busy' };
let backup = null;
/** The code of the last refused request; it stays until the user tries something else. */
let refusal = null;
/** The phase the page last saw, so a stale refusal dies with its step. */
let phaseSeen = null;
/** What the backup part shows, so an unchanged state is not drawn again every second. */
let drawn = '';

const value = (probe) => (probe && probe.status === 'present' ? probe.value : null);

function windowsText(host, t) {
  if (!host) return t.windowsUnknown;
  // Windows 11 still calls itself "Windows 10" in the registry; its builds start at 22000.
  const name = parseInt(host.build, 10) >= 22000 ? host.product_name.replace('Windows 10', 'Windows 11') : host.product_name;
  return [name, host.display_version, t.build(host.build)].filter(Boolean).join(' · ');
}

function wslText(probe, t) {
  if (probe.status === 'absent') return t.wslAbsent;
  if (probe.status !== 'present') return t.wslUnknown;
  const version = value(probe.value.version);
  return version ? t.version(version) : t.versionUnknown;
}

function nextText(wsl, distros, t) {
  if (wsl.status === 'absent') return t.nextNoWsl;
  if (!distros) return t.nextUnknown;
  return distros.length ? t.nextSome : t.nextEmpty;
}

/** Names come from the computer: always text, never HTML. */
function distroItem(distro, t) {
  const item = document.createElement('li');
  const add = (tag, text, className) => {
    const node = document.createElement(tag);
    node.textContent = text;
    if (className) node.className = className;
    item.append(node);
  };
  add('strong', distro.name);
  if (distro.is_default) add('span', t.isDefault, 'default');
  add('span', t.states[distro.state] || distro.state);
  add('span', distro.version.replace('wsl', 'WSL '));
  return item;
}

function inventoryDistros() {
  if (!state || state.kind !== 'ready') return null;
  const { wsl } = state.inventory;
  return wsl.status === 'present' ? value(wsl.value.distros) : null;
}

function formatBytes(bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let unit = 0;
  while (bytes >= 1024 && unit < units.length - 1) { bytes /= 1024; unit += 1; }
  return `${bytes.toLocaleString(lang, { maximumFractionDigits: 1 })} ${units[unit]}`;
}

/** Plain words for a code, in the current language. */
function errorWords(code) {
  const entry = ERRORS[code];
  if (!entry) return null;
  return lang === 'es' ? entry[0] : entry[1];
}

function say(node, text) {
  // Writing the same text again would make a screen reader repeat it.
  if (node.textContent !== text) node.textContent = text;
  node.hidden = !text;
}

function render() {
  const t = TEXTS[lang];
  document.documentElement.lang = lang;
  document.querySelectorAll('[data-text]').forEach((node) => { node.textContent = t[node.dataset.text]; });
  document.querySelectorAll('[data-lang]').forEach((node) => {
    node.setAttribute('aria-pressed', String(node.dataset.lang === lang));
  });
  const ready = state.kind === 'ready';
  $('status').textContent = ready ? '' : t[state.kind];
  $('status').className = state.kind;
  $('again').hidden = state.kind === 'busy';
  $('facts').hidden = $('next').hidden = !ready;
  const distros = inventoryDistros();
  $('distros').hidden = !(ready && distros && distros.length);
  if (ready) {
    const { windows_host: host, wsl } = state.inventory;
    $('windows').textContent = windowsText(value(host), t);
    $('wsl').textContent = wslText(wsl, t);
    $('next').textContent = nextText(wsl, distros, t);
    $('list').replaceChildren(...(distros || []).map((distro) => distroItem(distro, t)));
  }
  renderBackup();
}

// --- The backup of every environment (T9, V2-V8) ------------------------------

function buildDrives() {
  const t = TEXTS[lang];
  const box = $('driveList');
  const before = box.querySelector('input:checked');
  const drives = backup.drives || [];
  // When some drive could not be read, no drive is presented as a safe recommendation (L40).
  const unknown = backup.drivesKnown === false;
  const kept = before && drives.some((drive) => drive.letter.startsWith(before.value)) ? before.value : null;
  const focused = box.contains(document.activeElement);
  box.replaceChildren();
  for (const drive of drives) {
    const label = document.createElement('label');
    label.className = 'drive';
    const input = document.createElement('input');
    input.type = 'radio';
    input.name = 'drive';
    input.value = drive.letter.replace(':', '');
    input.checked = kept ? input.value === kept : Boolean(drive.recommended);
    label.append(input, document.createTextNode(` ${drive.letter} — ${t.driveFree(formatBytes(drive.free))}`));
    const marks = [];
    if (drive.recommended && !unknown) marks.push(t.recommended);
    if (drive.holdsDistros) marks.push(t.holdsDistros);
    if (marks.length) {
      const span = document.createElement('span');
      span.className = 'mark';
      span.textContent = marks.join(' · ');
      label.append(span);
    }
    box.append(label);
  }
  if (focused) box.querySelector('input:checked')?.focus();
}

function renderBackup() {
  const t = TEXTS[lang];
  const distros = inventoryDistros();
  const phase = backup ? backup.phase : null;
  const busy = phase === 'planning' || phase === 'running';
  // A backup in progress is always shown, even while the computer is being checked again.
  $('backup').hidden = !backup || !(busy || (distros && distros.length));
  if ($('backup').hidden) return;
  const now = JSON.stringify([lang, backup, refusal]);
  if (now === drawn) return;
  drawn = now;
  const focused = $('backup').contains(document.activeElement) ? document.activeElement : null;
  const choosing = (phase === 'idle' || phase === 'error' || phase === 'finished') && !backup.blocked;
  $('backupOpen').hidden = $('drives').hidden = !choosing;
  if (choosing) buildDrives();
  say($('drivesUnknown'), choosing && backup.drivesKnown === false ? t.drivesUnknown : '');
  $('planning').hidden = phase !== 'planning';
  $('planningCancel').hidden = phase !== 'planning';
  $('preview').hidden = phase !== 'ready';
  $('run').hidden = phase !== 'running';
  $('result').hidden = phase !== 'finished';
  $('closeWarning').hidden = !backup.closeRequested;
  const code = (backup.blocked && backup.blocked.code) || refusal || (phase === 'error' && backup.error.code);
  say($('backupError'), code ? errorWords(code) || code : '');
  if (phase === 'ready') renderPreview(t);
  if (phase === 'running') renderRun(t);
  if (phase === 'finished') renderResult(t);
  // The control in use may have just disappeared: the keyboard goes on in the step that replaced it.
  // But if something already took the focus back (like the rebuilt drive list), it stays there.
  const active = document.activeElement;
  const kept = active && $('backup').contains(active) && active.getClientRects().length;
  if (focused && !focused.getClientRects().length && !kept) {
    const next = { planning: 'planning', ready: 'confirmSave', running: 'runStatus', finished: 'resultState' }[phase];
    (next ? $(next) : $('driveList').querySelector('input:checked'))?.focus();
  }
}

function renderPreview(t) {
  const preview = backup.preview;
  $('previewFolder').textContent = preview.folder;
  $('previewFree').textContent = formatBytes(preview.free);
  const warnings = $('previewWarnings');
  warnings.replaceChildren();
  for (const text of [t.stoppedWarning, t.notImportedWarning, t.privacyWarning, t.aclAlways]) {
    const item = document.createElement('li');
    item.textContent = text;
    warnings.append(item);
  }
  const list = $('previewDistros');
  list.replaceChildren();
  for (const distro of preview.distros) {
    const item = document.createElement('li');
    item.textContent = `${distro.name} — ${t.distroSize(formatBytes(distro.size))}`;
    list.append(item);
  }
  // What the search found for each environment before the tick (A4): a warning only when
  // there are ACLs outside the system logs, mild notes for the logs and the unknown ones.
  const acls = $('previewAcls');
  acls.replaceChildren();
  for (const distro of preview.distros) {
    const note = { logs: t.aclLogs, elsewhere: t.aclElsewhere, unknown: t.aclUnknown }[distro.acl];
    if (!note) continue;
    const item = document.createElement('li');
    item.textContent = `${distro.name}: ${note(distro.aclCount || 0)}`;
    if (distro.acl === 'elsewhere') item.className = 'warn';
    acls.append(item);
  }
  $('backupStart').disabled = !$('confirmSave').checked;
}

function renderRun(t) {
  const progress = backup.progress;
  const stage = progress.stage === 'checking' ? t.checking : t.exporting;
  const name = progress.current || '';
  say($('runStatus'), name ? stage(name) : t.between);
  say($('runBytes'), name ? t.written(formatBytes(progress.bytes), formatBytes(progress.expected)) : '');
  // The elapsed time is a plain paragraph, not an aria-live one: it changes every second and a
  // screen reader must not repeat it (V9a).
  $('runElapsed').textContent = t.elapsed(backup.elapsed || 0);
  const copied = $('runCopied');
  copied.replaceChildren();
  for (const name of progress.copied) {
    const item = document.createElement('li');
    item.textContent = name;
    copied.append(item);
  }
}

function renderResult(t) {
  const result = backup.result;
  say($('resultState'), { done: t.resultDone, cancelled: t.resultCancelled }[result.state] || t.resultFailed);
  // A run that left nothing behind also removed its folder.
  const left = result.copied.length || result.cleanupFailed.length;
  say($('resultFolder'), left ? `${t.resultFolder}: ${result.folder}` : '');
  // The final value of the elapsed time, kept by the program when the run ended (V9a).
  $('resultElapsed').textContent = t.elapsed(backup.elapsed || 0);
  const copied = $('resultCopied');
  copied.replaceChildren();
  const addList = (ul, title, names) => {
    ul.replaceChildren();
    if (!names.length) {
      ul.hidden = true;
      return;
    }
    ul.hidden = false;
    const head = document.createElement('li');
    head.className = 'head';
    head.textContent = title;
    ul.append(head);
    for (const name of names) {
      const item = document.createElement('li');
      item.textContent = name;
      ul.append(item);
    }
  };
  addList(copied, t.resultCopied, result.copied);
  addList($('resultMissing'), t.resultMissing, result.missing);
  const detail = [];
  if (result.problem) {
    const words = errorWords(result.problem.code) || result.problem.code;
    detail.push(result.problem.distro ? `${t.problemOf(result.problem.distro)} ${words}` : words);
    // Only a failed export carries WSL's own words; other details are for developers.
    if (result.problem.code === 'export-failed') detail.push(t.wslSaid(result.problem.detail));
  }
  for (const name of result.cleanupFailed) {
    detail.push(`${t.cleanupFailed} ${name}`);
  }
  say($('resultDetail'), detail.join(' '));
}

async function postBackup(path, body) {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Wwm-Token': backup ? backup.token : '' },
    body: JSON.stringify(body),
  });
  try {
    return await response.json();
  } catch {
    return { ok: false, code: 'refused' };
  }
}

async function pollBackup() {
  try {
    const response = await fetch('/api/backup/state', { cache: 'no-store' });
    if (!response.ok) return;
    const next = await response.json();
    // A refusal belongs to the step it answered: when the phase moves on, a stale "busy" must
    // not hide what the program says now (L40 R4-003).
    if (next.phase !== phaseSeen) {
      refusal = null;
      phaseSeen = next.phase;
    }
    backup = next;
  } catch {
    // The last state stays on the page; the next poll tries again.
  }
  renderBackup();
}

async function check() {
  state = { kind: 'busy' };
  render();
  try {
    const response = await fetch('/api/inventory', { cache: 'no-store' });
    if (!response.ok) throw new Error(String(response.status));
    state = { kind: 'ready', inventory: await response.json() };
  } catch {
    state = { kind: 'failed' };
  }
  render();
}

document.querySelectorAll('[data-lang]').forEach((node) => {
  node.addEventListener('click', () => { lang = node.dataset.lang; render(); });
});
$('again').addEventListener('click', check);
/** Sends one action and shows why it was refused, if it was. */
async function act(path, body) {
  refusal = null;
  try {
    const answer = await postBackup(path, body);
    if (!answer.ok) refusal = answer.code;
  } catch {
    // The page could not talk to the program at all; that is its own message (L40 R3-005).
    refusal = 'no-connection';
  }
  await pollBackup();
}

$('backupOpen').addEventListener('click', () => {
  // Every preview needs its own confirmation.
  $('confirmSave').checked = false;
  $('backupStart').disabled = true;
  const chosen = document.querySelector('input[name="drive"]:checked');
  act('/api/backup/preview', { drive: chosen ? chosen.value : '' });
});
$('confirmSave').addEventListener('change', () => {
  $('backupStart').disabled = !$('confirmSave').checked;
});
$('backupStart').addEventListener('click', () => {
  // The language is told once, with the start request; changing it later may be ignored (V9b).
  act('/api/backup/start', { backupId: backup.preview.backupId, confirm: $('confirmSave').checked, lang });
});
$('backupBack').addEventListener('click', () => act('/api/backup/cancel', {}));
$('planningCancel').addEventListener('click', () => act('/api/backup/cancel', {}));
$('backupCancel').addEventListener('click', () => act('/api/backup/cancel', {}));
/** One question at a time: a slow answer never piles up more of them. A drawing error must not
 * stop the polling; the next tick draws again. */
async function follow() {
  try {
    await pollBackup();
  } catch {
    // The next tick draws everything again, even if nothing changed.
    drawn = '';
  }
  setTimeout(follow, 1000);
}

check();
follow();
