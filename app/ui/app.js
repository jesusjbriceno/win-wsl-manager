'use strict';

const TEXTS = {
  es: {
    title: 'Esto es lo que hay en tu equipo',
    lede: 'Antes de proponerte nada, comprobamos si ya tienes WSL y qué entornos hay.',
    readOnly: 'Esta versión consulta el equipo, puede crear un entorno nuevo, puede copiar todos los entornos en la unidad que elijas y puede instalar lo que falte en el entorno que elijas, en su propia terminal. No borra nada y no crea ni instala nada sin que lo pidas.',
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
    nextNoWsl: 'Para trabajar con Linux hace falta WSL y un entorno. Puedes crear uno aquí abajo.',
    nextEmpty: 'WSL está instalado, pero todavía no hay ningún entorno. Puedes crear uno aquí abajo.',
    nextSome: 'Puedes revisar o completar uno de estos entornos, crear otro aquí abajo o hacer una copia sin tocar los que ya tienes.',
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
    // The install step (T5b, X1-X12).
    installTitle: 'Instalar lo que falta',
    installLegend: 'Marca las herramientas que faltan y quieres instalar',
    installOpen: 'Ver qué se instalaría',
    installNoTools: 'Marca al menos una herramienta para ver qué se instalaría.',
    installPlanning: 'Comprobando qué se instalaría…',
    installPlanningCancel: 'Cancelar',
    installPlanTitle: 'Esto es lo que se instalaría:',
    installSharedLibs: 'Algunas herramientas comparten bibliotecas con otros programas: apt podría actualizarlas también.',
    installCounts: (c) => installCountsSentence(c, {
      head: (n) => `apt añadiría ${n} ${n === 1 ? 'paquete nuevo' : 'paquetes nuevos'}`,
      connector: 'Además ',
      alone: 'apt ',
      and: ' y ',
      update: (n) => `actualizaría ${n} ${n === 1 ? 'paquete' : 'paquetes'}`,
      downgrade: (n) => `bajaría de versión ${n} ${n === 1 ? 'paquete' : 'paquetes'}`,
      remove: (n) => `quitaría ${n} ${n === 1 ? 'paquete' : 'paquetes'}`,
      unknown: 'No se pudo contar cuántos paquetes añadiría apt.',
    }),
    installTerminalRoot: 'Se abrirá una ventana de terminal. El entorno usa root como usuario predeterminado: se ejecutará como administrador sin pedir contraseña.',
    installTerminalSudo: 'Se abrirá una ventana de terminal. Linux puede pedirte ahí la contraseña (sudo puede recordarla unos minutos): no se ve mientras la escribes y la aplicación nunca la ve.',
    installConsent: 'He leído qué se va a instalar y quiero seguir',
    installBackupFirst: 'Antes de instalar se recomienda hacer una copia de seguridad de todos los entornos; no es obligatoria: ',
    backupLink: 'ver la copia de seguridad',
    installStart: 'Instalar',
    installBack: 'Volver',
    installRunning: 'La instalación sigue en su ventana de terminal. Avanza allí; cuando termine, esta aplicación comprobará qué se instaló.',
    installCloseWarning: 'La instalación está en marcha en su ventana de terminal: no puedes cerrar esta ventana hasta que termine.',
    installResultDone: 'Todo lo que se intentó instalar quedó instalado.',
    installResultBad: 'La instalación no terminó bien.',
    installReasonNext: 'Repite el análisis de arriba para ver qué quedó instalado; puedes volver a intentar la instalación cuando quieras.',
    installOutcomes: { installed: 'Instalada', 'still-missing': 'Sigue faltando', 'not-checked': 'No se pudo comprobar', found: 'Está, pero la instalación no terminó bien' },
    installNotAttempted: 'No se intentó con:',
    installUnknownError: 'Algo falló al preparar o hacer la instalación. Vuelve a intentarlo desde la vista previa.',
    installNeedsStart: 'El entorno está detenido. Para instalar hay que arrancarlo y analizarlo antes: vuelve al análisis y pulsa «Arrancarlo y revisar».',
    installReasons: {
      done: '',
      'not-finished': 'La instalación no terminó: por ejemplo, respondiste que no o falló la conexión. Repite el análisis de arriba para ver qué quedó instalado; puedes volver a intentarlo cuando quieras.',
      'no-privileges': 'Tu usuario no tiene permiso de administrador (sudo), o la contraseña no era correcta; no se instaló nada. Repite el análisis de arriba para ver qué quedó instalado.',
      'update-failed': 'No se pudieron actualizar las listas de paquetes; no se instaló nada. Comprueba tu conexión y vuelve a mirar la vista previa.',
      'changed-after-update': 'Al actualizar las listas, la instalación prevista cambió; no se instaló nada. Vuelve a mirar la vista previa y revisa la nueva.',
      'closed-window': 'La ventana de terminal se cerró antes de terminar. Repite el análisis de arriba para ver qué quedó instalado.',
      interrupted: 'La instalación se interrumpió: no se sabe hasta dónde llegó. Repite el análisis de arriba para ver qué quedó instalado.',
      unknown: 'La instalación terminó de una manera no esperada. Repite el análisis de arriba para ver qué quedó instalado.',
    },
    installStates: {
      offered: (v) => `versión ${v}`,
      'no-package': 'no tiene paquete en apt',
      'not-in-archive': 'no está en el archivo oficial de Ubuntu o Debian',
      'third-party': 'solo la ofrece el repositorio de otro programa, así que no se ofrece',
      'no-apt-get': 'no se pudo comprobar: falta el gestor de paquetes (apt-get)',
      'no-apt-cache': 'no se pudo comprobar: falta la consulta de paquetes (apt-cache)',
      'lists-never-downloaded': 'no se pudo comprobar: las listas de paquetes nunca se han descargado',
      'already-installed': 'apt dice que ya está instalado, aunque el análisis no lo encontró',
      'no-answer': 'no se pudo comprobar: apt no dio una respuesta fiable',
      'timed-out': 'no se pudo comprobar: no hubo tiempo',
      error: 'no se pudo comprobar',
    },
    // Creating a new environment (T5c, S10, S11, S14).
    createTitle: 'Crear un entorno',
    createNameLabel: 'Nombre del entorno nuevo',
    createNameHelp: 'Usa letras, números, puntos (.), guiones (-) y guiones bajos (_), empezando por una letra o un número. Hasta 64 caracteres.',
    createPromise: 'Primero verás qué se hará, sin cambiar nada. Solo se empieza si lo confirmas.',
    createPreview: 'Ver qué se hará',
    createPlanning: 'Comprobando qué se hará…',
    createPlanTitle: 'Esto es lo que se hará, en orden:',
    createPlanName: (name) => `Entorno nuevo: ${name}`,
    createUntouched: 'Tus entornos actuales y el predeterminado no se cambian.',
    createPlatformOnly: 'Solo se preparará WSL2. El entorno se crea después, con una vista previa nueva, tras reiniciar Windows si hace falta.',
    createStepDetails: {
      wsl2: 'Instalar WSL2 (Windows pedirá permiso de administrador; puede hacer falta reiniciar).',
      distro: 'Descargar Ubuntu 26.04 LTS; puede tardar varios minutos.',
      'linux-user': 'Elegir el usuario y la contraseña de Linux en una ventana que abre Linux.',
      'wsl-conf': 'Configuración final del entorno.',
      'distro-restart': 'Configuración final: reiniciar el entorno nuevo para aplicar los cambios.',
    },
    createStepNames: {
      wsl2: 'Instalar WSL2',
      distro: 'Descargar Ubuntu 26.04 LTS',
      'linux-user': 'Crear tu usuario de Linux',
      'wsl-conf': 'Configurar el entorno',
      'distro-restart': 'Reiniciar el entorno nuevo',
    },
    createUnknownStep: 'Paso de la preparación',
    createPassword: 'La aplicación nunca ve ni guarda la contraseña: la escribes en la ventana de Linux.',
    createExit: 'Cuando ya hayas creado el usuario, escribe exit en esa ventana para continuar.',
    createCancelNote: 'Cancelar solo actúa entre pasos: no detiene una descarga, la ventana de Linux ni el instalador de Windows.',
    createCancelNoteWslOnly: 'Cancelar solo actúa entre pasos: no detiene el instalador de Windows.',
    createCloseNote: 'Mientras se prepara el entorno, esta ventana no se puede cerrar.',
    createConsent: 'He leído lo que se hará y quiero empezar',
    createStart: 'Empezar',
    createBack: 'Volver',
    createRunning: 'Preparando el entorno…',
    createNowWsl2: 'Acepta el permiso de administrador que te pedirá Windows.',
    createNowLinuxUser: 'Usa la ventana de Linux: crea tu usuario y contraseña y, cuando termines, escribe exit en esa ventana.',
    createNowDownloading: 'Se está descargando Ubuntu 26.04 LTS; puede tardar varios minutos. Espera, no hace falta que hagas nada.',
    createNowWaitingRestart: 'Reinicia Windows tú mismo y vuelve a abrir la aplicación: la aplicación nunca reinicia Windows.',
    createNowWait: 'Espera; no hace falta que hagas nada ahora.',
    createCancel: 'Cancelar',
    createCancelAccepted: 'Se detendrá al terminar este paso.',
    createCloseWarning: 'La ventana no se puede cerrar mientras se prepara o crea el entorno. Cancela y espera a que termine.',
    createProgressStates: { pending: 'Pendiente', started: 'En marcha', checked: 'Comprobado', skipped: 'Omitido', waiting: 'Esperando', failed: 'Falló' },
    createProgressSigns: { pending: '○', started: '▶', checked: '✓', skipped: '↷', waiting: '⏳', failed: '✗' },
    createResultDone: 'El entorno está listo.',
    createResultFresh: 'WSL está listo, pero el entorno todavía NO está creado.',
    createResultFreshNote: 'Solo se preparó WSL2. Para crear el entorno hace falta una vista previa nueva, después de reiniciar Windows si hace falta.',
    createFreshPreview: 'Ver una vista previa nueva',
    createResultElevationAmbiguous: 'No se sabe si la instalación de WSL2 terminó. El instalador de Windows puede seguir abierto: deja que termine, reinicia Windows y vuelve a abrir la aplicación. La aplicación nunca reinicia Windows.',
    createResultStates: {
      partial: 'La creación no terminó: se detuvo antes de completar todos los pasos.',
      cancelled: 'La creación se canceló.',
      interrupted: 'La creación se interrumpió: no se sabe hasta dónde llegó.',
      uncertain: 'No se sabe si el entorno llegó a crearse; no se ha tocado.',
      'pending-restart': 'WSL2 está instalado, pero Windows necesita reiniciarse. Reinicia Windows tú mismo y vuelve a abrir la aplicación: la aplicación nunca reinicia Windows.',
      'removal-incomplete': 'No se pudo terminar de quitar el entorno creado.',
      removed: 'El entorno creado se quitó.',
      closed: 'La creación se dio por cerrada sin tocar nada.',
    },
    createResultUncertainUnowned: 'Apareció un entorno con el nombre pedido, pero la aplicación no puede saber si lo creó ella. No se ha cambiado ni adoptado.',
    createResultUnknownState: 'La preparación terminó de una manera no esperada.',
    createResultStopped: (step, word) => `Se detuvo en: ${step} (${word}).`,
    createNoDelete: 'No se borró nada que ya tuvieras.',
    createReasonWsl2CommandFailed: 'Windows no inició o no terminó la instalación de WSL2. Suele pasar cuando no se acepta el permiso de administrador.',
    createUnsettled: (distro) => `La creación de ${distro} quedó sin terminar.`,
    createContinue: 'Continuar',
    createContinueChecksOnly: 'Continuar solo vuelve a comprobar si ya está listo y nunca abre un segundo instalador.',
    createContinueRechecks: 'Continuar vuelve a comprobar si ya está listo. Si la instalación anterior terminó con un error, puede pedirte permiso para repetirla.',
    createContinueGoesOn: 'Continuar vuelve a comprobar cómo quedó y, si puede, sigue desde el paso donde se detuvo: puede abrir la ventana de Linux o pedirte el permiso de administrador. Si encuentra un entorno con ese nombre y no puede confirmar que es de esta creación, no lo toca y no sigue.',
    createCloseIt: 'Dar por cerrada',
    createCloseConfirmTitle: 'Dar por cerrada esta creación',
    createCloseConfirmNoDelete: 'No se borra nada.',
    createCloseConfirmStays: 'Si el entorno llegó a crearse en parte, se queda en Windows.',
    createCloseConfirmNoResume: 'Después no se podrá continuar esta creación.',
    createCloseConfirmTick: 'Entiendo que esta creación no se podrá continuar después',
    createCloseConfirmGo: 'Sí, darla por cerrada',
    createCloseConfirmBack: 'Volver',
    createCloseElevationWarning: 'Es posible que el primer instalador de Windows siga abierto. Espera a que termine o reinicia Windows antes de darla por cerrada: al cerrarla se permite que empiece otra instalación.',
    createNeedsRemoval: 'Está esperando a que se quite, y esta versión no puede quitarlo desde esta ventana.',
    createResumableIntro: 'Un entorno sin terminar se puede continuar; su nombre solo sigue en uso si llegó a crearse.',
    createShowMore: 'Ver más',
    createShowLess: 'Ver menos',
    createClosedNotice: 'La creación se dio por cerrada. No se borró nada.',
    createResumablePartial: (distro, step) => `La creación de ${distro} quedó sin terminar en el paso «${step}».`,
    createResumableCancelled: (distro, step) => `La creación de ${distro} se canceló en el paso «${step}».`,
    createFallbackError: 'Algo falló al preparar o crear el entorno. Vuelve a intentarlo.',
  },
  en: {
    title: 'This is what your computer has',
    lede: 'Before suggesting anything, we check whether you already have WSL and which environments exist.',
    readOnly: 'This version looks at the computer, can create a new environment, can copy all the environments to the drive you choose and can install what is missing in the environment you choose, in its own terminal. It deletes nothing, and creates or installs nothing unless you ask for it.',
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
    nextNoWsl: 'To work with Linux you need WSL and an environment. You can create one below.',
    nextEmpty: 'WSL is installed, but there are no environments yet. You can create one below.',
    nextSome: 'You can review or complete one of these environments, create another below or make a copy without touching the ones you have.',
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
    // The install step (T5b, X1-X12).
    installTitle: 'Install what is missing',
    installLegend: 'Tick the missing tools you want to install',
    installOpen: 'See what would be installed',
    installNoTools: 'Tick at least one tool to see what would be installed.',
    installPlanning: 'Checking what would be installed…',
    installPlanningCancel: 'Cancel',
    installPlanTitle: 'This is what would be installed:',
    installSharedLibs: 'Some tools share libraries with other programs: apt may update those too.',
    installCounts: (c) => installCountsSentence(c, {
      head: (n) => `apt would add ${n} ${n === 1 ? 'new package' : 'new packages'}`,
      connector: 'It would also ',
      alone: 'apt would ',
      and: ' and ',
      update: (n) => `update ${n} ${n === 1 ? 'package' : 'packages'}`,
      downgrade: (n) => `downgrade ${n} ${n === 1 ? 'package' : 'packages'}`,
      remove: (n) => `remove ${n} ${n === 1 ? 'package' : 'packages'}`,
      unknown: 'How many packages apt would add could not be counted.',
    }),
    installTerminalRoot: 'A terminal window opens. The environment uses root as its default user: it runs as administrator without asking for a password.',
    installTerminalSudo: 'A terminal window opens. Linux may ask for your password there (sudo may remember it for a few minutes): it is not shown while you type it, and the application never sees it.',
    installConsent: 'I have read what would be installed and I want to go on',
    installBackupFirst: 'Before installing, backing up all the environments is recommended; it is not required: ',
    backupLink: 'see the backup',
    installStart: 'Install',
    installBack: 'Go back',
    installRunning: 'The installation goes on in its terminal window. Carry on there; when it ends, this application checks what was installed.',
    installCloseWarning: 'The installation is running in its terminal window: you cannot close this window until it ends.',
    installResultDone: 'Everything attempted was installed.',
    installResultBad: 'The installation did not end well.',
    installReasonNext: 'Repeat the analysis above to see what was installed; you can try the installation again at any time.',
    installOutcomes: { installed: 'Installed', 'still-missing': 'Still missing', 'not-checked': 'Could not be checked', found: 'Present, but the installation did not end well' },
    installNotAttempted: 'Nothing was attempted for:',
    installUnknownError: 'Something failed while preparing or making the installation. Try again from the preview.',
    installNeedsStart: 'The environment is stopped. To install, it has to be started and analysed first: go back to the analysis and press "Start it and review".',
    installReasons: {
      done: '',
      'not-finished': 'The installation did not finish: for example you answered no, or the internet connection failed. Repeat the analysis above to see what was installed; you can try again at any time.',
      'no-privileges': 'Your user has no administrator permission (sudo), or the password was wrong; nothing was installed. Repeat the analysis above to see what was installed.',
      'update-failed': 'The package lists could not be updated; nothing was installed. Check your connection and look at the preview again.',
      'changed-after-update': 'After updating the lists, the planned installation changed; nothing was installed. Look at the preview again and review the new one.',
      'closed-window': 'The terminal window was closed before it finished. Repeat the analysis above to see what was installed.',
      interrupted: 'The installation was interrupted: how far it got is not known. Repeat the analysis above to see what was installed.',
      unknown: 'The installation ended in an unexpected way. Repeat the analysis above to see what was installed.',
    },
    installStates: {
      offered: (v) => `version ${v}`,
      'no-package': 'has no package in apt',
      'not-in-archive': 'is not in the official Ubuntu or Debian archive',
      'third-party': "is only offered by another program's repository, so it is not offered",
      'no-apt-get': 'could not be checked: the package manager is missing (apt-get)',
      'no-apt-cache': 'could not be checked: the package query is missing (apt-cache)',
      'lists-never-downloaded': 'could not be checked: the package lists have never been downloaded',
      'already-installed': 'apt says it is already installed, although the analysis did not find it',
      'no-answer': 'could not be checked: apt gave no reliable answer',
      'timed-out': 'could not be checked: there was no time',
      error: 'could not be checked',
    },
    // Creating a new environment (T5c, S10, S11, S14).
    createTitle: 'Create an environment',
    createNameLabel: 'Name of the new environment',
    createNameHelp: 'Use letters, numbers, dots (.), hyphens (-) and underscores (_), starting with a letter or a number. Up to 64 characters.',
    createPromise: 'First you will see what will be done, changing nothing. It only starts if you confirm it.',
    createPreview: 'See what will be done',
    createPlanning: 'Checking what will be done…',
    createPlanTitle: 'This is what will be done, in order:',
    createPlanName: (name) => `New environment: ${name}`,
    createUntouched: 'Your current environments and the default one are not changed.',
    createPlatformOnly: 'Only WSL2 will be prepared. The environment is created afterwards, with a new preview, after restarting Windows if needed.',
    createStepDetails: {
      wsl2: 'Install WSL2 (Windows asks for administrator permission; a restart may be needed).',
      distro: 'Download Ubuntu 26.04 LTS; it can take several minutes.',
      'linux-user': 'Choose the Linux user and password in a window that Linux itself opens.',
      'wsl-conf': 'Final setup of the environment.',
      'distro-restart': 'Final setup: restart the new environment to apply the changes.',
    },
    createStepNames: {
      wsl2: 'Install WSL2',
      distro: 'Download Ubuntu 26.04 LTS',
      'linux-user': 'Create your Linux user',
      'wsl-conf': 'Configure the environment',
      'distro-restart': 'Restart the new environment',
    },
    createUnknownStep: 'Preparation step',
    createPassword: 'The application never sees or stores the password: you type it in the Linux window.',
    createExit: 'Once you have created the user, type exit in that window to continue.',
    createCancelNote: 'Cancelling only acts between steps: it does not stop a download, the Linux window or the Windows installer.',
    createCancelNoteWslOnly: 'Cancelling only acts between steps: it does not stop the Windows installer.',
    createCloseNote: 'While the environment is being prepared, this window cannot be closed.',
    createConsent: 'I have read what will be done and I want to start',
    createStart: 'Start',
    createBack: 'Go back',
    createRunning: 'Preparing the environment…',
    createNowWsl2: 'Accept the administrator permission Windows asks for.',
    createNowLinuxUser: 'Use the Linux window: create your user and password and, when you finish, type exit in that window.',
    createNowDownloading: 'Ubuntu 26.04 LTS is being downloaded; it can take several minutes. Wait, you do not need to do anything.',
    createNowWaitingRestart: 'Restart Windows yourself and open the application again: the application never restarts Windows.',
    createNowWait: 'Wait; you do not need to do anything now.',
    createCancel: 'Cancel',
    createCancelAccepted: 'It will stop after this step.',
    createCloseWarning: 'The window cannot be closed while the environment is being prepared or created. Cancel and wait for it to finish.',
    createProgressStates: { pending: 'Pending', started: 'Started', checked: 'Checked', skipped: 'Skipped', waiting: 'Waiting', failed: 'Failed' },
    createProgressSigns: { pending: '○', started: '▶', checked: '✓', skipped: '↷', waiting: '⏳', failed: '✗' },
    createResultDone: 'The environment is ready.',
    createResultFresh: 'WSL is ready, but the environment is NOT created yet.',
    createResultFreshNote: 'Only WSL2 was prepared. Creating the environment needs a new preview, after restarting Windows if needed.',
    createFreshPreview: 'See a new preview',
    createResultElevationAmbiguous: 'It is not known whether the WSL2 installation finished. The Windows installer may still be open: let it finish, restart Windows and open the application again. The application never restarts Windows.',
    createResultStates: {
      partial: 'The creation did not finish: it stopped before completing every step.',
      cancelled: 'The creation was cancelled.',
      interrupted: 'The creation was interrupted: how far it got is not known.',
      uncertain: 'It is not known whether the environment was created; it has not been touched.',
      'pending-restart': 'WSL2 is installed, but Windows needs a restart. Restart Windows yourself and open the application again: the application never restarts Windows.',
      'removal-incomplete': 'The created environment could not be removed completely.',
      removed: 'The created environment was removed.',
      closed: 'The creation was closed without touching anything.',
    },
    createResultUncertainUnowned: 'An environment with the requested name appeared, but the application cannot tell whether it created it. It has not been changed or adopted.',
    createResultUnknownState: 'The preparation ended in an unexpected way.',
    createResultStopped: (step, word) => `It stopped at: ${step} (${word}).`,
    createNoDelete: 'Nothing you already had was deleted.',
    createReasonWsl2CommandFailed: 'Windows did not start or did not finish the WSL2 installation. This usually happens when the administrator permission is not accepted.',
    createUnsettled: (distro) => `The creation of ${distro} was left unfinished.`,
    createContinue: 'Continue',
    createContinueChecksOnly: 'Continuing only checks again whether it is ready and never opens a second installer.',
    createContinueRechecks: 'Continuing checks again whether it is ready. If the previous installation ended with an error, it may ask for your permission to repeat it.',
    createContinueGoesOn: 'Continuing checks again how it was left and, if it can, goes on from the step where it stopped: it may open the Linux window or ask for the administrator permission. If it finds an environment with that name and cannot confirm it belongs to this creation, it does not touch it and stops.',
    createCloseIt: 'Close it',
    createCloseConfirmTitle: 'Close this creation',
    createCloseConfirmNoDelete: 'Nothing is deleted.',
    createCloseConfirmStays: 'If an environment was partly created, it stays in Windows.',
    createCloseConfirmNoResume: 'Afterwards this creation cannot be continued.',
    createCloseConfirmTick: 'I understand this creation cannot be continued afterwards',
    createCloseConfirmGo: 'Yes, close it',
    createCloseConfirmBack: 'Go back',
    createCloseElevationWarning: 'The first Windows installer may still be open. Wait for it to finish or restart Windows before closing it: closing it allows another installation to start.',
    createNeedsRemoval: 'It is waiting to be removed, and this version cannot remove it from this window.',
    createResumableIntro: 'An unfinished environment can be continued; its name stays in use only if it was created.',
    createShowMore: 'Show more',
    createShowLess: 'Show less',
    createClosedNotice: 'The creation was closed. Nothing was deleted.',
    createResumablePartial: (distro, step) => `The creation of ${distro} was left unfinished at step "${step}".`,
    createResumableCancelled: (distro, step) => `The creation of ${distro} was cancelled at step "${step}".`,
    createFallbackError: 'Something failed while preparing or creating the environment. Try again.',
  },
};


