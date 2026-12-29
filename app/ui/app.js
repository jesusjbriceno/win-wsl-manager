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
    // The analysis of one environment (T5a, W1-W8).
    analysisTitle: 'Revisar un entorno',
    createNotYet: 'Crear un entorno nuevo: todavía no está disponible en esta versión.',
    installNotYet: 'Instalar lo que falte: todavía no está disponible en esta versión.',
    envLegend: 'Elige el entorno que quieres revisar',
    envUnknown: 'No se pudo leer la lista de entornos. Pulsa «Comprobar de nuevo» arriba para intentarlo otra vez.',
    otherPrograms: 'Estos entornos pertenecen a otros programas y no se ofrecen:',
    compLegend: 'Elige qué quieres que se mire',
    all: 'todos',
    none: 'ninguno',
    groupNames: { basic: 'Básico', terminal: 'Terminal', development: 'Desarrollo', editor: 'Editor' },
    tools: {
      bash: 'Bash', git: 'Git', curl: 'curl', wget: 'wget', jq: 'jq',
      ripgrep: 'Ripgrep (rg)', fd: 'fd', fzf: 'fzf', zoxide: 'zoxide', eza: 'eza',
      starship: 'Starship', lazygit: 'Lazygit', delta: 'delta', fastfetch: 'Fastfetch',
      ghostty: 'Ghostty', 'nerd-font': 'Fuentes Nerd',
      node: 'Node.js', npm: 'npm', python3: 'Python', pip3: 'pip', go: 'Go',
      dotnet: '.NET', opencode: 'OpenCode', neovim: 'Neovim',
    },
    promiseNoChange: 'Nada se instala ni se cambia.',
    promiseOwnUser: 'Se abre una sesión con el propio usuario del entorno, que ejecuta sus archivos de inicio.',
    promiseTime: 'Puede tardar hasta dos minutos.',
    analysisStart: 'Analizar el entorno',
    analysisChecking: 'Analizando el entorno… Puede tardar hasta dos minutos.',
    analysisCancel: 'Cancelar el análisis',
    needsStartExplain: (name) => `El entorno ${name} está detenido. Para revisarlo hay que arrancarlo: se abre con su propio usuario. Después puede quedarse en marcha, y este programa no lo detiene.`,
    needsStartAsk: '¿Continuar?',
    analysisStartStopped: 'Arrancarlo y revisar',
    analysisBack: 'Volver',
    stateWords: {
      ready: 'Lista para usar',
      old: 'Versión antigua',
      'not-found-by-terminal': 'Instalada, pero la terminal no la encuentra',
      missing: 'Falta',
      'not-checked': 'No se pudo comprobar',
    },
    stateSigns: { ready: '✓', old: '⚠', 'not-found-by-terminal': '◌', missing: '✗', 'not-checked': '?' },
    summaryLabels: {
      ready: 'Listas para usar',
      old: 'Versiones antiguas',
      'not-found-by-terminal': 'Instaladas, pero la terminal no las encuentra',
      missing: 'Faltan',
      'not-checked': 'No se pudo comprobar',
    },
    namedSummary: (name, counts) => `${name}: ${counts}`,
    version: (v) => `Versión ${v}`,
    origin: (o) => `Viene de ${o}`.replace('de el ', 'del '),
    copies: (list) => `Otras copias: ${list}`,
    startedNote: 'Se arrancó este entorno para revisarlo; puede quedarse en marcha después, y este programa no lo detiene.',
    rootNote: 'Su usuario predeterminado es root, el administrador de Linux.',
    shellFailedNote: 'No se pudo preguntar a su terminal, así que solo se miraron las carpetas habituales. Los comandos que no aparecieron ahí figuran como «No se pudo comprobar»; las fuentes Nerd se miran aparte.',
    shellUnknownNote: 'No se pudo leer la respuesta del entorno, así que nada se marcó como que falta.',
    notCheckedNote: '«No se pudo comprobar» no significa que falte: hubo un error o no hubo tiempo.',
    gitNoName: 'A Git le falta tu nombre.',
    gitNoEmail: 'A Git le falta tu correo.',
    loadedByShell: 'Tu terminal lo abre a su manera (una función o un alias); lo que aquí se muestra puede no ser lo que la terminal usa.',
    dotnetNoSdk: '.NET está instalado, pero no la parte para programar (SDK).',
    nvimConfigs: (list) => (list ? `Configuraciones de Neovim encontradas: ${list}. Ninguna está elegida.` : 'No se encontró ninguna configuración de Neovim.'),
    notesLabel: 'Notas',
    origins: { apt: 'apt', Homebrew: 'Homebrew', NVM: 'NVM', '/opt': '/opt', '/usr/local': '/usr/local', snap: 'snap', system: 'el sistema', 'user folder': 'tu carpeta de usuario' },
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
    // The analysis of one environment (T5a, W1-W8).
    analysisTitle: 'Review an environment',
    createNotYet: 'Create a new environment: it is not available in this version yet.',
    installNotYet: 'Install what is missing: it is not available in this version yet.',
    envLegend: 'Choose the environment to review',
    envUnknown: 'The list of environments could not be read. Press "Check again" above to try once more.',
    otherPrograms: 'These environments belong to other programs and are not offered:',
    compLegend: 'Choose what to look at',
    all: 'all',
    none: 'none',
    groupNames: { basic: 'Basic', terminal: 'Terminal', development: 'Development', editor: 'Editor' },
    tools: {
      bash: 'Bash', git: 'Git', curl: 'curl', wget: 'wget', jq: 'jq',
      ripgrep: 'Ripgrep (rg)', fd: 'fd', fzf: 'fzf', zoxide: 'zoxide', eza: 'eza',
      starship: 'Starship', lazygit: 'Lazygit', delta: 'delta', fastfetch: 'Fastfetch',
      ghostty: 'Ghostty', 'nerd-font': 'Nerd Fonts',
      node: 'Node.js', npm: 'npm', python3: 'Python', pip3: 'pip', go: 'Go',
      dotnet: '.NET', opencode: 'OpenCode', neovim: 'Neovim',
    },
    promiseNoChange: 'Nothing is installed or changed.',
    promiseOwnUser: 'A session is opened with the environment\'s own user, which runs their start-up files.',
    promiseTime: 'It can take up to two minutes.',
    analysisStart: 'Analyse the environment',
    analysisChecking: 'Analysing the environment… It can take up to two minutes.',
    analysisCancel: 'Cancel the analysis',
    needsStartExplain: (name) => `The environment ${name} is stopped. To review it, it has to start: it opens with its own user. It may stay running afterwards, and this program does not stop it.`,
    needsStartAsk: 'Continue?',
    analysisStartStopped: 'Start it and review',
    analysisBack: 'Go back',
    stateWords: {
      ready: 'Ready to use',
      old: 'Old version',
      'not-found-by-terminal': 'Installed, but the terminal does not find it',
      missing: 'Missing',
      'not-checked': 'Could not be checked',
    },
    stateSigns: { ready: '✓', old: '⚠', 'not-found-by-terminal': '◌', missing: '✗', 'not-checked': '?' },
    summaryLabels: {
      ready: 'Ready to use',
      old: 'Old versions',
      'not-found-by-terminal': 'Installed but not found by the terminal',
      missing: 'Missing',
      'not-checked': 'Could not be checked',
    },
    namedSummary: (name, counts) => `${name}: ${counts}`,
    version: (v) => `Version ${v}`,
    origin: (o) => `Comes from ${o}`,
    copies: (list) => `Other copies: ${list}`,
    startedNote: 'This environment was started to review it; it may stay running afterwards, and this program does not stop it.',
    rootNote: 'Its default user is root, the administrator of Linux.',
    shellFailedNote: 'Its terminal could not be asked, so only the usual folders were looked at. Commands that did not appear there are shown as "Could not be checked"; Nerd Fonts are looked at separately.',
    shellUnknownNote: 'The environment\'s answer could not be read, so nothing was marked as missing.',
    notCheckedNote: '"Could not be checked" does not mean it is missing: there was an error or no time.',
    gitNoName: 'Git is missing your name.',
    gitNoEmail: 'Git is missing your email.',
    loadedByShell: 'Your terminal opens it in its own way (a function or an alias); what is shown here may not be what the terminal uses.',
    dotnetNoSdk: '.NET is installed, but not the programming part (the SDK).',
    nvimConfigs: (list) => (list ? `Neovim configurations found: ${list}. None is chosen.` : 'No Neovim configuration was found.'),
    notesLabel: 'Notes',
    origins: { apt: 'apt', Homebrew: 'Homebrew', NVM: 'NVM', '/opt': '/opt', '/usr/local': '/usr/local', snap: 'snap', system: 'the system', 'user folder': 'your user folder' },
  },
};

