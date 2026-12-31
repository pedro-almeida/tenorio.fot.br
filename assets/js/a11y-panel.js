/*
[PT-BR]: Painel local de acessibilidade (Svitlo parity), leitura por voz sintética do navegador e VLibras carregado somente sob clique.
[EN-GB]: Local accessibility panel (Svitlo parity), synthetic browser speech, and VLibras loaded only after an explicit click.
[AI-CTX]:
@llm-context: Vanilla JS accessibility controller at assets/js/a11y-panel.js loaded with defer in index.html.
@llm-invariant: Zero inline handlers, zero innerHTML, no external speech service, no cross-language voice fallback; VLibras loads only after explicit user click.
@llm-security: Persists only non-sensitive UI preferences under tenorio_a11y_prefs; speech text stays in the browser.
*/
(function () {
  'use strict';

  var STORAGE_KEY = 'tenorio_a11y_prefs';
  var DEFAULT_PREFS = {
    dark: false,
    dyslexia: false,
    fontScale: 100,
    cvd: 'none',
    reducedMotion: false,
    readingFocus: false
  };
  var VLIBRAS_SRC = 'https://vlibras.gov.br/app/vlibras-plugin.js';
  var vlibrasState = 'idle';

  function systemPrefersDark() {
    return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
      ? window.matchMedia('(prefers-color-scheme: dark)').matches
      : false;
  }

  function hasSavedDarkPref() {
    try {
      var raw = window.localStorage.getItem(STORAGE_KEY);
      if (!raw) return false;
      var parsed = JSON.parse(raw);
      return Boolean(parsed && typeof parsed.dark === 'boolean');
    } catch (_err) {
      return false;
    }
  }

  function loadPrefs() {
    try {
      var raw = window.localStorage.getItem(STORAGE_KEY);
      if (!raw) {
        return Object.assign({}, DEFAULT_PREFS, { dark: systemPrefersDark() });
      }
      var parsed = JSON.parse(raw);
      var hasDark = parsed && typeof parsed.dark === 'boolean';
      return {
        dark: hasDark ? parsed.dark : systemPrefersDark(),
        dyslexia: Boolean(parsed.dyslexia),
        fontScale: [100, 112.5, 125, 137.5].indexOf(Number(parsed.fontScale)) >= 0 ? Number(parsed.fontScale) : 100,
        cvd: ['none', 'deuteranopia', 'protanopia', 'tritanopia'].indexOf(parsed.cvd) >= 0 ? parsed.cvd : 'none',
        reducedMotion: Boolean(parsed.reducedMotion),
        readingFocus: Boolean(parsed.readingFocus)
      };
    } catch (_err) {
      return Object.assign({}, DEFAULT_PREFS, { dark: systemPrefersDark() });
    }
  }

  function savePrefs(prefs) {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
    } catch (_err) {
      // Storage unavailable; keep prefs in memory only.
    }
  }

  function createEl(tag, className, text) {
    var el = document.createElement(tag);
    if (className) el.className = className;
    if (typeof text === 'string') el.textContent = text;
    return el;
  }

  function injectCvdFilters() {
    var svgNs = 'http://www.w3.org/2000/svg';
    var svg = document.createElementNS(svgNs, 'svg');
    svg.setAttribute('class', 'a11y-svg-defs');
    svg.setAttribute('aria-hidden', 'true');
    var defs = document.createElementNS(svgNs, 'defs');
    var matrices = {
      'a11y-filter-deuteranopia': '0.625 0.375 0 0 0  0.7 0.3 0 0 0  0 0.3 0.7 0 0  0 0 0 1 0',
      'a11y-filter-protanopia': '0.567 0.433 0 0 0  0.558 0.442 0 0 0  0 0.242 0.758 0 0  0 0 0 1 0',
      'a11y-filter-tritanopia': '0.95 0.05 0 0 0  0 0.433 0.567 0 0  0 0.475 0.525 0 0  0 0 0 1 0'
    };
    Object.keys(matrices).forEach(function (id) {
      var filter = document.createElementNS(svgNs, 'filter');
      filter.setAttribute('id', id);
      var matrix = document.createElementNS(svgNs, 'feColorMatrix');
      matrix.setAttribute('type', 'matrix');
      matrix.setAttribute('values', matrices[id]);
      filter.appendChild(matrix);
      defs.appendChild(filter);
    });
    svg.appendChild(defs);
    document.body.appendChild(svg);
  }

  function createListenIconSvg() {
    var svgNs = 'http://www.w3.org/2000/svg';
    var svg = document.createElementNS(svgNs, 'svg');
    svg.setAttribute('class', 'a11y-section-listen-icon');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('width', '20');
    svg.setAttribute('height', '20');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    [
      'M3 14v-2a9 9 0 0 1 18 0v2',
      'M3 14a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-1a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2z',
      'M16 13v1a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-1a2 2 0 0 0-2-2h-1a2 2 0 0 0-2 2z'
    ].forEach(function (d) {
      var p = document.createElementNS(svgNs, 'path');
      p.setAttribute('d', d);
      svg.appendChild(p);
    });
    return svg;
  }

  function applyPrefs(prefs) {
    var root = document.documentElement;
    root.classList.toggle('a11y-dark', prefs.dark);
    root.classList.toggle('a11y-light', !prefs.dark);
    root.classList.toggle('a11y-dyslexia', prefs.dyslexia);
    root.classList.toggle('a11y-reduced-motion', prefs.reducedMotion);
    root.classList.toggle('a11y-reading-focus', prefs.readingFocus);
    root.classList.remove('a11y-cvd-deuteranopia', 'a11y-cvd-protanopia', 'a11y-cvd-tritanopia');
    if (prefs.cvd !== 'none') {
      root.classList.add('a11y-cvd-' + prefs.cvd);
    }
    root.style.fontSize = prefs.fontScale === 100 ? '' : prefs.fontScale + '%';
  }

  function loadVLibras(statusEl, triggerBtn) {
    if (vlibrasState === 'ready') {
      statusEl.textContent = 'VLibras já está ativo nesta página.';
      return;
    }
    if (vlibrasState === 'loading') {
      statusEl.textContent = 'Carregando VLibras...';
      return;
    }
    vlibrasState = 'loading';
    triggerBtn.disabled = true;
    statusEl.textContent = 'Carregando tradutor VLibras sob sua solicitação...';

    if (!document.querySelector('[vw]')) {
      var vw = createEl('div');
      vw.setAttribute('vw', '');
      vw.className = 'enabled';
      var accessBtn = createEl('div');
      accessBtn.setAttribute('vw-access-button', '');
      accessBtn.className = 'active';
      var wrapper = createEl('div');
      wrapper.setAttribute('vw-plugin-wrapper', '');
      var topWrap = createEl('div');
      topWrap.className = 'vw-plugin-top-wrapper';
      wrapper.appendChild(topWrap);
      vw.appendChild(accessBtn);
      vw.appendChild(wrapper);
      document.body.appendChild(vw);
    }

    var script = document.createElement('script');
    script.src = VLIBRAS_SRC;
    script.async = true;
    script.onload = function () {
      try {
        if (window.VLibras && typeof window.VLibras.Widget === 'function') {
          new window.VLibras.Widget('https://vlibras.gov.br/app');
          vlibrasState = 'ready';
          statusEl.textContent = 'VLibras ativado. Use o botão flutuante de Libras na tela.';
        } else {
          throw new Error('VLibras indisponível');
        }
      } catch (_err) {
        vlibrasState = 'error';
        triggerBtn.disabled = false;
        statusEl.textContent = 'Não foi possível iniciar o VLibras neste ambiente.';
      }
    };
    script.onerror = function () {
      vlibrasState = 'error';
      triggerBtn.disabled = false;
      statusEl.textContent = 'VLibras indisponível (offline ou bloqueado pela política de segurança/CSP).';
    };
    document.body.appendChild(script);
  }

  function createFlagSvg(code) {
    var svgNs = 'http://www.w3.org/2000/svg';
    var svg = document.createElementNS(svgNs, 'svg');
    svg.setAttribute('class', 'a11y-flag');
    svg.setAttribute('viewBox', '0 0 24 16');
    svg.setAttribute('width', '20');
    svg.setAttribute('height', '14');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');

    function rect(x, y, w, h, fill) {
      var r = document.createElementNS(svgNs, 'rect');
      r.setAttribute('x', String(x));
      r.setAttribute('y', String(y));
      r.setAttribute('width', String(w));
      r.setAttribute('height', String(h));
      r.setAttribute('fill', fill);
      svg.appendChild(r);
    }

    if (code === 'pt-BR') {
      rect(0, 0, 24, 16, '#009B3A');
      var diamond = document.createElementNS(svgNs, 'polygon');
      diamond.setAttribute('points', '12,2 22,8 12,14 2,8');
      diamond.setAttribute('fill', '#FFDF00');
      svg.appendChild(diamond);
      var circle = document.createElementNS(svgNs, 'circle');
      circle.setAttribute('cx', '12');
      circle.setAttribute('cy', '8');
      circle.setAttribute('r', '3.5');
      circle.setAttribute('fill', '#002776');
      svg.appendChild(circle);
    } else if (code === 'en-GB') {
      rect(0, 0, 24, 16, '#012169');
      var d1 = document.createElementNS(svgNs, 'path');
      d1.setAttribute('d', 'M0,0 L24,16 M24,0 L0,16');
      d1.setAttribute('stroke', '#FFFFFF');
      d1.setAttribute('stroke-width', '3');
      svg.appendChild(d1);
      var d2 = document.createElementNS(svgNs, 'path');
      d2.setAttribute('d', 'M0,0 L24,16 M24,0 L0,16');
      d2.setAttribute('stroke', '#C8102E');
      d2.setAttribute('stroke-width', '1.4');
      svg.appendChild(d2);
      rect(10, 0, 4, 16, '#FFFFFF');
      rect(0, 6, 24, 4, '#FFFFFF');
      rect(11, 0, 2, 16, '#C8102E');
      rect(0, 7, 24, 2, '#C8102E');
    } else if (code === 'uk') {
      rect(0, 0, 24, 8, '#0057B7');
      rect(0, 8, 24, 8, '#FFD700');
    } else if (code === 'it') {
      rect(0, 0, 8, 16, '#009246');
      rect(8, 0, 8, 16, '#FFFFFF');
      rect(16, 0, 8, 16, '#CE2B37');
    } else if (code === 'es') {
      rect(0, 0, 24, 4, '#AA151B');
      rect(0, 4, 24, 8, '#F1BF00');
      rect(0, 12, 24, 4, '#AA151B');
    }
    return svg;
  }

  function createA11yIconSvg() {
    var svgNs = 'http://www.w3.org/2000/svg';
    var svg = document.createElementNS(svgNs, 'svg');
    svg.setAttribute('class', 'a11y-icon');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('width', '20');
    svg.setAttribute('height', '20');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('focusable', 'false');

    var ring = document.createElementNS(svgNs, 'circle');
    ring.setAttribute('cx', '12');
    ring.setAttribute('cy', '12');
    ring.setAttribute('r', '10');
    svg.appendChild(ring);

    var head = document.createElementNS(svgNs, 'circle');
    head.setAttribute('cx', '12');
    head.setAttribute('cy', '7.2');
    head.setAttribute('r', '1.4');
    head.setAttribute('fill', 'currentColor');
    head.setAttribute('stroke', 'none');
    svg.appendChild(head);

    var arms = document.createElementNS(svgNs, 'path');
    arms.setAttribute('d', 'M7.5 10.5 L16.5 10.5 M12 10.5 L12 14.2 M12 14.2 L9.5 18 M12 14.2 L14.5 18');
    svg.appendChild(arms);
    return svg;
  }

  function i18nText(key, fallback) {
    if (typeof window !== 'undefined' && window.TENORIO_I18N && typeof window.TENORIO_I18N.t === 'function') {
      var translated = window.TENORIO_I18N.t(key);
      if (translated) return translated;
    }
    return fallback;
  }

  var LANG_SHORT_MAP = {
    'pt-BR': 'PT',
    'en-GB': 'EN',
    'uk': 'UK',
    'it': 'IT',
    'es': 'ES'
  };

  function init() {
    if (!document.body || document.getElementById('a11y-panel-toggle')) return;

    var prefs = loadPrefs();
    injectCvdFilters();
    applyPrefs(prefs);

    var currentLang = typeof window !== 'undefined' && window.TENORIO_I18N && typeof window.TENORIO_I18N.getCurrentLanguage === 'function'
      ? window.TENORIO_I18N.getCurrentLanguage()
      : 'pt-BR';

    var fabGroup = createEl('div', 'a11y-fab-group');
    var toggleBtn = createEl('button', 'a11y-fab');
    toggleBtn.type = 'button';
    toggleBtn.id = 'a11y-panel-toggle';
    toggleBtn.setAttribute('aria-haspopup', 'dialog');
    toggleBtn.setAttribute('aria-expanded', 'false');
    toggleBtn.setAttribute('aria-controls', 'a11y-panel');
    var fabIcon = createA11yIconSvg();
    var fabLabel = createEl('span', 'a11y-fab-label', i18nText('a11y.toggle', 'Acessibilidade'));
    var fabBadge = createEl('span', 'a11y-fab-lang');
    fabBadge.setAttribute('aria-hidden', 'true');
    var fabFlagSlot = createEl('span', 'a11y-fab-flag-slot');
    fabFlagSlot.appendChild(createFlagSvg(currentLang));
    var fabCode = createEl('span', 'a11y-fab-code', LANG_SHORT_MAP[currentLang] || 'PT');
    fabBadge.appendChild(fabFlagSlot);
    fabBadge.appendChild(fabCode);
    toggleBtn.appendChild(fabIcon);
    toggleBtn.appendChild(fabLabel);
    toggleBtn.appendChild(fabBadge);
    toggleBtn.setAttribute('aria-label', i18nText('a11y.fabAria.' + currentLang, 'Acessibilidade e idioma, português selecionado'));
    fabGroup.appendChild(toggleBtn);
    document.body.appendChild(fabGroup);

    var panel = createEl('aside', 'a11y-panel');
    panel.id = 'a11y-panel';
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-modal', 'true');
    panel.setAttribute('aria-labelledby', 'a11y-panel-title');
    panel.hidden = true;

    var header = createEl('div', 'a11y-panel-header');
    var title = createEl('h2', 'a11y-panel-title', i18nText('a11y.toggle', 'Acessibilidade'));
    title.id = 'a11y-panel-title';
    var closeBtn = createEl('button', 'a11y-close-btn', i18nText('a11y.close', 'Fechar'));
    closeBtn.type = 'button';
    closeBtn.setAttribute('aria-label', i18nText('a11y.closeLabel', 'Fechar painel de acessibilidade'));
    header.appendChild(title);
    header.appendChild(closeBtn);
    panel.appendChild(header);

    var statusEl = createEl('p', 'a11y-status', '');
    statusEl.setAttribute('role', 'status');
    statusEl.setAttribute('aria-live', 'polite');

    var langOptions = [
      { code: 'pt-BR', short: 'PT', nameKey: 'a11y.lang.pt', fallbackName: 'Português (Brasil)' },
      { code: 'en-GB', short: 'EN', nameKey: 'a11y.lang.en', fallbackName: 'English (United Kingdom)' },
      { code: 'uk', short: 'UK', nameKey: 'a11y.lang.uk', fallbackName: 'Українська (Україна)' },
      { code: 'it', short: 'IT', nameKey: 'a11y.lang.it', fallbackName: 'Italiano (Italia)' },
      { code: 'es', short: 'ES', nameKey: 'a11y.lang.es', fallbackName: 'Español (España)' }
    ];

    var langGroup = createEl('div', 'a11y-group');
    var langLabel = createEl('span', 'a11y-group-label', i18nText('nav.langLabel', 'Idioma'));
    langLabel.id = 'a11y-lang-label';
    var langGrid = createEl('div', 'a11y-lang-grid');
    langGrid.setAttribute('role', 'radiogroup');
    langGrid.setAttribute('aria-labelledby', 'a11y-lang-label');

    var langButtons = [];

    function syncLangRadios(activeLang) {
      langButtons.forEach(function (item) {
        var selected = item.opt.code === activeLang;
        item.btn.setAttribute('aria-checked', selected ? 'true' : 'false');
        item.btn.setAttribute('tabindex', selected ? '0' : '-1');
        item.btn.setAttribute('aria-label', i18nText(item.opt.nameKey, item.opt.fallbackName) + ' (' + item.opt.short + ')');
      });
    }

    function selectLanguage(code, announce) {
      currentLang = code;
      var chosen = code;
      if (typeof window !== 'undefined' && window.TENORIO_I18N && typeof window.TENORIO_I18N.setLanguage === 'function') {
        chosen = window.TENORIO_I18N.setLanguage(code);
      }
      currentLang = chosen;
      syncLangRadios(chosen);
      syncPanelLabels();
      if (announce) {
        var chosenOpt = langOptions.filter(function (o) { return o.code === chosen; })[0];
        var langName = chosenOpt ? i18nText(chosenOpt.nameKey, chosenOpt.fallbackName) : chosen;
        statusEl.textContent = i18nText('a11y.langChanged', 'Idioma alterado para') + ' ' + langName + '.';
      }
    }

    langOptions.forEach(function (opt, idx) {
      var btn = createEl('button', 'a11y-lang-btn');
      btn.type = 'button';
      btn.setAttribute('role', 'radio');
      btn.setAttribute('data-lang', opt.code);
      btn.appendChild(createFlagSvg(opt.code));
      btn.appendChild(createEl('span', 'a11y-lang-code', opt.short));
      btn.addEventListener('click', function () {
        selectLanguage(opt.code, true);
      });
      btn.addEventListener('keydown', function (event) {
        var nextIdx = -1;
        if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
          nextIdx = (idx + 1) % langOptions.length;
        } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
          nextIdx = (idx - 1 + langOptions.length) % langOptions.length;
        } else if (event.key === 'Home') {
          nextIdx = 0;
        } else if (event.key === 'End') {
          nextIdx = langOptions.length - 1;
        }
        if (nextIdx >= 0) {
          event.preventDefault();
          var target = langButtons[nextIdx];
          target.btn.focus();
          selectLanguage(target.opt.code, true);
        }
      });
      langGrid.appendChild(btn);
      langButtons.push({ opt: opt, btn: btn });
    });

    syncLangRadios(currentLang);
    langGroup.appendChild(langLabel);
    langGroup.appendChild(langGrid);
    panel.appendChild(langGroup);

    function syncToggle(btn, active) {
      btn.setAttribute('aria-pressed', active ? 'true' : 'false');
      var badge = btn.querySelector('[data-state]');
      if (badge) {
        badge.textContent = active
          ? i18nText('a11y.stateOn', 'Ativo')
          : i18nText('a11y.stateOff', 'Off');
      }
    }

    var toggleMeta = [];
    function addToggle(labelKey, fallbackLabel, key) {
      var group = createEl('div', 'a11y-group');
      var btn = createEl('button', 'a11y-toggle-btn');
      btn.type = 'button';
      var labelSpan = createEl('span', '', i18nText(labelKey, fallbackLabel));
      btn.appendChild(labelSpan);
      var stateSpan = createEl('span', '', prefs[key] ? i18nText('a11y.stateOn', 'Ativo') : i18nText('a11y.stateOff', 'Off'));
      stateSpan.setAttribute('data-state', 'true');
      btn.appendChild(stateSpan);
      btn.setAttribute('aria-pressed', prefs[key] ? 'true' : 'false');
      btn.addEventListener('click', function () {
        prefs[key] = !prefs[key];
        savePrefs(prefs);
        applyPrefs(prefs);
        syncToggle(btn, prefs[key]);
      });
      group.appendChild(btn);
      panel.appendChild(group);
      toggleMeta.push({ btn: btn, labelSpan: labelSpan, labelKey: labelKey, fallbackLabel: fallbackLabel, key: key });
      return btn;
    }

    var darkBtn = addToggle('a11y.darkMode', 'Modo escuro', 'dark');
    var dyslexiaBtn = addToggle('a11y.dyslexia', 'Fonte para dislexia', 'dyslexia');
    var motionBtn = addToggle('a11y.reducedMotion', 'Reduzir movimento', 'reducedMotion');
    var focusBtn = addToggle('a11y.readingFocus', 'Foco de leitura', 'readingFocus');

    var scaleGroup = createEl('div', 'a11y-group');
    var scaleLabel = createEl('span', 'a11y-group-label', i18nText('a11y.textSize', 'Tamanho do texto'));
    scaleGroup.appendChild(scaleLabel);
    var scaleRow = createEl('div', 'a11y-scale-row');
    var scaleButtons = [];
    [100, 112.5, 125, 137.5].forEach(function (scale) {
      var sb = createEl('button', 'a11y-scale-btn', Math.round(scale) + '%');
      sb.type = 'button';
      sb.setAttribute('aria-pressed', prefs.fontScale === scale ? 'true' : 'false');
      sb.addEventListener('click', function () {
        prefs.fontScale = scale;
        savePrefs(prefs);
        applyPrefs(prefs);
        scaleButtons.forEach(function (item) {
          item.btn.setAttribute('aria-pressed', item.scale === scale ? 'true' : 'false');
        });
      });
      scaleRow.appendChild(sb);
      scaleButtons.push({ scale: scale, btn: sb });
    });
    scaleGroup.appendChild(scaleRow);
    panel.appendChild(scaleGroup);

    var cvdGroup = createEl('div', 'a11y-group');
    var cvdLabel = createEl('label', 'a11y-group-label', i18nText('a11y.cvdLabel', 'Filtro de daltonismo'));
    cvdLabel.setAttribute('for', 'a11y-cvd-select');
    var cvdSelect = createEl('select', 'a11y-select');
    cvdSelect.id = 'a11y-cvd-select';
    var cvdMeta = [
      ['none', 'a11y.cvdNone', 'Nenhum'],
      ['deuteranopia', 'a11y.cvdDeuteranopia', 'Deuteranopia'],
      ['protanopia', 'a11y.cvdProtanopia', 'Protanopia'],
      ['tritanopia', 'a11y.cvdTritanopia', 'Tritanopia']
    ];
    var cvdOptionEls = [];
    cvdMeta.forEach(function (opt) {
      var o = createEl('option', '', i18nText(opt[1], opt[2]));
      o.value = opt[0];
      if (prefs.cvd === opt[0]) o.selected = true;
      cvdSelect.appendChild(o);
      cvdOptionEls.push({ el: o, key: opt[1], fallback: opt[2] });
    });
    cvdSelect.addEventListener('change', function () {
      prefs.cvd = cvdSelect.value;
      savePrefs(prefs);
      applyPrefs(prefs);
    });
    cvdGroup.appendChild(cvdLabel);
    cvdGroup.appendChild(cvdSelect);
    panel.appendChild(cvdGroup);

    var librasGroup = createEl('div', 'a11y-group');
    var librasBtn = createEl('button', 'a11y-libras-btn', i18nText('a11y.vlibras', 'Ativar VLibras (Libras)'));
    librasBtn.type = 'button';
    librasBtn.addEventListener('click', function () {
      loadVLibras(statusEl, librasBtn);
    });
    librasGroup.appendChild(librasBtn);
    panel.appendChild(librasGroup);

    var speechGroup = createEl('div', 'a11y-group a11y-speech-group');
    var speechTitle = createEl('span', 'a11y-group-label', i18nText('a11y.voiceTitle', 'Page voice'));
    var listenPageBtn = createEl('button', 'a11y-speech-btn', i18nText('a11y.listenPage', 'Listen to this page'));
    listenPageBtn.type = 'button';
    var speechControls = createEl('div', 'a11y-speech-controls');
    var pauseBtn = createEl('button', 'a11y-speech-btn', i18nText('a11y.voicePause', 'Pause'));
    var resumeBtn = createEl('button', 'a11y-speech-btn', i18nText('a11y.voiceResume', 'Resume'));
    var stopBtn = createEl('button', 'a11y-speech-btn', i18nText('a11y.voiceStop', 'Stop'));
    [pauseBtn, resumeBtn, stopBtn].forEach(function (btn) { btn.type = 'button'; speechControls.appendChild(btn); });
    var rateLabel = createEl('label', 'a11y-group-label', i18nText('a11y.voiceSpeed', 'Speech speed'));
    rateLabel.setAttribute('for', 'a11y-speech-rate');
    var rateSelect = createEl('select', 'a11y-select');
    rateSelect.id = 'a11y-speech-rate';
    [0.75, 1, 1.25, 1.5].forEach(function (rate) {
      var option = createEl('option', '', String(rate).replace('.', ',') + '×');
      option.value = String(rate);
      if (rate === 1) option.selected = true;
      rateSelect.appendChild(option);
    });
    var voiceLabel = createEl('label', 'a11y-group-label', i18nText('a11y.voiceLabel', 'Browser voice'));
    voiceLabel.setAttribute('for', 'a11y-speech-voice');
    var voiceSelect = createEl('select', 'a11y-select');
    voiceSelect.id = 'a11y-speech-voice';
    voiceSelect.disabled = true;
    var voiceSelectGroup = createEl('div', 'a11y-speech-voice-group');
    voiceSelectGroup.appendChild(voiceLabel);
    voiceSelectGroup.appendChild(voiceSelect);
    voiceSelectGroup.hidden = true;
    var voiceDisclosure = createEl('p', 'a11y-voice-disclosure', i18nText('a11y.voiceSynthetic', 'This is synthetic browser speech, not Pedro’s voice or external AI.'));
    var transcript = createEl('p', 'a11y-transcript', '');
    transcript.hidden = true;
    transcript.setAttribute('lang', currentLang);
    transcript.setAttribute('role', 'region');
    transcript.setAttribute('aria-label', i18nText('a11y.voiceTranscript', 'Translated text for reading'));
    var activeSpeechSectionId = null;
    var sectionListenButtons = [];

    function syncSectionListenPressed(activeId) {
      sectionListenButtons.forEach(function (btn) {
        btn.setAttribute('aria-pressed', activeId && btn.getAttribute('data-speech-section') === activeId ? 'true' : 'false');
      });
    }

    var voiceAudio = window.TENORIO_VOICE_AUDIO && typeof window.TENORIO_VOICE_AUDIO.createController === 'function'
      ? window.TENORIO_VOICE_AUDIO.createController({
        getLanguage: function () { return currentLang; },
        onStatus: function (state) {
          var stateKeys = {
            speaking: 'a11y.voicePlaying',
            paused: 'a11y.voicePaused',
            resumed: 'a11y.voiceResumed',
            stopped: 'a11y.voiceStopped',
            finished: 'a11y.voiceFinished',
            error: 'a11y.voiceError'
          };
          if (stateKeys[state]) statusEl.textContent = i18nText(stateKeys[state], '');
          if (state === 'stopped' || state === 'finished' || state === 'error') {
            activeSpeechSectionId = null;
            syncSectionListenPressed(null);
          }
        },
        onFallback: function (text) {
          if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.speak([text]);
        }
      })
      : null;

    listenPageBtn.addEventListener('click', function () {
      var reader = window.TENORIO_PAGE_SPEECH_READER;
      var speech = window.TENORIO_PAGE_SPEECH;
      if (voiceAudio) voiceAudio.stop(false);
      activeSpeechSectionId = null;
      syncSectionListenPressed(null);
      if (reader && speech) {
        var blocks = speech.collectText(document.querySelector('main'), currentLang);
        if (voiceAudio) voiceAudio.play('home', blocks.join(' '));
        else reader.speak(blocks);
      }
    });
    pauseBtn.addEventListener('click', function () {
      if (voiceAudio && voiceAudio.pause()) return;
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.pause();
    });
    resumeBtn.addEventListener('click', function () {
      if (voiceAudio && voiceAudio.resume()) return;
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.resume();
    });
    stopBtn.addEventListener('click', function () {
      if (voiceAudio) voiceAudio.stop(false);
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.stop();
    });
    rateSelect.addEventListener('change', function () {
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.setRate(rateSelect.value);
    });
    voiceSelect.addEventListener('change', function () {
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.setVoice(voiceSelect.value);
    });
    speechGroup.appendChild(speechTitle);
    speechGroup.appendChild(listenPageBtn);
    speechGroup.appendChild(speechControls);
    speechGroup.appendChild(rateLabel);
    speechGroup.appendChild(rateSelect);
    speechGroup.appendChild(voiceSelectGroup);
    speechGroup.appendChild(voiceDisclosure);
    speechGroup.appendChild(transcript);
    panel.appendChild(speechGroup);

    var speechApi = window.TENORIO_PAGE_SPEECH;
    if (speechApi && typeof speechApi.createController === 'function') {
      window.TENORIO_PAGE_SPEECH_READER = speechApi.createController({
        synth: window.speechSynthesis || null,
        Utterance: window.SpeechSynthesisUtterance || null,
        getLanguage: function () { return currentLang; },
        onStatus: function (state) {
          var stateKeys = {
            speaking: 'a11y.voicePlaying',
            paused: 'a11y.voicePaused',
            resumed: 'a11y.voiceResumed',
            stopped: 'a11y.voiceStopped',
            finished: 'a11y.voiceFinished',
            fallback: 'a11y.voiceUnavailable',
            empty: 'a11y.voiceEmpty',
            error: 'a11y.voiceError'
          };
          if (stateKeys[state]) statusEl.textContent = i18nText(stateKeys[state], '');
          if (state === 'stopped' || state === 'finished' || state === 'fallback' || state === 'empty' || state === 'error') {
            activeSpeechSectionId = null;
            syncSectionListenPressed(null);
          }
        },
        onTranscript: function (text) {
          transcript.textContent = text;
          transcript.hidden = !text;
          transcript.lang = currentLang;
        },
        onVoices: function (voices, selectedVoice) {
          voiceSelect.textContent = '';
          voiceSelectGroup.hidden = voices.length < 2;
          voiceSelect.disabled = voices.length < 2;
          voices.forEach(function (voice) {
            var option = createEl('option', '', voice.name + ' (' + voice.lang + ')');
            option.value = voice.voiceURI;
            option.selected = selectedVoice === voice;
            voiceSelect.appendChild(option);
          });
        }
      });
    }

    Array.prototype.slice.call(document.querySelectorAll('main section[id]')).forEach(function (section) {
      var heading = section.querySelector('h1,h2');
      if (!heading) return;
      var sectionBtn = createEl('button', 'a11y-section-listen');
      var label = i18nText('a11y.listenSection', 'Listen to section') + ': ' + heading.textContent.trim();
      sectionBtn.type = 'button';
      sectionBtn.setAttribute('data-speech-section', section.id);
      sectionBtn.setAttribute('aria-pressed', 'false');
      sectionBtn.setAttribute('aria-label', label);
      sectionBtn.setAttribute('title', label);
      sectionBtn.appendChild(createListenIconSvg());
      sectionBtn.addEventListener('click', function () {
        var reader = window.TENORIO_PAGE_SPEECH_READER;
        var speech = window.TENORIO_PAGE_SPEECH;
        if (!reader || !speech) return;
        if (activeSpeechSectionId === section.id) {
          if (voiceAudio) voiceAudio.stop(false);
          reader.stop();
          activeSpeechSectionId = null;
          syncSectionListenPressed(null);
          return;
        }
        if (voiceAudio) voiceAudio.stop(false);
        reader.stop(false);
        activeSpeechSectionId = section.id;
        syncSectionListenPressed(section.id);
        var blocks = speech.collectText(section, currentLang);
        if (voiceAudio) voiceAudio.play(section.id, blocks.join(' '));
        else reader.speak(blocks);
      });
      heading.insertAdjacentElement('afterend', sectionBtn);
      sectionListenButtons.push(sectionBtn);
    });

    var resetBtn = createEl('button', 'a11y-reset-btn', i18nText('a11y.reset', 'Restaurar padrões'));
    resetBtn.type = 'button';
    resetBtn.addEventListener('click', function () {
      prefs = Object.assign({}, DEFAULT_PREFS);
      savePrefs(prefs);
      applyPrefs(prefs);
      syncToggle(darkBtn, false);
      syncToggle(dyslexiaBtn, false);
      syncToggle(motionBtn, false);
      syncToggle(focusBtn, false);
      scaleButtons.forEach(function (item) {
        item.btn.setAttribute('aria-pressed', item.scale === 100 ? 'true' : 'false');
      });
      cvdSelect.value = 'none';
      statusEl.textContent = i18nText('a11y.resetDone', 'Padrões de acessibilidade restaurados.');
    });
    var backdrop = createEl('div', 'a11y-backdrop');
    backdrop.hidden = true;
    backdrop.setAttribute('aria-hidden', 'true');
    document.body.appendChild(backdrop);

    panel.appendChild(resetBtn);
    panel.appendChild(statusEl);
    document.body.appendChild(panel);

    function syncPanelLabels() {
      fabLabel.textContent = i18nText('a11y.toggle', 'Acessibilidade');
      fabFlagSlot.textContent = '';
      fabFlagSlot.appendChild(createFlagSvg(currentLang));
      fabCode.textContent = LANG_SHORT_MAP[currentLang] || 'PT';
      toggleBtn.setAttribute('aria-label', i18nText('a11y.fabAria.' + currentLang, 'Acessibilidade e idioma, português selecionado'));
      title.textContent = i18nText('a11y.toggle', 'Acessibilidade');
      closeBtn.textContent = i18nText('a11y.close', 'Fechar');
      closeBtn.setAttribute('aria-label', i18nText('a11y.closeLabel', 'Fechar painel de acessibilidade'));
      langLabel.textContent = i18nText('nav.langLabel', 'Idioma');
      scaleLabel.textContent = i18nText('a11y.textSize', 'Tamanho do texto');
      cvdLabel.textContent = i18nText('a11y.cvdLabel', 'Filtro de daltonismo');
      cvdOptionEls.forEach(function (item) {
        item.el.textContent = i18nText(item.key, item.fallback);
      });
      librasBtn.textContent = i18nText('a11y.vlibras', 'Ativar VLibras (Libras)');
      speechTitle.textContent = i18nText('a11y.voiceTitle', 'Page voice');
      listenPageBtn.textContent = i18nText('a11y.listenPage', 'Listen to this page');
      pauseBtn.textContent = i18nText('a11y.voicePause', 'Pause');
      resumeBtn.textContent = i18nText('a11y.voiceResume', 'Resume');
      stopBtn.textContent = i18nText('a11y.voiceStop', 'Stop');
      rateLabel.textContent = i18nText('a11y.voiceSpeed', 'Speech speed');
      voiceLabel.textContent = i18nText('a11y.voiceLabel', 'Browser voice');
      voiceDisclosure.textContent = i18nText('a11y.voiceSynthetic', 'This is synthetic browser speech, not Pedro’s voice or external AI.');
      transcript.setAttribute('aria-label', i18nText('a11y.voiceTranscript', 'Translated text for reading'));
      sectionListenButtons.forEach(function (btn) {
        var target = document.getElementById(btn.getAttribute('data-speech-section'));
        var targetHeading = target && target.querySelector('h1,h2');
        if (targetHeading) {
          var label = i18nText('a11y.listenSection', 'Listen to section') + ': ' + targetHeading.textContent.trim();
          btn.setAttribute('aria-label', label);
          btn.setAttribute('title', label);
        }
      });
      resetBtn.textContent = i18nText('a11y.reset', 'Restaurar padrões');
      toggleMeta.forEach(function (item) {
        item.labelSpan.textContent = i18nText(item.labelKey, item.fallbackLabel);
        syncToggle(item.btn, prefs[item.key]);
      });
      syncLangRadios(currentLang);
    }

    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('languagechange', function (event) {
        if (event && event.detail && event.detail.lang) {
          currentLang = event.detail.lang;
          syncPanelLabels();
        }
      });
      window.addEventListener('pageshow', function () {
        prefs = loadPrefs();
        applyPrefs(prefs);
        syncToggle(darkBtn, prefs.dark);
      });
      if (typeof window.matchMedia === 'function') {
        var darkMq = window.matchMedia('(prefers-color-scheme: dark)');
        var onSystemSchemeChange = function (ev) {
          if (hasSavedDarkPref()) return;
          prefs.dark = Boolean(ev && ev.matches);
          applyPrefs(prefs);
          syncToggle(darkBtn, prefs.dark);
        };
        if (typeof darkMq.addEventListener === 'function') {
          darkMq.addEventListener('change', onSystemSchemeChange);
        } else if (typeof darkMq.addListener === 'function') {
          darkMq.addListener(onSystemSchemeChange);
        }
      }
    }

    var savedBodyOverflow = null;
    function restoreScroll() {
      if (savedBodyOverflow !== null && document.body) {
        document.body.style.overflow = savedBodyOverflow;
        savedBodyOverflow = null;
      }
    }

    function setOpen(open) {
      try {
        panel.hidden = !open;
        backdrop.hidden = !open;
        toggleBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
        if (open) {
          if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.stop();
          if (document.body && savedBodyOverflow === null) {
            savedBodyOverflow = document.body.style.overflow;
            document.body.style.overflow = 'hidden';
          }
          closeBtn.focus();
        } else {
          restoreScroll();
          if (typeof toggleBtn.focus === 'function') toggleBtn.focus();
        }
      } catch (_err) {
        panel.hidden = true;
        backdrop.hidden = true;
        toggleBtn.setAttribute('aria-expanded', 'false');
        restoreScroll();
      }
    }

    toggleBtn.addEventListener('click', function () {
      setOpen(panel.hidden);
    });
    closeBtn.addEventListener('click', function () {
      setOpen(false);
    });
    backdrop.addEventListener('click', function () {
      setOpen(false);
    });
    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('pagehide', function () {
        if (!panel.hidden) setOpen(false);
        else restoreScroll();
      });
    }
    document.addEventListener('keydown', function (event) {
      if (panel.hidden) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        setOpen(false);
        return;
      }
      if (event.key === 'Tab') {
        var focusable = Array.prototype.slice.call(
          panel.querySelectorAll('button:not([disabled]), select:not([disabled]), a[href], [tabindex="0"]')
        );
        if (focusable.length === 0) return;
        var first = focusable[0];
        var last = focusable[focusable.length - 1];
        if (event.shiftKey && document.activeElement === first) {
          event.preventDefault();
          last.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault();
          first.focus();
        }
      }
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