/** Plain words for every code the backup can answer with (V7): [Spanish, English]. */
const ERRORS = {
  'program-inside-wsl': ['Este programa está dentro de un entorno de Linux. Copia su carpeta a Windows antes de hacer la copia de seguridad.', 'This program is inside a Linux environment. Copy its folder to Windows before backing up.'],
  'refused': ['La petición no viene de esta página.', 'The request does not come from this page.'],
  'busy': ['Ya hay una copia (preparándose o en marcha), un análisis, una instalación o la creación de un entorno en marcha. Espera o cancela.', 'A backup (being prepared or running), an analysis, an install or creating an environment is already going. Wait or cancel.'],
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

/** Plain words for the codes only the install part answers with (X12): [Spanish, English].
 * Codes shared with the backup or the analysis keep their words there. */
const INSTALL_ERRORS = {
  'consent-missing': ['Marca la casilla para confirmar que quieres instalar.', 'Tick the box to confirm you want to install.'],
  'no-preview': ['Primero mira qué se instalaría.', 'First see what would be installed.'],
  'preview-stale': ['Lo que se instalaría cambió desde que lo miraste. Míralo de nuevo.', 'What would be installed changed since you looked at it. Look again.'],
  'nothing-offered': ['El archivo oficial no ofrece nada de lo marcado.', 'The official archive offers nothing of what was ticked.'],
  'no-privileges': ['Tu usuario no tiene permiso de administrador (sudo) en este entorno; nada se puede instalar.', 'Your user has no administrator permission (sudo) in this environment; nothing can be installed.'],
  'privileges-unknown': ['No se pudo saber si tu usuario tiene permiso de administrador (sudo); vuelve a mirar la vista previa.', 'It could not be told whether your user has administrator permission (sudo); look at the preview again.'],
  'removal-reported': ['apt quitaría algún programa para instalar esto; no se ofrece.', 'apt would remove some program to install this; it is not offered.'],
  'simulation-failed': ['La prueba en seco del propio gestor de paquetes falló; no se ofrece.', "The package manager's own dry run failed; it is not offered."],
  'extra-third-party': ['Entrarían paquetes de repositorios que no son oficiales; no se ofrece.', 'Packages from repositories that are not official would come in; it is not offered.'],
  'would-downgrade': ['apt bajaría de versión algún programa; no se ofrece.', 'apt would take some program back to an older version; it is not offered.'],
  'unknown-note': ['La consulta informa de algo que esta página no conoce; no se ofrece.', 'The answer reports something this page does not know; it is not offered.'],
  'bad-language': ['El idioma de la página no se pudo usar para la instalación.', 'The page\'s language could not be used for the installation.'],
  'console-refused': ['No se pudo abrir la ventana de terminal; no se instaló nada.', 'The terminal window could not be opened; nothing was installed.'],
  'other-program-distro': ['Ese entorno pertenece a otro programa y no se completa.', 'That environment belongs to another program and is not completed.'],
  'closing': ['La ventana se está cerrando.', 'The window is closing.'],
};

/** The counts sentence: whole sentences, correct singular and plural, and updates,
 * downgrades and removals only when they are not zero; a count that could not be read is
 * said as such, never shown as a number. */
function installCountsSentence(c, words) {
  // apt's own simulation reports all four together; if any could not be read, none is
  // shown as a number (engine M6).
  if (!['added', 'updated', 'downgraded', 'removed'].every((key) => typeof c[key] === 'number')) return words.unknown;
  const extras = [];
  for (const [key, sentence] of [['updated', words.update], ['downgraded', words.downgrade], ['removed', words.remove]]) {
    if (c[key] > 0) extras.push(sentence(c[key]));
  }
  const joined = () => {
    const last = extras.pop();
    return `${extras.length ? `${extras.join(', ')}${words.and}` : ''}${last}`;
  };
  // Zero added packages are never said: with nothing else non-zero there is no sentence.
  if (c.added === 0) return extras.length ? `${words.alone}${joined()}.` : '';
  const head = `${words.head(c.added)}.`;
  if (!extras.length) return head;
  return `${head} ${words.connector}${joined()}.`;
}

/** Plain words for an install code, in the current language. */
function installWords(code) {
  const entry = INSTALL_ERRORS[code] || ANALYSIS_ERRORS[code] || ERRORS[code];
  if (!entry) return null;
  return lang === 'es' ? entry[0] : entry[1];
}

/** Plain words for the codes the creation part answers with (T5c): [Spanish, English].
 * Codes shared with the other parts keep their words in ERRORS, ANALYSIS_ERRORS or INSTALL_ERRORS. */
const CREATE_ERRORS = {
  'invalid-request': ['La petición no tenía el formato esperado.', 'The request did not have the expected shape.'],
  'invalid-distro-name': ['El nombre no sirve: usa letras, números, puntos (.), guiones (-) y guiones bajos (_), empezando por una letra o un número, hasta 64 caracteres.', 'That name cannot be used: use letters, numbers, dots (.), hyphens (-) and underscores (_), starting with a letter or a number, up to 64 characters.'],
  closing: ['La ventana se está cerrando.', 'The window is closing.'],
  'no-preview': ['Primero mira la vista previa.', 'First look at the preview.'],
  'preview-blocked': ['Esa vista previa está bloqueada: no se puede empezar.', 'That preview is blocked: it cannot start.'],
  'preview-stale': ['La vista previa cambió desde que la miraste. Mírala de nuevo.', 'The preview changed since you looked at it. Look again.'],
  'unfinished-run': ['Ya hay una creación sin terminar; no se puede empezar otra hasta terminarla o darla por cerrada.', 'There is already an unfinished creation; another cannot start until it is finished or closed.'],
  'not-resumable': ['Esa creación no se puede continuar.', 'That creation cannot be continued.'],
  'not-unsettled': ['Esa creación no está sin terminar.', 'That creation is not unfinished.'],
  'acknowledgement-required': ['Falta confirmar que quieres dar la creación por cerrada.', 'Confirmation that you want to close the creation is missing.'],
  'profile-without-wsl': ['El perfil no necesita WSL2.', 'The profile does not need WSL2.'],
  'not-native-windows': ['Esta vista previa solo funciona en Windows.', 'This preview only works on Windows.'],
  'guest-missing': ['La aplicación no tiene el programa de configuración que necesita para crear el entorno.', 'The application is missing the setup program it needs to create the environment.'],
  'bad-language': ['El idioma de la página no se pudo usar para la creación.', 'The page\'s language could not be used for creation.'],
};

/** One correct plain sentence for every journal error code (T5c 6). */
const CREATE_JOURNAL_ERRORS = {
  'journal-corrupt': ['El registro de la creación está dañado; no se puede empezar. Pide ayuda para revisar la carpeta de datos de la aplicación.', 'The creation log is damaged; nothing can start. Ask for help to review the application data folder.'],
  'journal-version': ['El registro de la creación lo escribió otra versión de la aplicación; no se puede empezar. Usa la versión de la aplicación que lo creó.', 'The creation log was written by another version of the application; nothing can start. Use the version of the application that wrote it.'],
  'state-not-private': ['La carpeta de datos de la aplicación puede leerla más gente; no se puede empezar hasta que sea privada. Haz que solo tu usuario pueda leerla.', 'Other people can read the application data folder; nothing can start until it is private. Make it readable only by your user.'],
  'no-state-folder': ['Windows no indica la carpeta de datos de la aplicación, así que no se puede empezar. Comprueba la carpeta de datos de tu usuario en Windows.', 'Windows does not name the application data folder, so nothing can start. Check your user data folder in Windows.'],
  'journal-unwritable': ['No se pudo escribir el registro de la creación; no se puede empezar. Comprueba que la carpeta de datos se puede escribir y vuelve a intentarlo.', 'The creation log could not be written; nothing can start. Check that the data folder can be written and try again.'],
  'invalid-path': ['La carpeta de datos de la aplicación no es una ruta válida; no se puede empezar. Revisa la carpeta de datos de la aplicación.', 'The application data folder is not a valid path; nothing can start. Review the application data folder.'],
  io: ['No se pudo leer la carpeta de datos de la aplicación; no se puede empezar. Vuelve a intentarlo en un momento.', 'The application data folder could not be read; nothing can start. Try again in a moment.'],
  locked: ['Otra copia de la aplicación está usando la carpeta de datos; ciérrala o espera un momento y vuelve a intentarlo.', 'Another copy of the application is using the data folder; close it or wait a moment and try again.'],
};

/** Plain words for the problems and warnings a creation preview can carry (T5c). */
const CREATE_PROBLEMS = {
  'wsl2-unproven': ['Ningún entorno demuestra que WSL2 funcione en este equipo; puede que haga falta reiniciar Windows o activar la virtualización.', 'No environment shows that WSL2 works on this computer; WSL2 may need a Windows restart or virtualization may not be enabled.'],
  'pending-restart': ['WSL está instalado, pero Windows tiene que reiniciarse. Después vuelve a abrir la aplicación.', 'WSL is installed, but Windows needs a restart. Then open the application again.'],
  'platform-not-enabled': ['Windows no pudo activar la parte que WSL2 necesita. WSL puede estar instalado, pero todavía no puede arrancar entornos: activa Plataforma de máquina virtual en las características de Windows y vuelve a intentarlo.', 'Windows could not turn on the part WSL2 needs. WSL may be installed, but it cannot start environments yet: turn on Virtual Machine Platform in Windows features and try again.'],
  'virtualization-off': ['La virtualización está desactivada en este equipo. Reinicia Windows primero y, si sigue igual, actívala en la configuración de la BIOS o UEFI del equipo.', "Virtualization is off on this computer. Restart Windows first and, if it continues, turn it on in the computer's BIOS or UEFI settings."],
  'platform-unproven': ['No se pudo confirmar que WSL2 pueda arrancar en este equipo. Espera un momento y vuelve a comprobarlo.', 'It could not be confirmed that WSL2 can start on this computer. Wait a moment and check again.'],
  'distro-install-failed': ['El entorno no llegó a crearse. No se borró nada de lo que ya tenías. Puedes intentarlo otra vez.', 'The environment was not created. Nothing you already had was deleted. You can try again.'],
  'distro-missing': ['El entorno nuevo existía y ya no está.', 'The new environment existed and is gone now.'],
  'windows-unknown': ['No se pudo leer la versión de Windows.', 'The Windows version could not be read.'],
  'windows-too-old': ['Esta versión de Windows es demasiado antigua para WSL: hace falta la compilación 19041 o posterior.', 'This Windows version is too old for WSL: build 19041 or later is needed.'],
  'wsl-options-unknown': ['No se pudo comprobar qué opciones tiene WSL para instalar.', 'What WSL can install could not be checked.'],
  'wsl-too-old': ['Esta versión de WSL no puede instalar un entorno nuevo con nombre.', 'This WSL version cannot install a new named environment.'],
  'release-not-offered': ['WSL no ofrece Ubuntu 26.04 LTS en este equipo.', 'WSL does not offer Ubuntu 26.04 LTS on this computer.'],
  'release-unknown': ['No se pudo leer la lista de versiones que ofrece WSL.', 'The list of releases WSL offers could not be read.'],
  internal: ['Algo falló dentro del programa.', 'Something failed inside the program.'],
  'wsl-unknown': ['No se pudo comprobar WSL.', 'WSL could not be checked.'],
  'distro-exists': ['Ya existe un entorno con ese nombre; los entornos existentes no se cambian.', 'An environment with that name already exists; existing environments are not changed.'],
  'distro-list-unknown': ['No se pudo leer la lista de entornos instalados.', 'The list of installed environments could not be read.'],
  'registry-unreadable': ['No se pudieron leer los entornos registrados.', 'The registered environments could not be read.'],
};

/** Plain words for why a creation stopped (T5c 5). Unknown codes get a plain sentence,
 * never the raw code. */
const CREATE_REASONS = {
  'command-failed': ['Windows no pudo iniciar o terminar un paso.', 'Windows could not start or finish a step.'],
  'check-failed': ['Un paso terminó, pero su comprobación no pasó.', 'A step finished, but its check did not pass.'],
  'guest-delivery': ['No se pudo enviar la configuración dentro del entorno.', 'The setup could not be sent into the environment.'],
  'guest-answer': ['La configuración dentro del entorno no respondió bien.', 'The setup inside the environment did not answer well.'],
  review: ['La configuración de /etc/wsl.conf tiene otra sección [boot] y hay que revisarla a mano; no se escribió nada.', 'The /etc/wsl.conf file has another [boot] section that needs a person to review it; nothing was written.'],
  'elevation-ambiguous': ['No se sabe si la instalación de WSL2 terminó. El instalador de Windows puede seguir abierto: deja que termine, reinicia Windows y vuelve a abrir la aplicación.', 'It is not known whether the WSL2 installation finished. The Windows installer may still be open: let it finish, restart Windows and open the application again.'],
  'pending-restart': ['Windows necesita reiniciarse antes de continuar. Reinicia Windows y vuelve a comprobarlo.', 'Windows needs a restart before continuing. Restart Windows and check again.'],
  'platform-not-enabled': ['Windows no pudo activar la parte que WSL2 necesita. WSL puede estar instalado, pero todavía no puede arrancar entornos: activa Plataforma de máquina virtual en las características de Windows y vuelve a intentarlo.', 'Windows could not turn on the part WSL2 needs. WSL may be installed, but it cannot start environments yet: turn on Virtual Machine Platform in Windows features and try again.'],
  'virtualization-off': ['La virtualización está desactivada en este equipo. Reinicia Windows primero y, si sigue igual, actívala en la configuración de la BIOS o UEFI del equipo.', "Virtualization is off on this computer. Restart Windows first and, if it continues, turn it on in the computer's BIOS or UEFI settings."],
  'platform-unproven': ['No se pudo confirmar que WSL2 pueda arrancar en este equipo. Espera un momento y vuelve a comprobarlo.', 'It could not be confirmed that WSL2 can start on this computer. Wait a moment and check again.'],
  'distro-install-failed': ['El entorno no llegó a crearse. No se borró nada de lo que ya tenías. Puedes intentarlo otra vez.', 'The environment was not created. Nothing you already had was deleted. You can try again.'],
  'distro-changed': ['El entorno cambió mientras se preparaba; se detuvo antes de tocarlo.', 'The environment changed while it was being prepared; it stopped before touching it.'],
  'distro-unowned': ['El entorno con ese nombre apareció, pero esta creación no puede reclamarlo; no se ha tocado.', 'An environment with that name appeared, but this creation cannot claim it; it has not been touched.'],
  'not-owned': ['Esta creación no tiene ningún entorno propio que pueda tocar; no se ha tocado nada.', 'This creation has no environment of its own it can touch; nothing has been touched.'],
  'plan-changed': ['El plan cambió desde que se preparó; no se ha continuado.', 'The plan changed since it was prepared; it did not continue.'],
  'plan-blocked': ['El plan tiene problemas; no se puede continuar.', 'The plan has problems; it cannot continue.'],
  'authorization-stale': ['Lo que se preparó cambió desde que lo confirmaste.', 'What was prepared changed since you confirmed it.'],
  'still-root': ['El usuario de Linux sigue siendo root; falta crear tu usuario.', 'The Linux user is still root; your user is still missing.'],
  'pre-existing': ['Ya existía un entorno con ese nombre antes de empezar; no se ha tocado.', 'An environment with that name already existed before starting; it has not been touched.'],
  'running-distro': ['La aplicación está abierta dentro de ese entorno, así que no se puede quitar desde ahí.', 'The application is open inside that environment, so it cannot be removed from there.'],
  'not-resumable': ['Esa creación no se puede continuar.', 'That creation cannot be continued.'],
  locked: ['Otra copia de la aplicación está usando la carpeta de datos; vuelve a intentarlo en un momento.', 'Another copy of the application is using the data folder; try again in a moment.'],
  'removal-incomplete': ['No se pudo terminar de quitar el entorno creado.', 'The created environment could not be removed completely.'],
  'registry-unreadable': ['No se pudieron leer los entornos registrados.', 'The registered environments could not be read.'],
  'distro-missing': ['El entorno nuevo existía y ya no está.', 'The new environment existed and is gone now.'],
  'distro-mismatch': ['La configuración se intentó aplicar en otro entorno; no se ha tocado nada.', 'The setup was tried in another environment; nothing has been touched.'],
  'read-conf': ['No se pudo leer la configuración de /etc/wsl.conf; no se ha escrito nada.', 'The /etc/wsl.conf file could not be read; nothing was written.'],
  apply: ['No se pudo aplicar la configuración del entorno.', 'The environment setup could not be applied.'],
};

/** The one lookup of creation codes: the words of creating come first, and the ones shared
 * with the other parts are only used for codes creating has no words for. */
function createEntry(code) {
  return CREATE_ERRORS[code] || CREATE_REASONS[code] || CREATE_PROBLEMS[code] || CREATE_JOURNAL_ERRORS[code]
    || ERRORS[code] || ANALYSIS_ERRORS[code] || INSTALL_ERRORS[code];
}

/** Plain words for a creation error or refusal; an unknown code never reaches the reader. */
function createWords(code) {
  const entry = createEntry(code);
  if (!entry) return TEXTS[lang].createFallbackError;
  return lang === 'es' ? entry[0] : entry[1];
}

/** Plain words for a preview problem or warning; unknown codes get a plain sentence. */
function createProblemWords(code) {
  const entry = CREATE_PROBLEMS[code];
  if (!entry) {
    return lang === 'es' ? 'La vista previa informa de un problema que esta página no conoce.'
      : 'The preview reports a problem this page does not know.';
  }
  return lang === 'es' ? entry[0] : entry[1];
}

/** Plain words for why a creation stopped; unknown codes get a plain sentence. */
function createReasonWords(code) {
  const entry = createEntry(code);
  if (!entry) {
    return lang === 'es' ? 'La preparación no terminó como se esperaba.'
      : 'The preparation did not finish as expected.';
  }
  return lang === 'es' ? entry[0] : entry[1];
}

/** One correct plain sentence for a journal error code, including unknown ones. */
function createJournalSentence(code) {
  const entry = CREATE_JOURNAL_ERRORS[code];
  if (entry) return lang === 'es' ? entry[0] : entry[1];
  return lang === 'es' ? 'No se pudo leer el registro de la creación; no se puede empezar.'
    : 'The creation log could not be read, so nothing can start.';
}

/** The reason a step stopped, with the special truthful words for a refused or failed WSL2
 * install and no doubled punctuation. */
function createStepReasonWords(t, stepId, code) {
  if (stepId === 'wsl2' && code === 'command-failed') return t.createReasonWsl2CommandFailed;
  return createReasonWords(code);
}

/** Two pending-restart problems whose cause must be shown, never only a restart note. */
function pendingRestartCause(code) {
  return code === 'virtualization-off' || code === 'platform-unproven';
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
  $('analysisNotes').setAttribute('aria-label', t.notesLabel);
  renderBackup();
  renderAnalysis();
  renderInstall();
  renderCreate();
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

async function readInventory() {
  try {
    const response = await fetch('/api/inventory', { cache: 'no-store' });
    if (!response.ok) throw new Error(String(response.status));
    return await response.json();
  } catch {
    return null;
  }
}

async function check() {
  state = { kind: 'busy' };
  render();
  const inventory = await readInventory();
  state = inventory ? { kind: 'ready', inventory } : { kind: 'failed' };
  render();
  fetchEnvironments();
}

/** Reads the inventory and environment list once after a creation run this page saw end,
 * without hiding the creation result, losing the focus or jumping the scroll. */
async function refreshAfterCreate() {
  const inventory = await readInventory();
  if (!inventory) return;
  state = { kind: 'ready', inventory };
  await fetchEnvironments();
  // Keep what the user has on screen and where the keyboard is while the lists redraw.
  const focused = document.activeElement;
  const scroll = window.scrollY;
  render();
  if (focused && focused.id && document.getElementById(focused.id) &&
      document.getElementById(focused.id).getClientRects().length && document.activeElement !== focused) {
    focused.focus({ preventScroll: true });
  }
  if (Math.abs(window.scrollY - scroll) > 1) window.scrollTo(0, scroll);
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
    const before = analysis && analysis.phase === 'done' && analysis.result
      ? `${analysis.result.guid}|${analysis.result.state}` : null;
    analysis = next;
    const after = next.phase === 'done' && next.result ? `${next.result.guid}|${next.result.state}` : null;
    // Another environment, another analysis or a result that no longer has missing tools:
    // a shown install preview or result belongs to the old analysis and is discarded (X6).
    if (changed || before !== after) discardInstallIfStale();
  } catch {
    // The last state stays on the page; the next poll tries again.
  }
  renderAnalysis();
}

/** Discards an install preview or result when it no longer belongs to the shown analysis. */
function discardInstallIfStale() {
  if (!install || install.phase === 'idle' || install.phase === 'running') return;
  const result = analysis && analysis.phase === 'done' && analysis.result;
  const matches = result && result.state === 'analysed' && install.preview && install.preview.guid === result.guid
    && missingTools().length > 0;
  if (!matches) discardInstall();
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
  const installBusy = install && (install.phase === 'planning' || install.phase === 'running');
  const createBusy = create && (create.phase === 'planning' || create.phase === 'running');
  return Boolean((analysis && analysis.phase === 'checking') || backupBusy || installBusy || createBusy);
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
  discardInstall();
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
  discardInstall();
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
$('analysisCancel').addEventListener('click', () => { discardInstall(); actAnalysis('/api/analysis/cancel', {}); });
$('analysisStopBack').addEventListener('click', () => { discardInstall(); actAnalysis('/api/analysis/cancel', {}); });
$('analysisBack').addEventListener('click', () => { discardInstall(); actAnalysis('/api/analysis/cancel', {}); });
// Choosing another environment discards any install preview and consent of the old one (X6).
$('envList').addEventListener('change', () => { discardInstall(); });

// --- The install step's actions (T5b, X1-X12) ---------------------------------

/** True while an install request is on its way: a second one in that window is ignored. */
let installStarting = false;
// The install step always sends allowStart: false: it only works on the environment the
// analysis already opened; a stopped environment gets the needs-start guidance instead.
const INSTALL_ALLOW_START = false;

$('installOpen').addEventListener('click', async () => {
  // Every preview needs its own confirmation: the consent tick of the last one is taken
  // away here, whatever the preview id says (X6).
  clearInstallConsent();
  const result = analysis && analysis.phase === 'done' && analysis.result;
  const ids = Array.from(document.querySelectorAll('#installTools input:checked')).map((input) => input.dataset.id);
  // The page sends only the GUID of the analysed environment and the ticked ids — never
  // package names or versions, which the engine derives from its own table (X1, X12).
  if (installStarting || !result || !ids.length) return;
  installStarting = true;
  try {
    await actInstall('/api/install/preview', { guid: result.guid, ids, allowStart: INSTALL_ALLOW_START });
  } finally {
    installStarting = false;
  }
});

$('installCancel').addEventListener('click', () => actInstall('/api/install/cancel', {}));

$('installConsent').addEventListener('change', () => {
  // The consent tick is the only consent (X6): without it, nothing starts. It is given for
  // the preview shown, so a change of tools or preview takes it away.
  if (install && install.preview && $('installConsent').checked) installConsentFor = install.preview.previewId;
  else installConsentFor = null;
  $('installStart').disabled = !$('installConsent').checked;
});

$('installStart').addEventListener('click', async () => {
  const result = analysis && analysis.phase === 'done' && analysis.result;
  const preview = install && install.phase === 'ready' ? install.preview : null;
  if (installStarting || !result || !preview) return;
  const ids = Array.from(document.querySelectorAll('#installTools input:checked')).map((input) => input.dataset.id);
  // The consent is bound to THIS preview id, this environment and these tools (X6): checked
  // explicitly here, not only by the disabled button, so a stale plan sends nothing.
  const previewIds = (preview.tools || []).map((tool) => tool.id);
  if (!$('installConsent').checked || installConsentFor !== preview.previewId
      || preview.guid !== result.guid || !ids.length || !ids.every((id) => previewIds.includes(id))) {
    clearInstallConsent();
    return;
  }
  installStarting = true;
  // The consent is spent: a later preview of the same id needs a new tick.
  clearInstallConsent();
  try {
    // The language the terminal will speak travels here (X6, X7).
    await actInstall('/api/install/start', { guid: result.guid, ids, previewId: preview.previewId, consent: true, lang, allowStart: INSTALL_ALLOW_START });
  } finally {
    installStarting = false;
  }
  if (install && install.phase === 'running') $('installRunText').focus();
});

$('installBack').addEventListener('click', () => actInstall('/api/install/cancel', {}));
$('installResultBack').addEventListener('click', () => actInstall('/api/install/cancel', {}));
$('installErrorBack').addEventListener('click', () => actInstall('/api/install/cancel', {}));

// Any change of tools while a preview is shown clears the consent (X6): the plan is left
// and the shown preview is discarded, so a stale plan can never be started.
$('installTools').addEventListener('change', (event) => {
  const input = event.target.closest('input[data-id]');
  if (!input) return;
  if (input.checked) installTicks.add(input.dataset.id); else installTicks.delete(input.dataset.id);
  if (install && install.phase === 'ready') {
    clearInstallConsent();
    actInstall('/api/install/cancel', {});
  }
  updateInstallOpen();
});

/** Discards any shown install preview or result with its consent and ticks: called when the
 * analysis goes back, another environment is chosen or a new analysis starts (X6). */
async function discardInstall() {
  clearInstallConsent();
  installTicks = null;
  installTicksKey = null;
  buildInstallTools.key = '';
  if (install && ['ready', 'planning', 'finished', 'error'].includes(install.phase)) {
    await actInstall('/api/install/cancel', {});
  }
}
// --- The install step (T5b, X1-X12) -------------------------------------------

let install = null;
/** The ticked missing tools (X1): the page only ever sends ids the engine knows. */
let installTicks = null;
/** The missing tool ids the ticks were last initialised for, so a language change keeps
 * deselections while a new set of missing tools starts ticked. */
let installTicksKey = null;
/** Writes the consent tick and the Start button back to "not given". */
function clearInstallConsent() {
  installConsentFor = null;
  const tick = $('installConsent');
  if (tick) tick.checked = false;
  const start = $('installStart');
  if (start) start.disabled = true;
}
/** The code of the last refused install request; it stays until the user tries again. */
let installRefusal = null;
/** The phase the page last saw, so a stale refusal dies with its step. */
let installPhaseSeen = null;
/** Every install action takes a new epoch before dispatch; a poll started before it (or
 * older than one already applied) is discarded (X12, like the analysis). */
let installEpoch = 0;
let installPollApplied = 0;
/** The preview id the consent tick was given for (X6): any change of tools or preview
 * clears it, and a start only carries the consent of the preview shown. */
let installConsentFor = null;
/** What the result last showed, so an unchanged result is not drawn again every second. */
let installDrawn = '';

async function postInstall(path, body) {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Wwm-Token': install ? install.token : '' },
    body: JSON.stringify(body),
  });
  try {
    return await response.json();
  } catch {
    return { ok: false, code: 'refused' };
  }
}