/** Plain words for every code the backup can answer with (V7): [Spanish, English]. */
const ERRORS = {
  'program-inside-wsl': ['Este programa está dentro de un entorno de Linux. Copia su carpeta a Windows antes de hacer la copia de seguridad.', 'This program is inside a Linux environment. Copy its folder to Windows before backing up.'],
  'refused': ['La petición no viene de esta página.', 'The request does not come from this page.'],
  'busy': ['Ya hay una copia (preparándose o en marcha) o un análisis en marcha. Espera o cancela.', 'A backup (being prepared or running) or an analysis is already going. Wait or cancel.'],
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

/** Plain words for the codes only the analysis answers with (W7): [Spanish, English]. Codes
 * shared with the backup keep their words in ERRORS. */
const ANALYSIS_ERRORS = {
  'nothing-chosen': ['Marca al menos un componente para revisar.', 'Tick at least one component to review.'],
  'unknown-id': ['Ese componente no está en la lista de esta página.', 'That component is not in this page\'s list.'],
  'unknown-distro': ['Ese entorno no está disponible. Elige otro de la lista.', 'That environment is not available. Choose another from the list.'],
  'state-unreadable': ['No se pudo leer el estado del entorno. Vuelve a intentarlo.', 'The state of the environment could not be read. Try again.'],
  'distro-changed': ['El entorno cambió de nombre o se quitó. Vuelve a la lista y elige de nuevo.', 'The environment changed its name or was removed. Go back to the list and choose again.'],
  'cancelled': ['El análisis se canceló.', 'The analysis was cancelled.'],
};

/** The plain words the page shows for a note of the engine (W5). `nvim-configs` carries the
 * configuration names; the rest are fixed sentences. */
function noteWords(note, configs) {
  const t = TEXTS[lang];
  if (note === 'nvim-configs') return t.nvimConfigs((configs || []).join(', ') || null);
  return { 'loaded-by-shell': t.loadedByShell, 'git-no-name': t.gitNoName, 'git-no-email': t.gitNoEmail, 'dotnet-no-sdk': t.dotnetNoSdk }[note] || null;
}

/** Plain words for an analysis code, in the current language. */
function analysisWords(code) {
  const entry = ANALYSIS_ERRORS[code] || ERRORS[code];
  if (!entry) return null;
  return lang === 'es' ? entry[0] : entry[1];
}

/** The engine says where a copy comes from with an English word; the page shows it in the
 * reader's language (W5). */
function originWord(value) {
  return TEXTS[lang].origins[value] || value;
}

const $ = (id) => document.getElementById(id);
let lang = navigator.language.toLowerCase().startsWith('es') ? 'es' : 'en';
let state = { kind: 'busy' };
let backup = null;
/** The code of the last refused request; it stays until the user tries something else. */
let refusal = null;
/** The phase the page last saw, so a stale refusal dies with its step. */
let phaseSeen = null;
/** Fresh evidence of both parts: a busy refusal clears only after polls that started after
 * it report nothing busy (W6). */
let pollSeq = 0;
let backupFresh = 0;
let analysisFresh = 0;
let busyRefusedAt = 0;
let backupBusyAt = 0;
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
  $('analysisNotYet').textContent = `${t.createNotYet} ${t.installNotYet}`;
  $('analysisNotYet').hidden = state.kind !== 'ready';
  $('analysisNotes').setAttribute('aria-label', t.notesLabel);
  renderBackup();
  renderAnalysis();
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
  // A "busy" refusal stays until fresh polls of both parts, started after the refusal, report
  // that nothing is busy any more; unrelated refusals are never cleared here (W6).
  if (refusal === 'busy' && !busyRefusalStillTrue() &&
      backupFresh > backupBusyAt && analysisFresh > backupBusyAt) refusal = null;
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
  const asked = ++pollSeq;
  try {
    const response = await fetch('/api/backup/state', { cache: 'no-store' });
    if (!response.ok) return;
    const next = await response.json();
    backupFresh = asked;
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
  fetchEnvironments();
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
    if (!answer.ok) {
      refusal = answer.code;
      if (answer.code === 'busy') backupBusyAt = ++pollSeq;
    }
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

// --- The analysis of one environment (T5a, W1-W8) ------------------------------

let analysis = null;
/** The environments the program may offer, once they were read. */
let environments = null;
/** Keys of the last drawn chooser and groups, so an unchanged state is not rebuilt. */
let envKey = '';
let compKey = '';
/** The ticked components, kept across rebuilds; null until the first build applies the
 * groups' own defaults. An empty set is a real choice ("none") and survives (W2). */
let compTicks = null;
/** The code of the last refused analysis request; it stays until the user tries again. */
let analysisRefusal = null;
/** The phase (or error code) the page last saw, so a stale refusal dies with its step and a
 * new error reads the environments again even when the phase stays "error" (W7). */
let analysisPhaseSeen = null;
/** An accepted start whose analysis may have ended as an error before our next poll. */
let analysisAccepted = false;
/** Every analysis action takes a new epoch before dispatch; a poll started before it (or
 * older than one already applied) is discarded and never lands on newer state (W6, W7). */
let analysisEpoch = 0;
let analysisPollApplied = 0;
let analysisErrorSeenEpoch = 0;
/** What the user chose when the analysis started, kept for the consent of a stopped
 * environment: the program's own result carries the ids too, and this is the fallback. */
let lastAnalysisChoice = null;
/** The environments fetch in flight: only the newest answer may land, so a slow answer for
 * an older list can never overwrite a fresh one. */
let environmentsFetch = 0;
/** What the result last showed, so an unchanged result is not drawn again every second. */
let analysisDrawn = '';

async function postAnalysis(path, body) {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Wwm-Token': analysis ? analysis.token : '' },
    body: JSON.stringify(body),
  });
  try {
    return await response.json();
  } catch {
    return { ok: false, code: 'refused' };
  }
}

