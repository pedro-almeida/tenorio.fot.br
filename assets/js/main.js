/*
[PT-BR]: Script principal fluido da Tenório Fotografias, com contatos centralizados, catálogo público, galeria por consentimento e orçamento por WhatsApp.
[EN-GB]: Core Tenório Fotografias script with centralised contacts, public catalog, consent-gated gallery and WhatsApp quote flow.
[AI-CTX]:
@llm-context: Vanilla JS entry point at assets/js/main.js loaded with defer in index.html.
@llm-invariant: Public channels live in SITE_CONFIG; quote form sends no backend request; catalog read is GET only with no visitor data and static fallback on failure.
@llm-ui: Catalog hydration via textContent, portfolio filters, native dialogs and WhatsApp quote validation.
@llm-consent: Portfolio renders only from TENORIO_CONSENT.filterAuthorizedPortfolio().
*/
(function () {
  'use strict';
  var SITE_CONFIG = {
    brand: 'Tenório Fotografias',
    domain: 'tenorio.fot.br',
    whatsappNumber: '5588981260225',
    whatsappCatalogUrl: '',
    instagramHandle: '@tenorio.fot.br',
    instagramUrl: 'https://www.instagram.com/tenorio.fot.br/',
    behanceUrl: 'https://www.behance.net/tenoriofot',
    catalogApiUrl: 'https://www.espectroipe.com.br/projeto',
    catalogTimeoutMs: 2500,
    bookingApiUrl: '',
    bookingTimeoutMs: 4000,
    ageGuardianSkeletonEnabled: false,
    publicIdentificationSkeletonEnabled: false,
    publicIdentificationParams: {
      legalName: '',
      taxId: '',
      address: '',
      email: ''
    }
  };
  if (typeof window !== 'undefined') {
    window.TENORIO_SITE_CONFIG = SITE_CONFIG;
  }
  var activePhotos = [];
  var activeLightboxIndex = -1;
  var lastLightboxTrigger = null;
  var activePortfolioCategory = 'todos';

  function i18nText(key, fallback) {
    if (window.TENORIO_I18N && typeof window.TENORIO_I18N.t === 'function') {
      return window.TENORIO_I18N.t(key) || fallback;
    }
    return fallback;
  }
  function formatText(key, fallback, values) {
    return Object.keys(values).reduce(function (text, name) {
      return text.replace('{' + name + '}', String(values[name]));
    }, i18nText(key, fallback));
  }
  function currentLanguage() {
    return window.TENORIO_I18N && typeof window.TENORIO_I18N.getCurrentLanguage === 'function'
      ? window.TENORIO_I18N.getCurrentLanguage()
      : 'pt-BR';
  }
  function portfolioPhoto(item) {
    var dictionary = window.TENORIO_PORTFOLIO_I18N;
    var language = currentLanguage();
    return {
      language: language,
      dictionary: dictionary && dictionary[language] ? dictionary[language] : null,
      photo: dictionary && dictionary[language] && dictionary[language].photos[item.id]
        ? dictionary[language].photos[item.id]
        : { title: item.title, alt: item.alt }
    };
  }
  function interpolate(text, values) {
    return Object.keys(values).reduce(function (result, key) {
      return result.replace('{' + key + '}', String(values[key]));
    }, text);
  }
  function buildWhatsAppUrl(message) {
    if (!SITE_CONFIG.whatsappNumber) return '';
    return 'https://wa.me/' + SITE_CONFIG.whatsappNumber + '?text=' + encodeURIComponent(message);
  }
  function hydratePublicLinks() {
    var yearEl = document.getElementById('ano');
    if (yearEl) yearEl.textContent = String(new Date().getFullYear());
    var map = {
      instagram: SITE_CONFIG.instagramUrl,
      'whatsapp-catalog': SITE_CONFIG.whatsappCatalogUrl || '#pacotes',
      'whatsapp-human': SITE_CONFIG.whatsappNumber
        ? buildWhatsAppUrl('Oi, Pedro. Quero falar diretamente com você sobre um ensaio fotográfico.')
        : SITE_CONFIG.instagramUrl,
      behance: SITE_CONFIG.behanceUrl
    };
    document.querySelectorAll('[data-link]').forEach(function (anchor) {
      var key = anchor.getAttribute('data-link');
      if (key && map[key]) anchor.setAttribute('href', map[key]);
    });
  }
  function renderPortfolio(category) {
    var grid = document.getElementById('portfolio-grid');
    var statusEl = document.getElementById('portfolio-filter-status');
    var consentModule = window.TENORIO_CONSENT;
    if (!grid || !consentModule || typeof consentModule.filterAuthorizedPortfolio !== 'function') return;
    if (category) activePortfolioCategory = category;
    var totalAuthorized = consentModule.filterAuthorizedPortfolio(consentModule.items, 'todos').length;
    activePhotos = consentModule.filterAuthorizedPortfolio(consentModule.items, activePortfolioCategory);
    grid.textContent = '';
    if (!activePhotos.length) {
      if (statusEl) statusEl.textContent = formatText('portfolio.filterCount', '{count} of {total} authorized photos', { count: 0, total: totalAuthorized });
      var emptyMsg = document.createElement('p');
      emptyMsg.className = 'portfolio-empty';
      emptyMsg.textContent = i18nText('portfolio.filterEmpty', 'No authorized photographs in this category.');
      grid.appendChild(emptyMsg);
      return;
    }
    var fragment = document.createDocumentFragment();
    activePhotos.forEach(function (item, index) {
      var figure = document.createElement('figure');
      figure.className = 'portfolio-card';
      figure.setAttribute('data-orientation', item.width > item.height ? 'landscape' : 'portrait');
      var localized = portfolioPhoto(item);
      var button = document.createElement('button');
      button.className = 'portfolio-trigger';
      button.type = 'button';
      button.setAttribute('data-lightbox-index', String(index));
      button.setAttribute('aria-label', interpolate(
        localized.dictionary ? localized.dictionary.expand : 'Enlarge photo {code}: {title}',
        { code: item.instagramCode || item.id, title: localized.photo.title }
      ));
      button.setAttribute('lang', localized.language);
      var img = document.createElement('img');
      img.src = item.src; img.alt = ''; img.setAttribute('data-speech-alt', localized.photo.alt); img.width = item.width; img.height = item.height;
      img.loading = 'lazy'; img.decoding = 'async';
      button.appendChild(img);
      var caption = document.createElement('figcaption');
      caption.className = 'portfolio-caption';
      caption.lang = localized.language;
      caption.textContent = localized.photo.title;
      figure.lang = localized.language;
      figure.appendChild(button); figure.appendChild(caption); fragment.appendChild(figure);
    });
    grid.appendChild(fragment);
    if (statusEl) statusEl.textContent = formatText('portfolio.filterCount', '{count} of {total} authorized photos', { count: activePhotos.length, total: totalAuthorized });
  }
  function initPortfolio() {
    var filterButtons = document.querySelectorAll('[data-filter]');
    var grid = document.getElementById('portfolio-grid');
    var dialog = document.getElementById('lightbox');
    var dialogImg = document.getElementById('lightbox-img');
    var dialogTitle = document.getElementById('lightbox-titulo');
    var dialogCaption = document.getElementById('lightbox-caption');
    var closeBtn = document.getElementById('lightbox-close');
    var prevBtn = document.getElementById('lightbox-prev');
    var nextBtn = document.getElementById('lightbox-next');
    renderPortfolio('todos');
    window.addEventListener('languagechange', function () {
      var triggerIndex = lastLightboxTrigger && lastLightboxTrigger.getAttribute('data-lightbox-index');
      renderPortfolio(activePortfolioCategory);
      if (triggerIndex !== null && triggerIndex !== undefined) {
        lastLightboxTrigger = grid.querySelector('[data-lightbox-index="' + triggerIndex + '"]');
      }
      if (activeLightboxIndex >= 0 && dialog.open) showPhotoAt(activeLightboxIndex);
    });
    filterButtons.forEach(function (btn) {
      btn.addEventListener('click', function () {
        if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.stop();
        var chosen = btn.getAttribute('data-filter') || 'todos';
        filterButtons.forEach(function (other) { other.setAttribute('aria-pressed', other === btn ? 'true' : 'false'); });
        renderPortfolio(chosen);
      });
    });
    if (!dialog || !dialogImg || !dialogTitle || !grid) return;
    function showPhotoAt(index) {
      if (!activePhotos.length) return;
      var safeIndex = (index + activePhotos.length) % activePhotos.length;
      var photo = activePhotos[safeIndex];
      var localized = portfolioPhoto(photo);
      activeLightboxIndex = safeIndex;
      dialogImg.src = photo.src; dialogImg.alt = localized.photo.alt; dialogImg.width = photo.width; dialogImg.height = photo.height;
      dialogImg.lang = localized.language;
      dialogTitle.textContent = localized.photo.title + ' (' + interpolate(
        localized.dictionary ? localized.dictionary.position : 'Photo {current} of {total}',
        { current: safeIndex + 1, total: activePhotos.length }
      ) + ')';
      dialogTitle.lang = localized.language;
      if (dialogCaption) {
        dialogCaption.textContent = localized.photo.alt;
        dialogCaption.lang = localized.language;
      }
      if (prevBtn) prevBtn.disabled = activePhotos.length <= 1;
      if (nextBtn) nextBtn.disabled = activePhotos.length <= 1;
    }
    var savedLightboxOverflow = null;
    function restoreLightboxScroll() {
      if (savedLightboxOverflow !== null && document.body) {
        document.body.style.overflow = savedLightboxOverflow;
        savedLightboxOverflow = null;
      }
    }
    function closeLightbox() {
      try {
        if (typeof dialog.close === 'function' && dialog.open) dialog.close();
        else if (typeof dialog.removeAttribute === 'function') dialog.removeAttribute('open');
      } finally {
        restoreLightboxScroll();
        if (lastLightboxTrigger && typeof lastLightboxTrigger.focus === 'function') lastLightboxTrigger.focus();
        lastLightboxTrigger = null;
      }
    }
    grid.addEventListener('click', function (event) {
      var trigger = event.target.closest('[data-lightbox-index]');
      if (!trigger) return;
      var index = parseInt(trigger.getAttribute('data-lightbox-index'), 10);
      if (Number.isNaN(index)) return;
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.stop();
      lastLightboxTrigger = trigger;
      showPhotoAt(index);
      try {
        if (document.body && savedLightboxOverflow === null) {
          savedLightboxOverflow = document.body.style.overflow;
          document.body.style.overflow = 'hidden';
        }
        if (typeof dialog.showModal === 'function') dialog.showModal();
        else dialog.setAttribute('open', '');
        if (closeBtn) closeBtn.focus();
      } catch (_err) {
        restoreLightboxScroll();
      }
    });
    if (prevBtn) prevBtn.addEventListener('click', function () { showPhotoAt(activeLightboxIndex - 1); });
    if (nextBtn) nextBtn.addEventListener('click', function () { showPhotoAt(activeLightboxIndex + 1); });
    if (closeBtn) closeBtn.addEventListener('click', closeLightbox);
    dialog.addEventListener('click', function (event) {
      if (event.target === dialog) closeLightbox();
    });
    dialog.addEventListener('keydown', function (event) {
      if (event.key === 'ArrowLeft') { event.preventDefault(); showPhotoAt(activeLightboxIndex - 1); }
      else if (event.key === 'ArrowRight') { event.preventDefault(); showPhotoAt(activeLightboxIndex + 1); }
      else if (event.key === 'Escape') { event.preventDefault(); closeLightbox(); }
      else if (event.key === 'Tab') {
        var focusables = Array.prototype.slice.call(dialog.querySelectorAll('button:not([disabled]), a[href], [tabindex="0"]'));
        if (!focusables.length) return;
        var first = focusables[0];
        var last = focusables[focusables.length - 1];
        if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
        else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
      }
    });
    dialog.addEventListener('close', function () {
      restoreLightboxScroll();
      if (lastLightboxTrigger && typeof lastLightboxTrigger.focus === 'function') lastLightboxTrigger.focus();
      lastLightboxTrigger = null;
    });
    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('pagehide', restoreLightboxScroll);
    }
  }
  function initFormPreselection() {
    var packageSelect = document.getElementById('pacote');
    var serviceSelect = document.getElementById('tipo');
    document.querySelectorAll('[data-pacote]').forEach(function (link) {
      link.addEventListener('click', function () { if (packageSelect) packageSelect.value = link.getAttribute('data-pacote') || ''; });
    });
    document.querySelectorAll('[data-servico]').forEach(function (link) {
      link.addEventListener('click', function () { if (serviceSelect) serviceSelect.value = link.getAttribute('data-servico') || ''; });
    });
  }
  function buildQuoteMessage(data) {
    return [
      'Oi, Pedro. Quero um orçamento de fotografia.',
      'Nome: ' + data.nome,
      'Tipo: ' + data.tipo,
      data.pacote ? 'Pacote: ' + data.pacote : '',
      'Cidade: ' + data.cidade,
      data.data ? 'Data pretendida: ' + data.data : '',
      data.contato ? 'Contato: ' + data.contato : '',
      data.mensagem ? 'Detalhes: ' + data.mensagem : ''
    ].filter(Boolean).join('\n');
  }
  function initQuoteForm() {
    var form = document.getElementById('form-orcamento');
    var feedbackEl = document.getElementById('form-aviso');
    var copyBtn = document.getElementById('btn-copiar');
    if (!form) return;
    var validationAttempted = false;
    var requiredFields = [
      { id: 'nome', errorId: 'nome-error', errorKey: 'quote.error.name' },
      { id: 'tipo', errorId: 'tipo-error', errorKey: 'quote.error.type' },
      { id: 'cidade', errorId: 'cidade-error', errorKey: 'quote.error.city' }
    ];
    function setFeedback(text, kind) {
      if (!feedbackEl) return;
      feedbackEl.textContent = text;
      feedbackEl.classList.remove('is-error', 'is-success');
      if (kind) feedbackEl.classList.add(kind === 'error' ? 'is-error' : 'is-success');
    }
    function setPopupBlockedFeedback(waUrl) {
      if (!feedbackEl) return;
      feedbackEl.textContent = '';
      feedbackEl.classList.remove('is-error'); feedbackEl.classList.add('is-success');
      feedbackEl.appendChild(document.createTextNode('O navegador bloqueou a nova aba. Clique aqui para enviar: '));
      var link = document.createElement('a');
      link.className = 'form-fallback-link'; link.href = waUrl; link.target = '_blank'; link.rel = 'noopener noreferrer';
      link.textContent = 'Abrir orçamento no WhatsApp';
      feedbackEl.appendChild(link);
    }
    function collectAndValidate() {
      var firstInvalid = null;
      requiredFields.forEach(function (field) {
        var el = document.getElementById(field.id);
        var errorEl = document.getElementById(field.errorId);
        if (!el) return;
        var isEmpty = !String(el.value || '').trim();
        if (validationAttempted && isEmpty) {
          el.setAttribute('aria-invalid', 'true');
          el.setAttribute('aria-describedby', field.errorId);
          if (errorEl) {
            errorEl.textContent = i18nText(field.errorKey, 'This field is required.');
            errorEl.hidden = false;
          }
        } else {
          el.removeAttribute('aria-invalid');
          el.removeAttribute('aria-describedby');
          if (errorEl) errorEl.hidden = true;
        }
        if (isEmpty && !firstInvalid) firstInvalid = el;
      });
      if (firstInvalid) {
        setFeedback(i18nText('quote.error.summary', 'Complete the required fields to prepare your quote.'), 'error');
        firstInvalid.focus(); return null;
      }
      var raw = Object.fromEntries(new FormData(form).entries());
      return {
        nome: String(raw.nome || '').trim(), contato: String(raw.contato || '').trim(),
        tipo: String(raw.tipo || '').trim(), pacote: String(raw.pacote || '').trim(),
        cidade: String(raw.cidade || '').trim(), data: String(raw.data || '').trim(),
        mensagem: String(raw.mensagem || '').trim()
      };
    }
    function showFormattedSummary(message) {
      var summaryEl = document.getElementById('form-resumo-texto');
      if (!summaryEl) {
        summaryEl = document.createElement('pre');
        summaryEl.id = 'form-resumo-texto';
        summaryEl.className = 'form-summary-output';
        summaryEl.setAttribute('tabindex', '0');
        summaryEl.setAttribute('aria-label', i18nText('quote.summaryAria', 'Generated quote summary'));
        summaryEl.setAttribute('data-i18n-aria-label', 'quote.summaryAria');
        if (feedbackEl && feedbackEl.parentNode) {
          feedbackEl.parentNode.insertBefore(summaryEl, feedbackEl.nextSibling);
        } else {
          form.appendChild(summaryEl);
        }
      }
      summaryEl.textContent = message;
      if (copyBtn) copyBtn.disabled = false;
    }
    form.addEventListener('submit', function (event) {
      event.preventDefault();
      validationAttempted = true;
      var data = collectAndValidate(); if (!data) return;
      var message = buildQuoteMessage(data);
      showFormattedSummary(message);
      var waUrl = buildWhatsAppUrl(message);
      if (waUrl) {
        var popup = window.open(waUrl, '_blank');
        if (popup) {
          try { popup.opener = null; } catch (err) {}
          setFeedback('Abrindo o WhatsApp com tua mensagem pronta.', 'success');
        } else setPopupBlockedFeedback(waUrl);
        return;
      }
      showFormattedSummary(message);
      if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
        navigator.clipboard.writeText(message).then(
          function () { setFeedback('Resumo montado abaixo e copiado. Envie pelo Instagram @tenorio.fot.br ou canal oficial.', 'success'); },
          function () { setFeedback('Resumo montado abaixo. Use o botão Copiar mensagem e envie pelo Instagram @tenorio.fot.br.', 'success'); }
        );
      } else {
        setFeedback('Resumo montado abaixo. Use o botão Copiar mensagem e envie pelo Instagram @tenorio.fot.br.', 'success');
      }
    });
    requiredFields.forEach(function (field) {
      var el = document.getElementById(field.id);
      if (!el) return;
      el.addEventListener('input', function () {
        if (!validationAttempted) return;
        if (String(el.value || '').trim()) {
          el.removeAttribute('aria-invalid');
          el.removeAttribute('aria-describedby');
          var errorEl = document.getElementById(field.errorId);
          if (errorEl) errorEl.hidden = true;
        }
      });
      el.addEventListener('change', function () {
        if (!validationAttempted || !String(el.value || '').trim()) return;
        el.removeAttribute('aria-invalid');
        el.removeAttribute('aria-describedby');
        var errorEl = document.getElementById(field.errorId);
        if (errorEl) errorEl.hidden = true;
      });
    });
    if (copyBtn) copyBtn.addEventListener('click', function () {
      validationAttempted = true;
      var data = collectAndValidate(); if (!data) return;
      var message = buildQuoteMessage(data);
      showFormattedSummary(message);
      if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
        navigator.clipboard.writeText(message).then(
          function () { setFeedback('Mensagem copiada. Agora é só colar no Instagram @tenorio.fot.br ou canal oficial.', 'success'); },
          function () { setFeedback('Não foi possível copiar automaticamente. Selecione e copie o resumo exibido abaixo.', 'error'); }
        );
      } else setFeedback('Não foi possível copiar automaticamente. Selecione e copie o resumo exibido abaixo.', 'error');
    });
  }
  function initAiModal() {
    var dialog = document.getElementById('modal-ia');
    var closeInitialBtn = document.getElementById('modal-ia-fechar');
    var lastTrigger = null;
    if (!dialog) return;
    function openDialog(triggerEl) {
      if (window.TENORIO_PAGE_SPEECH_READER) window.TENORIO_PAGE_SPEECH_READER.stop();
      lastTrigger = triggerEl || document.activeElement;
      if (typeof dialog.showModal === 'function') dialog.showModal(); else dialog.setAttribute('open', '');
      if (closeInitialBtn) closeInitialBtn.focus();
    }
    function closeDialog() {
      if (typeof dialog.close === 'function') dialog.close();
      else {
        dialog.removeAttribute('open');
        if (lastTrigger && typeof lastTrigger.focus === 'function') lastTrigger.focus();
        lastTrigger = null;
      }
    }
    document.querySelectorAll('[data-open-ai-modal]').forEach(function (btn) {
      btn.addEventListener('click', function () { openDialog(btn); });
    });
    dialog.querySelectorAll('[data-close-ai-modal]').forEach(function (btn) { btn.addEventListener('click', closeDialog); });
    dialog.addEventListener('click', function (event) { if (event.target === dialog) closeDialog(); });
    dialog.addEventListener('close', function () {
      if (lastTrigger && typeof lastTrigger.focus === 'function') lastTrigger.focus();
      lastTrigger = null;
    });
  }

  var KNOWN_PACKAGE_IDS = ['pacote-essencial', 'pacote-completo', 'pacote-premium'];
  // Approved table published 2026-12-23. A stale catalog response below these
  // floors must never overwrite the front fallback with old prices.
  var MINIMUM_APPROVED_PRICES = {
    'pacote-essencial': { pix: 29990, card: 32990 },
    'pacote-completo': { pix: 44990, card: 49990 },
    'pacote-premium': { pix: 59990, card: 65990 }
  };
  var EXTRA_PHOTO_ID = 'foto-extra-tratada';
  function formatCentsBrl(cents) {
    if (typeof cents !== 'number' || !Number.isInteger(cents) || cents <= 0) return null;
    var reais = Math.floor(cents / 100);
    var centavos = String(cents % 100).padStart(2, '0');
    return 'R$ ' + String(reais).replace(/\B(?=(\d{3})+(?!\d))/g, '.') + ',' + centavos;
  }
  function isPositiveInt(value) { return typeof value === 'number' && Number.isInteger(value) && value > 0; }
  function isNonNegativeInt(value) { return typeof value === 'number' && Number.isInteger(value) && value >= 0; }
  function validatePublicCatalogPayload(payload) {
    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return null;
    if (!isPositiveInt(payload.version) || !Array.isArray(payload.packages)) return null;
    var packageMap = {};
    for (var i = 0; i < payload.packages.length; i += 1) {
      var pkg = payload.packages[i];
      if (!pkg || typeof pkg !== 'object') return null;
      if (KNOWN_PACKAGE_IDS.indexOf(pkg.item_id) === -1 || packageMap[pkg.item_id]) return null;
      var name = typeof pkg.name === 'string' ? pkg.name.trim() : '';
      if (!name || !isNonNegativeInt(pkg.treated_photos) || !isPositiveInt(pkg.pix_price_cents) || !isPositiveInt(pkg.card_price_cents)) return null;
      var floor = MINIMUM_APPROVED_PRICES[pkg.item_id];
      if (pkg.pix_price_cents < floor.pix || pkg.card_price_cents < floor.card) return null;
      packageMap[pkg.item_id] = { item_id: pkg.item_id, name: name, treated_photos: pkg.treated_photos, pix_price_cents: pkg.pix_price_cents, card_price_cents: pkg.card_price_cents };
    }
    for (var j = 0; j < KNOWN_PACKAGE_IDS.length; j += 1) if (!packageMap[KNOWN_PACKAGE_IDS[j]]) return null;
    var extra = payload.extra_photo;
    if (!extra || typeof extra !== 'object' || extra.item_id !== EXTRA_PHOTO_ID) return null;
    var extraName = typeof extra.name === 'string' ? extra.name.trim() : '';
    if (!extraName || !isPositiveInt(extra.price_cents)) return null;
    return {
      version: payload.version,
      packages: KNOWN_PACKAGE_IDS.map(function (id) { return packageMap[id]; }),
      extra_photo: { item_id: EXTRA_PHOTO_ID, name: extraName, price_cents: extra.price_cents }
    };
  }
  function applyCatalogToDom(doc, catalog) {
    if (!doc || !catalog) return false;
    var minPkg = null, minPhotos = null, maxPhotos = null;
    catalog.packages.forEach(function (pkg) {
      var pixFormatted = formatCentsBrl(pkg.pix_price_cents);
      var cardFormatted = formatCentsBrl(pkg.card_price_cents);
      if (!pixFormatted || !cardFormatted) return;
      if (!minPkg || pkg.pix_price_cents < minPkg.pix_price_cents) minPkg = pkg;
      if (minPhotos === null || pkg.treated_photos < minPhotos) minPhotos = pkg.treated_photos;
      if (maxPhotos === null || pkg.treated_photos > maxPhotos) maxPhotos = pkg.treated_photos;
      var cardEl = doc.querySelector('[data-catalog-item="' + pkg.item_id + '"]');
      if (cardEl) {
        var nameEl = cardEl.querySelector('[data-catalog-name]');
        var deliverableEl = cardEl.querySelector('[data-catalog-deliverable]');
        var pixEl = cardEl.querySelector('[data-catalog-pix]');
        var cardPriceEl = cardEl.querySelector('[data-catalog-card]');
        var ctaEl = cardEl.querySelector('[data-catalog-cta]');
        if (nameEl) nameEl.textContent = pkg.name;
        if (deliverableEl) deliverableEl.textContent = pkg.treated_photos + ' fotos tratadas em alta resolução';
        if (pixEl) pixEl.textContent = pixFormatted;
        if (cardPriceEl) cardPriceEl.textContent = cardFormatted + ' no cartão';
        if (ctaEl) { ctaEl.setAttribute('data-pacote', pkg.name); ctaEl.textContent = 'Escolher ' + pkg.name; }
      }
      var optEl = doc.querySelector('[data-catalog-option="' + pkg.item_id + '"]');
      if (optEl) { optEl.value = pkg.name; optEl.textContent = pkg.name + ' — ' + pixFormatted + ' Pix / ' + cardFormatted + ' cartão'; }
    });
    var extraPriceFormatted = formatCentsBrl(catalog.extra_photo.price_cents);
    var extraWrap = doc.querySelector('[data-catalog-extra="' + EXTRA_PHOTO_ID + '"]');
    if (extraWrap && extraPriceFormatted) {
      var extraLabelEl = extraWrap.querySelector('[data-catalog-extra-label]');
      var extraPriceEl = extraWrap.querySelector('[data-catalog-extra-price]');
      if (extraLabelEl) extraLabelEl.textContent = catalog.extra_photo.name;
      if (extraPriceEl) extraPriceEl.textContent = extraPriceFormatted;
    }
    if (minPkg) {
      var heroPixEl = doc.querySelector('[data-catalog-hero-pix]');
      var heroCardEl = doc.querySelector('[data-catalog-hero-card]');
      var heroRangeEl = doc.querySelector('[data-catalog-hero-range]');
      if (heroPixEl) heroPixEl.textContent = formatCentsBrl(minPkg.pix_price_cents) + ' no Pix';
      if (heroCardEl) heroCardEl.textContent = formatCentsBrl(minPkg.card_price_cents) + ' no cartão';
      if (heroRangeEl && minPhotos !== null && maxPhotos !== null) heroRangeEl.textContent = minPhotos + ' a ' + maxPhotos + ' fotos tratadas';
    }
    return true;
  }
  function catalogEndpoint(baseUrl) {
    var clean = String(baseUrl || '').trim().replace(/\/+$/, '');
    if (!clean) return '';
    if (/\/projeto$/.test(clean) || /\/api\/publico\/catalogo$/.test(clean)) return clean;
    return clean + '/api/publico/catalogo';
  }
  function loadPublicCatalog(config, doc, fetchImpl) {
    var activeConfig = config || SITE_CONFIG;
    var endpoint = catalogEndpoint(activeConfig.catalogApiUrl);
    var fn = fetchImpl || (typeof fetch === 'function' ? fetch : null);
    if (!endpoint || !fn) return Promise.resolve({ updated: false, reason: 'disabled' });
    var timeoutMs = typeof activeConfig.catalogTimeoutMs === 'number' && activeConfig.catalogTimeoutMs > 0 ? activeConfig.catalogTimeoutMs : 2500;
    var controller = typeof AbortController === 'function' ? new AbortController() : null;
    var timerId = controller ? setTimeout(function () { controller.abort(); }, timeoutMs) : null;
    var options = { method: 'GET', credentials: 'omit', cache: 'no-store', headers: { Accept: 'application/json' } };
    if (controller) options.signal = controller.signal;
    return Promise.resolve()
      .then(function () { return fn(endpoint, options); })
      .then(function (response) {
        if (!response || response.status !== 200) return { updated: false, reason: 'http_error' };
        return response.json().then(function (payload) {
          var validated = validatePublicCatalogPayload(payload);
          if (!validated) return { updated: false, reason: 'invalid_payload' };
          applyCatalogToDom(doc || (typeof document !== 'undefined' ? document : null), validated);
          return { updated: true, catalog: validated };
        });
      })
      .catch(function () { return { updated: false, reason: 'network_error' }; })
      .finally(function () { if (timerId !== null) clearTimeout(timerId); });
  }

  function replaceWithFallback(img) {
    if (!img || !img.parentNode || img.dataset.fallbackApplied === 'true') return;
    img.dataset.fallbackApplied = 'true';
    var box = document.createElement('div');
    box.className = 'img-fallback-placeholder';
    box.setAttribute('role', 'img');
    box.setAttribute('aria-label', img.alt || 'Imagem indisponível');
    box.textContent = 'Imagem indisponível';
    img.parentNode.replaceChild(box, img);
  }

  function attachImageFallbacks(root) {
    if (!root || typeof root.querySelectorAll !== 'function') return;
    root.querySelectorAll('img').forEach(function (img) {
      if (img.dataset.fallbackBound === 'true') return;
      if (img.id === 'lightbox-img') return;
      var rawSrc = typeof img.getAttribute === 'function' ? img.getAttribute('src') : img.src;
      if (!rawSrc || !String(rawSrc).trim()) return;
      img.dataset.fallbackBound = 'true';
      if (img.complete && img.naturalWidth === 0) {
        replaceWithFallback(img);
        return;
      }
      img.addEventListener('error', function () { replaceWithFallback(img); }, { once: true });
    });
  }

  function resolveComplianceFlags(config, loc) {
    var activeConfig = config || SITE_CONFIG;
    var hostname = loc && typeof loc.hostname === 'string' ? loc.hostname : '';
    var search = loc && typeof loc.search === 'string' ? loc.search : '';
    var isLocalHost = hostname === 'localhost' || hostname === '127.0.0.1';
    var ageGuardianEnabled = Boolean(activeConfig.ageGuardianSkeletonEnabled);
    if (!ageGuardianEnabled && isLocalHost && /(?:^\?|&)local_flag_age_guardian=1(?:&|$)/.test(search)) {
      ageGuardianEnabled = true;
    }
    return {
      ageGuardianSkeletonEnabled: ageGuardianEnabled,
      publicIdentificationSkeletonEnabled: Boolean(activeConfig.publicIdentificationSkeletonEnabled)
    };
  }

  function hydrateComplianceSkeletons(config, doc, loc) {
    if (!doc || typeof doc.getElementById !== 'function') return;
    var activeConfig = config || SITE_CONFIG;
    var activeLoc = loc || (typeof window !== 'undefined' ? window.location : null);
    var flags = resolveComplianceFlags(activeConfig, activeLoc);
    if (typeof window !== 'undefined') {
      window.TENORIO_COMPLIANCE_FLAGS = flags;
    }
    var ageEl = doc.getElementById('skeleton-age-guardian');
    if (ageEl) ageEl.hidden = !flags.ageGuardianSkeletonEnabled;
    var idEl = doc.getElementById('skeleton-public-id');
    if (idEl) {
      idEl.hidden = !flags.publicIdentificationSkeletonEnabled;
      if (flags.publicIdentificationSkeletonEnabled) {
        var params = activeConfig.publicIdentificationParams || {};
        var legalName = String(params.legalName || '').trim() || '[PENDENTE]';
        var taxId = String(params.taxId || '').trim() || '[PENDENTE]';
        var address = String(params.address || '').trim() || '[PENDENTE]';
        var email = String(params.email || '').trim() || '[PENDENTE]';
        var p = idEl.querySelector('p');
        if (p) {
          p.textContent = '[PLACEHOLDER INTERNO — FLAG OFF EM PRODUÇÃO] Identificação pública: razão social ' + legalName + ' · documento ' + taxId + ' · endereço ' + address + ' · e-mail ' + email + '.';
        }
      }
    }
  }

  if (typeof document !== 'undefined') {
    document.addEventListener('DOMContentLoaded', function () {
      hydratePublicLinks(); initPortfolio(); initAiModal(); initFormPreselection(); initQuoteForm();
      attachImageFallbacks(document);
      hydrateComplianceSkeletons(SITE_CONFIG, document, typeof window !== 'undefined' ? window.location : null);
      loadPublicCatalog(SITE_CONFIG, document);
    });
  }
  if (typeof module === 'object' && module.exports) {
    module.exports = {
      SITE_CONFIG: SITE_CONFIG, formatCentsBrl: formatCentsBrl,
      validatePublicCatalogPayload: validatePublicCatalogPayload,
      applyCatalogToDom: applyCatalogToDom, loadPublicCatalog: loadPublicCatalog,
      catalogEndpoint: catalogEndpoint, buildWhatsAppUrl: buildWhatsAppUrl, buildQuoteMessage: buildQuoteMessage,
      attachImageFallbacks: attachImageFallbacks,
      resolveComplianceFlags: resolveComplianceFlags,
      hydrateComplianceSkeletons: hydrateComplianceSkeletons
    };
  }
})();