async function pollInstall() {
  const asked = ++pollSeq;
  const epoch = installEpoch;
  try {
    const response = await fetch('/api/install/state', { cache: 'no-store' });
    if (!response.ok) return;
    const next = await response.json();
    if (epoch !== installEpoch || asked < installPollApplied) return;
    installPollApplied = asked;
    // A refusal belongs to the step it answered: when the phase moves on, it must not stay.
    if (next.phase !== installPhaseSeen) {
      installRefusal = null;
      installPhaseSeen = next.phase;
    }
    install = next;
  } catch {
    // The last state stays on the page; the next poll tries again.
  }
  renderInstall();
}

/** Sends one install action and shows why it was refused, if it was. */
async function actInstall(path, body) {
  installRefusal = null;
  const epoch = ++installEpoch;
  try {
    const answer = await postInstall(path, body);
    if (epoch === installEpoch && !answer.ok) {
      installRefusal = answer.code;
      if (answer.code === 'busy') busyRefusedAt = ++pollSeq;
    }
  } catch {
    if (epoch === installEpoch) installRefusal = 'no-connection';
  }
  await pollInstall();
}

/** The missing tools of the finished analysis: the install step only appears for them
 * (X1). An analysis still running, a needs-start answer or an error offer nothing. */
function missingTools() {
  const result = analysis && analysis.phase === 'done' && analysis.result;
  if (!result || result.state !== 'analysed') return [];
  return result.tools.filter((tool) => tool.state === 'missing');
}