async function pollAnalysis() {
  const asked = ++pollSeq;
  const epoch = analysisEpoch;
  try {
    const response = await fetch('/api/analysis/state', { cache: 'no-store' });
    if (!response.ok) return;
    const next = await response.json();
    // An observation started before a newer action, or older than one already applied, must
    // never land on newer state or clear a later refusal (W6, W7).
    if (epoch !== analysisEpoch || asked < analysisPollApplied) return;
    analysisPollApplied = asked;
    analysisFresh = asked;
    // A new error code is a new episode even when the phase stays "error"; an accepted start
    // also reads the list once when its analysis ends in these errors, so repeated rapid
    // errors each read it once and never loop (W7).
    const errorCode = next.phase === 'error' && next.error ? next.error.code : null;
    const episode = errorCode ? `error:${errorCode}` : next.phase;
    const changed = episode !== analysisPhaseSeen;
    const accepted = analysisAccepted;
    if (next.phase !== 'checking') analysisAccepted = false;
    if (changed) {
      analysisRefusal = null;
      analysisPhaseSeen = episode;
    }
    if (errorCode && (errorCode === 'unknown-distro' || errorCode === 'distro-changed') && (changed || accepted)) {
      fetchEnvironments();
      analysisErrorSeenEpoch = epoch;
    }
    analysis = next;
  } catch {
    // The last state stays on the page; the next poll tries again.
  }
  renderAnalysis();
}

