(function () {
  'use strict';

  const CHECK_SVG = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>';
  const CHECK_SVG_TINY = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>';

  const AVATARS = [
    {
      id: 'byte', name: 'Byte',
      es: {
        role: 'Robot DevOps',
        tag: 'El compañero técnico del equipo',
        quote: 'Leído, listo. Deploy… y seguimos.',
        specs: 'Automatización · CI/CD · Infraestructura'
      },
      en: {
        role: 'DevOps robot',
        tag: "The team's technical sidekick",
        quote: 'Read, ready. Deploy… and on we go.',
        specs: 'Automation · CI/CD · Infrastructure'
      }
    },
    {
      id: 'kernel', name: 'Kernel',
      es: {
        role: 'Pingüino desarrollador',
        tag: 'El arquitecto del sistema',
        quote: 'Está bien diseñado hoy. Vamos por más; mañana lo resolvemos.',
        specs: 'Arquitectura · Código · Buenas prácticas'
      },
      en: {
        role: 'Developer penguin',
        tag: 'The system architect',
        quote: "Well designed today. Let's go further; we'll solve tomorrow.",
        specs: 'Architecture · Code · Best practices'
      }
    },
    {
      id: 'tuxy', name: 'Tuxy',
      es: {
        role: 'Pingüino explorador',
        tag: 'El explorador curioso del equipo',
        quote: '¿Y si lo probamos? ¡A ver qué pasa!',
        specs: 'Descubrimiento · Experimentación · Aprendizaje'
      },
      en: {
        role: 'Explorer penguin',
        tag: 'The team’s curious explorer',
        quote: 'What if we try it? Let’s see what happens!',
        specs: 'Discovery · Experimentation · Learning'
      }
    },
    {
      id: 'orla', name: 'Orla',
      es: {
        role: 'Estratega del conocimiento',
        tag: 'La estratega del conocimiento',
        quote: 'Primero entendamos el siguiente paso.',
        specs: 'Diseño · Planificación · Documentación'
      },
      en: {
        role: 'Knowledge strategist',
        tag: 'The knowledge strategist',
        quote: 'First, let’s understand the next step.',
        specs: 'Design · Planning · Documentation'
      }
    }
  ];

  const THEMES = [
    { id: 'medianoche', es: { name: 'Medianoche', sub: 'Oscuro sereno' }, en: { name: 'Midnight', sub: 'Calm dark' } },
    { id: 'aurora', es: { name: 'Aurora', sub: 'Claro y luminoso' }, en: { name: 'Aurora', sub: 'Bright and airy' } },
    { id: 'brasa', es: { name: 'Brasa', sub: 'Cálido y profundo' }, en: { name: 'Ember', sub: 'Warm and deep' } }
  ];

  const PREF_DEFS = [
    {
      id: 'stack', defaultOn: true,
      es: { title: 'Stack de desarrollo', desc: 'Neovim, LSP, Treesitter y formateadores', short: 'Stack dev' },
      en: { title: 'Development stack', desc: 'Neovim, LSP, Treesitter and formatters', short: 'Dev stack' }
    },
    {
      id: 'terminal', defaultOn: true,
      es: { title: 'Terminal Ghostty + Gentle Shell', desc: 'Fuentes, temas e iconos incluidos', short: 'Ghostty' },
      en: { title: 'Ghostty + Gentle Shell terminal', desc: 'Fonts, themes and icons included', short: 'Ghostty' }
    },
    {
      id: 'dotfiles', defaultOn: true,
      es: { title: 'Dotfiles del perfil DevTop', desc: 'Alias, PATH y funciones del shell', short: 'Dotfiles' },
      en: { title: 'DevTop profile dotfiles', desc: 'Aliases, PATH and shell functions', short: 'Dotfiles' }
    },
    {
      id: 'containers', defaultOn: false,
      es: { title: 'Contenedores y bases de datos', desc: 'Docker, PostgreSQL y utilidades de infraestructura', short: 'Docker + DB' },
      en: { title: 'Containers and databases', desc: 'Docker, PostgreSQL and infrastructure utilities', short: 'Docker + DB' }
    }
  ];

  const DISTROS = [
    { id: 'ubuntu', label: 'Ubuntu 24.04 LTS', wsl: 'Ubuntu-24.04' },
    { id: 'debian', label: 'Debian 12 Bookworm', wsl: 'Debian' },
    { id: 'fedora', label: 'Fedora 41', wsl: 'FedoraLinux-41' }
  ];

  const T = {
    es: {
      'brand.sub': 'Instalador',
      'demo.full': 'Demo de diseño · Sin cambios reales',
      'demo.mini': 'Demo de diseño',
      'rail.ariaLabel': 'Pasos del instalador',
      'rail.kicker': 'Recorrido de instalación',
      'rail.s1': 'Bienvenida',
      'rail.s2': 'Personaliza',
      'rail.s3': 'Revisión',
      'rail.s4': 'Instalación',
      'rail.s5': 'Listo',
      'rail.noteTitle': 'Simulación de diseño',
      'rail.noteBody': 'No se instala nada ni se modifica tu sistema. Es un prototipo visual interactivo.',
      'rail.version': 'v0.1 · prototipo de diseño',
      'lang.esAria': 'Ver la interfaz en español',
      'lang.enAria': 'Ver la interfaz en inglés',
      's1.eyebrow': 'Instalador · demo interactiva',
      's1.title': 'De un Windows limpio a un entorno listo para trabajar.',
      's1.lede': 'Win WSL Manager configura WSL2, terminales, dotfiles y tu stack completo a partir de un perfil reproducible. Tú eliges el perfil, revisas el plan y autorizas la instalación.',
      's1.f1t': 'Perfil reproducible',
      's1.f1d': 'El mismo perfil se aplica a cualquier equipo compatible, sin repetir configuraciones a mano.',
      's1.f2t': 'Plan visible',
      's1.f2d': 'El motor resuelve dependencias y muestra cada componente antes de tocar nada.',
      's1.f3t': 'Sin copiar y pegar',
      's1.f3d': 'La automatización ejecuta el plan; solo intervienes cuando es imprescindible.',
      's1.simT': 'Esta es una demostración de diseño, no una instalación real.',
      's1.simD': 'Ningún archivo, servicio ni configuración de tu equipo se modifica. Todo el flujo está simulado en el navegador.',
      's2.eyebrow': 'Paso 02 · Personalización',
      's2.title': 'Elige cómo se ve y qué instala',
      's2.lede': 'Tu avatar te acompaña en el widget y en cada paso del aprovisionamiento. El tema y las preferencias se aplican al instante en esta vista previa.',
      's2.avatarTitle': 'Tu compañero',
      's2.themeTitle': 'Tema de la interfaz',
      's2.prefsTitle': 'Preferencias de instalación',
      's2.distroLabel': 'Distribución WSL',
      's2.settings.eyebrow': 'Ajustes · demo',
      's2.settings.title': 'Ajustes de la aplicación',
      's2.settings.lede': 'Cambia tu avatar, el tema y las preferencias de la app instalada. Los cambios se aplican al instante en la vista previa.',
      's3.eyebrow': 'Paso 03 · Revisión',
      's3.title': 'Revisa el plan antes de instalar',
      's3.lede': 'Esto es exactamente lo que la app ejecutaría. Ajusta lo que quieras y autoriza la simulación para continuar.',
      's3.configTitle': 'Tu configuración',
      's3.theme': 'Tema',
      's3.distro': 'Distribución',
      's3.prefs': 'Opcionales',
      's3.planTitle': 'Plan de instalación',
      's3.planMeta': '{n} componentes · ~{m} min',
      's3.baseOnly': 'Solo componentes base',
      's3.planLoading': 'Calculando plan…',
      's3.planError': 'No se pudo calcular el plan. Recarga la página.',
      's3.auth': 'Autorizo la ejecución simulada de este plan y entiendo que esta demo no modificará mi equipo.',
      's4.eyebrow': 'Paso 04 · Instalación simulada',
      's4.title': 'Aprovisionando tu entorno',
      's4.lede': 'Así se vería el plan ejecutándose automáticamente. Nada de esto se ejecuta en tu equipo: es una animación de demostración.',
      's4.progressLabel': 'Progreso',
      's4.progressAria': 'Progreso de la instalación simulada',
      's4.logTitle': 'registro-simulado.log',
      's4.logAria': 'Registro de la instalación simulada',
      's4.simPill': 'Simulación',
      's4.statusPreparing': 'Preparando simulación…',
      's4.statusStep': 'Ejecutando {i} de {n}: {name}',
      's4.statusDone': 'Simulación completada',
      's4.realChanges': 'cambios reales',
      's5.eyebrow': 'Paso 05 · Completado',
      's5.title': 'Tu entorno está listo',
      's5.lede': 'Simulación completada. Así se vería el informe final de la app real tras aprovisionar y validar el equipo.',
      's5.reportTitle': 'Informe del entorno',
      's5.reportBadge': 'Perfil listo',
      's5.theme': 'Tema',
      's5.distro': 'Distribución',
      's5.time': 'Tiempo simulado',
      's5.timeValue': '~{m} min (simulados)',
      's5.components': 'Componentes',
      's5.componentsValue': '{n} componentes',
      's5.micro': 'Ningún comando se ejecutó y ningún archivo del sistema cambió. El informe real verifica cada componente con su método de detección.',
      'f.back': 'Atrás',
      'f.start': 'Comenzar',
      'f.nextReview': 'Continuar a revisión',
      'f.install': 'Instalar plan (simulación)',
      'f.installing': 'Instalando… (simulación)',
      'f.step1Note': '5 pasos · ~1 min de recorrido',
      'f.step2Note': 'Vista previa en vivo · sin guardar cambios reales.',
      'f.installNoteAuth': 'Marca la autorización para continuar.',
      'f.installNoteReady': 'Plan autorizado · nada se ejecutará de verdad.',
      'f.step4Note': 'Simulación en curso · observa el registro.',
      'f.step5Note': 'Demo finalizada · tu sistema sigue intacto.',
      'f.settingsNote': 'Los cambios se confirman al guardar y volver.',
      'f.openSettings': 'Abrir ajustes',
      'f.resetDemo': 'Reiniciar demo',
      'f.saveBack': 'Guardar y volver',
      'f.editPrefs': 'Editar preferencias',
      'f.resetSettings': 'Restablecer demo'
    },
    en: {
      'brand.sub': 'Installer',
      'demo.full': 'Design demo · No real changes',
      'demo.mini': 'Design demo',
      'rail.ariaLabel': 'Installer steps',
      'rail.kicker': 'Setup walkthrough',
      'rail.s1': 'Welcome',
      'rail.s2': 'Personalize',
      'rail.s3': 'Review',
      'rail.s4': 'Install',
      'rail.s5': 'Done',
      'rail.noteTitle': 'Design simulation',
      'rail.noteBody': 'Nothing is installed and your system is not touched. This is an interactive visual prototype.',
      'rail.version': 'v0.1 · design prototype',
      'lang.esAria': 'View the interface in Spanish',
      'lang.enAria': 'View the interface in English',
      's1.eyebrow': 'Installer · interactive demo',
      's1.title': 'From a clean Windows to a work-ready environment.',
      's1.lede': 'Win WSL Manager sets up WSL2, terminals, dotfiles and your full stack from a reproducible profile. You pick the profile, review the plan and authorize the install.',
      's1.f1t': 'Reproducible profile',
      's1.f1d': 'The same profile applies to any compatible machine, with no manual setup repeated.',
      's1.f2t': 'Visible plan',
      's1.f2d': 'The engine resolves dependencies and shows every component before touching anything.',
      's1.f3t': 'No copy-paste',
      's1.f3d': 'Automation runs the plan; you only step in when strictly needed.',
      's1.simT': 'This is a design demo, not a real installation.',
      's1.simD': 'No file, service or setting on your machine is changed. The whole flow is simulated in the browser.',
      's2.eyebrow': 'Step 02 · Personalization',
      's2.title': 'Choose how it looks and what it installs',
      's2.lede': 'Your avatar joins you in the widget and through every provisioning step. Theme and preferences apply instantly in this preview.',
      's2.avatarTitle': 'Your companion',
      's2.themeTitle': 'Interface theme',
      's2.prefsTitle': 'Installation preferences',
      's2.distroLabel': 'WSL distribution',
      's2.settings.eyebrow': 'Settings · demo',
      's2.settings.title': 'Application settings',
      's2.settings.lede': 'Change your avatar, theme and preferences for the installed app. Changes apply instantly in the preview.',
      's3.eyebrow': 'Step 03 · Review',
      's3.title': 'Review the plan before installing',
      's3.lede': 'This is exactly what the app would run. Adjust anything and authorize the simulation to continue.',
      's3.configTitle': 'Your setup',
      's3.theme': 'Theme',
      's3.distro': 'Distribution',
      's3.prefs': 'Optional items',
      's3.planTitle': 'Installation plan',
      's3.planMeta': '{n} components · ~{m} min',
      's3.baseOnly': 'Base components only',
      's3.planLoading': 'Calculating plan…',
      's3.planError': 'Could not calculate the plan. Reload the page.',
      's3.auth': 'I authorize the simulated run of this plan and understand this demo will not change my machine.',
      's4.eyebrow': 'Step 04 · Simulated install',
      's4.title': 'Provisioning your environment',
      's4.lede': 'This is how the plan would run automatically. None of this executes on your machine: it is a demo animation.',
      's4.progressLabel': 'Progress',
      's4.progressAria': 'Simulated installation progress',
      's4.logTitle': 'simulated-log.log',
      's4.logAria': 'Simulated installation log',
      's4.simPill': 'Simulation',
      's4.statusPreparing': 'Preparing simulation…',
      's4.statusStep': 'Running {i} of {n}: {name}',
      's4.statusDone': 'Simulation complete',
      's4.realChanges': 'real changes',
      's5.eyebrow': 'Step 05 · Complete',
      's5.title': 'Your environment is ready',
      's5.lede': "Simulation complete. This is how the real app's final report would look after provisioning and validating the machine.",
      's5.reportTitle': 'Environment report',
      's5.reportBadge': 'Profile ready',
      's5.theme': 'Theme',
      's5.distro': 'Distribution',
      's5.time': 'Simulated time',
      's5.timeValue': '~{m} min (simulated)',
      's5.components': 'Components',
      's5.componentsValue': '{n} components',
      's5.micro': 'No command ran and no system file changed. The real report verifies each component with its detection method.',
      'f.back': 'Back',
      'f.start': 'Get started',
      'f.nextReview': 'Continue to review',
      'f.install': 'Install plan (simulation)',
      'f.installing': 'Installing… (simulation)',
      'f.step1Note': '5 steps · ~1 min walkthrough',
      'f.step2Note': 'Live preview · no real changes saved.',
      'f.installNoteAuth': 'Tick the authorization to continue.',
      'f.installNoteReady': 'Plan authorized · nothing will really run.',
      'f.step4Note': 'Simulation running · watch the log.',
      'f.step5Note': 'Demo finished · your system is untouched.',
      'f.settingsNote': 'Changes are committed when you save and go back.',
      'f.openSettings': 'Open settings',
      'f.resetDemo': 'Restart demo',
      'f.saveBack': 'Save and go back',
      'f.editPrefs': 'Edit preferences',
      'f.resetSettings': 'Reset demo'
    }
  };

  function byId(list, id) {
    return list.find(function (entry) { return entry.id === id; }) || list[0];
  }

  function avatarAsset(id) { return '/assets/avatar-' + id + '.png'; }

  function defaultState() {
    const prefs = {};
    PREF_DEFS.forEach(function (pref) { prefs[pref.id] = pref.defaultOn; });
    return {
      lang: 'es', step: 1, settingsOpen: false,
      avatar: 'byte', theme: 'medianoche', distro: 'ubuntu',
      prefs: prefs, authorized: false,
      plan: null, planStatus: 'idle'
    };
  }

  function fill(template, vars) {
    let out = template;
    Object.keys(vars).forEach(function (key) {
      out = out.replace('{' + key + '}', String(vars[key]));
    });
    return out;
  }

  function esc(value) {
    return String(value).replace(/[&<>"']/g, function (character) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[character];
    });
  }

  let state = defaultState();
  let installTimer = null;
  let finishTimer = null;
  let logDone = 0;
  let logCmdFor = -1;
  let finishedLogged = false;
  let currentTotalMins = 0;
  let planSeq = 0;

  const root = document.getElementById('app');
  const panels = Array.prototype.slice.call(document.querySelectorAll('.panel'));
  const railItems = Array.prototype.slice.call(document.querySelectorAll('.rail-item'));
  const stageScroll = document.getElementById('stageScroll');
  const langEs = document.getElementById('langEs');
  const langEn = document.getElementById('langEn');
  const avatarGrid = document.getElementById('avatarGrid');
  const avatarDetail = document.getElementById('avatarDetail');
  const themeGrid = document.getElementById('themeGrid');
  const toggleList = document.getElementById('toggleList');
  const distroSelect = document.getElementById('distroSelect');
  const panel2Eyebrow = document.getElementById('panel2Eyebrow');
  const panel2Title = document.getElementById('panel2Title');
  const panel2Lede = document.getElementById('panel2Lede');
  const reviewAvatarImg = document.getElementById('reviewAvatarImg');
  const reviewAvatarName = document.getElementById('reviewAvatarName');
  const reviewAvatarRole = document.getElementById('reviewAvatarRole');
  const reviewTheme = document.getElementById('reviewTheme');
  const reviewDistro = document.getElementById('reviewDistro');
  const reviewPrefs = document.getElementById('reviewPrefs');
  const reviewPlanMeta = document.getElementById('reviewPlanMeta');
  const planList = document.getElementById('planList');
  const authCheck = document.getElementById('authCheck');
  const editPrefsBtn = document.getElementById('editPrefsBtn');
  const editPrefsLabel = document.getElementById('editPrefsLabel');
  const progressPct = document.getElementById('progressPct');
  const progressStatus = document.getElementById('progressStatus');
  const progressBar = document.getElementById('progressBar');
  const progressFill = document.getElementById('progressFill');
  const progressSteps = document.getElementById('progressSteps');
  const logLines = document.getElementById('logLines');
  const doneAvatarImg = document.getElementById('doneAvatarImg');
  const doneAvatarName = document.getElementById('doneAvatarName');
  const doneAvatarRole = document.getElementById('doneAvatarRole');
  const doneBadge = document.getElementById('doneBadge');
  const doneTheme = document.getElementById('doneTheme');
  const doneDistro = document.getElementById('doneDistro');
  const doneTime = document.getElementById('doneTime');
  const doneCount = document.getElementById('doneCount');
  const doneList = document.getElementById('doneList');
  const btnBack = document.getElementById('btnBack');
  const btnBackLabel = document.getElementById('btnBackLabel');
  const btnResetSettings = document.getElementById('btnResetSettings');
  const btnResetSettingsLabel = document.getElementById('btnResetSettingsLabel');
  const btnOpenSettings = document.getElementById('btnOpenSettings');
  const btnOpenSettingsLabel = document.getElementById('btnOpenSettingsLabel');
  const btnPrimary = document.getElementById('btnPrimary');
  const btnPrimaryLabel = document.getElementById('btnPrimaryLabel');
  const footerNote = document.getElementById('footerNote');

  function L() { return T[state.lang]; }

  function visibleStep() {
    return state.settingsOpen ? 2 : state.step;
  }

  function applyStaticI18n() {
    const dict = L();
    document.documentElement.lang = state.lang;
    document.title = state.lang === 'es'
      ? 'Win WSL Manager — Demo del instalador'
      : 'Win WSL Manager — Installer demo';
    document.querySelectorAll('[data-i18n]').forEach(function (element) {
      const key = element.getAttribute('data-i18n');
      if (typeof dict[key] === 'string') element.textContent = dict[key];
    });
    document.querySelectorAll('[data-i18n-aria]').forEach(function (element) {
      const key = element.getAttribute('data-i18n-aria');
      if (typeof dict[key] === 'string') element.setAttribute('aria-label', dict[key]);
    });
    langEs.setAttribute('aria-pressed', String(state.lang === 'es'));
    langEn.setAttribute('aria-pressed', String(state.lang === 'en'));
  }

  function buildControls() {
    const dict = L();
    avatarGrid.innerHTML = AVATARS.map(function (avatar) {
      const detail = avatar[state.lang];
      const selected = state.avatar === avatar.id;
      return '<label class="avatar-card' + (selected ? ' is-selected' : '') + '" data-avatar="' + avatar.id + '">' +
        '<input class="sr-only-input" type="radio" name="avatar" value="' + avatar.id + '"' + (selected ? ' checked' : '') + '>' +
        '<span class="avatar-portrait"><img src="' + avatarAsset(avatar.id) + '" alt="" width="128" height="128"></span>' +
        '<span class="avatar-copy"><strong>' + esc(avatar.name) + '</strong><span>' + esc(detail.role) + '</span></span>' +
        '<span class="avatar-check" aria-hidden="true">' + CHECK_SVG + '</span>' +
        '</label>';
    }).join('');

    themeGrid.innerHTML = THEMES.map(function (theme) {
      const detail = theme[state.lang];
      const selected = state.theme === theme.id;
      return '<label class="theme-card' + (selected ? ' is-selected' : '') + '" data-theme-option="' + theme.id + '">' +
        '<input class="sr-only-input" type="radio" name="theme" value="' + theme.id + '"' + (selected ? ' checked' : '') + '>' +
        '<span class="theme-swatch" data-swatch="' + theme.id + '" aria-hidden="true">' +
          '<span class="sw-top"><i></i><i></i><i></i></span>' +
          '<span class="sw-body"><span class="sw-dot"></span><span class="sw-line"></span><span class="sw-accent"></span></span>' +
        '</span>' +
        '<span class="theme-meta"><strong>' + esc(detail.name) + '</strong><span>' + esc(detail.sub) + '</span></span>' +
        '<span class="theme-dot" aria-hidden="true">' + CHECK_SVG + '</span>' +
        '</label>';
    }).join('');

    toggleList.innerHTML = PREF_DEFS.map(function (pref) {
      const detail = pref[state.lang];
      const on = !!state.prefs[pref.id];
      return '<label class="toggle-row">' +
        '<input class="sr-only-input" type="checkbox" data-pref="' + pref.id + '"' + (on ? ' checked' : '') + '>' +
        '<span class="switch" aria-hidden="true"></span>' +
        '<span class="toggle-copy"><strong>' + esc(detail.title) + '</strong><span>' + esc(detail.desc) + '</span></span>' +
        '</label>';
    }).join('');

    distroSelect.value = state.distro;
    distroSelect.setAttribute('aria-label', dict['s2.distroLabel']);
    authCheck.checked = !!state.authorized;

    syncAvatar();
    syncThemes();
  }

  function syncAvatar() {
    const avatar = byId(AVATARS, state.avatar);
    const detail = avatar[state.lang];
    avatarGrid.querySelectorAll('.avatar-card').forEach(function (card) {
      const selected = card.getAttribute('data-avatar') === state.avatar;
      card.classList.toggle('is-selected', selected);
      const input = card.querySelector('input');
      if (input) input.checked = selected;
    });
    avatarDetail.innerHTML =
      '<p class="quote">“' + esc(detail.quote) + '”</p>' +
      '<p class="tag">' + esc(detail.tag) + '</p>' +
      '<p class="specs">' + esc(detail.specs) + '</p>';
  }

  function syncThemes() {
    root.setAttribute('data-theme', state.theme);
    themeGrid.querySelectorAll('.theme-card').forEach(function (card) {
      const selected = card.getAttribute('data-theme-option') === state.theme;
      card.classList.toggle('is-selected', selected);
      const input = card.querySelector('input');
      if (input) input.checked = selected;
    });
  }

  function planMessage() {
    const dict = L();
    return state.planStatus === 'error' ? dict['s3.planError'] : dict['s3.planLoading'];
  }

  function buildReview() {
    const dict = L();
    const avatar = byId(AVATARS, state.avatar);
    const avatarCopy = avatar[state.lang];
    const theme = byId(THEMES, state.theme);
    const distro = byId(DISTROS, state.distro);
    const plan = state.plan;

    reviewAvatarImg.src = avatarAsset(avatar.id);
    reviewAvatarImg.alt = avatar.name;
    reviewAvatarName.textContent = avatar.name;
    reviewAvatarRole.textContent = avatarCopy.role;
    reviewTheme.textContent = theme[state.lang].name;
    reviewDistro.textContent = distro.label;

    const activePrefs = PREF_DEFS.filter(function (pref) { return state.prefs[pref.id]; });
    if (activePrefs.length) {
      reviewPrefs.innerHTML = activePrefs.map(function (pref) {
        return '<span class="chip">' + esc(pref[state.lang].short) + '</span>';
      }).join('');
    } else {
      reviewPrefs.innerHTML = '<span class="chip">' + esc(dict['s3.baseOnly']) + '</span>';
    }

    const planReady = !!(plan && Array.isArray(plan.items));
    if (planReady) {
      reviewPlanMeta.textContent = fill(dict['s3.planMeta'], {
        n: plan.items.length,
        m: plan.total_mins
      });
      planList.innerHTML = plan.items.map(function (item, index) {
        return '<li class="plan-item">' +
          '<span class="plan-index">' + (index + 1) + '</span>' +
          '<span class="plan-copy"><strong>' + esc(item.title) + '</strong><span>' + esc(item.sub) + '</span></span>' +
          '<span class="plan-tag">' + esc(item.tag) + '</span>' +
          '</li>';
      }).join('');
    } else {
      reviewPlanMeta.textContent = state.planStatus === 'error' ? '—' : '…';
      planList.innerHTML = '<li class="plan-state' + (state.planStatus === 'error' ? ' is-error' : '') + '">' + esc(planMessage()) + '</li>';
    }
    planList.setAttribute('aria-busy', String(!planReady));

    authCheck.checked = !!state.authorized;
    editPrefsLabel.textContent = dict['f.editPrefs'];
  }

  function buildDone() {
    const dict = L();
    const avatar = byId(AVATARS, state.avatar);
    const avatarCopy = avatar[state.lang];
    const theme = byId(THEMES, state.theme);
    const distro = byId(DISTROS, state.distro);
    const plan = state.plan;

    doneAvatarImg.src = avatarAsset(avatar.id);
    doneAvatarImg.alt = avatar.name;
    doneAvatarName.textContent = avatar.name;
    doneAvatarRole.textContent = avatarCopy.role;
    doneBadge.textContent = dict['s5.reportBadge'];
    doneTheme.textContent = theme[state.lang].name;
    doneDistro.textContent = distro.label;

    if (plan && Array.isArray(plan.items)) {
      doneTime.textContent = fill(dict['s5.timeValue'], { m: plan.total_mins });
      doneCount.textContent = fill(dict['s5.componentsValue'], { n: plan.items.length });
      doneList.innerHTML = plan.items.map(function (item) {
        return '<li>' + CHECK_SVG + '<span><strong>' + esc(item.title) + '</strong><span>' + esc(item.sub) + '</span></span></li>';
      }).join('');
    } else {
      doneTime.textContent = '…';
      doneCount.textContent = '…';
      doneList.innerHTML = '<li class="plan-state' + (state.planStatus === 'error' ? ' is-error' : '') + '">' + esc(planMessage()) + '</li>';
    }
  }

  function updateFooter() {
    const dict = L();
    btnBack.hidden = true;
    btnResetSettings.hidden = true;
    btnOpenSettings.hidden = true;
    btnPrimary.hidden = false;
    btnPrimary.disabled = false;
    btnBackLabel.textContent = dict['f.back'];
    btnResetSettingsLabel.textContent = dict['f.resetSettings'];
    btnOpenSettingsLabel.textContent = dict['f.openSettings'];

    if (state.settingsOpen) {
      btnResetSettings.hidden = false;
      btnPrimaryLabel.textContent = dict['f.saveBack'];
      footerNote.textContent = dict['f.settingsNote'];
      return;
    }

    switch (state.step) {
      case 1:
        btnPrimaryLabel.textContent = dict['f.start'];
        footerNote.textContent = dict['f.step1Note'];
        break;
      case 2:
        btnBack.hidden = false;
        btnPrimaryLabel.textContent = dict['f.nextReview'];
        footerNote.textContent = dict['f.step2Note'];
        break;
      case 3: {
        btnBack.hidden = false;
        btnPrimaryLabel.textContent = dict['f.install'];
        const planReady = !!(state.plan && Array.isArray(state.plan.items));
        btnPrimary.disabled = !state.authorized || !planReady;
        if (!planReady) {
          footerNote.textContent = planMessage();
        } else {
          footerNote.textContent = state.authorized ? dict['f.installNoteReady'] : dict['f.installNoteAuth'];
        }
        break;
      }
      case 4:
        btnPrimary.disabled = true;
        btnPrimaryLabel.textContent = dict['f.installing'];
        footerNote.textContent = dict['f.step4Note'];
        break;
      case 5:
        btnOpenSettings.hidden = false;
        btnPrimaryLabel.textContent = dict['f.resetDemo'];
        footerNote.textContent = dict['f.step5Note'];
        break;
      default:
        break;
    }
  }

  function renderStep() {
    const dict = L();
    const shown = visibleStep();

    panels.forEach(function (panel) {
      panel.hidden = Number(panel.getAttribute('data-step')) !== shown;
    });

    railItems.forEach(function (item) {
      const i = Number(item.getAttribute('data-step-item'));
      const itemState = state.step > i ? 'done' : (state.step === i ? 'active' : 'upcoming');
      item.setAttribute('data-state', itemState);
      if (itemState === 'active') item.setAttribute('aria-current', 'step');
      else item.removeAttribute('aria-current');
    });

    const mode = state.settingsOpen ? 's2.settings.' : 's2.';
    panel2Eyebrow.textContent = dict[mode + 'eyebrow'];
    panel2Title.textContent = dict[mode + 'title'];
    panel2Lede.textContent = dict[mode + 'lede'];

    const installing = state.step === 4 && !state.settingsOpen;
    langEs.disabled = installing;
    langEn.disabled = installing;

    if (shown === 3) buildReview();
    if (shown === 5) buildDone();

    updateFooter();
  }

  function renderAll() {
    applyStaticI18n();
    buildControls();
    renderStep();
  }

  function renderPlanDependent() {
    const shown = visibleStep();
    if (shown === 3) buildReview();
    if (shown === 5) buildDone();
    updateFooter();
  }

  function clearTimers() {
    if (installTimer) { clearInterval(installTimer); installTimer = null; }
    if (finishTimer) { clearTimeout(finishTimer); finishTimer = null; }
  }

  function scrollStageTop() {
    if (stageScroll) stageScroll.scrollTop = 0;
  }

  function goStep(step) {
    if (state.step === 4) return;
    state.step = step;
    state.settingsOpen = false;
    if (step === 3) state.authorized = false;
    renderAll();
    scrollStageTop();
    if (step === 3 && (state.planStatus === 'idle' || state.planStatus === 'error')) refreshPlan();
  }

  function openSettings() {
    state.settingsOpen = true;
    renderAll();
    scrollStageTop();
  }

  function saveSettings() {
    state.settingsOpen = false;
    state.step = 5;
    state.authorized = false;
    renderAll();
    scrollStageTop();
  }

  function resetDemo() {
    clearTimers();
    planSeq++;
    state = defaultState();
    logDone = 0;
    logCmdFor = -1;
    finishedLogged = false;
    currentTotalMins = 0;
    renderAll();
    scrollStageTop();
    refreshPlan();
  }

  function appendLog(text, ok, timestamp) {
    const line = document.createElement('li');
    if (ok) line.className = 'ok';
    const time = document.createElement('span');
    time.className = 't';
    time.textContent = '[' + timestamp + ']';
    line.appendChild(time);
    line.appendChild(document.createTextNode(' ' + text));
    logLines.appendChild(line);
    logLines.scrollTop = logLines.scrollHeight;
  }

  function timestampFor(elapsed) {
    const totalSeconds = Math.floor(currentTotalMins * 60 * elapsed);
    const minutes = Math.floor(totalSeconds / 60);
    const seconds = totalSeconds % 60;
    return String(minutes).padStart(2, '0') + ':' + String(seconds).padStart(2, '0');
  }

  function syncProgress(plan, index, pct, elapsed, finished) {
    const dict = L();
    progressPct.textContent = String(pct);
    progressFill.style.width = pct + '%';
    progressBar.setAttribute('aria-valuenow', String(pct));

    progressSteps.querySelectorAll('.p-step').forEach(function (step) {
      const i = Number(step.getAttribute('data-i'));
      let status = 'pending';
      if (finished || i < index) status = 'done';
      else if (i === index) status = 'active';
      step.setAttribute('data-state', status);
    });

    if (finished) {
      progressStatus.textContent = dict['s4.statusDone'];
    } else if (pct < 3) {
      progressStatus.textContent = dict['s4.statusPreparing'];
    } else {
      progressStatus.textContent = fill(dict['s4.statusStep'], {
        i: index + 1,
        n: plan.items.length,
        name: plan.items[index].title
      });
    }

    const doneUntil = finished ? plan.items.length : index;
    while (logDone < doneUntil) {
      appendLog(plan.items[logDone].done, true, timestampFor(elapsed));
      logDone++;
    }
    if (!finished && logCmdFor !== index) {
      appendLog(plan.items[index].cmd, false, timestampFor(elapsed));
      logCmdFor = index;
    }
    if (finished && !finishedLogged) {
      appendLog('✓ ' + dict['s4.statusDone'] + ' · 0 ' + dict['s4.realChanges'], true, timestampFor(1));
      finishedLogged = true;
    }
  }

  function completeInstall() {
    finishTimer = null;
    state.step = 5;
    state.settingsOpen = false;
    renderAll();
    scrollStageTop();
  }

  function startInstall() {
    const plan = state.plan;
    if (!state.authorized || state.step !== 3 || !plan || !Array.isArray(plan.items) || !plan.items.length) return;
    clearTimers();
    state.step = 4;
    state.settingsOpen = false;
    logDone = 0;
    logCmdFor = -1;
    finishedLogged = false;
    logLines.innerHTML = '';
    applyStaticI18n();
    renderStep();

    const dict = L();
    currentTotalMins = Number(plan.total_mins) || 0;
    if (!currentTotalMins) {
      currentTotalMins = plan.items.reduce(function (acc, item) { return acc + Number(item.mins || 0); }, 0);
    }

    progressSteps.innerHTML = plan.items.map(function (item, index) {
      return '<li class="p-step" data-state="pending" data-i="' + index + '">' +
        '<span class="p-ico">' + CHECK_SVG_TINY + '</span>' +
        '<span>' + esc(item.title) + '</span>' +
        '<span class="p-time">' + esc(item.mins) + ' min</span>' +
        '</li>';
    }).join('');
    progressPct.textContent = '0';
    progressFill.style.width = '0%';
    progressBar.setAttribute('aria-valuenow', '0');
    progressStatus.textContent = dict['s4.statusPreparing'];
    syncProgress(plan, 0, 0, 0, false);

    const duration = 1200 + plan.items.length * 850;
    const now = function () {
      return (window.performance && performance.now) ? performance.now() : Date.now();
    };
    const start = now();

    installTimer = setInterval(function () {
      const elapsed = Math.min(1, (now() - start) / duration);
      const finished = elapsed >= 1;
      const pct = Math.round(elapsed * 100);
      const index = Math.min(plan.items.length - 1, Math.floor(elapsed * plan.items.length));
      syncProgress(plan, index, pct, elapsed, finished);
      if (finished) {
        clearInterval(installTimer);
        installTimer = null;
        finishTimer = setTimeout(completeInstall, 700);
      }
    }, 80);
  }

  function planUrl() {
    const prefs = PREF_DEFS.filter(function (pref) { return state.prefs[pref.id]; })
      .map(function (pref) { return pref.id; })
      .join(',');
    return '/api/plan?distro=' + encodeURIComponent(state.distro) +
      '&prefs=' + encodeURIComponent(prefs) +
      '&lang=' + encodeURIComponent(state.lang);
  }

  function refreshPlan() {
    const token = ++planSeq;
    state.plan = null;
    state.planStatus = 'loading';
    renderPlanDependent();

    if (typeof fetch !== 'function') {
      state.planStatus = 'error';
      renderPlanDependent();
      return;
    }

    fetch(planUrl(), { headers: { Accept: 'application/json' }, cache: 'no-store' })
      .then(function (response) {
        if (!response.ok) throw new Error('plan request failed: ' + response.status);
        return response.json();
      })
      .then(function (plan) {
        if (token !== planSeq) return;
        if (!plan || !Array.isArray(plan.items)) throw new Error('invalid plan payload');
        state.plan = plan;
        state.planStatus = 'ready';
        renderPlanDependent();
      })
      .catch(function (error) {
        if (token !== planSeq) return;
        console.error('Win WSL Manager demo: plan request failed', error);
        state.plan = null;
        state.planStatus = 'error';
        renderPlanDependent();
      });
  }

  function onPreferencesChanged() {
    state.authorized = false;
    authCheck.checked = false;
    refreshPlan();
  }

  function setLang(lang) {
    if (state.step === 4) return;
    if (lang !== 'es' && lang !== 'en') return;
    state.lang = lang;
    renderAll();
    refreshPlan();
  }

  avatarGrid.addEventListener('change', function (event) {
    if (event.target && event.target.name === 'avatar') {
      state.avatar = event.target.value;
      syncAvatar();
    }
  });

  themeGrid.addEventListener('change', function (event) {
    if (event.target && event.target.name === 'theme') {
      state.theme = event.target.value;
      syncThemes();
    }
  });

  toggleList.addEventListener('change', function (event) {
    const target = event.target;
    if (target && target.getAttribute && target.getAttribute('data-pref')) {
      state.prefs[target.getAttribute('data-pref')] = target.checked;
      onPreferencesChanged();
    }
  });

  distroSelect.addEventListener('change', function (event) {
    state.distro = event.target.value;
    state.authorized = false;
    authCheck.checked = false;
    onPreferencesChanged();
  });

  authCheck.addEventListener('change', function (event) {
    state.authorized = event.target.checked;
    updateFooter();
  });

  editPrefsBtn.addEventListener('click', function () { goStep(2); });

  btnBack.addEventListener('click', function () {
    if (state.step > 1 && state.step !== 4) goStep(state.step - 1);
  });

  btnOpenSettings.addEventListener('click', openSettings);
  btnResetSettings.addEventListener('click', resetDemo);

  btnPrimary.addEventListener('click', function () {
    if (state.settingsOpen) { saveSettings(); return; }
    if (state.step === 1) { goStep(2); return; }
    if (state.step === 2) { goStep(3); return; }
    if (state.step === 3) { startInstall(); return; }
    if (state.step === 5) { resetDemo(); }
  });

  langEs.addEventListener('click', function () { setLang('es'); });
  langEn.addEventListener('click', function () { setLang('en'); });

  renderAll();
  refreshPlan();
})();