/** The plain words for one tool of the preview: the exact version, or why it is not
 * offered or not known — never a raw code (X3, X4). */
function previewWords(tool) {
  const t = TEXTS[lang].installStates;
  if (tool.state === 'offered' && tool.version) return t.offered(tool.version);
  return t[tool.reason] || t.error;
}

/** X4: when the engine would refuse, the install button is not offered and the reason is
 * said. It mirrors engine install_run::run exactly: a stopped environment first, nothing
 * offered, the preview's notes in their own order (the first decides), then root/sudo. */
const NOTE_REFUSALS = {
  'would-remove': 'removal-reported',
  'simulation-failed': 'simulation-failed',
  'extra-third-party': 'extra-third-party',
  'would-downgrade': 'would-downgrade',
};
function installRefusalOf(preview) {
  if (preview.state === 'needs-start') return 'needs-start';
  const offered = (preview.tools || []).filter((tool) => tool.state === 'offered');
  if (!offered.length) return 'nothing-offered';
  const note = (preview.notes || [])[0];
  if (note !== undefined) return NOTE_REFUSALS[note] || 'unknown-note';
  // Engine J5: root true, or root false with sudo true, may go on; root false with sudo
  // false is no-privileges; everything unproven (null) is privileges-unknown.
  if (preview.root === true || preview.sudo === true) return null;
  if (preview.root === false && preview.sudo === false) return 'no-privileges';
  return 'privileges-unknown';
}

