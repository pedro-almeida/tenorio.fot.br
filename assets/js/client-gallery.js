/*
[PT-BR]: Lógica client-side da galeria de seleção (fixtures sintéticas, estados vazios/carregando/erro, retorno selections.json e gate de IA desativado por padrão).
[EN-GB]: Client-side gallery selection logic (synthetic fixtures, explicit empty/loading/error states, selections.json inspection, and disabled-by-default AI gate).
[AI-CTX]:
@llm-context: Client gallery module at assets/js/client-gallery.js with dual browser/CommonJS export for Node.js acceptance tests.
@llm-invariant: Zero innerHTML, zero window.location.href mutation, zero real client photos or personal data, and AI gate strictly disabled by default.
@llm-workflow: Connects galeria.html to the local Rust + PostgreSQL backend (/health, /api/v1/galleries, /selections, /selections.json, /ai/assist).
*/

(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    root.TenorioClientGallery = api;
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', () => api.initClientGalleryPage(document));
    } else {
      api.initClientGalleryPage(document);
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  const CONSERVATIVE_RETOUCH_NOTE = 'Retoque conservador: preservar textura natural e luz original.';
  const GALLERY_TOKEN_HEADER = 'X-Gallery-Token';

  const SYNTHETIC_GALLERY_FIXTURE = {
    gallery_id: 'syn-gallery-demo',
    title: 'Galeria sintética de teste local',
    package_limit: 2,
    items: [
      { item_id: 'syn-item-001', filename: 'SYN_0001.webp', label: 'Quadro sintético 01' },
      { item_id: 'syn-item-002', filename: 'SYN_0002.webp', label: 'Quadro sintético 02' },
      { item_id: 'syn-item-003', filename: 'SYN_0003.webp', label: 'Quadro sintético 03' },
      { item_id: 'syn-item-004', filename: 'SYN_0004.webp', label: 'Quadro sintético 04' }
    ]
  };

  function normalizeBaseUrl(baseUrl) {
    return String(baseUrl || '').trim().replace(/\/+$/, '');
  }

  function buildGalleryItemAlt(item) {
    if (!item || typeof item !== 'object') {
      return 'Quadro da galeria de seleção';
    }
    const platformAlt = typeof item.alt === 'string'
      ? item.alt.trim()
      : (typeof item.alt_text === 'string' ? item.alt_text.trim() : '');
    if (platformAlt) {
      return platformAlt;
    }
    const label = typeof item.label === 'string' ? item.label.trim() : '';
    const filename = typeof item.filename === 'string' ? item.filename.trim() : '';
    const itemId = typeof item.item_id === 'string' ? item.item_id.trim() : '';
    const prefix = label || 'Item da galeria';
    if (filename && itemId) {
      return `${prefix} — arquivo ${filename} (código ${itemId})`;
    }
    if (filename) {
      return `${prefix} — arquivo ${filename}`;
    }
    if (itemId) {
      return `${prefix} (código ${itemId})`;
    }
    return prefix;
  }

  function parseGalleryLinkParams(search) {
    const params = new URLSearchParams(String(search || ''));
    const galleryId = String(params.get('gallery') || '').trim();
    const token = String(params.get('token') || '').trim();
    return { galleryId, token };
  }

  function formatGalleryAuthError(err, isTokenMode) {
    const status = err && typeof err.status === 'number' ? err.status : 0;
    if (isTokenMode && status === 401) {
      return 'Token inválido, expirado ou revogado. Solicite um novo link de acesso.';
    }
    if (isTokenMode && status === 403) {
      return 'Este token não autoriza o acesso a esta galeria.';
    }
    if (!isTokenMode && status === 401) {
      return 'Sessão expirada ou ausente. Faça login novamente.';
    }
    return err && err.message ? err.message : 'Não foi possível concluir a operação.';
  }

  function createApiClient(baseUrl, fetchImpl, options) {
    const cleanBase = normalizeBaseUrl(baseUrl);
    const doFetch = fetchImpl || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);
    const galleryToken = options && options.galleryToken ? String(options.galleryToken).trim() : '';

    async function requestJson(path, reqOptions) {
      if (!doFetch) {
        throw new Error('Cliente HTTP indisponível neste ambiente.');
      }
      if (!cleanBase) {
        throw new Error('Informe a URL da API local (ex.: http://127.0.0.1:8080).');
      }
      const method = String((reqOptions && reqOptions.method) || 'GET').toUpperCase();
      const useToken = Boolean(galleryToken && reqOptions && reqOptions.allowGalleryToken);
      const baseHeaders = { 'content-type': 'application/json' };
      if (useToken) {
        baseHeaders[GALLERY_TOKEN_HEADER] = galleryToken;
      } else if (method !== 'GET' && method !== 'HEAD') {
        baseHeaders['X-Requested-With'] = 'tenorio-ui';
      }
      const headers = { ...baseHeaders, ...((reqOptions && reqOptions.headers) || {}) };

      let response;
      try {
        response = await doFetch(`${cleanBase}${path}`, {
          credentials: useToken ? 'omit' : 'include',
          ...reqOptions,
          headers
        });
      } catch (_err) {
        throw new Error('Falha de conexão com o backend local. Verifique se a API está em execução e tente novamente.');
      }

      const text = await response.text();
      let payload = null;
      if (text) {
        try {
          payload = JSON.parse(text);
        } catch (_err) {
          payload = null;
        }
      }

      if (!response.ok) {
        const message = payload && payload.error ? payload.error : `Erro HTTP ${response.status}`;
        const error = new Error(message);
        error.status = response.status;
        throw error;
      }

      return payload;
    }

    return {
      baseUrl: cleanBase,
      checkHealth() {
        return requestJson('/health', { method: 'GET' });
      },
      getMe() {
        return requestJson('/api/v1/auth/me', { method: 'GET' });
      },
      login(username, password) {
        return requestJson('/api/v1/auth/login', {
          method: 'POST',
          body: JSON.stringify({ username: String(username || ''), password: String(password || '') })
        });
      },
      logout() {
        return requestJson('/api/v1/auth/logout', { method: 'POST' });
      },
      upsertGallery(galleryPayload) {
        return requestJson('/api/v1/galleries', {
          method: 'POST',
          body: JSON.stringify(galleryPayload)
        });
      },
      getGallery(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}`, { method: 'GET', allowGalleryToken: true });
      },
      submitSelection(galleryId, selectionPayload) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}/selections`, {
          method: 'POST',
          allowGalleryToken: true,
          body: JSON.stringify(selectionPayload)
        });
      },
      getSelectionsDocument(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}/selections.json`, { method: 'GET', allowGalleryToken: true });
      },
      requestAiAssist(prompt) {
        return requestJson('/api/v1/ai/assist', {
          method: 'POST',
          body: JSON.stringify({ prompt: String(prompt || '') })
        });
      }
    };
  }

  function createGalleryStore() {
    const state = {
      status: 'empty',
      errorMessage: '',
      gallery: null,
      selectedIds: new Set(),
      lastSelection: null,
      selectionsDoc: null,
      conservativeRetouch: true,
      aiGateEnabled: false,
      backendAiEnabled: false
    };

    return {
      getState() {
        return state;
      },
      setLoading() {
        state.status = 'loading';
        state.errorMessage = '';
      },
      setError(message) {
        state.status = 'error';
        state.errorMessage = String(message || 'Erro desconhecido.');
      },
      setGallery(gallery) {
        state.gallery = gallery;
        state.selectedIds = new Set();
        if (!gallery || !Array.isArray(gallery.items) || gallery.items.length === 0) {
          state.status = 'empty';
        } else {
          state.status = 'ready';
        }
        state.errorMessage = '';
      },
      setSelectionsDocument(doc) {
        state.selectionsDoc = doc;
        if (doc && doc.latest_selection) {
          state.lastSelection = doc.latest_selection;
        }
      },
      setLastSelection(record) {
        state.lastSelection = record;
      },
      toggleItem(itemId) {
        if (state.selectedIds.has(itemId)) {
          state.selectedIds.delete(itemId);
          return false;
        }
        state.selectedIds.add(itemId);
        return true;
      },
      clearSelection() {
        state.selectedIds.clear();
      },
      setConservativeRetouch(enabled) {
        state.conservativeRetouch = Boolean(enabled);
      },
      setAiGateEnabled(enabled) {
        state.aiGateEnabled = Boolean(enabled);
      },
      setBackendAiEnabled(enabled) {
        state.backendAiEnabled = Boolean(enabled);
      },
      getCounts() {
        const selected = state.selectedIds.size;
        const limit = state.gallery ? Number(state.gallery.package_limit) || 0 : 0;
        const extra = Math.max(0, selected - limit);
        return { selected, limit, extra };
      },
      buildSelectionPayload(clientRef, userNotes) {
        const parts = [];
        if (state.conservativeRetouch) {
          parts.push(CONSERVATIVE_RETOUCH_NOTE);
        }
        const trimmedNotes = String(userNotes || '').trim();
        if (trimmedNotes) {
          parts.push(trimmedNotes);
        }
        const payload = {
          client_ref: String(clientRef || '').trim(),
          selected_ids: Array.from(state.selectedIds)
        };
        if (parts.length > 0) {
          payload.notes = parts.join(' | ');
        }
        return payload;
      }
    };
  }

  function clearElement(el) {
    while (el.firstChild) {
      el.removeChild(el.firstChild);
    }
  }

  function appendMetaPair(dl, term, value) {
    const dt = dl.ownerDocument.createElement('dt');
    dt.textContent = term;
    const dd = dl.ownerDocument.createElement('dd');
    dd.textContent = value;
    dl.appendChild(dt);
    dl.appendChild(dd);
  }

  function initClientGalleryPage(doc) {
    const configForm = doc.getElementById('gallery-config-form');
    if (!configForm) {
      return;
    }

    const store = createGalleryStore();
    const apiBaseInput = doc.getElementById('api-base-url');
    const authSection = doc.getElementById('auth-section');
    const loginForm = doc.getElementById('login-form');
    const loginUsername = doc.getElementById('login-username');
    const loginPassword = doc.getElementById('login-password');
    const loginError = doc.getElementById('login-error');
    const loginErrorText = doc.getElementById('login-error-text');
    const sessionBar = doc.getElementById('session-bar');
    const sessionUserLabel = doc.getElementById('session-user-label');
    const btnLogout = doc.getElementById('btn-logout');
    const galleryWorkspace = doc.getElementById('gallery-workspace');
    const clientTokenForm = doc.getElementById('client-token-form');
    const clientTokenInput = doc.getElementById('client-token-input');
    const tokenError = doc.getElementById('token-error');
    const tokenErrorText = doc.getElementById('token-error-text');
    const btnSeed = doc.getElementById('btn-seed-gallery');
    const aiGateSection = doc.getElementById('ai-gate-section');
    const galleryIdInput = doc.getElementById('gallery-id-input');
    let activeClientToken = '';

    function setTokenError(message) {
      if (!tokenError || !tokenErrorText) return;
      if (message) {
        tokenErrorText.textContent = message;
        tokenError.hidden = false;
      } else {
        tokenErrorText.textContent = '';
        tokenError.hidden = true;
      }
    }

    function setClientTokenUiState(enabled, message) {
      if (enabled) {
        if (authSection) authSection.hidden = true;
        if (sessionBar) sessionBar.hidden = false;
        if (galleryWorkspace) galleryWorkspace.hidden = false;
        if (btnSeed) btnSeed.hidden = true;
        if (aiGateSection) aiGateSection.hidden = true;
        if (sessionUserLabel) {
          sessionUserLabel.textContent = 'Acesso do cliente ativo (escopo de galeria única)';
        }
        if (btnLogout) btnLogout.textContent = 'Encerrar acesso';
        setTokenError('');
      } else {
        activeClientToken = '';
        if (btnSeed) btnSeed.hidden = false;
        if (aiGateSection) aiGateSection.hidden = false;
        if (btnLogout) btnLogout.textContent = 'Sair';
        setTokenError(message || '');
      }
    }

    function setAuthUiState(user, message) {
      if (user) {
        activeClientToken = '';
        if (authSection) authSection.hidden = true;
        if (sessionBar) sessionBar.hidden = false;
        if (galleryWorkspace) galleryWorkspace.hidden = false;
        if (btnSeed) btnSeed.hidden = false;
        if (aiGateSection) aiGateSection.hidden = false;
        if (btnLogout) btnLogout.textContent = 'Sair';
        if (sessionUserLabel) {
          sessionUserLabel.textContent = `Sessão ativa: ${user.username} (${user.role})`;
        }
        if (loginError) loginError.hidden = true;
        setTokenError('');
      } else {
        if (authSection) authSection.hidden = false;
        if (sessionBar) sessionBar.hidden = true;
        if (galleryWorkspace) galleryWorkspace.hidden = true;
        if (sessionUserLabel) sessionUserLabel.textContent = '';
        if (message && loginError && loginErrorText) {
          loginErrorText.textContent = message;
          loginError.hidden = false;
        } else if (loginError) {
          loginError.hidden = true;
        }
      }
    }

    if (loginForm) {
      loginForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const api = createApiClient(apiBaseInput ? apiBaseInput.value : '');
        const username = loginUsername ? loginUsername.value.trim() : '';
        const password = loginPassword ? loginPassword.value : '';
        try {
          const data = await api.login(username, password);
          if (loginPassword) loginPassword.value = '';
          setAuthUiState(data && data.user ? data.user : null, '');
        } catch (err) {
          setAuthUiState(null, err && err.message ? err.message : 'Falha ao autenticar.');
        }
      });
    }

    if (clientTokenForm) {
      clientTokenForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const token = clientTokenInput ? clientTokenInput.value.trim() : '';
        if (!token) {
          setTokenError('Informe um token de acesso válido para a galeria.');
          return;
        }
        activeClientToken = token;
        if (clientTokenInput) clientTokenInput.value = '';
        setClientTokenUiState(true, '');
        await loadGalleryById(galleryIdInput ? galleryIdInput.value : '');
      });
    }

    if (btnLogout) {
      btnLogout.addEventListener('click', async () => {
        if (activeClientToken) {
          setClientTokenUiState(false, '');
          setAuthUiState(null, '');
          return;
        }
        const api = createApiClient(apiBaseInput ? apiBaseInput.value : '');
        try {
          await api.logout();
        } catch (_err) {
          // Always return UI to logged-out state even if session already expired.
        }
        setAuthUiState(null, '');
      });
    }

    const clientRefInput = doc.getElementById('client-ref-input');
    const titleMeta = doc.getElementById('gallery-title-meta');
    const countSelected = doc.getElementById('count-selected');
    const countLimit = doc.getElementById('count-limit');
    const countExtra = doc.getElementById('count-extra');
    const loadingBox = doc.getElementById('gallery-loading');
    const errorBox = doc.getElementById('gallery-error');
    const errorText = doc.getElementById('gallery-error-text');
    const emptyBox = doc.getElementById('gallery-empty');
    const grid = doc.getElementById('client-gallery-grid');
    const selectionForm = doc.getElementById('selection-form');
    const retouchCheckbox = doc.getElementById('retouch-conservative');
    const notesInput = doc.getElementById('selection-notes');
    const btnClearSelection = doc.getElementById('btn-clear-selection');
    const resultEmpty = doc.getElementById('result-empty');
    const resultPanel = doc.getElementById('selection-result');
    const resultMeta = doc.getElementById('result-meta');
    const jsonOutput = doc.getElementById('selections-json-output');
    const btnCopyJson = doc.getElementById('btn-copy-json');
    const copyJsonStatus = doc.getElementById('copy-json-status');
    const aiGateToggle = doc.getElementById('ai-gate-toggle');
    const aiGatePanel = doc.getElementById('ai-gate-panel');
    const aiGateStatus = doc.getElementById('ai-gate-status');
    const aiGateForm = doc.getElementById('ai-gate-form');
    const aiPromptInput = doc.getElementById('ai-prompt-input');
    const aiResponseBox = doc.getElementById('ai-response-box');
    const aiResponseOutput = doc.getElementById('ai-response-output');

    const btnDownloadJson = doc.getElementById('btn-download-json');
    const lightboxDialog = doc.getElementById('gallery-lightbox');
    const lightboxClose = doc.getElementById('lightbox-close');
    const lightboxCounter = doc.getElementById('lightbox-counter');
    const lightboxTitle = doc.getElementById('lightbox-title');
    const lightboxFrame = doc.getElementById('lightbox-frame');
    const lightboxFrameId = doc.getElementById('lightbox-frame-id');
    const lightboxFilename = doc.getElementById('lightbox-filename');
    const lightboxLabel = doc.getElementById('lightbox-label');
    const lightboxPrev = doc.getElementById('lightbox-prev');
    const lightboxNext = doc.getElementById('lightbox-next');
    const lightboxSelectBtn = doc.getElementById('lightbox-select-btn');
    let lightboxIndex = -1;
    let lastLightboxTrigger = null;

    function renderLightbox() {
      if (!lightboxDialog) {
        return;
      }
      const state = store.getState();
      const items = state.gallery && Array.isArray(state.gallery.items) ? state.gallery.items : [];
      if (lightboxIndex < 0 || lightboxIndex >= items.length) {
        return;
      }
      const item = items[lightboxIndex];
      const isSelected = state.selectedIds.has(item.item_id);
      if (lightboxCounter) {
        lightboxCounter.textContent = `${lightboxIndex + 1} de ${items.length}`;
      }
      if (lightboxTitle) {
        lightboxTitle.textContent = item.label || item.filename || item.item_id;
      }
      if (lightboxFrame) {
        lightboxFrame.setAttribute('aria-label', buildGalleryItemAlt(item));
      }
      if (lightboxFrameId) {
        lightboxFrameId.textContent = item.item_id;
      }
      if (lightboxFilename) {
        lightboxFilename.textContent = item.filename;
      }
      if (lightboxLabel) {
        lightboxLabel.textContent = item.label || 'Sem legenda adicional';
      }
      if (lightboxSelectBtn) {
        lightboxSelectBtn.setAttribute('aria-pressed', String(isSelected));
        lightboxSelectBtn.textContent = isSelected ? 'Selecionada (remover)' : 'Selecionar foto';
      }
      if (lightboxPrev) {
        lightboxPrev.disabled = items.length <= 1;
      }
      if (lightboxNext) {
        lightboxNext.disabled = items.length <= 1;
      }
    }

    function openLightboxAt(index, triggerEl) {
      if (!lightboxDialog) {
        return;
      }
      const items = store.getState().gallery && Array.isArray(store.getState().gallery.items)
        ? store.getState().gallery.items
        : [];
      if (index < 0 || index >= items.length) {
        return;
      }
      lastLightboxTrigger = triggerEl || null;
      lightboxIndex = index;
      renderLightbox();
      if (typeof lightboxDialog.showModal === 'function' && !lightboxDialog.open) {
        lightboxDialog.showModal();
      }
    }

    function stepLightbox(delta) {
      const items = store.getState().gallery && Array.isArray(store.getState().gallery.items)
        ? store.getState().gallery.items
        : [];
      if (items.length === 0) {
        return;
      }
      lightboxIndex = (lightboxIndex + delta + items.length) % items.length;
      renderLightbox();
    }

    if (lightboxClose && lightboxDialog) {
      lightboxClose.addEventListener('click', () => {
        if (typeof lightboxDialog.close === 'function' && lightboxDialog.open) {
          lightboxDialog.close();
        }
      });
    }

    if (lightboxDialog) {
      lightboxDialog.addEventListener('close', () => {
        lightboxIndex = -1;
        if (lastLightboxTrigger && typeof lastLightboxTrigger.focus === 'function') {
          lastLightboxTrigger.focus();
        }
        lastLightboxTrigger = null;
      });
      lightboxDialog.addEventListener('click', (event) => {
        if (event.target === lightboxDialog && typeof lightboxDialog.close === 'function') {
          lightboxDialog.close();
        }
      });
      lightboxDialog.addEventListener('keydown', (event) => {
        if (event.key === 'ArrowLeft') {
          event.preventDefault();
          stepLightbox(-1);
        } else if (event.key === 'ArrowRight') {
          event.preventDefault();
          stepLightbox(1);
        }
      });
    }

    if (lightboxPrev) {
      lightboxPrev.addEventListener('click', () => stepLightbox(-1));
    }

    if (lightboxNext) {
      lightboxNext.addEventListener('click', () => stepLightbox(1));
    }

    if (lightboxSelectBtn) {
      lightboxSelectBtn.addEventListener('click', () => {
        const items = store.getState().gallery && Array.isArray(store.getState().gallery.items)
          ? store.getState().gallery.items
          : [];
        const item = items[lightboxIndex];
        if (!item) {
          return;
        }
        store.toggleItem(item.item_id);
        render();
        renderLightbox();
      });
    }

    function getClient() {
      return createApiClient(apiBaseInput.value, undefined, { galleryToken: activeClientToken });
    }

    function renderCounts() {
      const counts = store.getCounts();
      countSelected.textContent = String(counts.selected);
      countLimit.textContent = String(counts.limit);
      countExtra.textContent = String(counts.extra);
    }

    function renderCards() {
      const state = store.getState();
      clearElement(grid);
      if (!state.gallery || !Array.isArray(state.gallery.items)) {
        return;
      }

      state.gallery.items.forEach((item, index) => {
        const isSelected = store.getState().selectedIds.has(item.item_id);
        const card = doc.createElement('article');
        card.className = isSelected ? 'gallery-card is-selected' : 'gallery-card';

        const frame = doc.createElement('div');
        frame.className = 'synthetic-frame';
        frame.setAttribute('role', 'img');
        frame.setAttribute('aria-label', buildGalleryItemAlt(item));

        if (isSelected) {
          const badge = doc.createElement('span');
          badge.className = 'gallery-selected-badge';
          badge.textContent = 'Selecionada';
          frame.appendChild(badge);
        }

        const frameId = doc.createElement('span');
        frameId.className = 'synthetic-frame-id';
        frameId.textContent = item.item_id;

        const frameTag = doc.createElement('span');
        frameTag.className = 'synthetic-frame-tag';
        frameTag.textContent = 'Quadro de teste';

        frame.appendChild(frameId);
        frame.appendChild(frameTag);

        const meta = doc.createElement('div');
        meta.className = 'gallery-card-meta';

        const filename = doc.createElement('span');
        filename.className = 'gallery-card-filename';
        filename.textContent = item.filename;
        meta.appendChild(filename);

        if (item.label) {
          const label = doc.createElement('span');
          label.className = 'gallery-card-label';
          label.textContent = item.label;
          meta.appendChild(label);
        }

        const actions = doc.createElement('div');
        actions.className = 'gallery-card-actions';

        const btn = doc.createElement('button');
        btn.type = 'button';
        btn.className = isSelected ? 'btn btn-primary gallery-select-btn' : 'btn gallery-select-btn';
        btn.setAttribute('aria-pressed', String(isSelected));
        btn.textContent = isSelected ? 'Selecionada (remover)' : 'Selecionar foto';
        btn.addEventListener('click', () => {
          store.toggleItem(item.item_id);
          render();
        });

        const zoomBtn = doc.createElement('button');
        zoomBtn.type = 'button';
        zoomBtn.className = 'btn';
        zoomBtn.textContent = 'Ampliar';
        zoomBtn.setAttribute('aria-label', `Ampliar ${item.label || item.filename || item.item_id}`);
        zoomBtn.addEventListener('click', () => {
          openLightboxAt(index, zoomBtn);
        });

        actions.appendChild(btn);
        actions.appendChild(zoomBtn);

        card.appendChild(frame);
        card.appendChild(meta);
        card.appendChild(actions);
        grid.appendChild(card);
      });
    }

    function renderResult() {
      const state = store.getState();
      if (!state.selectionsDoc && !state.lastSelection) {
        resultEmpty.hidden = false;
        resultPanel.hidden = true;
        return;
      }

      resultEmpty.hidden = true;
      resultPanel.hidden = false;
      clearElement(resultMeta);

      const latest = state.lastSelection || (state.selectionsDoc ? state.selectionsDoc.latest_selection : null);
      if (latest) {
        appendMetaPair(resultMeta, 'ID da seleção', latest.selection_id);
        appendMetaPair(resultMeta, 'Referência', latest.client_ref);
        appendMetaPair(resultMeta, 'Selecionadas / Extras', `${latest.selected_count} / ${latest.extra_count}`);
        appendMetaPair(resultMeta, 'Itens escolhidos', (latest.selected_ids || []).join(', ') || 'nenhum');
        if (latest.notes) {
          appendMetaPair(resultMeta, 'Observações', latest.notes);
        }
      }

      jsonOutput.textContent = JSON.stringify(state.selectionsDoc || state.lastSelection, null, 2);
    }

    function render() {
      const state = store.getState();
      loadingBox.hidden = state.status !== 'loading';
      errorBox.hidden = state.status !== 'error';
      emptyBox.hidden = state.status !== 'empty';
      grid.hidden = state.status !== 'ready';
      selectionForm.hidden = state.status !== 'ready';

      if (state.status === 'error') {
        errorText.textContent = state.errorMessage;
      }

      if (state.gallery) {
        titleMeta.textContent = `${state.gallery.title} (${state.gallery.gallery_id}) · ${state.gallery.items.length} itens`;
      } else {
        titleMeta.textContent = 'Nenhuma galeria carregada.';
      }

      renderCounts();
      if (state.status === 'ready') {
        renderCards();
      }
      renderResult();
    }

    async function loadGalleryById(galleryId) {
      store.setLoading();
      render();
      try {
        const client = getClient();
        const health = await client.checkHealth();
        store.setBackendAiEnabled(Boolean(health && health.ai_enabled));
        const gallery = await client.getGallery(galleryId);
        store.setGallery(gallery);
        try {
          const selectionsDoc = await client.getSelectionsDocument(galleryId);
          store.setSelectionsDocument(selectionsDoc);
        } catch (_err) {
          // selections.json is optional if gallery was just created
        }
        render();
      } catch (err) {
        const isTokenMode = Boolean(activeClientToken);
        const msg = formatGalleryAuthError(err, isTokenMode);
        if (isTokenMode && err && err.status === 401) {
          setClientTokenUiState(false, msg);
          setAuthUiState(null, '');
        }
        store.setError(msg);
        render();
      }
    }

    configForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      await loadGalleryById(galleryIdInput.value);
    });

    btnSeed.addEventListener('click', async () => {
      store.setLoading();
      render();
      try {
        const client = getClient();
        const targetId = String(galleryIdInput.value || '').trim() || SYNTHETIC_GALLERY_FIXTURE.gallery_id;
        const payload = {
          ...SYNTHETIC_GALLERY_FIXTURE,
          gallery_id: targetId
        };
        const gallery = await client.upsertGallery(payload);
        galleryIdInput.value = gallery.gallery_id;
        store.setGallery(gallery);
        const selectionsDoc = await client.getSelectionsDocument(gallery.gallery_id);
        store.setSelectionsDocument(selectionsDoc);
        render();
      } catch (err) {
        store.setError(err.message);
        render();
      }
    });

    retouchCheckbox.addEventListener('change', () => {
      store.setConservativeRetouch(retouchCheckbox.checked);
    });

    btnClearSelection.addEventListener('click', () => {
      store.clearSelection();
      render();
    });

    selectionForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      const state = store.getState();
      if (!state.gallery) {
        return;
      }
      store.setConservativeRetouch(retouchCheckbox.checked);
      const payload = store.buildSelectionPayload(clientRefInput.value, notesInput.value);
      if (!payload.client_ref) {
        store.setError('Informe uma referência sintética de cliente antes de enviar.');
        render();
        return;
      }
      store.setLoading();
      render();
      try {
        const client = getClient();
        const record = await client.submitSelection(state.gallery.gallery_id, payload);
        store.setLastSelection(record);
        const selectionsDoc = await client.getSelectionsDocument(state.gallery.gallery_id);
        store.setSelectionsDocument(selectionsDoc);
        store.getState().status = 'ready';
        render();
      } catch (err) {
        store.setError(err.message);
        render();
      }
    });

    btnCopyJson.addEventListener('click', async () => {
      try {
        if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
          await navigator.clipboard.writeText(jsonOutput.textContent || '{}');
          copyJsonStatus.textContent = 'selections.json copiado para a área de transferência.';
        } else {
          copyJsonStatus.textContent = 'Copie manualmente o conteúdo JSON acima.';
        }
      } catch (_err) {
        copyJsonStatus.textContent = 'Não foi possível copiar automaticamente. Copie manualmente o JSON acima.';
      }
    });

    if (btnDownloadJson) {
      btnDownloadJson.addEventListener('click', () => {
        const content = jsonOutput.textContent || '{}';
        const state = store.getState();
        const gallerySlug = state.gallery && state.gallery.gallery_id
          ? String(state.gallery.gallery_id).replace(/[^a-zA-Z0-9_-]+/g, '-')
          : 'galeria';
        const blob = new Blob([content], { type: 'application/json;charset=utf-8' });
        const objectUrl = URL.createObjectURL(blob);
        const link = doc.createElement('a');
        link.href = objectUrl;
        link.download = `${gallerySlug}-selections.json`;
        doc.body.appendChild(link);
        link.click();
        doc.body.removeChild(link);
        URL.revokeObjectURL(objectUrl);
        copyJsonStatus.textContent = 'Arquivo selections.json baixado.';
      });
    }

    aiGateToggle.addEventListener('change', async () => {
      const enabled = aiGateToggle.checked;
      store.setAiGateEnabled(enabled);
      aiGatePanel.hidden = !enabled;
      aiResponseBox.hidden = true;
      if (!enabled) {
        return;
      }
      try {
        const health = await getClient().checkHealth();
        const backendEnabled = Boolean(health && health.ai_enabled);
        store.setBackendAiEnabled(backendEnabled);
        aiGateStatus.textContent = backendEnabled
          ? 'Backend informa que o assistente de IA está habilitado explicitamente.'
          : 'Assistente de IA desativado por padrão no backend (defina AI_ASSIST_ENABLED=true para habilitar).';
      } catch (_err) {
        store.setBackendAiEnabled(false);
        aiGateStatus.textContent = 'Backend indisponível; o assistente de IA permanece desativado.';
      }
    });

    aiGateForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      if (!store.getState().aiGateEnabled || !store.getState().backendAiEnabled) {
        aiGateStatus.textContent = 'Envio bloqueado: o assistente de IA está desativado por padrão.';
        aiResponseBox.hidden = true;
        return;
      }
      try {
        const resp = await getClient().requestAiAssist(aiPromptInput.value);
        aiResponseOutput.textContent = JSON.stringify(resp, null, 2);
        aiResponseBox.hidden = false;
      } catch (err) {
        aiGateStatus.textContent = `Assistente bloqueado ou indisponível: ${err.message}`;
        aiResponseBox.hidden = true;
      }
    });

    (async () => {
      if (!authSection || !galleryWorkspace) return;
      const search = typeof window !== 'undefined' && window.location ? window.location.search : '';
      const linkParams = parseGalleryLinkParams(search);
      if (linkParams.galleryId && galleryIdInput) {
        galleryIdInput.value = linkParams.galleryId;
      }
      if (linkParams.token) {
        activeClientToken = linkParams.token;
        if (typeof window !== 'undefined' && window.history && typeof window.history.replaceState === 'function') {
          const cleanUrl = window.location.pathname + (linkParams.galleryId ? `?gallery=${encodeURIComponent(linkParams.galleryId)}` : '');
          window.history.replaceState(null, '', cleanUrl);
        }
        setClientTokenUiState(true, '');
        await loadGalleryById(linkParams.galleryId || (galleryIdInput ? galleryIdInput.value : ''));
        return;
      }
      const api = createApiClient(apiBaseInput ? apiBaseInput.value : '');
      try {
        const data = await api.getMe();
        setAuthUiState(data && data.user ? data.user : null, '');
      } catch (_err) {
        setAuthUiState(null, '');
      }
    })();

    render();
  }

  return {
    CONSERVATIVE_RETOUCH_NOTE,
    GALLERY_TOKEN_HEADER,
    SYNTHETIC_GALLERY_FIXTURE,
    buildGalleryItemAlt,
    parseGalleryLinkParams,
    formatGalleryAuthError,
    createApiClient,
    createGalleryStore,
    initClientGalleryPage
  };
});