/** True while a start request is on its way: a second start in that window is ignored, not
 * queued (W6). The control the keyboard is on is never disabled. */
let analysisStarting = false;

/** Sends one analysis action and shows why it was refused, if it was. */
async function actAnalysis(path, body) {
  analysisRefusal = null;
  // The action takes its ordering epoch before dispatch: older polls must not land after it.
  const epoch = ++analysisEpoch;
  analysisErrorSeenEpoch = 0;
  try {
    const answer = await postAnalysis(path, body);
    if (epoch === analysisEpoch) {
      if (!answer.ok) {
        analysisRefusal = answer.code;
        analysisAccepted = false;
        if (answer.code === 'busy') busyRefusedAt = ++pollSeq;
        // After unknown-distro or distro-changed the environments may have changed: read them
        // again, and keep the message visible (W7).
        if (answer.code === 'unknown-distro' || answer.code === 'distro-changed') fetchEnvironments();
      } else if (path === '/api/analysis/start') {
        // One refresh for an accepted start unless a poll after this action already saw its
        // terminal error (never rearm it after the terminal error was handled).
        analysisAccepted = analysisErrorSeenEpoch !== epoch;
      }
    }
  } catch {
    // The page could not talk to the program at all; that is its own message.
    if (epoch === analysisEpoch) {
      analysisRefusal = 'no-connection';
      analysisAccepted = false;
    }
  }
  await pollAnalysis();
  analysisStarting = false;
}