// --- The install step (T5b, X1-X12) -------------------------------------------

/** The chooser of missing tools (X1): one tick per missing tool, all ticked by default.
 * Built again when the analysis changes, so a redraw never undoes a new result's tools. */
function buildInstallTools(missing) {
  const t = TEXTS[lang];
  const key = `${lang}|${missing.map((tool) => tool.id).join(',')}`;
  if (key === buildInstallTools.key && $('installTools').children.length) return;
  buildInstallTools.key = key;
  // The ticks are reset only when the missing tools themselves change, never by a language
  // change: a deselected tool stays deselected (X6).
  const idsKey = missing.map((tool) => tool.id).join(',');
  if (installTicks === null || installTicksKey !== idsKey) {
    installTicks = new Set(missing.map((tool) => tool.id));
    installTicksKey = idsKey;
  }
  const box = $('installTools');
  const focused = box.contains(document.activeElement);
  box.replaceChildren();
  for (const tool of missing) {
    const label = document.createElement('label');
    label.className = 'choice';
    const input = document.createElement('input');
    input.type = 'checkbox';
    input.dataset.id = tool.id;
    input.checked = installTicks.has(tool.id);
    label.append(input, document.createTextNode(` ${t.tools[tool.id] || tool.id}`));
    box.append(label);
  }
  if (focused) box.querySelector('input')?.focus();
}

function renderInstall() {
  const t = TEXTS[lang];
  const missing = missingTools();
  const phase = install ? install.phase : 'idle';
  // X1: the step appears only after a finished analysis with at least one missing tool;
  // a running preview, a shown plan, an open terminal, a result and an error stay visible
  // on their own, without offering a stale chooser.
  const visible = Boolean(missing.length || phase !== 'idle');
  $('install').hidden = !visible;
  if ($('install').hidden) return;
  const focused = $('install').contains(document.activeElement) ? document.activeElement : null;
  buildInstallTools(missing);
  updateInstallOpen();
  const choosing = phase === 'idle';
  $('installChoose').hidden = !choosing;
  $('installPlanning').hidden = phase !== 'planning';
  $('installPlan').hidden = phase !== 'ready';
  $('installRun').hidden = phase !== 'running';
  $('installResult').hidden = phase !== 'finished';
  $('installErrorRow').hidden = phase !== 'error';
  $('installCloseWarning').hidden = !(phase === 'running' && install.closeRequested);
  if (phase === 'planning') {
    $('installElapsed').textContent = t.elapsed(install.elapsed || 0);
  }
  if (phase === 'running') {
    $('installRunElapsed').textContent = t.elapsed(install.elapsed || 0);
  }
  if (phase === 'finished') {
    $('installResultElapsed').textContent = t.elapsed(install.elapsed || 0);
  }
  // Consent lives only while its own ready plan is on screen (X6): leaving ready (running,
  // idle, planning, finished, error) or arriving at a different preview id takes it away.
  if (phase !== 'ready') clearInstallConsent();
  if (phase === 'ready' && install.preview && installConsentFor !== install.preview.previewId) {
    clearInstallConsent();
  }
  if (renderInstall.phase !== phase) {
    renderInstall.phase = phase;
    installDrawn = '';
  }
  if (phase === 'ready') renderInstallPlan(t, install.preview);
  if (phase === 'finished') renderInstallResult(t, install.result);
  // A busy refusal stays until fresh polls of both parts report nothing busy (X8, W6).
  if (installRefusal === 'busy' && !busyRefusalStillTrue() &&
      backupFresh > busyRefusedAt && installFreshOf() > busyRefusedAt) installRefusal = null;
  const code = installRefusal || (phase === 'error' && install.error && install.error.code);
  // An unknown code falls back to localized words, never to the raw code (X12).
  say($('installError'), code ? installWords(code) || t.installUnknownError : '');
  // The control in use may have just disappeared: the keyboard stays inside the section,
  // on the Back when the plan or the error has one, never on a hidden button.
  const active = document.activeElement;
  const kept = active && $('install').contains(active) && active.getClientRects().length;
  if (focused && !focused.getClientRects().length && !kept) {
    const next = { planning: 'installStatus', running: 'installRunText', finished: 'installResultState', error: 'installErrorBack' }[phase];
    if (next) {
      $(next).focus();
    } else if (phase === 'ready' && $('installGo').hidden) {
      $('installBack').focus();
    } else {
      ($('installTools').querySelector('input:checked') || $('installOpen'))?.focus();
    }
  }
}

/** With no tool ticked the preview button is disabled and a short visible note says why. */
function updateInstallOpen() {
  const any = document.querySelectorAll('#installTools input:checked').length > 0;
  $('installOpen').disabled = !any;
  say($('installNoTools'), any ? '' : TEXTS[lang].installNoTools);
}

function installFreshOf() {
  return installPollApplied || 0;
}

/** The shown preview (X3, X4, X5, X6, X7): per tool the exact version or plain words, the
 * totals by apt's own simulation, the shared-libraries note, the backup recommendation, the
 * terminal explanation and the consent tick bound to this preview id. When the engine
 * would refuse, the reason is said and no install button is offered. */
