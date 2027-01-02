/*
[PT-BR]: Controlador da tela administrativa de curadoria de elogios do Instagram (Issue #182), com validação estrita de fonte, foto e consentimento antes de aprovar.
[EN-GB]: Controller for the Instagram elogios admin curation screen (Issue #182), enforcing strict source, profile photo, and consent checks before approval.
[AI-CTX]:
@llm-context: Vanilla JS admin module at assets/js/curadoria-elogios.js paired with curadoria-elogios.html.
@llm-invariant: Zero innerHTML; zero fabricated links, photos, or consent; Kaylane and José default to pending with consentRecorded=false; blocks approval without sourceUrl, profilePhotoSrc, and consentRecorded+consentDate.
@llm-consent: Prevents any elogio from reaching status=approved without verified source URL and recorded consent.
*/
(function () {
  'use strict';

  var DEFAULT_QUEUE = {
    schemaVersion: 1,
    featureFlag: 'instagramTestimonialsEnabled',
    featureFlagDefault: false,
    items: [
      {
        id: 'kaylane-instagram',
        displayName: 'Kaylane',
        text: 'Trabalho impecável',
        source: 'instagram_comment',
        status: 'pending',
        pedroPreAuthorized: true,
        consentRecorded: false,
        consentDate: null,
        sourceUrl: null,
        profilePhotoSrc: null,
        profilePhotoAlt: null
      },
      {
        id: 'jose-instagram',
        displayName: 'José',
        text: 'Profissional é outro nível',
        source: 'instagram_comment',
        status: 'pending',
        pedroPreAuthorized: true,
        consentRecorded: false,
        consentDate: null,
        sourceUrl: null,
        profilePhotoSrc: null,
        profilePhotoAlt: null
      }
    ]
  };

  function isValidHttpsUrl(value) {
    if (typeof value !== 'string') return false;
    var trimmed = value.trim();
    return /^https:\/\//i.test(trimmed);
  }

  function isValidPhotoSrc(value) {
    if (typeof value !== 'string') return false;
    var trimmed = value.trim();
    if (!trimmed) return false;
    if (/^https:\/\//i.test(trimmed)) return true;
    return /^assets\/[a-zA-Z0-9._/-]+$/.test(trimmed) && trimmed.indexOf('..') === -1;
  }

  function validateApproval(item) {
    var missing = [];
    if (!item || typeof item !== 'object') {
      return { ok: false, missing: ['registro inválido'] };
    }
    if (!isValidHttpsUrl(item.sourceUrl)) {
      missing.push('fonte/link original HTTPS (sourceUrl)');
    }
    if (!isValidPhotoSrc(item.profilePhotoSrc)) {
      missing.push('foto de perfil da fonte (profilePhotoSrc)');
    }
    if (item.consentRecorded !== true) {
      missing.push('consentimento registrado (consentRecorded)');
    }
    if (!item.consentDate || !String(item.consentDate).trim()) {
      missing.push('data do consentimento (consentDate)');
    }
    return { ok: missing.length === 0, missing: missing };
  }

  function applyDecision(item, decision, updates) {
    var next = Object.assign({}, item, updates || {});
    if (decision === 'approved') {
      var check = validateApproval(next);
      if (!check.ok) {
        return { ok: false, item: item, missing: check.missing };
      }
      next.status = 'approved';
      next.reviewedAt = new Date().toISOString().slice(0, 10);
      return { ok: true, item: next, missing: [] };
    }
    if (decision === 'rejected') {
      next.status = 'rejected';
      next.reviewedAt = new Date().toISOString().slice(0, 10);
      return { ok: true, item: next, missing: [] };
    }
    next.status = 'pending';
    return { ok: true, item: next, missing: [] };
  }

  function statusLabel(status) {
    if (status === 'approved') return 'Aprovado';
    if (status === 'rejected') return 'Rejeitado';
    return 'Pendente';
  }

  function setFeedback(el, message) {
    if (!el) return;
    el.hidden = !message;
    el.textContent = message || '';
  }

  function updateCounters(items) {
    var pending = 0;
    var approved = 0;
    var rejected = 0;
    for (var i = 0; i < items.length; i += 1) {
      if (items[i].status === 'approved') approved += 1;
      else if (items[i].status === 'rejected') rejected += 1;
      else pending += 1;
    }
    var pEl = document.getElementById('count-pending');
    var aEl = document.getElementById('count-approved');
    var rEl = document.getElementById('count-rejected');
    if (pEl) pEl.textContent = String(pending);
    if (aEl) aEl.textContent = String(approved);
    if (rEl) rEl.textContent = String(rejected);
  }

  function mountCurationApp() {
    var listEl = document.getElementById('curadoria-list');
    var feedbackEl = document.getElementById('curadoria-feedback');
    var exportBtn = document.getElementById('btn-export-json');
    var exportOut = document.getElementById('export-json-output');
    if (!listEl) return;

    var state = JSON.parse(JSON.stringify(DEFAULT_QUEUE));

    function render() {
      listEl.textContent = '';
      updateCounters(state.items);

      var frag = document.createDocumentFragment();
      for (var i = 0; i < state.items.length; i += 1) {
        (function (index) {
          var item = state.items[index];
          var card = document.createElement('article');
          card.className = 'testimonial-card';
          card.setAttribute('data-elogio-id', item.id);

          var header = document.createElement('div');
          header.className = 'testimonial-meta';

          if (isValidPhotoSrc(item.profilePhotoSrc)) {
            var avatar = document.createElement('img');
            avatar.className = 'testimonial-avatar';
            avatar.src = item.profilePhotoSrc;
            avatar.alt = item.displayName;
            avatar.width = 48;
            avatar.height = 48;
            avatar.loading = 'lazy';
            header.appendChild(avatar);
          }

          var titleWrap = document.createElement('div');
          titleWrap.className = 'testimonial-author';
          var nameEl = document.createElement('strong');
          nameEl.className = 'testimonial-name';
          nameEl.textContent = item.displayName;
          titleWrap.appendChild(nameEl);

          var statusEl = document.createElement('span');
          statusEl.textContent = 'Status: ' + statusLabel(item.status);
          titleWrap.appendChild(statusEl);
          header.appendChild(titleWrap);
          card.appendChild(header);

          var quote = document.createElement('blockquote');
          quote.className = 'testimonial-quote';
          quote.setAttribute('lang', 'pt-BR');
          quote.textContent = '“' + item.text + '”';
          card.appendChild(quote);

          var sourceField = document.createElement('div');
          sourceField.className = 'form-field';
          var sourceLabel = document.createElement('label');
          var sourceId = 'source-' + item.id;
          sourceLabel.setAttribute('for', sourceId);
          sourceLabel.textContent = 'Link original no Instagram (sourceUrl)';
          var sourceInput = document.createElement('input');
          sourceInput.type = 'url';
          sourceInput.id = sourceId;
          sourceInput.placeholder = 'https://www.instagram.com/p/...';
          sourceInput.value = item.sourceUrl || '';
          sourceField.appendChild(sourceLabel);
          sourceField.appendChild(sourceInput);
          card.appendChild(sourceField);

          var photoField = document.createElement('div');
          photoField.className = 'form-field';
          var photoLabel = document.createElement('label');
          var photoId = 'photo-' + item.id;
          photoLabel.setAttribute('for', photoId);
          photoLabel.textContent = 'Foto de perfil da fonte (profilePhotoSrc)';
          var photoInput = document.createElement('input');
          photoInput.type = 'text';
          photoInput.id = photoId;
          photoInput.placeholder = 'https://... ou assets/img/...';
          photoInput.value = item.profilePhotoSrc || '';
          photoField.appendChild(photoLabel);
          photoField.appendChild(photoInput);
          card.appendChild(photoField);

          var consentField = document.createElement('div');
          consentField.className = 'form-field';
          var consentLabel = document.createElement('label');
          var consentId = 'consent-' + item.id;
          consentLabel.setAttribute('for', consentId);
          var consentCheck = document.createElement('input');
          consentCheck.type = 'checkbox';
          consentCheck.id = consentId;
          consentCheck.checked = item.consentRecorded === true;
          consentLabel.appendChild(consentCheck);
          consentLabel.appendChild(document.createTextNode(' Consentimento de uso registrado (consentRecorded)'));
          consentField.appendChild(consentLabel);
          card.appendChild(consentField);

          var dateField = document.createElement('div');
          dateField.className = 'form-field';
          var dateLabel = document.createElement('label');
          var dateId = 'consent-date-' + item.id;
          dateLabel.setAttribute('for', dateId);
          dateLabel.textContent = 'Data do consentimento (consentDate)';
          var dateInput = document.createElement('input');
          dateInput.type = 'date';
          dateInput.id = dateId;
          dateInput.value = item.consentDate || '';
          dateField.appendChild(dateLabel);
          dateField.appendChild(dateInput);
          card.appendChild(dateField);

          var actions = document.createElement('div');
          actions.className = 'testimonial-meta';

          var approveBtn = document.createElement('button');
          approveBtn.type = 'button';
          approveBtn.className = 'btn btn-primary';
          approveBtn.textContent = 'Aprovar';
          approveBtn.addEventListener('click', function () {
            var res = applyDecision(item, 'approved', {
              sourceUrl: sourceInput.value.trim() || null,
              profilePhotoSrc: photoInput.value.trim() || null,
              consentRecorded: consentCheck.checked,
              consentDate: dateInput.value.trim() || null
            });
            if (!res.ok) {
              setFeedback(
                feedbackEl,
                'Bloqueado para ' + item.displayName + ': falta ' + res.missing.join(', ') + '.'
              );
              return;
            }
            state.items[index] = res.item;
            setFeedback(feedbackEl, 'Elogio de ' + item.displayName + ' aprovado na fila local (flag pública segue desligada).');
            render();
          });

          var rejectBtn = document.createElement('button');
          rejectBtn.type = 'button';
          rejectBtn.className = 'btn';
          rejectBtn.textContent = 'Rejeitar';
          rejectBtn.addEventListener('click', function () {
            var res = applyDecision(item, 'rejected', {
              sourceUrl: sourceInput.value.trim() || null,
              profilePhotoSrc: photoInput.value.trim() || null,
              consentRecorded: consentCheck.checked,
              consentDate: dateInput.value.trim() || null
            });
            state.items[index] = res.item;
            setFeedback(feedbackEl, 'Elogio de ' + item.displayName + ' rejeitado e bloqueado.');
            render();
          });

          actions.appendChild(approveBtn);
          actions.appendChild(rejectBtn);
          card.appendChild(actions);
          frag.appendChild(card);
        })(i);
      }
      listEl.appendChild(frag);
    }

    if (exportBtn && exportOut) {
      exportBtn.addEventListener('click', function () {
        exportOut.hidden = false;
        exportOut.textContent = JSON.stringify(state, null, 2);
      });
    }

    render();

    if (typeof fetch === 'function') {
      fetch('assets/data/instagram-elogios-curation.json')
        .then(function (resp) {
          if (!resp.ok) return null;
          return resp.json();
        })
        .then(function (data) {
          if (data && Array.isArray(data.items)) {
            state = data;
            render();
          }
        })
        .catch(function () {
          // Keep default pending state offline.
        });
    }
  }

  var api = {
    validateApproval: validateApproval,
    applyDecision: applyDecision,
    isValidHttpsUrl: isValidHttpsUrl,
    isValidPhotoSrc: isValidPhotoSrc
  };

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined') {
    window.TENORIO_CURADORIA_ELOGIOS = api;
    if (document.readyState !== 'loading') {
      mountCurationApp();
    } else {
      document.addEventListener('DOMContentLoaded', mountCurationApp);
    }
  }
})();
