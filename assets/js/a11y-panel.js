/*
[PT-BR]: Painel local de acessibilidade (Svitlo parity) com VLibras carregado apenas sob clique explícito do usuário.
[EN-GB]: Local accessibility panel (Svitlo parity) with VLibras strictly click-gated lazy loading.
[AI-CTX]:
@llm-context: Vanilla JS accessibility controller at assets/js/a11y-panel.js loaded with defer in index.html.
@llm-invariant: Zero inline handlers, zero innerHTML, zero auth/token localStorage sync, zero external CDN for panel UI; VLibras loads only after explicit user click with offline/blocked fallback.
@llm-security: Persists only non-sensitive UI preferences under tenorio_a11y_prefs; documents CSP implication for vlibras.gov.br.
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

  function loadPrefs() {
    try {
      var raw = window.localStorage.getItem(STORAGE_KEY);
      if (!raw) {
        return Object.assign({}, DEFAULT_PREFS, { dark: systemPrefersDark() });
      }
      var parsed = JSON.parse(raw);
      return {
        dark: Boolean(parsed.dark),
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

  function init() {
    if (!document.body || document.getElementById('a11y-panel-toggle')) return;

    var prefs = loadPrefs();
    injectCvdFilters();
    applyPrefs(prefs);

    var fabGroup = createEl('div', 'a11y-fab-group');
    var toggleBtn = createEl('button', 'a11y-fab', 'Acessibilidade');
    toggleBtn.type = 'button';
    toggleBtn.id = 'a11y-panel-toggle';
    toggleBtn.setAttribute('aria-expanded', 'false');
    toggleBtn.setAttribute('aria-controls', 'a11y-panel');
    toggleBtn.setAttribute('aria-label', 'Abrir painel de acessibilidade');
    fabGroup.appendChild(toggleBtn);
    document.body.appendChild(fabGroup);

    var panel = createEl('aside', 'a11y-panel');
    panel.id = 'a11y-panel';
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-label', 'Configurações de acessibilidade');
    panel.hidden = true;

    var header = createEl('div', 'a11y-panel-header');
    var title = createEl('h2', 'a11y-panel-title', 'Acessibilidade');
    var closeBtn = createEl('button', 'a11y-close-btn', 'Fechar');
    closeBtn.type = 'button';
    closeBtn.setAttribute('aria-label', 'Fechar painel de acessibilidade');
    header.appendChild(title);
    header.appendChild(closeBtn);
    panel.appendChild(header);

    var statusEl = createEl('p', 'a11y-status', '');
    statusEl.setAttribute('role', 'status');
    statusEl.setAttribute('aria-live', 'polite');

    function syncToggle(btn, active) {
      btn.setAttribute('aria-pressed', active ? 'true' : 'false');
      var badge = btn.querySelector('[data-state]');
      if (badge) badge.textContent = active ? 'Ativo' : 'Off';
    }

    function addToggle(label, key) {
      var group = createEl('div', 'a11y-group');
      var btn = createEl('button', 'a11y-toggle-btn');
      btn.type = 'button';
      btn.appendChild(createEl('span', '', label));
      var stateSpan = createEl('span', '', prefs[key] ? 'Ativo' : 'Off');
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
      return btn;
    }

    var darkBtn = addToggle('Modo escuro', 'dark');
    var dyslexiaBtn = addToggle('Fonte para dislexia', 'dyslexia');
    var motionBtn = addToggle('Reduzir movimento', 'reducedMotion');
    var focusBtn = addToggle('Foco de leitura', 'readingFocus');

    var scaleGroup = createEl('div', 'a11y-group');
    scaleGroup.appendChild(createEl('span', 'a11y-group-label', 'Tamanho do texto'));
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
    var cvdLabel = createEl('label', 'a11y-group-label', 'Filtro de daltonismo');
    cvdLabel.setAttribute('for', 'a11y-cvd-select');
    var cvdSelect = createEl('select', 'a11y-select');
    cvdSelect.id = 'a11y-cvd-select';
    [
      ['none', 'Nenhum'],
      ['deuteranopia', 'Deuteranopia'],
      ['protanopia', 'Protanopia'],
      ['tritanopia', 'Tritanopia']
    ].forEach(function (opt) {
      var o = createEl('option', '', opt[1]);
      o.value = opt[0];
      if (prefs.cvd === opt[0]) o.selected = true;
      cvdSelect.appendChild(o);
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
    var librasBtn = createEl('button', 'a11y-libras-btn', 'Ativar VLibras (Libras)');
    librasBtn.type = 'button';
    librasBtn.addEventListener('click', function () {
      loadVLibras(statusEl, librasBtn);
    });
    librasGroup.appendChild(librasBtn);
    panel.appendChild(librasGroup);

    var resetBtn = createEl('button', 'a11y-reset-btn', 'Restaurar padrões');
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
      statusEl.textContent = 'Padrões de acessibilidade restaurados.';
    });
    panel.appendChild(resetBtn);
    panel.appendChild(statusEl);
    document.body.appendChild(panel);

    function setOpen(open) {
      panel.hidden = !open;
      toggleBtn.setAttribute('aria-expanded', open ? 'true' : 'false');
      if (open) {
        closeBtn.focus();
      } else {
        toggleBtn.focus();
      }
    }

    toggleBtn.addEventListener('click', function () {
      setOpen(panel.hidden);
    });
    closeBtn.addEventListener('click', function () {
      setOpen(false);
    });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && !panel.hidden) {
        setOpen(false);
      }
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