function renderInstallPlan(t, preview) {
  const key = JSON.stringify([lang, preview]);
  if (key === installDrawn) return;
  installDrawn = key;
  const list = $('installPlanTools');
  list.replaceChildren();
  for (const tool of preview.tools) {
    const item = document.createElement('li');
    item.textContent = `${t.tools[tool.id] || tool.id} — ${previewWords(tool)}`;
    if (tool.state === 'unknown') item.className = 'warn';
    list.append(item);
  }
  say($('installCounts'), t.installCounts({
    added: preview.extraPackages ?? '?', updated: preview.updatedPackages ?? '?',
    downgraded: preview.downgradedPackages ?? '?', removed: preview.removePackages ?? '?',
  }));
  // X7: before consent, say truthfully who asks for the password: a root default user runs
  // as administrator with none; otherwise Linux may ask (sudo can remember it for a while),
  // hidden while typing and never seen by the application.
  $('installTerminal').textContent = preview.root === true ? t.installTerminalRoot : t.installTerminalSudo;
  // X5: a backup is recommended before installing, never required — a link to that section.
  const recommendation = $('installBackupFirst');
  recommendation.replaceChildren(document.createTextNode(t.installBackupFirst));
  const link = document.createElement('a');
  link.href = '#backup';
  link.textContent = t.backupLink;
  recommendation.append(link);
  // X4: the button is not offered when the engine would refuse; the reason is said (and
  // an unknown refusal or the stopped environment gets its localized words, never a code).
  const refusal = installRefusalOf(preview);
  const refusalText = !refusal ? ''
    : refusal === 'needs-start' ? t.installNeedsStart
    : installWords(refusal) || t.installUnknownError;
  $('installPlanRefusal').textContent = refusalText;
  $('installPlanRefusal').hidden = !refusal;
  $('installGo').hidden = Boolean(refusal);
  if (refusal) {
    clearInstallConsent();
  } else {
    // The consent is bound to this preview id: any change of tools or preview clears it.
    const tick = $('installConsent');
    if (installConsentFor !== preview.previewId) clearInstallConsent();
    $('installStart').disabled = !tick.checked;
  }
}

/** The result of the fresh analysis (X10): success only when the run ended well AND every
 * attempted tool is installed; a present tool after a bad end is said as found but not
 * finished well; the tools nothing was attempted for are named. */
function renderInstallResult(t, result) {
  const key = JSON.stringify([lang, result]);
  if (key === installDrawn) return;
  installDrawn = key;
  const attempted = result.tools || [];
  const allInstalled = result.reason === 'done' && attempted.length > 0
    && attempted.every((tool) => tool.outcome === 'installed');
  say($('installResultState'), allInstalled ? t.installResultDone : t.installResultBad);
  // The bad end always carries its reason and what to do next (X10).
  const reason = t.installReasons[result.reason] || (allInstalled ? '' : t.installReasonNext);
  say($('installResultReason'), allInstalled ? '' : reason);
  const list = $('installResultTools');
  list.replaceChildren();
  for (const tool of attempted) {
    const item = document.createElement('li');
    const word = tool.outcome === 'installed' && !allInstalled ? t.installOutcomes.found : t.installOutcomes[tool.outcome];
    item.textContent = `${t.tools[tool.id] || tool.id} — ${word}`;
    list.append(item);
  }
  const notAttempted = $('installNotAttempted');
  if (result.notAttempted && result.notAttempted.length) {
    notAttempted.textContent = `${t.installNotAttempted} ${result.notAttempted.map((id) => t.tools[id] || id).join(', ')}.`;
    notAttempted.hidden = false;
  } else {
    notAttempted.hidden = true;
  }
}

// --- Creating a new environment (T5c, S10, S11, S14) --------------------------

let create = null;
/** The code of the last refused creation request; it stays until the user tries again. */
let createRefusal = null;
/** The phase (or error code) the page last saw, so a stale refusal dies with its step. */
let createPhaseSeen = null;
/** Every creation action takes a new epoch before dispatch; a poll started before it (or
 * older than one already applied) is discarded and never lands on newer state. */
let createEpoch = 0;
let createPollApplied = 0;
/** The planId the consent tick was given for: any change of name or new preview clears it. */
let createConsentFor = null;
/** True while a creation request is on its way: a second one in that window is ignored. */
let createStarting = false;
/** True when the user went Back to the name form instead of showing the program's plan,
 * result or error; a new preview clears it. */
let createShowForm = false;
/** True once the user typed in the name field, so a poll never overwrites it. */
let createNameTouched = false;
/** Keys of the last drawn lists, so polls do not rebuild what did not change. */
let createPlanKey = '';
let createProgressKey = '';
let createRunsKey = '';
/** True from an accepted Start or Continue, or a run seen running, until its end is seen. */
let createAwaitingEnd = false;
/** Set once when this page sees running -> finished, so the inventory is read again once. */
let createRefreshPending = false;
/** Page-side elapsed time while running (the state carries no start time). */
let createStartedAt = null;
/** Inline close confirmation open for this unsettled run id, and the tick given for it. */
let createSettleOpenFor = null;
let createSettleTickFor = null;
/** The run, state and installer doubt last seen unsettled: a change clears the tick, a language change keeps it. */
let createUnsettledKeySeen = '';
/** True when the rest of the resumable list is shown (more than three entries). */
let createResumableExpanded = false;
/** True right after a creation was closed, until the next creation action. */
let createClosedNoticeOn = false;
/** Server sends resumable runs oldest first; the page shows the newest ones first, this many
 * before the show-more button. */
const CREATE_RESUMABLE_LIMIT = 3;

/** A sensible new name that is not one of the environments already listed. */
function suggestedCreateName() {
  const distros = inventoryDistros() || [];
  const taken = new Set(distros.map((one) => String(one.name).toLowerCase()));
  const base = 'Ubuntu-26.04';
  if (!taken.has(base.toLowerCase())) return base;
  for (let n = 2; ; n += 1) {
    const candidate = `${base}-${n}`;
    if (!taken.has(candidate.toLowerCase())) return candidate;
  }
}

/** Fills the suggested name until the user types something of their own. */
function syncCreateNameSuggestion() {
  const input = $('createName');
  if (!input || createNameTouched) return;
  const suggested = suggestedCreateName();
  if (input.value !== suggested) input.value = suggested;
}

/** Writes the consent tick and the Start button back to "not given". */
function clearCreateConsent() {
  createConsentFor = null;
  const tick = $('createConsent');
  if (tick) tick.checked = false;
  const start = $('createStart');
  if (start) start.disabled = true;
}

/** True when the backend would refuse a new start because of the journal. */
function createJournalBlocked() {
  return Boolean(create && (create.unsettled || create.journalError));
}

async function postCreate(path, body) {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Wwm-Token': create ? create.token : '' },
    body: JSON.stringify(body),
  });
  try {
    return await response.json();
  } catch {
    return { ok: false, code: 'internal-error' };
  }
}

async function pollCreate() {
  const asked = ++pollSeq;
  const epoch = createEpoch;
  try {
    const response = await fetch('/api/create/state', { cache: 'no-store' });
    if (!response.ok) return;
    const next = await response.json();
    if (epoch !== createEpoch || asked < createPollApplied) return;
    createPollApplied = asked;
    const errorCode = next.phase === 'error' && next.error ? next.error.code : null;
    const episode = errorCode ? `error:${errorCode}` : next.phase;
    if (episode !== createPhaseSeen) {
      createRefusal = null;
      createPhaseSeen = episode;
    }
    const previousPhase = create ? create.phase : null;
    create = next;
    // The page refreshes the inventory once when a run it started or saw running ends, even
    // if no poll saw it running; never in a loop.
    if (next.phase === 'running') createAwaitingEnd = true;
    if (createAwaitingEnd && ['finished', 'error'].includes(next.phase)) {
      createAwaitingEnd = false;
      createRefreshPending = true;
    }
    // A new preview arriving from the backend after another phase shows its plan again,
    // unless the user is still on the form of the same ready phase (Back).
    if (previousPhase && previousPhase !== next.phase && next.phase === 'ready') {
      createShowForm = false;
      createPlanKey = '';
    }
    if (next.phase === 'running') {
      if (previousPhase !== 'running' || createStartedAt === null) createStartedAt = Date.now();
    } else {
      createStartedAt = null;
    }
  } catch {
    // The last state stays on the page; the next poll tries again.
  }
  renderCreate();
  if (createRefreshPending) {
    createRefreshPending = false;
    // Not awaited: reading the computer can take a minute and the other parts keep polling.
    refreshAfterCreate().catch(() => {});
  }
}

/** Sends one creation action and shows why it was refused, if it was. */
async function actCreate(path, body) {
  createRefusal = null;
  createClosedNoticeOn = false;
  const epoch = ++createEpoch;
  let answer = null;
  try {
    answer = await postCreate(path, body);
    if (answer.ok && (path === '/api/create/start' || path === '/api/create/resume')) createAwaitingEnd = true;
    if (epoch === createEpoch && !answer.ok) {
      createRefusal = answer.code;
      createSettleTickFor = null;
      if (answer.code === 'busy') busyRefusedAt = ++pollSeq;
    }
  } catch {
    if (epoch === createEpoch) {
      createRefusal = 'no-connection';
      createSettleTickFor = null;
    }
    answer = null;
  }
  await pollCreate();
  return answer;
}

/** Sends Continue for one reported run and handles the shared response path. */
async function continueCreateRun(runId) {
  createStarting = true;
  let answer = null;
  try {
    answer = await actCreate('/api/create/resume', { run: runId, lang });
  } finally {
    createStarting = false;
  }
  // Only an accepted Continue leaves the form: a refused one must not show an old result.
  if (answer && answer.ok) {
    createShowForm = false;
    createPlanKey = '';
  }
  renderCreate();
  if (answer && answer.ok && create && create.phase === 'running') $('createRunStatus').focus();
  return answer;
}

/** The elapsed time while running: the state's own field if a future backend carries one,
 * otherwise whole seconds since this page first saw the run running. */
function createElapsedSeconds() {
  if (create && typeof create.elapsed === 'number') return Math.max(0, Math.floor(create.elapsed));
  if (createStartedAt === null) return 0;
  return Math.max(0, Math.floor((Date.now() - createStartedAt) / 1000));
}

/** The notices of the creation journal: unfinished creations, resumable creations and
 * journal errors. No continue or settle buttons are built here (unit 4 adds its controls
 * next to each notice, keyed by the id in `data-run`); while the journal blocks a start the
 * notice stands alone. */
