(function () {
  'use strict';

  /**
   * Configuração pública centralizada da Tenório Fotografias.
   * Centralized public configuration for Tenório Fotografias.
   *
   * @llm-context Front-end estático tenorio.fot.br; única fonte de contatos públicos e integrações.
   * @llm-invariant Contém apenas dados públicos autorizados; nunca armazenar chaves ou segredos privados.
   * @llm-rule Todos os links externos de WhatsApp, Instagram e e-mail devem ler exclusivamente deste objeto.
   */
  var SITE_CONFIG = {
    brand: 'Tenório Fotografias',
    cnpj: '56.152.053/0001-82',
    domain: 'tenorio.fot.br',
    whatsapp: '5588981260225',
    instagramHandle: '@tenorio.fot.br',
    instagramUrl: 'https://instagram.com/tenorio.fot.br',
    email: 'pedroluistenorio@gmail.com',
    svitanokApiBase: 'https://svitanok.espectroipe.com.br',
    themeStorageKey: 'tenorio_theme'
  };

  var activeModal = null;
  var lastTriggerEl = null;

  /**
   * Aplica o tema visual claro ou escuro e atualiza o estado de acessibilidade do botão.
   * Applies light or dark visual theme and updates the toggle button accessibility state.
   *
   * @llm-context Gerenciamento de tema do front-end estático via atributo data-theme em <html>.
   * @llm-invariant Aceita apenas 'dark' ou 'light'; persiste com fallback seguro em try/catch.
   * @llm-rule Atualiza document.documentElement[data-theme], aria-pressed e localStorage.
   */
  function applyTheme(theme, persist) {
    var resolved = theme === 'dark' ? 'dark' : 'light';
    var toggleBtn = document.getElementById('theme-toggle');

    document.documentElement.setAttribute('data-theme', resolved);

    if (toggleBtn) {
      toggleBtn.setAttribute('aria-pressed', resolved === 'dark' ? 'true' : 'false');
    }

    if (persist) {
      try {
        localStorage.setItem(SITE_CONFIG.themeStorageKey, resolved);
      } catch (err) {
        /* Storage indisponível no navegador atual */
      }
    }
  }

  /**
   * Inicializa o botão de alternância entre modo claro e escuro.
   * Initializes the light/dark theme toggle control.
   *
   * @llm-context Cabeçalho de tenorio.fot.br; sincroniza estado inicial salvo em localStorage.
   * @llm-invariant Nunca falha caso o botão não exista no DOM.
   * @llm-rule Alterna entre 'light' e 'dark' a cada clique do usuário.
   */
  function initThemeToggle() {
    var toggleBtn = document.getElementById('theme-toggle');
    var initial = document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'light';

    applyTheme(initial, false);

    if (!toggleBtn) {
      return;
    }

    toggleBtn.addEventListener('click', function () {
      var current = document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'light';
      applyTheme(current === 'dark' ? 'light' : 'dark', true);
    });
  }

  /**
   * Inicializa o menu hambúrguer responsivo para telas menores que 640px.
   * Initializes the responsive mobile menu drawer for viewports narrower than 640px.
   *
   * @llm-context Navegação móvel do header; controla abertura, fechamento e atributos ARIA.
   * @llm-invariant Mantém aria-expanded sincronizado com o atributo hidden do painel móvel.
   * @llm-rule Fecha automaticamente ao selecionar um link, pressionar Escape ou redimensionar para desktop.
   */
  function initMobileMenu() {
    var toggleBtn = document.getElementById('menu-toggle');
    var panel = document.getElementById('mobile-menu');

    if (!toggleBtn || !panel) {
      return;
    }

    function setMenuOpen(isOpen) {
      panel.hidden = !isOpen;
      toggleBtn.setAttribute('aria-expanded', isOpen ? 'true' : 'false');
      toggleBtn.setAttribute('aria-label', isOpen ? 'Fechar menu de navegação' : 'Abrir menu de navegação');
    }

    toggleBtn.addEventListener('click', function () {
      var isOpen = toggleBtn.getAttribute('aria-expanded') === 'true';
      setMenuOpen(!isOpen);
    });

    panel.addEventListener('click', function (event) {
      if (event.target.closest('a, button')) {
        setMenuOpen(false);
      }
    });

    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && !panel.hidden) {
        setMenuOpen(false);
        toggleBtn.focus();
      }
    });

    window.addEventListener('resize', function () {
      if (window.innerWidth >= 640 && !panel.hidden) {
        setMenuOpen(false);
      }
    });
  }

  /**
   * Monta uma URL oficial do WhatsApp com mensagem codificada em UTF-8.
   * Builds an official WhatsApp deep-link URL with UTF-8 encoded message text.
   *
   * @llm-context Integração de contato sem back-end usando SITE_CONFIG.whatsapp.
   * @llm-invariant Utiliza exclusivamente dígitos em SITE_CONFIG.whatsapp e encodeURIComponent.
   * @llm-rule Retorna URL no formato https://wa.me/<numero>?text=<mensagem>.
   */
  function buildWhatsAppUrl(message) {
    return 'https://wa.me/' + SITE_CONFIG.whatsapp + '?text=' + encodeURIComponent(message);
  }

  /**
   * Hidrata os links públicos de Instagram, E-mail e Área do Cliente com base em SITE_CONFIG.
   * Hydrates public Instagram, Email, and Client Area links from SITE_CONFIG.
   *
   * @llm-context Evita duplicação de contatos hardcoded no HTML.
   * @llm-invariant Todos os destinos externos usam noopener/noreferrer no HTML e dados de SITE_CONFIG.
   * @llm-rule Atualiza href e texto legível dos links de contato nos modais.
   */
  function hydratePublicContacts() {
    var clientWhatsapp = document.getElementById('client-whatsapp-btn');
    var instagramLinks = [
      document.getElementById('client-instagram-link'),
      document.getElementById('contact-instagram-link')
    ];
    var emailLinks = [
      document.getElementById('client-email-link'),
      document.getElementById('contact-email-link')
    ];

    if (clientWhatsapp) {
      var clientMsg = 'Olá! Gostaria de solicitar o link privado das minhas fotos na Área do Cliente (Tenório Fotografias).';
      clientWhatsapp.href = buildWhatsAppUrl(clientMsg);
    }

    instagramLinks.forEach(function (link) {
      if (link) {
        link.href = SITE_CONFIG.instagramUrl;
        link.textContent = 'Instagram (' + SITE_CONFIG.instagramHandle + ')';
      }
    });

    emailLinks.forEach(function (link) {
      if (link) {
        link.href = 'mailto:' + SITE_CONFIG.email;
        link.textContent = SITE_CONFIG.email;
      }
    });
  }

  /**
   * Abre um modal acessível, trava a rolagem do body e move o foco para o primeiro elemento interativo.
   * Opens an accessible modal dialog, locks body scroll, and moves focus inside the dialog.
   *
   * @llm-context Controle central de modais (#modal-cliente e #modal-contato).
   * @llm-invariant Garante apenas um modal ativo por vez e preserva referência ao gatilho para restaurar foco.
   * @llm-rule Remove hidden do modal alvo, adiciona body.modal-open e foca o primeiro campo ou botão de fechar.
   */
  function openModal(modalEl, triggerEl) {
    if (!modalEl) {
      return;
    }

    if (activeModal && activeModal !== modalEl) {
      closeModal(activeModal, false);
    }

    lastTriggerEl = triggerEl || document.activeElement;
    modalEl.hidden = false;
    activeModal = modalEl;
    document.body.classList.add('modal-open');

    var focusTarget = modalEl.querySelector('input, select, textarea, a[href], button[data-close-modal]');
    if (focusTarget) {
      focusTarget.focus();
    }
  }

  /**
   * Fecha o modal ativo, libera a rolagem do body e restaura o foco ao gatilho original.
   * Closes the active modal dialog, restores body scroll, and returns focus to the triggering element.
   *
   * @llm-context Controle central de modais (#modal-cliente e #modal-contato).
   * @llm-invariant Sempre remove body.modal-open ao encerrar o modal.
   * @llm-rule Oculta o modal via atributo hidden e devolve o foco quando restoreFocus não é false.
   */
  function closeModal(modalEl, restoreFocus) {
    var target = modalEl || activeModal;
    if (!target) {
      return;
    }

    target.hidden = true;
    if (activeModal === target) {
      activeModal = null;
    }
    document.body.classList.remove('modal-open');

    if (restoreFocus !== false && lastTriggerEl && typeof lastTriggerEl.focus === 'function') {
      lastTriggerEl.focus();
    }
    lastTriggerEl = null;
  }

  /**
   * Registra ouvintes globais para abertura, fechamento por botão, backdrop e tecla Escape dos modais.
   * Registers global listeners for modal triggers, close buttons, backdrop clicks, and Escape key.
   *
   * @llm-context Orquestração de diálogos em index.html via atributos data-open-modal e data-close-modal.
   * @llm-invariant Se o gatilho possuir data-open-contact, pré-seleciona o serviço no formulário de contato.
   * @llm-rule Delega cliques de abertura/fechamento de forma determinística sem alterar histórico do browser.
   */
  function initModals() {
    var serviceSelect = document.getElementById('contact-service');
    var feedbackEl = document.getElementById('copy-feedback');

    document.addEventListener('click', function (event) {
      var openTrigger = event.target.closest('[data-open-modal]');
      if (openTrigger) {
        var modalId = openTrigger.getAttribute('data-open-modal');
        var modalEl = document.getElementById(modalId);
        var preselected = openTrigger.getAttribute('data-open-contact');

        if (preselected && serviceSelect) {
          serviceSelect.value = preselected;
        }
        if (feedbackEl) {
          feedbackEl.textContent = '';
        }

        openModal(modalEl, openTrigger);
        return;
      }

      var closeTrigger = event.target.closest('[data-close-modal]');
      if (closeTrigger) {
        closeModal(closeTrigger.closest('.modal'));
        return;
      }

      if (activeModal && event.target === activeModal) {
        closeModal(activeModal);
      }
    });

    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && activeModal) {
        closeModal(activeModal);
      }
    });
  }

  /**
   * Constrói o texto formatado de orçamento a partir dos campos do formulário de contato.
   * Builds a formatted quote request message from the contact form fields.
   *
   * @llm-context Usado tanto no envio direto para WhatsApp quanto na cópia para a área de transferência.
   * @llm-invariant Omite data quando vazia, mantendo a mensagem limpa e legível.
   * @llm-rule Retorna string pronta para envio em atendimento humano.
   */
  function buildQuoteMessage(name, service, date) {
    var cleanName = (name || '').trim();
    var cleanService = (service || '').trim();
    var cleanDate = (date || '').trim();

    var lines = [
      'Olá! Gostaria de solicitar um orçamento na Tenório Fotografias.',
      'Nome: ' + (cleanName || 'Não informado'),
      'Serviço/Pacote: ' + (cleanService || 'A definir')
    ];

    if (cleanDate) {
      lines.push('Data prevista: ' + cleanDate);
    }

    return lines.join('\n');
  }

  /**
   * Inicializa o formulário de orçamento com envio via WhatsApp e cópia da mensagem.
   * Initializes the quote form with WhatsApp submission and clipboard copy fallback.
   *
   * @llm-context Modal #modal-contato; evita dependências externas mantendo usabilidade em desktop e mobile.
   * @llm-invariant Valida o campo obrigatório Nome via reportValidity() antes de copiar ou abrir WhatsApp.
   * @llm-rule Exibe feedback acessível em #copy-feedback ao copiar e abre WhatsApp em nova aba segura.
   */
  function initContactForm() {
    var form = document.getElementById('contact-form');
    var nameInput = document.getElementById('contact-name');
    var serviceSelect = document.getElementById('contact-service');
    var dateInput = document.getElementById('contact-date');
    var copyBtn = document.getElementById('copy-message-btn');
    var feedbackEl = document.getElementById('copy-feedback');

    if (!form || !nameInput || !serviceSelect || !dateInput) {
      return;
    }

    function setFeedback(text) {
      if (feedbackEl) {
        feedbackEl.textContent = text;
      }
    }

    form.addEventListener('submit', function (event) {
      event.preventDefault();
      if (!form.reportValidity()) {
        return;
      }

      var message = buildQuoteMessage(nameInput.value, serviceSelect.value, dateInput.value);
      var url = buildWhatsAppUrl(message);
      window.open(url, '_blank', 'noopener,noreferrer');
      setFeedback('Abrindo WhatsApp com sua mensagem pronta.');
    });

    if (copyBtn) {
      copyBtn.addEventListener('click', function () {
        if (!form.reportValidity()) {
          return;
        }

        var message = buildQuoteMessage(nameInput.value, serviceSelect.value, dateInput.value);

        if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
          navigator.clipboard.writeText(message).then(
            function () {
              setFeedback('Mensagem copiada para a área de transferência.');
            },
            function () {
              setFeedback('Não foi possível copiar automaticamente. Use o botão Enviar pelo WhatsApp.');
            }
          );
          return;
        }

        try {
          var tempArea = document.createElement('textarea');
          tempArea.value = message;
          tempArea.setAttribute('readonly', '');
          tempArea.style.position = 'fixed';
          tempArea.style.opacity = '0';
          document.body.appendChild(tempArea);
          tempArea.select();
          var copied = document.execCommand('copy');
          document.body.removeChild(tempArea);
          setFeedback(copied
            ? 'Mensagem copiada para a área de transferência.'
            : 'Não foi possível copiar automaticamente. Use o botão Enviar pelo WhatsApp.');
        } catch (err) {
          setFeedback('Não foi possível copiar automaticamente. Use o botão Enviar pelo WhatsApp.');
        }
      });
    }
  }

  document.addEventListener('DOMContentLoaded', function () {
    initThemeToggle();
    initMobileMenu();
    hydratePublicContacts();
    initModals();
    initContactForm();
  });
})();
