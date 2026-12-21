/*
[PT-BR]: Script principal do front-end estático Tenório Fotografias (Modelo B), centralizando contatos, leitura opcional do catálogo público, galeria por consentimento, orçamento exclusivamente via WhatsApp e modal de transparência de IA.
[EN-GB]: Core client-side script for Tenório Fotografias (Modelo B), centralising contacts, optional public catalog read, consent-gated gallery, WhatsApp-only quote submission, and AI transparency modal.
[AI-CTX]:
@llm-context: Vanilla JS entry point at assets/js/main.js loaded with defer in index.html.
@llm-invariant: All public channels live exclusively in SITE_CONFIG; the quote form sends zero backend requests; the only optional network read is GET {catalogApiUrl}/api/publico/catalogo with no visitor data when SITE_CONFIG.catalogApiUrl is configured; never uses window.location.href or unsafe innerHTML.
@llm-ui: Controls optional public catalog hydration with static fallback, portfolio filters, native <dialog> lightbox, #modal-ia disclosure with direct human handoff, and WhatsApp-only quote form validation with popup-blocked fallback link.
@llm-consent: Reads strictly from TENORIO_CONSENT.filterAuthorizedPortfolio() before rendering any portfolio card.
*/
(function () {
  'use strict';

  /**
   * Configuração pública centralizada da Tenório Fotografias.
   * Centralized public configuration for Tenório Fotografias.
   *
   * @llm-context Front-end estático tenorio.fot.br (Modelo B); única fonte de canais públicos.
   * @llm-invariant Contém apenas dados públicos autorizados; nunca armazenar e-mails privados, chaves ou segredos.
   * @llm-rule Todos os pedidos de orçamento são encaminhados diretamente para o WhatsApp sem chamadas a servidor; catalogApiUrl vazio desativa qualquer chamada de rede e mantém o fallback estático.
   */
  var SITE_CONFIG = {
    brand: 'Tenório Fotografias',
    cnpj: '56.152.053/0001-82',
    domain: 'tenorio.fot.br',
    whatsappNumber: '558881260225',
    whatsappCatalogUrl: 'https://wa.me/c/558881260225',
    instagramHandle: '@tenorio.fot.br',
    instagramUrl: 'https://www.instagram.com/tenorio.fot.br/',
    behanceUrl: 'https://www.behance.net/tenoriofot',
    catalogApiUrl: '',
    catalogTimeoutMs: 2500
  };

  var activePhotos = [];
  var activeLightboxIndex = -1;
  var lastLightboxTrigger = null;

  /**
   * Hidrata links públicos (Instagram, WhatsApp catálogo, atendimento humano e Behance) e ano atual a partir de SITE_CONFIG.
   * Hydrates public channel links (Instagram, WhatsApp catalog, human handoff, Behance) and current year from SITE_CONFIG.
   *
   * @llm-context Centralização de contatos públicos em tenorio.fot.br.
   * @llm-invariant Todos os links externos usam exclusivamente valores de SITE_CONFIG.
   * @llm-rule Atualiza elementos com data-link e o marcador #ano no rodapé.
   */
  function hydratePublicLinks() {
    var yearEl = document.getElementById('ano');
    if (yearEl) {
      yearEl.textContent = String(new Date().getFullYear());
    }

    var map = {
      instagram: SITE_CONFIG.instagramUrl,
      'whatsapp-catalog': SITE_CONFIG.whatsappCatalogUrl,
      'whatsapp-human': buildWhatsAppUrl('Oi, Pedro. Quero falar diretamente com você sobre um ensaio fotográfico.'),
      behance: SITE_CONFIG.behanceUrl
    };

    document.querySelectorAll('[data-link]').forEach(function (anchor) {
      var key = anchor.getAttribute('data-link');
      if (key && map[key]) {
        anchor.setAttribute('href', map[key]);
      }
    });
  }

  /**
   * Monta a URL oficial do WhatsApp com mensagem codificada em UTF-8.
   * Builds an official WhatsApp deep-link URL with UTF-8 encoded message text.
   *
   * @llm-context Canal direto de envio de orçamento via WhatsApp sem back-end.
   * @llm-invariant Utiliza somente SITE_CONFIG.whatsappNumber e encodeURIComponent.
   * @llm-rule Retorna URL pronta no formato https://wa.me/<numero>?text=<mensagem>.
   */
  function buildWhatsAppUrl(message) {
    return 'https://wa.me/' + SITE_CONFIG.whatsappNumber + '?text=' + encodeURIComponent(message);
  }

  /**
   * Renderiza a galeria automaticamente a partir do registro de consentimento filtrado.
   * Automatically renders the portfolio gallery strictly from the consent-filtered registry.
   *
   * @llm-context Seção #portfolio; garante que nenhuma fotografia sem aceite ou autorização entre no DOM.
   * @llm-invariant Consome exclusivamente TENORIO_CONSENT.filterAuthorizedPortfolio() e atualiza #portfolio-consent-status mesmo com zero resultados.
   * @llm-rule Cria elementos sem innerHTML inseguro, mantendo alt descritivo e título simples serviço + cidade.
   */
  function renderPortfolio(category) {
    var grid = document.getElementById('portfolio-grid');
    var statusEl = document.getElementById('portfolio-consent-status');
    var consentModule = window.TENORIO_CONSENT;

    if (!grid || !consentModule || typeof consentModule.filterAuthorizedPortfolio !== 'function') {
      return;
    }

    var totalAuthorized = consentModule.filterAuthorizedPortfolio(consentModule.items, 'todos').length;
    activePhotos = consentModule.filterAuthorizedPortfolio(consentModule.items, category || 'todos');
    grid.textContent = '';

    if (!activePhotos.length) {
      if (statusEl) {
        statusEl.textContent = '0 de ' + totalAuthorized + ' fotos com aceite de marketing em contrato.';
      }
      var emptyMsg = document.createElement('p');
      emptyMsg.className = 'portfolio-empty';
      emptyMsg.textContent = 'Nenhuma fotografia autorizada nesta categoria no momento.';
      grid.appendChild(emptyMsg);
      return;
    }

    var fragment = document.createDocumentFragment();

    activePhotos.forEach(function (item, index) {
      var figure = document.createElement('figure');
      figure.className = 'portfolio-card';
      figure.setAttribute('data-orientation', item.width > item.height ? 'landscape' : 'portrait');

      var button = document.createElement('button');
      button.className = 'portfolio-trigger';
      button.type = 'button';
      button.setAttribute('data-lightbox-index', String(index));
      button.setAttribute('aria-label', 'Ampliar foto: ' + item.title);

      var img = document.createElement('img');
      img.src = item.src;
      img.alt = item.alt;
      img.width = item.width;
      img.height = item.height;
      img.loading = 'lazy';
      img.decoding = 'async';

      button.appendChild(img);

      var caption = document.createElement('figcaption');
      caption.className = 'portfolio-caption';
      caption.textContent = item.title;

      figure.appendChild(button);
      figure.appendChild(caption);
      fragment.appendChild(figure);
    });

    grid.appendChild(fragment);

    if (statusEl) {
      statusEl.textContent = activePhotos.length + ' de ' + totalAuthorized + ' fotos com aceite de marketing em contrato.';
    }
  }

  /**
   * Inicializa os filtros de categoria do portfólio e o lightbox nativo (<dialog>).
   * Initializes portfolio category filters and the native accessible <dialog> lightbox.
   *
   * @llm-context Interação acessível da galeria #portfolio com suporte a teclado (Escape, setas).
   * @llm-invariant Sempre devolve o foco ao botão que abriu a fotografia ao fechar o diálogo.
   * @llm-rule Usa showModal() nativo com fechamento por backdrop, botão Fechar e tecla Escape.
   */
  function initPortfolio() {
    var filterButtons = document.querySelectorAll('[data-filter]');
    var grid = document.getElementById('portfolio-grid');
    var dialog = document.getElementById('lightbox');
    var dialogImg = document.getElementById('lightbox-img');
    var dialogTitle = document.getElementById('lightbox-titulo');
    var closeBtn = document.getElementById('lightbox-close');
    var prevBtn = document.getElementById('lightbox-prev');
    var nextBtn = document.getElementById('lightbox-next');

    renderPortfolio('todos');

    filterButtons.forEach(function (btn) {
      btn.addEventListener('click', function () {
        var chosen = btn.getAttribute('data-filter') || 'todos';
        filterButtons.forEach(function (other) {
          other.setAttribute('aria-pressed', other === btn ? 'true' : 'false');
        });
        renderPortfolio(chosen);
      });
    });

    if (!dialog || !dialogImg || !dialogTitle || !grid) {
      return;
    }

    function showPhotoAt(index) {
      if (!activePhotos.length) {
        return;
      }
      var safeIndex = (index + activePhotos.length) % activePhotos.length;
      var photo = activePhotos[safeIndex];
      activeLightboxIndex = safeIndex;
      dialogImg.src = photo.src;
      dialogImg.alt = photo.alt;
      dialogImg.width = photo.width;
      dialogImg.height = photo.height;
      dialogTitle.textContent = photo.title + ' (' + (safeIndex + 1) + '/' + activePhotos.length + ')';
    }

    grid.addEventListener('click', function (event) {
      var trigger = event.target.closest('[data-lightbox-index]');
      if (!trigger) {
        return;
      }
      var index = parseInt(trigger.getAttribute('data-lightbox-index'), 10);
      if (Number.isNaN(index)) {
        return;
      }
      lastLightboxTrigger = trigger;
      showPhotoAt(index);
      if (typeof dialog.showModal === 'function') {
        dialog.showModal();
      } else {
        dialog.setAttribute('open', '');
      }
      if (closeBtn) {
        closeBtn.focus();
      }
    });

    if (prevBtn) {
      prevBtn.addEventListener('click', function () {
        showPhotoAt(activeLightboxIndex - 1);
      });
    }

    if (nextBtn) {
      nextBtn.addEventListener('click', function () {
        showPhotoAt(activeLightboxIndex + 1);
      });
    }

    if (closeBtn) {
      closeBtn.addEventListener('click', function () {
        if (typeof dialog.close === 'function') {
          dialog.close();
        } else {
          dialog.removeAttribute('open');
        }
      });
    }

    dialog.addEventListener('click', function (event) {
      if (event.target === dialog && typeof dialog.close === 'function') {
        dialog.close();
      }
    });

    dialog.addEventListener('keydown', function (event) {
      if (event.key === 'ArrowLeft') {
        event.preventDefault();
        showPhotoAt(activeLightboxIndex - 1);
      } else if (event.key === 'ArrowRight') {
        event.preventDefault();
        showPhotoAt(activeLightboxIndex + 1);
      }
    });

    dialog.addEventListener('close', function () {
      if (lastLightboxTrigger && typeof lastLightboxTrigger.focus === 'function') {
        lastLightboxTrigger.focus();
      }
      lastLightboxTrigger = null;
    });
  }

  /**
   * Pré-seleciona pacote ou serviço no formulário ao clicar nos botões das seções da página.
   * Pre-selects package or service in the quote form when clicking section CTA links.
   *
   * @llm-context Conexão entre #servicos, #pacotes e #orcamento sem usar window.location.href.
   * @llm-invariant Mantém navegação por âncora nativa (#orcamento) sem quebrar histórico.
   * @llm-rule Atualiza select#pacote ou select#tipo ao acionar data-pacote ou data-servico.
   */
  function initFormPreselection() {
    var packageSelect = document.getElementById('pacote');
    var serviceSelect = document.getElementById('tipo');

    document.querySelectorAll('[data-pacote]').forEach(function (link) {
      link.addEventListener('click', function () {
        if (packageSelect) {
          packageSelect.value = link.getAttribute('data-pacote') || '';
        }
      });
    });

    document.querySelectorAll('[data-servico]').forEach(function (link) {
      link.addEventListener('click', function () {
        if (serviceSelect) {
          serviceSelect.value = link.getAttribute('data-servico') || '';
        }
      });
    });
  }

  /**
   * Monta o texto limpo de orçamento para envio pelo WhatsApp ou cópia manual.
   * Builds a clean quote request message for WhatsApp delivery or clipboard copy.
   *
   * @llm-context Formatação determinística dos dados do formulário #form-orcamento.
   * @llm-invariant Omite campos opcionais vazios para manter a mensagem objetiva.
   * @llm-rule Retorna texto pronto em Português do Brasil.
   */
  function buildQuoteMessage(data) {
    var lines = [
      'Oi, Pedro. Quero um orçamento de fotografia.',
      'Nome: ' + data.nome,
      'Tipo: ' + data.tipo,
      data.pacote ? 'Pacote: ' + data.pacote : '',
      'Cidade: ' + data.cidade,
      data.data ? 'Data pretendida: ' + data.data : '',
      data.contato ? 'Contato: ' + data.contato : '',
      data.mensagem ? 'Detalhes: ' + data.mensagem : ''
    ].filter(Boolean);

    return lines.join('\n');
  }

  /**
   * Inicializa o formulário de orçamento estritamente via WhatsApp com cópia manual e fallback de pop-up.
   * Initializes the quote form strictly via client-side WhatsApp deep-link, clipboard copy, and popup-blocked fallback.
   *
   * @llm-context Seção #orcamento; 100% estático sem envio a servidores ou uso de innerHTML.
   * @llm-invariant Valida nome, tipo e cidade antes do envio, atualiza aria-invalid e exibe link wa.me clicável se window.open retornar null.
   * @llm-rule Nunca executa fetch() ou chamadas de rede; gera URL WhatsApp e preserva cópia via Clipboard API.
   */
  function initQuoteForm() {
    var form = document.getElementById('form-orcamento');
    var feedbackEl = document.getElementById('form-aviso');
    var copyBtn = document.getElementById('btn-copiar');

    if (!form) {
      return;
    }

    function setFeedback(text, kind) {
      if (!feedbackEl) {
        return;
      }
      feedbackEl.textContent = text;
      feedbackEl.classList.remove('is-error', 'is-success');
      if (kind === 'error') {
        feedbackEl.classList.add('is-error');
      } else if (kind === 'success') {
        feedbackEl.classList.add('is-success');
      }
    }

    function setPopupBlockedFeedback(waUrl) {
      if (!feedbackEl) {
        return;
      }
      feedbackEl.textContent = '';
      feedbackEl.classList.remove('is-error', 'is-success');
      feedbackEl.classList.add('is-success');
      feedbackEl.appendChild(
        document.createTextNode('O navegador bloqueou a nova aba. Clique aqui para enviar: ')
      );
      var link = document.createElement('a');
      link.className = 'form-fallback-link';
      link.href = waUrl;
      link.target = '_blank';
      link.rel = 'noopener noreferrer';
      link.textContent = 'Abrir orçamento no WhatsApp';
      feedbackEl.appendChild(link);
    }

    function collectAndValidate() {
      var requiredIds = ['nome', 'tipo', 'cidade'];
      var firstInvalid = null;

      requiredIds.forEach(function (id) {
        var el = document.getElementById(id);
        if (!el) {
          return;
        }
        var isEmpty = !String(el.value || '').trim();
        el.setAttribute('aria-invalid', isEmpty ? 'true' : 'false');
        if (isEmpty && !firstInvalid) {
          firstInvalid = el;
        }
      });

      if (firstInvalid) {
        setFeedback('Preenche teu nome, o tipo de ensaio e a cidade para montar o orçamento.', 'error');
        firstInvalid.focus();
        return null;
      }

      var raw = Object.fromEntries(new FormData(form).entries());
      return {
        nome: String(raw.nome || '').trim(),
        contato: String(raw.contato || '').trim(),
        tipo: String(raw.tipo || '').trim(),
        pacote: String(raw.pacote || '').trim(),
        cidade: String(raw.cidade || '').trim(),
        data: String(raw.data || '').trim(),
        mensagem: String(raw.mensagem || '').trim()
      };
    }

    form.addEventListener('submit', function (event) {
      event.preventDefault();
      var data = collectAndValidate();
      if (!data) {
        return;
      }

      var message = buildQuoteMessage(data);
      var waUrl = buildWhatsAppUrl(message);
      var popup = window.open(waUrl, '_blank');

      if (popup) {
        try {
          popup.opener = null;
        } catch (err) {
          // Proteção opener já isolada pelo navegador
        }
        setFeedback('Abrindo o WhatsApp com tua mensagem pronta.', 'success');
      } else {
        setPopupBlockedFeedback(waUrl);
      }
    });

    if (copyBtn) {
      copyBtn.addEventListener('click', function () {
        var data = collectAndValidate();
        if (!data) {
          return;
        }
        var message = buildQuoteMessage(data);

        if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
          navigator.clipboard.writeText(message).then(
            function () {
              setFeedback('Mensagem copiada. Agora é só colar no WhatsApp ou Instagram.', 'success');
            },
            function () {
              setFeedback('Não consegui copiar automaticamente. Use o botão Enviar pelo WhatsApp.', 'error');
            }
          );
          return;
        }

        try {
          var temp = document.createElement('textarea');
          temp.value = message;
          temp.setAttribute('readonly', '');
          temp.style.position = 'fixed';
          temp.style.opacity = '0';
          document.body.appendChild(temp);
          temp.select();
          var ok = document.execCommand('copy');
          document.body.removeChild(temp);
          setFeedback(
            ok
              ? 'Mensagem copiada. Agora é só colar no WhatsApp ou Instagram.'
              : 'Não consegui copiar automaticamente. Use o botão Enviar pelo WhatsApp.',
            ok ? 'success' : 'error'
          );
        } catch (err) {
          setFeedback('Não consegui copiar automaticamente. Use o botão Enviar pelo WhatsApp.', 'error');
        }
      });
    }
  }

  /**
   * Inicializa o modal nativo de transparência sobre IA, consentimento e atendimento humano.
   * Initializes the native accessible dialog disclosing AI/automation, consent, contract photo policy, and human handoff.
   *
   * @llm-context Diálogo #modal-ia acionado por [data-open-ai-modal] no portfólio e no rodapé.
   * @llm-invariant Usa showModal() nativo, fecha no backdrop ou Escape e restaura o foco ao gatilho original.
   * @llm-rule Garante saída direta para conversa humana com Pedro Tenório sem barreiras.
   */
  function initAiModal() {
    var dialog = document.getElementById('modal-ia');
    var closeInitialBtn = document.getElementById('modal-ia-fechar');
    var lastTrigger = null;

    if (!dialog) {
      return;
    }

    function openDialog(triggerEl) {
      lastTrigger = triggerEl || document.activeElement;
      if (typeof dialog.showModal === 'function') {
        dialog.showModal();
      } else {
        dialog.setAttribute('open', '');
      }
      if (closeInitialBtn) {
        closeInitialBtn.focus();
      }
    }

    function closeDialog() {
      if (typeof dialog.close === 'function') {
        dialog.close();
      } else {
        dialog.removeAttribute('open');
        if (lastTrigger && typeof lastTrigger.focus === 'function') {
          lastTrigger.focus();
        }
        lastTrigger = null;
      }
    }

    document.querySelectorAll('[data-open-ai-modal]').forEach(function (btn) {
      btn.addEventListener('click', function () {
        openDialog(btn);
      });
    });

    dialog.querySelectorAll('[data-close-ai-modal]').forEach(function (btn) {
      btn.addEventListener('click', closeDialog);
    });

    dialog.addEventListener('click', function (event) {
      if (event.target === dialog) {
        closeDialog();
      }
    });

    dialog.addEventListener('close', function () {
      if (lastTrigger && typeof lastTrigger.focus === 'function') {
        lastTrigger.focus();
      }
      lastTrigger = null;
    });
  }

  var KNOWN_PACKAGE_IDS = ['pacote-essencial', 'pacote-completo', 'pacote-premium'];
  var EXTRA_PHOTO_ID = 'foto-extra-tratada';

  /**
   * Formata centavos inteiros positivos em moeda BRL (pt-BR) sem ponto flutuante.
   * Formats integer cents into BRL (pt-BR) currency text without floating-point math.
   */
  function formatCentsBrl(cents) {
    if (typeof cents !== 'number' || !Number.isInteger(cents) || cents <= 0) {
      return null;
    }
    var reais = Math.floor(cents / 100);
    var centavos = String(cents % 100).padStart(2, '0');
    var reaisStr = String(reais).replace(/\B(?=(\d{3})+(?!\d))/g, '.');
    return 'R$ ' + reaisStr + ',' + centavos;
  }

  function isPositiveInt(value) {
    return typeof value === 'number' && Number.isInteger(value) && value > 0;
  }

  function isNonNegativeInt(value) {
    return typeof value === 'number' && Number.isInteger(value) && value >= 0;
  }

  /**
   * Valida estritamente o JSON retornado por GET /api/publico/catalogo antes de tocar o DOM.
   * Strictly validates the JSON payload from GET /api/publico/catalogo before touching the DOM.
   */
  function validatePublicCatalogPayload(payload) {
    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
      return null;
    }
    if (!isPositiveInt(payload.version) || !Array.isArray(payload.packages)) {
      return null;
    }

    var packageMap = {};
    for (var i = 0; i < payload.packages.length; i += 1) {
      var pkg = payload.packages[i];
      if (!pkg || typeof pkg !== 'object') {
        return null;
      }
      if (KNOWN_PACKAGE_IDS.indexOf(pkg.item_id) === -1) {
        return null;
      }
      if (packageMap[pkg.item_id]) {
        return null;
      }
      var name = typeof pkg.name === 'string' ? pkg.name.trim() : '';
      if (!name) {
        return null;
      }
      if (
        !isNonNegativeInt(pkg.treated_photos) ||
        !isPositiveInt(pkg.pix_price_cents) ||
        !isPositiveInt(pkg.card_price_cents)
      ) {
        return null;
      }
      packageMap[pkg.item_id] = {
        item_id: pkg.item_id,
        name: name,
        treated_photos: pkg.treated_photos,
        pix_price_cents: pkg.pix_price_cents,
        card_price_cents: pkg.card_price_cents
      };
    }

    for (var j = 0; j < KNOWN_PACKAGE_IDS.length; j += 1) {
      if (!packageMap[KNOWN_PACKAGE_IDS[j]]) {
        return null;
      }
    }

    var extra = payload.extra_photo;
    if (!extra || typeof extra !== 'object' || extra.item_id !== EXTRA_PHOTO_ID) {
      return null;
    }
    var extraName = typeof extra.name === 'string' ? extra.name.trim() : '';
    if (!extraName || !isPositiveInt(extra.price_cents)) {
      return null;
    }

    return {
      version: payload.version,
      packages: KNOWN_PACKAGE_IDS.map(function (id) {
        return packageMap[id];
      }),
      extra_photo: {
        item_id: EXTRA_PHOTO_ID,
        name: extraName,
        price_cents: extra.price_cents
      }
    };
  }

  /**
   * Atualiza preços, quantidades e opções do formulário via textContent a partir de catálogo validado.
   * Updates visible prices, photo counts, and quote form options via textContent from validated catalog data.
   */
  function applyCatalogToDom(doc, catalog) {
    if (!doc || !catalog) {
      return false;
    }

    var minPkg = null;
    var minPhotos = null;
    var maxPhotos = null;

    catalog.packages.forEach(function (pkg) {
      var pixFormatted = formatCentsBrl(pkg.pix_price_cents);
      var cardFormatted = formatCentsBrl(pkg.card_price_cents);
      if (!pixFormatted || !cardFormatted) {
        return;
      }

      if (!minPkg || pkg.pix_price_cents < minPkg.pix_price_cents) {
        minPkg = pkg;
      }
      if (minPhotos === null || pkg.treated_photos < minPhotos) {
        minPhotos = pkg.treated_photos;
      }
      if (maxPhotos === null || pkg.treated_photos > maxPhotos) {
        maxPhotos = pkg.treated_photos;
      }

      var cardEl = doc.querySelector('[data-catalog-item="' + pkg.item_id + '"]');
      if (cardEl) {
        var nameEl = cardEl.querySelector('[data-catalog-name]');
        var deliverableEl = cardEl.querySelector('[data-catalog-deliverable]');
        var pixEl = cardEl.querySelector('[data-catalog-pix]');
        var cardPriceEl = cardEl.querySelector('[data-catalog-card]');
        var ctaEl = cardEl.querySelector('[data-catalog-cta]');

        if (nameEl) {
          nameEl.textContent = pkg.name;
        }
        if (deliverableEl) {
          deliverableEl.textContent = pkg.treated_photos + ' fotos tratadas em alta resolução';
        }
        if (pixEl) {
          pixEl.textContent = pixFormatted;
        }
        if (cardPriceEl) {
          cardPriceEl.textContent = cardFormatted + ' no cartão';
        }
        if (ctaEl) {
          ctaEl.setAttribute('data-pacote', pkg.name);
          ctaEl.textContent = 'Escolher ' + pkg.name;
        }
      }

      var optEl = doc.querySelector('[data-catalog-option="' + pkg.item_id + '"]');
      if (optEl) {
        optEl.value = pkg.name;
        optEl.textContent = pkg.name + ' — ' + pixFormatted + ' Pix / ' + cardFormatted + ' cartão';
      }
    });

    var extraPriceFormatted = formatCentsBrl(catalog.extra_photo.price_cents);
    var extraWrap = doc.querySelector('[data-catalog-extra="' + EXTRA_PHOTO_ID + '"]');
    if (extraWrap && extraPriceFormatted) {
      var extraLabelEl = extraWrap.querySelector('[data-catalog-extra-label]');
      var extraPriceEl = extraWrap.querySelector('[data-catalog-extra-price]');
      if (extraLabelEl) {
        extraLabelEl.textContent = catalog.extra_photo.name;
      }
      if (extraPriceEl) {
        extraPriceEl.textContent = extraPriceFormatted;
      }
    }

    if (minPkg) {
      var heroPixEl = doc.querySelector('[data-catalog-hero-pix]');
      var heroCardEl = doc.querySelector('[data-catalog-hero-card]');
      var heroRangeEl = doc.querySelector('[data-catalog-hero-range]');
      var minPixStr = formatCentsBrl(minPkg.pix_price_cents);
      var minCardStr = formatCentsBrl(minPkg.card_price_cents);
      if (heroPixEl && minPixStr) {
        heroPixEl.textContent = minPixStr + ' no Pix';
      }
      if (heroCardEl && minCardStr) {
        heroCardEl.textContent = minCardStr + ' no cartão';
      }
      if (heroRangeEl && minPhotos !== null && maxPhotos !== null) {
        heroRangeEl.textContent = minPhotos + ' a ' + maxPhotos + ' fotos tratadas';
      }
    }

    return true;
  }

  /**
   * Busca opcionalmente GET {catalogApiUrl}/api/publico/catalogo sem dados do visitante.
   * Optionally fetches GET {catalogApiUrl}/api/publico/catalogo with no visitor data; keeps static fallback on any failure.
   */
  function loadPublicCatalog(config, doc, fetchImpl) {
    var activeConfig = config || SITE_CONFIG;
    var baseUrl = String(activeConfig.catalogApiUrl || '').trim().replace(/\/+$/, '');
    var fn = fetchImpl || (typeof fetch === 'function' ? fetch : null);

    if (!baseUrl || !fn) {
      return Promise.resolve({ updated: false, reason: 'disabled' });
    }

    var timeoutMs =
      typeof activeConfig.catalogTimeoutMs === 'number' && activeConfig.catalogTimeoutMs > 0
        ? activeConfig.catalogTimeoutMs
        : 2500;
    var controller = typeof AbortController === 'function' ? new AbortController() : null;
    var timerId = controller
      ? setTimeout(function () {
          controller.abort();
        }, timeoutMs)
      : null;

    var endpoint = baseUrl + '/api/publico/catalogo';
    var options = {
      method: 'GET',
      credentials: 'omit',
      headers: { Accept: 'application/json' }
    };
    if (controller) {
      options.signal = controller.signal;
    }

    return Promise.resolve()
      .then(function () {
        return fn(endpoint, options);
      })
      .then(function (response) {
        if (!response || response.status !== 200) {
          return { updated: false, reason: 'http_error' };
        }
        return response.json().then(function (payload) {
          var validated = validatePublicCatalogPayload(payload);
          if (!validated) {
            return { updated: false, reason: 'invalid_payload' };
          }
          applyCatalogToDom(doc || (typeof document !== 'undefined' ? document : null), validated);
          return { updated: true, catalog: validated };
        });
      })
      .catch(function () {
        return { updated: false, reason: 'network_error' };
      })
      .finally(function () {
        if (timerId !== null) {
          clearTimeout(timerId);
        }
      });
  }

  if (typeof document !== 'undefined') {
    document.addEventListener('DOMContentLoaded', function () {
      hydratePublicLinks();
      initPortfolio();
      initAiModal();
      initFormPreselection();
      initQuoteForm();
      loadPublicCatalog(SITE_CONFIG, document);
    });
  }

  if (typeof module === 'object' && module.exports) {
    module.exports = {
      SITE_CONFIG: SITE_CONFIG,
      formatCentsBrl: formatCentsBrl,
      validatePublicCatalogPayload: validatePublicCatalogPayload,
      applyCatalogToDom: applyCatalogToDom,
      loadPublicCatalog: loadPublicCatalog,
      buildWhatsAppUrl: buildWhatsAppUrl,
      buildQuoteMessage: buildQuoteMessage
    };
  }
})();