/** The busy refusal is only true while this analysis or a backup is really going; anywhere
 * else it clears by itself, and it never sits next to a running or finished analysis (W6). */
function busyRefusalStillTrue() {
  const backupBusy = backup && (backup.phase === 'planning' || backup.phase === 'running');
  return Boolean((analysis && analysis.phase === 'checking') || backupBusy);
}

/** The environments the page may offer, read again on every check of the page. The GUIDs travel here, and the page sends only a GUID back
 * (W7); the names of the environments never travel from the page (W7). */
async function fetchEnvironments() {
  const distros = inventoryDistros();
  if (!distros || !distros.length) {
    environments = null;
    envKey = '';
    return;
  }
  // Read again on every check: environments are created and removed outside this window.
  // Only the newest answer lands: a slow answer for an older list must never overwrite it.
  const id = ++environmentsFetch;
  let next;
  try {
    const response = await fetch('/api/analysis/environments', { cache: 'no-store' });
    next = response.ok ? await response.json() : { unreadable: true, environments: [] };
  } catch {
    next = { unreadable: true, environments: [] };
  }
  if (id !== environmentsFetch) return;
  environments = next;
  envKey = '';
  renderAnalysis();
}

/** The chooser of environments (W2): one choice per environment, with its state word and its
 * default mark; those of other programs are said apart, never offered. Rebuilt only when the
 * data or the language changed, so a redraw never undoes what the user is choosing. */
