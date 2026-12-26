/*
[PT-BR]: Cliente e controlador DOM da interface isolada do Svitlo (Acervo, Diálogo com citações verificáveis e Bancada com notas, flashcards, quiz e jobs de áudio), falando exclusivamente com /api/svitlo/... sem SSO e sem innerHTML.
[EN-GB]: Client and DOM controller for the standalone isolated Svitlo UI (Acervo, Diálogo with verifiable citations, and Bancada with notes, flashcards, quiz, and study-audio jobs), talking solely to /api/svitlo/... with zero SSO and zero innerHTML.
[AI-CTX]:
@llm-context: Isolated Svitlo UI script at assets/js/svitlo.js.
@llm-invariant: Zero innerHTML, zero window.location.href, zero shared /api/v1/auth calls, explicit unchecked AI/cloud consent, always sends X-Requested-With on writes.
@llm-security: Uses safe DOM creation APIs (createElement/textContent) and credentials:'include' scoped exclusively to /api/svitlo/... endpoints.
*/
(function (root, factory) {
  if (typeof module === 'object' && module.exports) {
    module.exports = factory();
  } else {
    root.SvitloUI = factory();
  }
}(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const DEFAULT_API_BASE = '';

  function formatCitationLocator(citation) {
    if (citation && typeof citation.page_number === 'number') {
      return 'p. ' + citation.page_number;
    }
    if (citation && typeof citation.timestamp_ms === 'number') {
      const totalSecs = Math.max(0, Math.floor(citation.timestamp_ms / 1000));
      const mins = String(Math.floor(totalSecs / 60)).padStart(2, '0');
      const secs = String(totalSecs % 60).padStart(2, '0');
      return mins + ':' + secs;
    }
    return 'chunk #' + (citation ? citation.chunk_index : 0);
  }

  function formatCitationLine(citation) {
    const locator = formatCitationLocator(citation);
    const shortHash = String((citation && citation.content_hash) || '').slice(0, 12);
    return (
      String((citation && citation.source_title) || 'Fonte') +
      ' · chunk #' +
      String((citation && citation.chunk_index) != null ? citation.chunk_index : 0) +
      ' · ' +
      locator +
      ' · hash ' +
      shortHash
    );
  }

  function buildSourcePayload(input) {
    const title = String((input && input.title) || '').trim();
    const reference = String((input && input.reference) || '').trim();
    const content = String((input && input.content) || '').trim();
    if (!title) {
      throw new Error('Informe o título da fonte sintética.');
    }
    if (!reference) {
      throw new Error('Informe a referência da fonte sintética.');
    }
    if (!content) {
      throw new Error('Informe o conteúdo sintético da fonte.');
    }
    const origin = (input && input.origin) || 'author_original';
    const aiCloudConsentExplicit = Boolean(input && input.aiCloudConsentExplicit);
    const consentStatus =
      origin === 'explicit_third_party_consent'
        ? 'explicit_consent_recorded'
        : 'self_authored';
    const consentScope = aiCloudConsentExplicit
      ? 'ai_cloud_allowed'
      : 'local_synthesis_allowed';
    return {
      title,
      source_kind: (input && input.sourceKind) || 'pdf_extract',
      origin,
      reference,
      content,
      consent_status: consentStatus,
      consent_scope: consentScope,
      ai_cloud_consent_explicit: aiCloudConsentExplicit,
      contains_personal_data: false
    };
  }

  function createSvitloClient(options) {
    const apiBase = (options && options.apiBase) || DEFAULT_API_BASE;
    const fetchImpl = (options && options.fetch) || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);

    async function request(method, path, body) {
      if (!fetchImpl) {
        throw new Error('fetch indisponível neste ambiente');
      }
      const headers = { Accept: 'application/json' };
      const isWrite = method !== 'GET' && method !== 'HEAD';
      if (isWrite) {
        headers['X-Requested-With'] = 'svitlo-ui';
      }
      const init = {
        method,
        credentials: 'include',
        headers
      };
      if (body !== undefined) {
        headers['Content-Type'] = 'application/json';
        init.body = JSON.stringify(body);
      }
      const res = await fetchImpl(apiBase + path, init);
      const text = await res.text();
      let data = null;
      if (text) {
        try {
          data = JSON.parse(text);
        } catch (_err) {
          data = { raw: text };
        }
      }
      if (!res.ok) {
        const msg = (data && data.error) || ('Erro HTTP ' + res.status);
        const err = new Error(msg);
        err.status = res.status;
        err.body = data;
        throw err;
      }
      return data;
    }

    return {
      login: (username, password) =>
        request('POST', '/api/svitlo/auth/login', { username, password }),
      me: () => request('GET', '/api/svitlo/auth/me'),
      logout: () => request('POST', '/api/svitlo/auth/logout', {}),
      listNotebooks: () => request('GET', '/api/svitlo/notebooks'),
      listSources: (notebookId) =>
        request('GET', '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/sources'),
      createSource: (notebookId, payload) =>
        request(
          'POST',
          '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/sources',
          payload
        ),
      updateSourceConsent: (sourceId, payload) =>
        request(
          'POST',
          '/api/svitlo/sources/' + encodeURIComponent(sourceId) + '/consent',
          payload
        ),
      listDialog: (notebookId) =>
        request('GET', '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/dialog'),
      askDialog: (notebookId, payload) =>
        request(
          'POST',
          '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/dialog',
          payload
        ),
      listNotes: (notebookId) =>
        request('GET', '/api/svitlo/notes?notebook_id=' + encodeURIComponent(notebookId)),
      createNote: (payload) => request('POST', '/api/svitlo/notes', payload),
      getQueue: () => request('GET', '/api/svitlo/queue'),
      createCard: (payload) => request('POST', '/api/svitlo/cards', payload),
      recordReview: (cardId, outcome) =>
        request('POST', '/api/svitlo/cards/' + encodeURIComponent(cardId) + '/reviews', {
          outcome
        }),
      listQuizzes: (notebookId) =>
        request('GET', '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/quizzes'),
      createQuiz: (notebookId, payload) =>
        request(
          'POST',
          '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/quizzes',
          payload
        ),
      submitQuiz: (quizId, answers) =>
        request('POST', '/api/svitlo/quizzes/' + encodeURIComponent(quizId) + '/submit', {
          answers
        }),
      listAudioJobs: (notebookId) =>
        request('GET', '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/audio-jobs'),
      createAudioJob: (notebookId, payload) =>
        request(
          'POST',
          '/api/svitlo/notebooks/' + encodeURIComponent(notebookId) + '/audio-jobs',
          payload
        ),
      updateAudioJobStatus: (jobId, status) =>
        request('POST', '/api/svitlo/audio-jobs/' + encodeURIComponent(jobId) + '/status', {
          status
        })
    };
  }

  function clearNode(node) {
    while (node && node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function initBrowserApp() {
    if (typeof document === 'undefined') {
      return;
    }
    const loginForm = document.getElementById('svl-login-form');
    if (!loginForm) {
      return;
    }

    const client = createSvitloClient({ apiBase: '' });
    const state = {
      notebooks: [],
      activeNotebookId: null
    };

    const authSection = document.getElementById('svl-auth-section');
    const sessionBar = document.getElementById('svl-session-bar');
    const sessionLabel = document.getElementById('svl-session-label');
    const loginError = document.getElementById('svl-login-error');
    const loginErrorText = document.getElementById('svl-login-error-text');
    const workspace = document.getElementById('svl-workspace');
    const notebookSelect = document.getElementById('svl-notebook-select');

    function showStatus(boxId, textId, message) {
      const box = document.getElementById(boxId);
      const text = document.getElementById(textId);
      if (box && text) {
        text.textContent = message;
        box.hidden = false;
      }
    }

    async function refreshWorkspace() {
      const nbId = state.activeNotebookId;
      if (!nbId) {
        return;
      }
      const [sources, turns, notes, queue, quizzes, audioJobs] = await Promise.all([
        client.listSources(nbId),
        client.listDialog(nbId),
        client.listNotes(nbId),
        client.getQueue(),
        client.listQuizzes(nbId),
        client.listAudioJobs(nbId)
      ]);

      document.getElementById('svl-kpi-sources').textContent = String(sources.length);
      document.getElementById('svl-kpi-turns').textContent = String(turns.length);
      document.getElementById('svl-kpi-due').textContent = String(queue.due_count || 0);

      renderSources(sources);
      renderDialogTurns(turns);
      renderNotes(notes);
      renderQueue(queue.cards || []);
      renderQuizzes(quizzes);
      renderAudioJobs(audioJobs);
    }

    function renderSources(sources) {
      const container = document.getElementById('svl-sources-list');
      clearNode(container);
      if (!sources.length) {
        container.appendChild(el('p', 'panel-meta', 'Nenhuma fonte sintética registrada neste caderno.'));
        return;
      }
      sources.forEach((src) => {
        const card = el('article', 'overview-card');
        card.appendChild(el('strong', '', src.title));
        card.appendChild(
          el(
            'p',
            'panel-meta',
            'Ref.: ' +
              src.reference +
              ' · Chunks: ' +
              src.chunk_count +
              ' · Hash: ' +
              src.content_hash.slice(0, 12) +
              ' · Consentimento: ' +
              src.consent.status +
              ' (' +
              src.consent.scope +
              ') · IA/nuvem explícita: ' +
              (src.consent.ai_cloud_consent_explicit ? 'SIM' : 'NÃO')
          )
        );
        const revokeBtn = el('button', 'btn', 'Revogar consentimento');
        revokeBtn.type = 'button';
        revokeBtn.addEventListener('click', async () => {
          try {
            await client.updateSourceConsent(src.source_id, {
              status: 'revoked',
              scope: 'local_study_only',
              ai_cloud_consent_explicit: false,
              contains_personal_data: false
            });
            showStatus('svl-acervo-status', 'svl-acervo-status-text', 'Consentimento revogado para "' + src.title + '".');
            await refreshWorkspace();
          } catch (err) {
            showStatus('svl-acervo-status', 'svl-acervo-status-text', err.message);
          }
        });
        card.appendChild(revokeBtn);
        container.appendChild(card);
      });
    }

    function renderDialogTurns(turns) {
      const container = document.getElementById('svl-dialog-turns');
      clearNode(container);
      if (!turns.length) {
        container.appendChild(el('p', 'panel-meta', 'Nenhum turno de diálogo registrado ainda.'));
        return;
      }
      turns.forEach((turn) => {
        const card = el('article', 'overview-card');
        card.appendChild(el('strong', '', 'Pergunta: ' + turn.question));
        card.appendChild(el('p', '', turn.answer));
        const list = el('ul', '');
        (turn.citations || []).forEach((cit) => {
          list.appendChild(el('li', 'panel-meta', formatCitationLine(cit)));
        });
        card.appendChild(list);
        container.appendChild(card);
      });
    }

    function renderNotes(notes) {
      const container = document.getElementById('svl-notes-list');
      clearNode(container);
      if (!notes.length) {
        container.appendChild(el('p', 'panel-meta', 'Nenhuma nota neste caderno.'));
        return;
      }
      notes.forEach((note) => {
        const card = el('article', 'overview-card');
        card.appendChild(el('strong', '', note.title));
        card.appendChild(el('p', '', note.body));
        container.appendChild(card);
      });
    }

    function renderQueue(cards) {
      const container = document.getElementById('svl-queue-list');
      clearNode(container);
      if (!cards.length) {
        container.appendChild(el('p', 'panel-meta', 'Nenhum flashcard pendente para hoje.'));
        return;
      }
      cards.forEach((c) => {
        const card = el('article', 'overview-card');
        card.appendChild(el('strong', '', c.front));
        card.appendChild(el('p', 'panel-meta', 'Resposta: ' + c.back + ' · Repetições: ' + c.reps));
        const okBtn = el('button', 'btn btn-primary', 'Acertei');
        okBtn.type = 'button';
        okBtn.addEventListener('click', async () => {
          await client.recordReview(c.card_id, 'correct');
          await refreshWorkspace();
        });
        const errBtn = el('button', 'btn', 'Errei');
        errBtn.type = 'button';
        errBtn.addEventListener('click', async () => {
          await client.recordReview(c.card_id, 'incorrect');
          await refreshWorkspace();
        });
        card.appendChild(okBtn);
        card.appendChild(errBtn);
        container.appendChild(card);
      });
    }

    function renderQuizzes(quizzes) {
      const container = document.getElementById('svl-quizzes-list');
      clearNode(container);
      if (!quizzes.length) {
        container.appendChild(el('p', 'panel-meta', 'Nenhum quiz gerado ainda.'));
        return;
      }
      quizzes.forEach((quiz) => {
        const card = el('article', 'overview-card');
        const scoreMeta =
          quiz.last_score !== null && quiz.last_score !== undefined
            ? ' · Última nota: ' + quiz.last_score + '/' + quiz.last_total
            : '';
        card.appendChild(el('strong', '', quiz.title + ' (' + quiz.questions.length + ' questões' + scoreMeta + ')'));
        container.appendChild(card);
      });
    }

    function renderAudioJobs(jobs) {
      const container = document.getElementById('svl-audio-jobs-list');
      clearNode(container);
      if (!jobs.length) {
        container.appendChild(el('p', 'panel-meta', 'Nenhum job de áudio de estudo registrado.'));
        return;
      }
      jobs.forEach((job) => {
        const card = el('article', 'overview-card');
        card.appendChild(
          el(
            'strong',
            '',
            job.title + ' · ' + job.format + ' · ' + job.status + ' (~' + job.estimated_duration_secs + 's)'
          )
        );
        card.appendChild(el('pre', 'panel-meta', job.script_text));
        container.appendChild(card);
      });
    }

    async function onAuthenticated(authResp) {
      authSection.hidden = true;
      sessionBar.hidden = false;
      workspace.hidden = false;
      sessionLabel.textContent =
        'Conectado como ' + authResp.operator.username + ' (' + authResp.operator.role + ') · sessão isolada svitlo_session';
      document.getElementById('svl-kpi-ai').textContent = authResp.ai_provider_enabled ? 'ATIVA' : 'DESLIGADA';

      state.notebooks = await client.listNotebooks();
      clearNode(notebookSelect);
      state.notebooks.forEach((nb) => {
        const opt = el('option', '', nb.title);
        opt.value = nb.notebook_id;
        notebookSelect.appendChild(opt);
      });
      if (state.notebooks.length) {
        state.activeNotebookId = state.notebooks[0].notebook_id;
        notebookSelect.value = state.activeNotebookId;
        await refreshWorkspace();
      }
    }

    loginForm.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      loginError.hidden = true;
      try {
        const resp = await client.login(
          document.getElementById('svl-login-username').value,
          document.getElementById('svl-login-password').value
        );
        await onAuthenticated(resp);
      } catch (err) {
        loginErrorText.textContent = err.message;
        loginError.hidden = false;
      }
    });

    document.getElementById('svl-btn-logout').addEventListener('click', async () => {
      try {
        await client.logout();
      } finally {
        workspace.hidden = true;
        sessionBar.hidden = true;
        authSection.hidden = false;
      }
    });

    notebookSelect.addEventListener('change', async () => {
      state.activeNotebookId = notebookSelect.value;
      await refreshWorkspace();
    });

    document.getElementById('svl-source-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        const payload = buildSourcePayload({
          title: document.getElementById('svl-source-title').value,
          sourceKind: document.getElementById('svl-source-kind').value,
          origin: document.getElementById('svl-source-origin').value,
          reference: document.getElementById('svl-source-ref').value,
          content: document.getElementById('svl-source-content').value,
          aiCloudConsentExplicit: document.getElementById('svl-source-ai-consent').checked
        });
        await client.createSource(state.activeNotebookId, payload);
        ev.target.reset();
        showStatus('svl-acervo-status', 'svl-acervo-status-text', 'Fonte sintética adicionada com chunks e hashes SHA-256.');
        await refreshWorkspace();
      } catch (err) {
        showStatus('svl-acervo-status', 'svl-acervo-status-text', err.message);
      }
    });

    document.getElementById('svl-dialog-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await client.askDialog(state.activeNotebookId, {
          question: document.getElementById('svl-dialog-question').value,
          use_ai_cloud: document.getElementById('svl-dialog-use-ai').checked
        });
        document.getElementById('svl-dialog-question').value = '';
        showStatus('svl-dialog-status', 'svl-dialog-status-text', 'Resposta registrada com citações verificáveis.');
        await refreshWorkspace();
      } catch (err) {
        showStatus('svl-dialog-status', 'svl-dialog-status-text', err.message);
      }
    });

    document.getElementById('svl-note-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      await client.createNote({
        notebook_id: state.activeNotebookId,
        title: document.getElementById('svl-note-title').value,
        body: document.getElementById('svl-note-body').value
      });
      ev.target.reset();
      await refreshWorkspace();
    });

    document.getElementById('svl-card-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      await client.createCard({
        front: document.getElementById('svl-card-front').value,
        back: document.getElementById('svl-card-back').value
      });
      ev.target.reset();
      await refreshWorkspace();
    });

    document.getElementById('svl-quiz-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      await client.createQuiz(state.activeNotebookId, {
        title: document.getElementById('svl-quiz-title').value || undefined
      });
      ev.target.reset();
      await refreshWorkspace();
    });

    document.getElementById('svl-audio-form').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      await client.createAudioJob(state.activeNotebookId, {
        title: document.getElementById('svl-audio-title').value || undefined,
        format: document.getElementById('svl-audio-format').value
      });
      ev.target.reset();
      await refreshWorkspace();
    });

    client.me().then(onAuthenticated).catch(() => {});
  }

  if (typeof document !== 'undefined') {
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', initBrowserApp);
    } else {
      initBrowserApp();
    }
  }

  return {
    formatCitationLocator,
    formatCitationLine,
    buildSourcePayload,
    createSvitloClient
  };
}));