function renderCreateRuns(t) {
  const unsettled = (create && create.unsettled) || null;
  const resumable = (create && create.resumable) || [];
  // The tick belongs to one run, state and installer warning: a change of any clears it, while a
  // language change keeps it because the run and its state are the same.
  const unsettledKey = unsettled ? `${unsettled.run}|${unsettled.state}|${unsettled.elevationUncertain}` : '';
  if (unsettledKey !== createUnsettledKeySeen) {
    createUnsettledKeySeen = unsettledKey;
    createSettleTickFor = null;
    if (!unsettled || (createSettleOpenFor && createSettleOpenFor !== unsettled.run)) createSettleOpenFor = null;
  }
  if (unsettled && !unsettled.canSettle && createSettleOpenFor === unsettled.run) {
    createSettleOpenFor = null;
    createSettleTickFor = null;
  }
  if (createSettleTickFor && (!unsettled || createSettleTickFor !== unsettled.run)) createSettleTickFor = null;
  if (resumable.length <= CREATE_RESUMABLE_LIMIT) createResumableExpanded = false;
  const key = JSON.stringify([lang, create && create.unsettled, create && create.journalError, resumable,
    createSettleOpenFor, createSettleTickFor, createResumableExpanded]);
  if (key === createRunsKey && $('createRuns').childElementCount) return;
  createRunsKey = key;
  const box = $('createRuns');
  const oldActive = box.contains(document.activeElement) ? document.activeElement : null;
  const focusKey = oldActive ? oldActive.dataset.focusKey || oldActive.id : null;
  const oldCard = oldActive ? oldActive.closest('.createUnsettled, .createResumableItem') : null;
  const oldCardKind = oldCard ? (oldCard.classList.contains('createUnsettled') ? 'createUnsettled' : 'createResumableItem') : null;
  const oldCardRun = oldCard ? oldCard.dataset.run : null;
  box.replaceChildren();
  if (!create) return;
  if (create.journalError) {
    const notice = document.createElement('p');
    notice.className = 'notice warn';
    notice.setAttribute('role', 'alert');
    notice.textContent = createJournalSentence(create.journalError.code);
    box.append(notice);
  }
  if (unsettled) {
    const card = document.createElement('div');
    card.className = 'createCard createUnsettled';
    card.tabIndex = -1;
    card.dataset.run = unsettled.run;
    card.dataset.focusKey = `card:${unsettled.run}`;
    card.setAttribute('role', 'group');
    card.setAttribute('aria-label', t.createUnsettled(unsettled.distro));
    const text = document.createElement('p');
    text.className = 'createCardText';
    const elevationSentence = unsettled.elevationUncertain &&
      (unsettled.state === 'interrupted' || unsettled.state === 'pending-restart');
    const pendingCause = !elevationSentence && unsettled.state === 'pending-restart' &&
      pendingRestartCause(unsettled.code);
    const stateSentence = elevationSentence
      ? t.createResultElevationAmbiguous
      : pendingCause ? createReasonWords(unsettled.code)
        : (t.createResultStates[unsettled.state] || t.createResultUnknownState);
    const parts = [t.createUnsettled(unsettled.distro), stateSentence];
    if (unsettled.needsRemoval) parts.push(t.createNeedsRemoval);
    text.textContent = parts.join(' ');
    card.append(text);
    const canContinue = Boolean(unsettled.canResume && !unsettled.needsRemoval);
    if (canContinue) {
      const hint = document.createElement('p');
      hint.className = 'createContinueHint';
      // Only an uncertain install is never repeated; a failed one may be, with permission.
      hint.textContent = unsettled.elevationUncertain ? t.createContinueChecksOnly
        : unsettled.state === 'pending-restart' ? t.createContinueRechecks : t.createContinueGoesOn;
      card.append(hint);
    }
    const actions = document.createElement('div');
    actions.className = 'row createCardActions';
    if (canContinue) {
      const cont = document.createElement('button');
      cont.type = 'button';
      cont.textContent = t.createContinue;
      cont.dataset.createAction = 'continue-unsettled';
      cont.dataset.run = unsettled.run;
      cont.dataset.focusKey = `continue-unsettled:${unsettled.run}`;
      actions.append(cont);
    }
    if (unsettled.canSettle) {
      const close = document.createElement('button');
      close.type = 'button';
      close.textContent = t.createCloseIt;
      close.dataset.createAction = 'open-close';
      close.dataset.run = unsettled.run;
      close.dataset.focusKey = `close:${unsettled.run}`;
      actions.append(close);
    }
    if (actions.childElementCount) card.append(actions);
    if (unsettled.canSettle && createSettleOpenFor === unsettled.run) {
      const confirm = document.createElement('div');
      confirm.className = 'createSettleBox';
      confirm.dataset.run = unsettled.run;
      confirm.setAttribute('role', 'group');
      confirm.setAttribute('aria-label', t.createCloseConfirmTitle);
      const title = document.createElement('p');
      title.className = 'createSettleTitle';
      title.textContent = t.createCloseConfirmTitle;
      confirm.append(title);
      for (const sentence of [t.createCloseConfirmNoDelete, t.createCloseConfirmStays, t.createCloseConfirmNoResume]) {
        const line = document.createElement('p');
        line.textContent = sentence;
        confirm.append(line);
      }
      if (unsettled.elevationUncertain) {
        const warning = document.createElement('p');
        warning.className = 'createSettleWarning';
        warning.setAttribute('role', 'alert');
        warning.textContent = t.createCloseElevationWarning;
        confirm.append(warning);
      }
      const label = document.createElement('label');
      label.className = 'confirm';
      const tick = document.createElement('input');
      tick.type = 'checkbox';
      tick.dataset.createTick = unsettled.run;
      tick.dataset.focusKey = `settle-tick:${unsettled.run}`;
      tick.checked = createSettleTickFor === unsettled.run;
      const tickText = document.createElement('span');
      tickText.textContent = t.createCloseConfirmTick;
      label.append(tick, tickText);
      confirm.append(label);
      const buttons = document.createElement('div');
      buttons.className = 'row';
      const go = document.createElement('button');
      go.type = 'button';
      go.textContent = t.createCloseConfirmGo;
      go.dataset.createAction = 'confirm-close';
      go.dataset.run = unsettled.run;
      go.dataset.focusKey = `settle-confirm:${unsettled.run}`;
      go.disabled = createSettleTickFor !== unsettled.run;
      const back = document.createElement('button');
      back.type = 'button';
      back.textContent = t.createCloseConfirmBack;
      back.dataset.createAction = 'cancel-close';
      back.dataset.run = unsettled.run;
      back.dataset.focusKey = `settle-cancel:${unsettled.run}`;
      buttons.append(go, back);
      confirm.append(buttons);
      card.append(confirm);
    }
    box.append(card);
  }
  if (resumable.length) {
    const intro = document.createElement('p');
    intro.className = 'createResumableIntro';
    intro.textContent = t.createResumableIntro;
    box.append(intro);
    if (!unsettled) {
      const hint = document.createElement('p');
      hint.className = 'createContinueHint';
      hint.textContent = t.createContinueGoesOn;
      box.append(hint);
    }
    // The server sends resumable runs oldest first; the page lists newest first.
    const ordered = resumable.slice().reverse();
    const shown = createResumableExpanded ? ordered : ordered.slice(0, CREATE_RESUMABLE_LIMIT);
    const list = document.createElement('ul');
    list.className = 'createResumableList';
    for (const run of shown) {
      const item = document.createElement('li');
      item.className = 'createResumableItem';
      item.tabIndex = -1;
      item.dataset.run = run.run;
      item.dataset.focusKey = `item:${run.run}`;
      const text = document.createElement('p');
      text.className = 'createResumableText';
      const step = t.createStepNames[run.step] || t.createUnknownStep;
      const first = run.state === 'cancelled'
        ? t.createResumableCancelled(run.distro, step)
        : t.createResumablePartial(run.distro, step);
      const parts = [first];
      if (run.code) parts.push(createStepReasonWords(t, run.step, run.code));
      text.textContent = parts.join(' ');
      item.append(text);
      if (!unsettled) {
        const cont = document.createElement('button');
        cont.type = 'button';
        cont.textContent = t.createContinue;
        cont.setAttribute('aria-label', `${t.createContinue}: ${run.distro}`);
        cont.dataset.createAction = 'continue-resumable';
        cont.dataset.run = run.run;
        cont.dataset.focusKey = `continue-resumable:${run.run}`;
        item.append(cont);
      }
      list.append(item);
    }
    box.append(list);
    if (ordered.length > CREATE_RESUMABLE_LIMIT) {
      const more = document.createElement('button');
      more.type = 'button';
      more.className = 'createShowMore';
      more.textContent = createResumableExpanded ? t.createShowLess : t.createShowMore;
      more.dataset.createAction = 'toggle-resumable';
      more.dataset.focusKey = 'resumable-toggle';
      box.append(more);
    }
  }
  if (focusKey) {
    const target = Array.from(box.querySelectorAll('[data-focus-key]'))
      .find((node) => node.dataset.focusKey === focusKey);
    if (target && !target.disabled) target.focus();
    else {
      // The focused control turned disabled or left: keep the keyboard in the same card (its
      // tick, else the card itself), or on the section title when there is no such card.
      // Never on another environment's button: one Enter there would continue it.
      const sameCard = oldCard && Array.from(box.querySelectorAll('.createUnsettled, .createResumableItem'))
        .find((node) => node.classList.contains(oldCardKind) && node.dataset.run === oldCardRun);
      const tick = sameCard && sameCard.querySelector('input[data-create-tick]');
      (tick || sameCard || $('createTitle')).focus();
    }
  }
}

function renderCreatePlan(t, preview, blockedByJournal) {
  const blocked = Boolean(preview.blocked || preview.status === 'blocked' || (preview.problems || []).length > 0);
  const platformOnly = !(preview.steps || []).some((step) => step.id === 'distro');
  const key = JSON.stringify([lang, preview, blockedByJournal]);
  if (key !== createPlanKey) {
    createPlanKey = key;
    say($('createPlanName'), t.createPlanName(preview.name));
    const steps = $('createSteps');
    steps.replaceChildren();
    for (const step of preview.steps || []) {
      const item = document.createElement('li');
      item.textContent = t.createStepDetails[step.id] || t.createUnknownStep;
      item.dataset.step = step.id;
      steps.append(item);
    }
    $('createPlatformOnly').hidden = !platformOnly;
    $('createPassword').hidden = platformOnly;
    $('createExit').hidden = platformOnly;
    const warnings = $('createWarnings');
    warnings.replaceChildren();
    for (const code of preview.warnings || []) {
      const item = document.createElement('li');
      item.textContent = `⚠ ${createProblemWords(code)}`;
      warnings.append(item);
    }
    const refusalText = blocked
      ? ((preview.problems || []).map(createProblemWords).join(' ') || createWords('preview-blocked'))
      : '';
    say($('createPlanRefusal'), refusalText);
    $('createGo').hidden = blocked || blockedByJournal;
  }
  // Outside the key: a full redraw writes the general note back from its data-text.
  $('createCancelNotePreview').textContent = platformOnly ? t.createCancelNoteWslOnly : t.createCancelNote;
  if (blocked || blockedByJournal) {
    clearCreateConsent();
  } else {
    if (createConsentFor !== preview.planId) clearCreateConsent();
    $('createStart').disabled = !($('createConsent').checked && createConsentFor === preview.planId);
  }
}

function renderCreateRun(t) {
  const progress = create.progress || [];
  const current = progress.find((step) => step.state === 'started' || step.state === 'waiting') || null;
  let nowText = t.createNowWait;
  if (current) {
    if (current.state === 'waiting' && current.code === 'pending-restart') {
      nowText = t.createNowWaitingRestart;
    } else if (current.state === 'waiting' && current.code === 'elevation-ambiguous') {
      nowText = t.createResultElevationAmbiguous;
    } else if (current.state === 'waiting' && pendingRestartCause(current.code)) {
      nowText = createReasonWords(current.code);
    } else if (current.id === 'wsl2') {
      nowText = t.createNowWsl2;
    } else if (current.id === 'distro' && current.state === 'started') {
      nowText = t.createNowDownloading;
    } else if (current.id === 'linux-user') {
      nowText = t.createNowLinuxUser;
    } else if (current.state === 'waiting') {
      nowText = t.createNowWait;
    }
  }
  const key = JSON.stringify([lang, progress, nowText]);
  if (key !== createProgressKey) {
    createProgressKey = key;
    const list = $('createProgress');
    list.replaceChildren();
    for (const step of progress) {
      const item = document.createElement('li');
      item.dataset.step = step.id;
      item.dataset.state = step.state;
      const word = t.createProgressStates[step.state] || (lang === 'es' ? 'Estado desconocido' : 'Unknown state');
      const sign = t.createProgressSigns[step.state] || '•';
      const name = t.createStepNames[step.id] || t.createUnknownStep;
      item.textContent = `${sign} ${word} — ${name}`;
      if (step.code) {
        const reason = document.createElement('span');
        const reasonText = createStepReasonWords(t, step.id, step.code).replace(/\.$/, '');
        reason.textContent = ` (${reasonText})`;
        item.append(reason);
      }
      if (step.state === 'failed' || step.state === 'waiting') item.className = step.state;
      list.append(item);
    }
  }
  say($('createNow'), nowText);
  $('createRunElapsed').textContent = t.elapsed(createElapsedSeconds());
  const cancelAccepted = $('createCancelAccepted');
  say(cancelAccepted, create.cancelRequested ? t.createCancelAccepted : '');
  $('createCloseWarning').hidden = !create.closeRequested;
  const platformOnlyProgress = progress.length > 0 &&
    !progress.some((step) => step.id === 'distro' || step.id === 'linux-user');
  $('createCancelHint').textContent = platformOnlyProgress ? t.createCancelNoteWslOnly : t.createCancelNote;
}