function buildEnvironments() {
  const t = TEXTS[lang];
  const entries = environments ? environments.environments || [] : [];
  const distros = inventoryDistros() || [];
  const digest = JSON.stringify(distros.map((one) => [one.name, one.state, one.is_default]));
  const key = `${lang}|${JSON.stringify(entries)}|${digest}`;
  if (key === envKey && $('envList').children.length) return;
  envKey = key;
  const box = $('envList');
  const before = box.querySelector('input:checked');
  const kept = before ? before.value : null;
  const focused = box.contains(document.activeElement);
  // The choice survives only while its environment exists; otherwise the default is offered.
  const keptValid = Boolean(kept && entries.some((env) => !env.other && env.guid === kept));
  const offered = entries.filter((env) => !env.other);
  const fallback = (offered.find((env) => (distros.find((one) => one.name === env.name) || {}).is_default) || offered[0] || {}).guid;
  box.replaceChildren();
  for (const env of entries) {
    if (env.other) continue;
    const inventory = distros.find((one) => one.name === env.name);
    const label = document.createElement('label');
    label.className = 'choice';
    const input = document.createElement('input');
    input.type = 'radio';
    input.name = 'analysisEnv';
    input.value = env.guid;
    input.checked = keptValid ? input.value === kept : input.value === fallback;
    label.append(input, document.createTextNode(` ${env.name}`));
    if (inventory) {
      const state = document.createElement('span');
      state.textContent = t.states[inventory.state] || inventory.state;
      label.append(state);
      if (inventory.is_default) {
        const mark = document.createElement('span');
        mark.className = 'default';
        mark.textContent = t.isDefault;
        label.append(mark);
      }
    }
    box.append(label);
  }
  const others = entries.filter((env) => env.other);
  say($('otherPrograms'), others.length ? `${t.otherPrograms} ${others.map((env) => env.name).join(', ')}` : '');
  say($('envUnknown'), environments && environments.unreadable ? t.envUnknown : '');
  if (focused) box.querySelector('input:checked')?.focus();
}

/** The component groups (W2): the four groups of the engine, one tick per component, and
 * "all / none" per group. Built once per language and groups, so the ticks survive every
 * redraw. The page only ever sends ids the engine knows (N3, W7). */
function buildComponents() {
  const t = TEXTS[lang];
  const groups = (analysis && analysis.groups) || [];
  if (!groups.length) return;
  const key = `${lang}|${JSON.stringify(groups)}`;
  if (key === compKey && $('compGroups').children.length) return;
  compKey = key;
  const box = $('compGroups');
  // The ticks and the focus survive the rebuild; the very first build applies the groups'
  // own defaults, and an empty set stays empty ("none" is a choice too).
  if (compTicks === null) {
    compTicks = new Set();
    for (const group of groups) for (const tool of group.tools) if (group.default) compTicks.add(tool);
  }
  const focusedId = box.contains(document.activeElement) ? document.activeElement.dataset.id : null;
  box.replaceChildren();
  for (const group of groups) {
    const field = document.createElement('fieldset');
    field.className = 'compGroup';
    const legend = document.createElement('legend');
    legend.textContent = t.groupNames[group.id] || group.id;
    field.append(legend);
    const row = document.createElement('div');
    row.className = 'groupRow';
    for (const action of ['all', 'none']) {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t[action];
      button.dataset.action = action;
      button.dataset.group = group.id;
      button.setAttribute('aria-label', `${t[action]} — ${t.groupNames[group.id] || group.id}`);
      row.append(button);
    }
    field.append(row);
    for (const tool of group.tools) {
      const label = document.createElement('label');
      label.className = 'choice';
      const input = document.createElement('input');
      input.type = 'checkbox';
      input.dataset.id = tool;
      input.dataset.group = group.id;
      input.checked = compTicks.has(tool);
      label.append(input, document.createTextNode(` ${t.tools[tool] || tool}`));
      field.append(label);
    }
    box.append(field);
  }
  if (focusedId) box.querySelector(`input[data-id="${focusedId}"]`)?.focus();
}

/** All or none of one group touches only its own ticks, and never steals the focus. */
$('compGroups').addEventListener('click', (event) => {
  const button = event.target.closest('button[data-action]');
  if (!button) return;
  const checked = button.dataset.action === 'all';
  document.querySelectorAll(`#compGroups input[data-group="${button.dataset.group}"]`).forEach((input) => {
    input.checked = checked;
    if (checked) compTicks.add(input.dataset.id); else compTicks.delete(input.dataset.id);
  });
});
$('compGroups').addEventListener('change', (event) => {
  const input = event.target.closest('input[data-id]');
  if (!input) return;
  if (input.checked) compTicks.add(input.dataset.id); else compTicks.delete(input.dataset.id);
});

