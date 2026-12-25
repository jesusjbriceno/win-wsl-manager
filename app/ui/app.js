'use strict';

const TEXTS = {
  es: {
    title: 'Esto es lo que hay en tu equipo',
    lede: 'Antes de proponerte nada, comprobamos si ya tienes WSL y qué entornos hay.',
    readOnly: 'Esta versión solo consulta: no instala, cambia ni borra nada.',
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
  },
  en: {
    title: 'This is what your computer has',
    lede: 'Before suggesting anything, we check whether you already have WSL and which environments exist.',
    readOnly: 'This version only looks: it does not install, change or delete anything.',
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
  },
};

const $ = (id) => document.getElementById(id);
let lang = navigator.language.toLowerCase().startsWith('es') ? 'es' : 'en';
let state = { kind: 'busy' };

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
  $('distros').hidden = true;
  if (!ready) return;

  const { windows_host: host, wsl } = state.inventory;
  const distros = wsl.status === 'present' ? value(wsl.value.distros) : null;
  $('windows').textContent = windowsText(value(host), t);
  $('wsl').textContent = wslText(wsl, t);
  $('next').textContent = nextText(wsl, distros, t);
  $('distros').hidden = !(distros && distros.length);
  $('list').replaceChildren(...(distros || []).map((distro) => distroItem(distro, t)));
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
check();