function renderCreateResult(t) {
  const finished = create.finished || {};
  const state = finished.state || null;
  const fresh = Boolean(create.freshPreviewRequired);
  const progress = create.progress || [];
  let stopped = progress.find((step) => step.state === 'failed' || step.state === 'waiting');
  if (!stopped && state !== 'done') {
    const touched = progress.filter((step) => step.state !== 'pending');
    stopped = touched.length ? touched[touched.length - 1] : null;
  }
  // The first uncertain attempt ends interrupted and a resumed one pending-restart.
  const elevationAmbiguous = (state === 'interrupted' || state === 'pending-restart') &&
    (finished.code === 'elevation-ambiguous' || Boolean(stopped && stopped.code === 'elevation-ambiguous'));
  let headline;
  let reason = '';
  if (fresh) {
    headline = t.createResultFresh;
    reason = t.createResultFreshNote;
  } else if (state === 'done') {
    headline = t.createResultDone;
  } else if (elevationAmbiguous) {
    headline = t.createResultElevationAmbiguous;
    if (finished.code && finished.code !== 'elevation-ambiguous') reason = createReasonWords(finished.code);
  } else if (state === 'pending-restart') {
    if (pendingRestartCause(finished.code)) {
      headline = createReasonWords(finished.code);
      reason = '';
    } else {
      headline = t.createResultStates['pending-restart'];
      if (finished.code && finished.code !== 'pending-restart') reason = createReasonWords(finished.code);
    }
  } else if (state === 'uncertain') {
    headline = finished.code === 'distro-unowned' ? t.createResultUncertainUnowned : t.createResultStates.uncertain;
    if (finished.code && finished.code !== 'distro-unowned') {
      reason = createStepReasonWords(t, stopped ? stopped.id : '', finished.code);
    }
  } else {
    headline = t.createResultStates[state] || t.createResultUnknownState;
    const code = finished.code || (stopped && stopped.code);
    if (code) reason = createStepReasonWords(t, stopped ? stopped.id : '', code);
  }
  say($('createResultState'), headline);
  say($('createResultReason'), reason);
  if (stopped && state !== 'done') {
    const stepName = t.createStepNames[stopped.id] || t.createUnknownStep;
    const stateWord = t.createProgressStates[stopped.state] || (lang === 'es' ? 'Estado desconocido' : 'Unknown state');
    say($('createResultStep'), t.createResultStopped(stepName, stateWord));
  } else {
    say($('createResultStep'), '');
  }
  say($('createResultNoDelete'), (state !== 'done' || fresh) ? t.createNoDelete : '');
  $('createFreshRow').hidden = !fresh;
}

function renderCreate() {
  const t = TEXTS[lang];
  const readyPage = state.kind === 'ready';
  const focused = $('create').contains(document.activeElement) ? document.activeElement : null;
  $('create').hidden = !readyPage;
  if (!readyPage) return;
  syncCreateNameSuggestion();
  const phase = create ? create.phase : 'idle';
  renderCreateRuns(t);
  // A busy refusal stays until fresh polls of both parts, started after the refusal, report
  // that nothing is busy any more (X8, W6).
  if (createRefusal === 'busy' && !busyRefusalStillTrue() &&
      backupFresh > busyRefusedAt && createPollApplied > busyRefusedAt) createRefusal = null;
  const blockedByJournal = createJournalBlocked();
  const formView = !blockedByJournal &&
    (phase === 'idle' || ((phase === 'ready' || phase === 'finished' || phase === 'error') && createShowForm));
  const planningView = !blockedByJournal && phase === 'planning';
  const planView = !blockedByJournal && phase === 'ready' && !createShowForm;
  const runView = phase === 'running';
  const resultView = phase === 'finished' && !createShowForm;
  const errorPhase = phase === 'error' && !createShowForm;
  $('createForm').hidden = !formView;
  $('createPlanning').hidden = !planningView;
  $('createPlan').hidden = !planView;
  $('createRun').hidden = !runView;
  $('createResult').hidden = !resultView;
  // While the journal blocks a new start there is no form to go back to.
  $('createErrorRow').hidden = !errorPhase || blockedByJournal;
  $('createResultBack').hidden = blockedByJournal;
  const freshFormNote = formView && create && create.freshPreviewRequired && create.phase === 'finished';
  say($('createFormNote'), freshFormNote ? `${t.createResultFresh} ${t.createResultFreshNote}` : '');
  say($('createClosedNotice'), createClosedNoticeOn && formView && !blockedByJournal ? t.createClosedNotice : '');
  if (phase !== 'ready' || blockedByJournal) clearCreateConsent();
  if (planView) renderCreatePlan(t, create.preview, blockedByJournal);
  if (runView) renderCreateRun(t);
  if (resultView) renderCreateResult(t);
  const code = createRefusal || (errorPhase && create.error && create.error.code);
  say($('createError'), code ? createWords(code) : '');
  // The control in use may have just disappeared: the keyboard goes on in the step that
  // replaced it, never on a hidden button.
  const active = document.activeElement;
  const kept = active && $('create').contains(active) && active.getClientRects().length;
  if (focused && !focused.getClientRects().length && !kept) {
    if (runView) {
      $('createRunStatus').focus();
    } else if (resultView) {
      $('createResultState').focus();
    } else if (errorPhase) {
      if (!blockedByJournal && !$('createErrorRow').hidden) $('createErrorBack').focus();
      else $('createError').focus();
    } else if (planView) {
      ($('createGo').hidden ? $('createBack') : $('createPlanTitle')).focus();
    } else if (planningView) {
      $('createPlanningText').focus();
    } else if (formView) {
      $('createPreview').focus();
    }
  }
}

$('createName').addEventListener('input', () => {
  createNameTouched = true;
  createRefusal = null;
  createClosedNoticeOn = false;
  clearCreateConsent();
  if (create && ['ready', 'finished', 'error'].includes(create.phase)) {
    createShowForm = true;
    createPlanKey = '';
  }
  renderCreate();
});

$('createConsent').addEventListener('change', () => {
  if (create && create.phase === 'ready' && create.preview && !createJournalBlocked() &&
      !create.preview.blocked && !(create.preview.problems || []).length && $('createConsent').checked) {
    createConsentFor = create.preview.planId;
  } else {
    createConsentFor = null;
  }
  const ready = create && create.phase === 'ready' && create.preview && createConsentFor === create.preview.planId;
  $('createStart').disabled = !($('createConsent').checked && ready);
});

$('createPreview').addEventListener('click', async () => {
  if (createStarting || (create && create.phase === 'planning')) return;
  clearCreateConsent();
  createStarting = true;
  let answer = null;
  try {
    answer = await actCreate('/api/create/preview', { name: $('createName').value });
  } finally {
    createStarting = false;
  }
  if (answer && answer.ok) {
    createShowForm = false;
    createPlanKey = '';
    renderCreate();
    if (create && create.phase === 'planning') $('createPlanningText').focus();
  } else if (create && create.phase !== 'idle') {
    createShowForm = true;
  }
  renderCreate();
});

$('createStart').addEventListener('click', async () => {
  const preview = create && create.phase === 'ready' ? create.preview : null;
  if (createStarting || !preview || createJournalBlocked() || preview.blocked || (preview.problems || []).length) return;
  if (!$('createConsent').checked || createConsentFor !== preview.planId) {
    clearCreateConsent();
    return;
  }
  createStarting = true;
  createShowForm = false;
  clearCreateConsent();
  try {
    await actCreate('/api/create/start', { planId: preview.planId, lang });
  } finally {
    createStarting = false;
  }
  if (create && create.phase === 'running') $('createRunStatus').focus();
});

$('createCancel').addEventListener('click', async () => {
  await actCreate('/api/create/cancel', {});
});

$('createBack').addEventListener('click', () => {
  clearCreateConsent();
  createRefusal = null;
  createShowForm = true;
  createPlanKey = '';
  renderCreate();
});

$('createErrorBack').addEventListener('click', () => {
  clearCreateConsent();
  createRefusal = null;
  createShowForm = true;
  renderCreate();
});

$('createResultBack').addEventListener('click', () => {
  clearCreateConsent();
  createRefusal = null;
  createShowForm = true;
  renderCreate();
});

$('createRuns').addEventListener('change', (event) => {
  const tick = event.target.closest('input[data-create-tick]');
  if (!tick) return;
  const runId = tick.dataset.createTick;
  if (!create || !create.unsettled || create.unsettled.run !== runId) {
    tick.checked = false;
    return;
  }
  createSettleTickFor = tick.checked ? runId : null;
  renderCreate();
});

$('createRuns').addEventListener('click', async (event) => {
  const button = event.target.closest('button[data-create-action]');
  if (!button || button.disabled || !create) return;
  const action = button.dataset.createAction;
  const runId = button.dataset.run;
  if (action === 'open-close') {
    if (!create.unsettled || create.unsettled.run !== runId || !create.unsettled.canSettle) return;
    createSettleOpenFor = runId;
    createSettleTickFor = null;
    createRefusal = null;
    renderCreate();
    const tick = Array.from($('createRuns').querySelectorAll('input[data-create-tick]'))
      .find((node) => node.dataset.createTick === runId);
    if (tick) tick.focus();
    return;
  }
  if (action === 'cancel-close') {
    createSettleOpenFor = null;
    createSettleTickFor = null;
    renderCreate();
    const close = Array.from($('createRuns').querySelectorAll('[data-focus-key]'))
      .find((node) => node.dataset.focusKey === `close:${runId}`);
    if (close) close.focus();
    return;
  }
  if (action === 'toggle-resumable') {
    createResumableExpanded = !createResumableExpanded;
    renderCreate();
    return;
  }
  if (action === 'continue-unsettled') {
    const unsettled = create.unsettled;
    if (!unsettled || unsettled.run !== runId || !unsettled.canResume || unsettled.needsRemoval) return;
    if (createStarting) return;
    createSettleOpenFor = null;
    createSettleTickFor = null;
    await continueCreateRun(runId);
    return;
  }
  if (action === 'continue-resumable') {
    if (create.unsettled) return;
    if (!(create.resumable || []).some((run) => run.run === runId)) return;
    if (createStarting) return;
    await continueCreateRun(runId);
    return;
  }
  if (action === 'confirm-close') {
    const unsettled = create.unsettled;
    if (!unsettled || unsettled.run !== runId || !unsettled.canSettle || createSettleTickFor !== runId) return;
    if (createStarting) return;
    createStarting = true;
    let answer = null;
    try {
      answer = await actCreate('/api/create/settle', { run: runId, acknowledged: true });
    } finally {
      createStarting = false;
    }
    if (answer && answer.ok) {
      createSettleOpenFor = null;
      createSettleTickFor = null;
      createClosedNoticeOn = true;
      createShowForm = true;
      createPlanKey = '';
      createProgressKey = '';
      renderCreate();
      $('createName').focus();
    } else {
      renderCreate();
    }
  }
});

$('createFreshPreview').addEventListener('click', async () => {
  if (createStarting || (create && create.phase === 'planning')) return;
  clearCreateConsent();
  createStarting = true;
  createShowForm = false;
  try {
    await actCreate('/api/create/preview', { name: $('createName').value });
  } finally {
    createStarting = false;
  }
  if (create && ['ready', 'planning'].includes(create.phase)) {
    createPlanKey = '';
  } else if (create && create.phase !== 'idle') {
    createShowForm = true;
  }
  renderCreate();
});

/** One question at a time: a slow answer never piles up more of them. A drawing error must not
 * stop the polling; the next tick draws again. */
async function follow() {
  try {
    await pollBackup();
    await pollAnalysis();
    await pollInstall();
    await pollCreate();
  } catch {
    // The next tick draws everything again, even if nothing changed.
    drawn = '';
  }
  setTimeout(follow, 1000);
}

check();
follow();
