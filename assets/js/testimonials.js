/*
[PT-BR]: Renderizador seguro da seção de depoimentos reais autorizados, com estado vazio honesto e bloqueio de nome/foto sem autorização explícita.
[EN-GB]: Safe renderer for authorized-only real client testimonials with an honest empty state and strict name/photo authorization gating.
[AI-CTX]:
@llm-context: Vanilla JS testimonials module at assets/js/testimonials.js loaded with defer in index.html.
@llm-invariant: Never fabricates testimonials; strips clientFirstName unless nameAuthorized===true and photoSrc unless photoAuthorized===true; zero innerHTML.
@llm-consent: Renders only entries with authorized===true and allowed source (instagram_comment or post_delivery_email).
*/
(function () {
  'use strict';

  var ALLOWED_SOURCES = ['instagram_comment', 'post_delivery_email'];

  var PUBLISHED_TESTIMONIALS = [
    {
      id: 'lara-emily-2026-12-09',
      authorized: true,
      source: 'instagram_comment',
      text: 'Grata por sua total dedicação e profissionalismo. Em cada foto, muita criatividade, paciência e delicadeza. A nossa família adorou.👏👏👏',
      service: 'Comentário público no Instagram',
      attribution: 'Lara Emily, comentário público no Instagram',
      date: '2026-12-09',
      authorizationDate: '2026-12-09',
      clientFirstName: 'Lara Emily',
      nameAuthorized: true,
      photoAuthorized: false,
      photoSrc: null,
      sourceUrl: 'https://www.instagram.com/p/DgsMi3_DBB4/c/18131819077667847/'
    },
    {
      id: 'edna-oliveira-2026-03-03',
      authorized: true,
      source: 'instagram_comment',
      text: 'Amém, obrigada pelo carinho de sempre ❤️ O melhor',
      service: 'Comentário público no Instagram',
      attribution: 'Edna Oliveira, comentário público no Instagram',
      date: '2026-03-03',
      authorizationDate: '2026-03-03',
      clientFirstName: 'Edna Oliveira',
      nameAuthorized: true,
      photoAuthorized: false,
      photoSrc: null,
      sourceUrl: 'https://www.instagram.com/p/DVbTKtUgE7n/c/18090133612896024/'
    },
    {
      id: 'wanessa-bandeira-2023-10-26',
      authorized: true,
      source: 'instagram_comment',
      text: '@cristenorio__ ❤️ ele o fotógrafo arrasou demais 😍',
      service: 'Comentário público no Instagram',
      attribution: 'Wanessa Bandeira, comentário público no Instagram',
      date: '2023-10-26',
      authorizationDate: '2023-10-26',
      clientFirstName: 'Wanessa Bandeira',
      nameAuthorized: true,
      photoAuthorized: false,
      photoSrc: null,
      sourceUrl: 'https://www.instagram.com/p/Cy143F2uo3U/c/18128422525313701/'
    }
  ];

  function sanitizeHttpsUrl(value) {
    if (typeof value !== 'string') return null;
    var trimmed = value.trim();
    return /^https:\/\//i.test(trimmed) ? trimmed : null;
  }

  function filterAuthorizedTestimonials(items) {
    if (!Array.isArray(items)) return [];
    var out = [];
    for (var i = 0; i < items.length; i += 1) {
      var item = items[i];
      if (!item || typeof item !== 'object') continue;
      if (item.authorized !== true) continue;
      if (ALLOWED_SOURCES.indexOf(item.source) === -1) continue;
      if (typeof item.text !== 'string' || !item.text.trim()) continue;
      if (typeof item.service !== 'string' || !item.service.trim()) continue;

      out.push({
        id: String(item.id || 'testimonial-' + i),
        text: item.text.trim(),
        service: item.service.trim(),
        attribution:
          typeof item.attribution === 'string' && item.attribution.trim()
            ? item.attribution.trim()
            : null,
        date:
          typeof item.date === 'string' && item.date.trim()
            ? item.date.trim()
            : null,
        source: item.source,
        sourceUrl: sanitizeHttpsUrl(item.sourceUrl),
        authorizationDate: item.authorizationDate ? String(item.authorizationDate) : 'PENDENTE_CONFIRMACAO_PEDRO',
        clientFirstName:
          item.nameAuthorized === true && typeof item.clientFirstName === 'string' && item.clientFirstName.trim()
            ? item.clientFirstName.trim()
            : null,
        photoSrc:
          item.photoAuthorized === true && typeof item.photoSrc === 'string' && item.photoSrc.trim()
            ? item.photoSrc.trim()
            : null,
        photoAlt:
          item.photoAuthorized === true && typeof item.photoAlt === 'string' && item.photoAlt.trim()
            ? item.photoAlt.trim()
            : ''
      });
    }
    return out;
  }

  function renderTestimonials(container, items) {
    if (!container || typeof document === 'undefined') return;
    container.textContent = '';
    var authorized = filterAuthorizedTestimonials(items);
    if (!authorized.length) {
      var empty = document.createElement('p');
      empty.className = 'testimonials-empty';
      empty.setAttribute('data-i18n', 'testimonials.empty');
      empty.textContent = 'Nenhum depoimento autorizado publicado ainda. Esta seção exibe apenas relatos reais com autorização expressa.';
      container.appendChild(empty);
      return;
    }

    var frag = document.createDocumentFragment();
    for (var i = 0; i < authorized.length; i += 1) {
      var entry = authorized[i];
      var card = document.createElement('article');
      card.className = 'testimonial-card';

      var quote = document.createElement('blockquote');
      quote.setAttribute('lang', 'pt-BR');
      quote.textContent = entry.text;
      card.appendChild(quote);

      var meta = document.createElement('div');
      meta.className = 'testimonial-meta';
      if (entry.photoSrc) {
        var img = document.createElement('img');
        img.src = entry.photoSrc;
        img.alt = entry.photoAlt || entry.clientFirstName || 'Cliente autorizado';
        img.width = 48;
        img.height = 48;
        img.loading = 'lazy';
        meta.appendChild(img);
      }
      var label = document.createElement('p');
      var baseLabel = (entry.clientFirstName ? entry.clientFirstName + ' · ' : '') + entry.service;
      label.textContent = entry.date ? baseLabel + ' · ' + entry.date : baseLabel;
      meta.appendChild(label);
      if (entry.sourceUrl) {
        var sourceLink = document.createElement('a');
        sourceLink.className = 'testimonial-source';
        sourceLink.href = entry.sourceUrl;
        sourceLink.target = '_blank';
        sourceLink.rel = 'noopener noreferrer';
        sourceLink.textContent = 'Ver comentário no Instagram';
        meta.appendChild(sourceLink);
      }
      card.appendChild(meta);
      frag.appendChild(card);
    }
    container.appendChild(frag);
  }

  var api = {
    ALLOWED_SOURCES: ALLOWED_SOURCES,
    PUBLISHED_TESTIMONIALS: PUBLISHED_TESTIMONIALS,
    filterAuthorizedTestimonials: filterAuthorizedTestimonials,
    renderTestimonials: renderTestimonials
  };

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined') {
    window.TENORIO_TESTIMONIALS = api;
    var mountTestimonials = function () {
      var container = document.getElementById('testimonials-list');
      if (container) renderTestimonials(container, PUBLISHED_TESTIMONIALS);
    };
    if (document.readyState !== 'loading') {
      mountTestimonials();
    } else {
      document.addEventListener('DOMContentLoaded', mountTestimonials);
    }
  }
})();