function renderAnalysis() {
  const t = TEXTS[lang];
  const distros = inventoryDistros();
  // W1: the analysis is offered where there are environments to review, and never on an
  // unreadable or empty state; what is not built yet is text, never a dead button.
  const phase = analysis ? analysis.phase : 'idle';
  const hasDistros = Boolean(distros && distros.length);
  // W1 offers the analysis only where there are environments; a running analysis, a result
  // and an analysis error stay visible even when the inventory has none or cannot be read
  // (W6, W5, W7), without offering a stale chooser.
  const visible = Boolean(hasDistros || phase === 'checking' || phase === 'done' || phase === 'error');
  $('analysis').hidden = !visible;
  if (!visible) return;
  const focused = $('analysis').contains(document.activeElement) ? document.activeElement : null;
  $('analysisNotYet').textContent = `${t.createNotYet} ${t.installNotYet}`;
  $('analysisNotYet').hidden = false;
  say($('analysisPromise'), `${t.promiseNoChange} ${t.promiseOwnUser} ${t.promiseTime}`);
  const choosing = (phase === 'idle' || phase === 'error') && hasDistros;
  $('analysisChoose').hidden = !choosing;
  $('analysisChecking').hidden = phase !== 'checking';
  const result = analysis ? analysis.result : null;
  const needsStart = phase === 'done' && result && result.state === 'needs-start';
  $('needsStart').hidden = !needsStart;
  $('analysisResult').hidden = !(phase === 'done' && !needsStart);
  if (choosing) {
    buildEnvironments();
    buildComponents();
  }
  if (phase === 'done' && !needsStart) renderAnalysisResult(t, result);
  if (needsStart) say($('needsStartText'), `${t.needsStartExplain(result.name)} ${t.needsStartAsk}`);
  // A busy refusal stays until fresh polls of both parts, started after the refusal, report
  // that nothing is busy any more; unrelated refusals are never cleared here (W6).
  if (analysisRefusal === 'busy' && !busyRefusalStillTrue() &&
      backupFresh > busyRefusedAt && analysisFresh > busyRefusedAt) analysisRefusal = null;
  const code = analysisRefusal || (phase === 'error' && analysis.error && analysis.error.code);
  say($('analysisError'), code ? analysisWords(code) || code : '');
  // The control in use may have just disappeared: the keyboard stays inside the section.
  const active = document.activeElement;
  const kept = active && $('analysis').contains(active) && active.getClientRects().length;
  if (focused && !focused.getClientRects().length && !kept) {
    const next = { checking: 'analysisStatus', done: needsStart ? 'needsStartText' : 'analysisSummary' }[phase];
    if (next) {
      $(next).focus();
    } else {
      ($('envList').querySelector('input:checked') || $('analysisStart'))?.focus();
    }
  }
}

/** The result per group (W5): one word and one sign per state, version, origin, other copies
 * and every note in plain words, with a summary count and the whole state of the environment
 * (started, root user, failed shell). Names as text, never HTML. */
