/*
[PT-BR]: Lógica client-side acessível da tela de pré-reserva de teste Mistse (reserva.html) integrada às rotas /api/mistse/* sem expor dados de terceiros.
[EN-GB]: Accessible client-side logic for the Mistse test-hold reservation screen (reserva.html) integrated with /api/mistse/* without exposing other customers' data.
[AI-CTX]:
@llm-context: Dual browser/CommonJS module at assets/js/reserva.js powering reserva.html and scripts/test-reserva.mjs.
@llm-invariant: Zero innerHTML, zero window.location.href assignment, zero PII sent or rendered, strictly test-only holds with all external gates OFF.
@llm-ui: Renders free/occupied slots safely, supports keyboard navigation, friendly pt-BR errors, and coherent light/dark theme toggle.
*/
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    root.TenorioReserva = api;
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', () => api.initReservaPage(document));
    } else {
      api.initReservaPage(document);
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  const THEME_STORAGE_KEY = 'tenorio_reserva_theme';

  function normalizeBaseUrl(baseUrl) {
    return String(baseUrl || '').trim().replace(/\/+$/, '');
  }

  function resolveMistseApiBase(win) {
    const w = win || (typeof window !== 'undefined' ? window : null);
    if (w && w.TENORIO_MISTSE_API_BASE) {
      return normalizeBaseUrl(w.TENORIO_MISTSE_API_BASE);
    }
    if (w && w.location && w.location.origin && w.location.origin !== 'null') {
      return normalizeBaseUrl(w.location.origin);
    }
    return '';
  }

  function todayIsoDate() {
    const now = new Date();
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, '0');
    const d = String(now.getDate()).padStart(2, '0');
    return `${y}-${m}-${d}`;
  }

  function formatSlotTimeRangePtBr(startIso, endIso) {
    const fmt = (iso) => {
      const m = /T(\d{2}:\d{2})/.exec(String(iso || ''));
      return m ? m[1] : '—';
    };
    return `${fmt(startIso)} – ${fmt(endIso)}`;
  }

  function formatFriendlyReservaError(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    if (status === 409) {
      return 'Este horário acabou de ficar ocupado. Escolha outro horário livre.';
    }
    if (status === 404) {
      return 'Recurso ou pré-reserva de teste não encontrado.';
    }
    if (status === 403) {
      return 'Somente pré-reservas criadas em modo de teste podem ser canceladas aqui.';
    }
    if (status === 400 || status === 422) {
      return 'Verifique o recurso, a data e o horário selecionados e tente novamente.';
    }
    return 'Não foi possível consultar o servidor de pré-reserva agora. Tente novamente em instantes.';
  }

  function createMistseReservaClient(baseUrl, fetchImpl) {
    const cleanBase = normalizeBaseUrl(baseUrl);
    const doFetch = fetchImpl || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);

    async function requestJson(path, options) {
      if (!doFetch) {
        throw new Error('fetch_unavailable');
      }
      const method = String((options && options.method) || 'GET').toUpperCase();
      const headers = { Accept: 'application/json' };
      if (method !== 'GET' && method !== 'HEAD') {
        headers['content-type'] = 'application/json';
      }
      const resp = await doFetch(`${cleanBase}${path}`, {
        method,
        credentials: 'omit',
        cache: 'no-store',
        headers,
        body: options && options.body ? JSON.stringify(options.body) : undefined
      });
      const text = await resp.text();
      let payload = null;
      if (text) {
        try {
          payload = JSON.parse(text);
        } catch (_err) {
          payload = null;
        }
      }
      if (!resp.ok) {
        const error = new Error('request_failed');
        error.status = resp.status;
        throw error;
      }
      return payload;
    }

    return {
      listResources() {
        return requestJson('/api/mistse/resources', { method: 'GET' });
      },
      listDaySlots(resourceId, date, slotMinutes) {
        const qs = new URLSearchParams({
          resource_id: String(resourceId || ''),
          date: String(date || '')
        });
        if (slotMinutes) {
          qs.set('slot_minutes', String(slotMinutes));
        }
        return requestJson(`/api/mistse/slots?${qs.toString()}`, { method: 'GET' });
      },
      createTestHold(resourceId, startAt, endAt) {
        return requestJson('/api/mistse/test-holds', {
          method: 'POST',
          body: {
            resource_id: String(resourceId || ''),
            start_at: String(startAt || ''),
            end_at: String(endAt || '')
          }
        });
      },
      cancelTestHold(holdId) {
        return requestJson(`/api/mistse/test-holds/${encodeURIComponent(String(holdId || ''))}/cancel`, {
          method: 'POST'
        });
      }
    };
  }

  function clearEl(el) {
    while (el && el.firstChild) {
      el.removeChild(el.firstChild);
    }
  }

  function applyTheme(doc, dark) {
    const root = doc.documentElement;
    root.classList.toggle('reserva-dark', Boolean(dark));
    root.classList.toggle('reserva-light', !dark);
    const btn = doc.getElementById('btn-tema');
    if (btn) {
      btn.setAttribute('aria-pressed', dark ? 'true' : 'false');
      btn.textContent = dark ? 'Tema claro' : 'Tema escuro';
    }
  }

  function initReservaPage(doc) {
    const resourceSelect = doc.getElementById('reserva-recurso');
    const dateInput = doc.getElementById('reserva-data');
    const statusEl = doc.getElementById('reserva-status');
    const errorEl = doc.getElementById('reserva-erro');
    const slotsEl = doc.getElementById('reserva-slots');
    const summaryResource = doc.getElementById('resumo-recurso');
    const summaryDate = doc.getElementById('resumo-data');
    const summaryTime = doc.getElementById('resumo-horario');
    const createBtn = doc.getElementById('btn-criar-hold');
    const holdCard = doc.getElementById('reserva-hold-ativo');
    const holdMeta = doc.getElementById('hold-resumo-texto');
    const holdNote = doc.getElementById('hold-aviso-texto');
    const cancelBtn = doc.getElementById('btn-cancelar-hold');
    const themeBtn = doc.getElementById('btn-tema');

    if (!resourceSelect || !dateInput || !slotsEl) {
      return;
    }

    let isDark = false;
    try {
      const stored = typeof window !== 'undefined' && window.localStorage
        ? window.localStorage.getItem(THEME_STORAGE_KEY)
        : null;
      if (stored === 'dark' || stored === 'light') {
        isDark = stored === 'dark';
      } else if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
        isDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
      }
    } catch (_err) {
      isDark = false;
    }
    applyTheme(doc, isDark);

    if (themeBtn) {
      themeBtn.addEventListener('click', () => {
        isDark = !isDark;
        applyTheme(doc, isDark);
        try {
          window.localStorage.setItem(THEME_STORAGE_KEY, isDark ? 'dark' : 'light');
        } catch (_err) {
          // Ignore storage restrictions.
        }
      });
    }

    const client = createMistseReservaClient(resolveMistseApiBase());
    let resources = [];
    let selectedSlot = null;
    let activeHold = null;

    if (!dateInput.value) {
      dateInput.value = todayIsoDate();
    }

    function setError(msg) {
      if (!errorEl) return;
      errorEl.textContent = msg || '';
      errorEl.hidden = !msg;
    }

    function setStatus(msg) {
      if (statusEl) statusEl.textContent = msg || '';
    }

    function updateSummary() {
      const currentRes = resources.find((r) => r.resource_id === resourceSelect.value);
      if (summaryResource) {
        summaryResource.textContent = currentRes ? currentRes.name : 'Selecione um recurso';
      }
      if (summaryDate) {
        summaryDate.textContent = dateInput.value || '—';
      }
      if (summaryTime) {
        summaryTime.textContent = selectedSlot
          ? formatSlotTimeRangePtBr(selectedSlot.start_at, selectedSlot.end_at)
          : 'Nenhum horário livre selecionado';
      }
      if (createBtn) {
        createBtn.disabled = !selectedSlot || !resourceSelect.value;
      }
    }

    function renderHold() {
      if (!holdCard) return;
      if (!activeHold) {
        holdCard.hidden = true;
        return;
      }
      holdCard.hidden = false;
      if (holdMeta) {
        holdMeta.textContent = formatSlotTimeRangePtBr(activeHold.start_at, activeHold.end_at);
      }
      if (holdNote && activeHold.notice_ptbr) {
        holdNote.textContent = activeHold.notice_ptbr;
      }
    }

    function renderSlots(slots) {
      clearEl(slotsEl);
      selectedSlot = null;
      const list = Array.isArray(slots) ? slots : [];
      if (!list.length) {
        setStatus('Nenhum horário disponível nesta data. Tente outra data.');
        updateSummary();
        return;
      }
      let freeCount = 0;
      for (const slot of list) {
        const isFree = slot.status === 'free';
        if (isFree) freeCount += 1;
        const btn = doc.createElement('button');
        btn.type = 'button';
        btn.className = isFree ? 'slot-btn' : 'slot-btn is-occupied';
        btn.disabled = !isFree;
        const timeSpan = doc.createElement('span');
        timeSpan.textContent = formatSlotTimeRangePtBr(slot.start_at, slot.end_at);
        const stateSpan = doc.createElement('span');
        stateSpan.className = 'slot-state';
        stateSpan.textContent = isFree ? 'Livre' : 'Ocupado';
        btn.appendChild(timeSpan);
        btn.appendChild(stateSpan);
        btn.setAttribute('aria-pressed', 'false');
        btn.setAttribute(
          'aria-label',
          `${timeSpan.textContent} — ${isFree ? 'Livre, selecionar' : 'Ocupado, indisponível'}`
        );
        if (isFree) {
          btn.addEventListener('click', () => {
            slotsEl.querySelectorAll('.slot-btn.is-selected').forEach((other) => {
              other.classList.remove('is-selected');
              other.setAttribute('aria-pressed', 'false');
            });
            btn.classList.add('is-selected');
            btn.setAttribute('aria-pressed', 'true');
            selectedSlot = slot;
            setError('');
            updateSummary();
          });
        }
        slotsEl.appendChild(btn);
      }
      setStatus(`${freeCount} horário(s) livre(s) de ${list.length} nesta data.`);
      updateSummary();
    }

    async function loadSlots() {
      const resourceId = resourceSelect.value;
      const date = dateInput.value;
      if (!resourceId || !date) {
        clearEl(slotsEl);
        setStatus('Selecione um recurso e uma data.');
        updateSummary();
        return;
      }
      setError('');
      setStatus('Consultando horários...');
      try {
        const data = await client.listDaySlots(resourceId, date, 60);
        renderSlots(data && data.slots ? data.slots : []);
      } catch (err) {
        clearEl(slotsEl);
        setStatus('Horários indisponíveis no momento.');
        setError(formatFriendlyReservaError(err));
        updateSummary();
      }
    }

    async function loadResources() {
      setError('');
      try {
        const list = await client.listResources();
        resources = Array.isArray(list) ? list : [];
        clearEl(resourceSelect);
        if (!resources.length) {
          const opt = doc.createElement('option');
          opt.value = '';
          opt.textContent = 'Nenhum recurso disponível';
          resourceSelect.appendChild(opt);
          setStatus('Nenhum recurso configurado para prévia.');
          updateSummary();
          return;
        }
        for (const r of resources) {
          const opt = doc.createElement('option');
          opt.value = r.resource_id;
          opt.textContent = r.name;
          resourceSelect.appendChild(opt);
        }
        await loadSlots();
      } catch (err) {
        clearEl(resourceSelect);
        const opt = doc.createElement('option');
        opt.value = '';
        opt.textContent = 'Indisponível';
        resourceSelect.appendChild(opt);
        setStatus('Não foi possível carregar os recursos.');
        setError(formatFriendlyReservaError(err));
        updateSummary();
      }
    }

    resourceSelect.addEventListener('change', loadSlots);
    dateInput.addEventListener('change', loadSlots);

    if (createBtn) {
      createBtn.addEventListener('click', async () => {
        if (!selectedSlot || !resourceSelect.value) return;
        createBtn.disabled = true;
        setError('');
        setStatus('Criando pré-reserva de teste...');
        try {
          activeHold = await client.createTestHold(
            resourceSelect.value,
            selectedSlot.start_at,
            selectedSlot.end_at
          );
          renderHold();
          await loadSlots();
          setStatus('Pré-reserva de teste criada (somente prévia).');
        } catch (err) {
          setError(formatFriendlyReservaError(err));
          await loadSlots();
        }
      });
    }

    if (cancelBtn) {
      cancelBtn.addEventListener('click', async () => {
        if (!activeHold || !activeHold.hold_id) return;
        cancelBtn.disabled = true;
        setError('');
        try {
          await client.cancelTestHold(activeHold.hold_id);
          activeHold = null;
          renderHold();
          await loadSlots();
          setStatus('Pré-reserva de teste cancelada.');
        } catch (err) {
          setError(formatFriendlyReservaError(err));
        } finally {
          cancelBtn.disabled = false;
        }
      });
    }

    loadResources();
  }

  return {
    resolveMistseApiBase,
    formatSlotTimeRangePtBr,
    formatFriendlyReservaError,
    createMistseReservaClient,
    initReservaPage
  };
});