function renderAnalysisResult(t, result) {
  const key = JSON.stringify([lang, result]);
  if (key === analysisDrawn) return;
  analysisDrawn = key;
  const counts = {};
  for (const tool of result.tools) counts[tool.state] = (counts[tool.state] || 0) + 1;
  const order = ['ready', 'old', 'not-found-by-terminal', 'missing', 'not-checked'];
  say($('analysisSummary'), t.namedSummary(result.name, order.filter((state) => counts[state]).map((state) => `${t.summaryLabels[state]}: ${counts[state]}`).join(' · ')));
  const notes = $('analysisNotes');
  notes.replaceChildren();
  const addNote = (text) => {
    if (!text) return;
    const item = document.createElement('li');
    item.textContent = text;
    notes.append(item);
  };
  if (result.started) addNote(t.startedNote);
  if (result.defaultUserRoot) addNote(t.rootNote);
  if (result.loginShell === 'failed') addNote(t.shellFailedNote);
  if (result.loginShell === 'unknown') addNote(t.shellUnknownNote);
  if (counts['not-checked']) addNote(t.notCheckedNote);
  const box = $('analysisGroups');
  box.replaceChildren();
  for (const groupId of Object.keys(t.groupNames)) {
    const tools = result.tools.filter((tool) => tool.group === groupId);
    if (!tools.length) continue;
    const section = document.createElement('div');
    section.className = 'resultGroup';
    const head = document.createElement('h3');
    head.textContent = t.groupNames[groupId];
    const list = document.createElement('ul');
    for (const tool of tools) {
      const item = document.createElement('li');
      const add = (tag, text, className) => {
        const node = document.createElement(tag);
        node.textContent = text;
        if (className) node.className = className;
        item.append(node);
      };
      add('strong', t.tools[tool.id] || tool.id);
      const word = t.stateWords[tool.state] || tool.state;
      const sign = t.stateSigns[tool.state] || '';
      add('span', sign ? `${sign} ${word}` : word, 'state');
      if (tool.version) add('span', t.version(tool.version));
      if (tool.origin) add('span', t.origin(originWord(tool.origin)));
      if (tool.copies && tool.copies.length) add('span', t.copies(tool.copies.map(originWord).join(', ')));
      for (const note of tool.notes || []) add('span', noteWords(note, tool.configs));
      list.append(item);
    }
    section.append(head, list);
    box.append(section);
  }
}

$('analysisStart').addEventListener('click', async () => {
  // The page sends only the GUID, known ids and, when the program asks for it, the consent of
  // this one request (W4, W7). A second start while one is in flight is ignored (W6).
  if (analysisStarting || (analysis && analysis.phase === 'checking')) return;
  analysisStarting = true;
  const chosen = document.querySelector('input[name="analysisEnv"]:checked');
  const ids = Array.from(document.querySelectorAll('#compGroups input:checked')).map((input) => input.dataset.id);
  lastAnalysisChoice = chosen ? { guid: chosen.value, ids } : null;
  await actAnalysis('/api/analysis/start', { guid: chosen ? chosen.value : '', ids, allowStart: false });
  if (analysis && analysis.phase === 'checking') $('analysisStatus').focus();
});
$('analysisStartStopped').addEventListener('click', async () => {
  if (analysisStarting || (analysis && analysis.phase === 'checking')) return;
  const result = analysis && analysis.result;
  if (!result) return;
  analysisStarting = true;
  // The consent travels with this one request, for this one environment (W4). The ids are
  // the ones the user chose: the program's result carries them (it survives a reload), and
  // the page's own last choice is the fallback.
  const ids = result.tools && result.tools.length
    ? result.tools.map((tool) => tool.id)
    : ((lastAnalysisChoice && lastAnalysisChoice.guid === result.guid) ? lastAnalysisChoice.ids : []);
  await actAnalysis('/api/analysis/start', { guid: result.guid, ids, allowStart: true });
  if (analysis && analysis.phase === 'checking') $('analysisStatus').focus();
});
$('analysisCancel').addEventListener('click', () => actAnalysis('/api/analysis/cancel', {}));
$('analysisStopBack').addEventListener('click', () => actAnalysis('/api/analysis/cancel', {}));
$('analysisBack').addEventListener('click', () => actAnalysis('/api/analysis/cancel', {}));
/** One question at a time: a slow answer never piles up more of them. A drawing error must not
 * stop the polling; the next tick draws again. */
async function follow() {
  try {
    await pollBackup();
    await pollAnalysis();
  } catch {
    // The next tick draws everything again, even if nothing changed.
    drawn = '';
  }
  setTimeout(follow, 1000);
}

check();
follow();
