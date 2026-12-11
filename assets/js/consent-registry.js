/*
[PT-BR]: Módulo de registro e filtragem automática de consentimento contratual das fotografias exibidas em tenorio.fot.br.
[EN-GB]: Contractual consent registry and automatic filtering module governing portfolio photographs displayed on tenorio.fot.br.
[AI-CTX]:
@llm-context: UMD consent gate module at assets/js/consent-registry.js consumed by browser main.js and Node scripts/check-consent.mjs.
@llm-invariant: Rejects any image lacking contractSigned===true and marketingConsent===true, any minor (containsMinor!==false), Dayane Holanda, or unauthorized Carla Luiza/Magda/Agna; never guesses unverified photo locations.
@llm-consent: Enforces signed-contract marketing consent strictly before any photograph reaches the DOM.
*/
(function (root, factory) {
  if (typeof module === 'object' && module.exports) {
    module.exports = factory();
  } else {
    root.TENORIO_CONSENT = factory();
  }
}(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  /**
   * Política de consentimento de imagem e registro das fotos autorizadas em contrato.
   * Image consent policy and registry of contract-authorized portfolio photos.
   *
   * @llm-context Fonte única de verdade para exibição automática da galeria em tenorio.fot.br.
   * @llm-invariant Foto sem aceite de marketing, sem contrato assinado, com criança ou de cliente bloqueado nunca entra.
   * @llm-rule Manter sincronizado com assets/data/consent-registry.json e validar com scripts/check-consent.mjs.
   */
  var CONSENT_POLICY = Object.freeze({
    requireMarketingConsent: true,
    requireSignedContract: true,
    allowMinors: false,
    blockedClients: Object.freeze([
      'Dayane Holanda',
      'Carla Luiza',
      'Magda',
      'Agna'
    ])
  });

  var PORTFOLIO_CONSENT_ITEMS = Object.freeze([
    {
      id: 'rafaela-retrato-pb',
      client: 'Rafaela',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'retrato',
      service: 'Retrato profissional',
      city: 'Juazeiro do Norte',
      locationSource: 'Behance oficial (@tenoriofot): Retrato profissional no Cariri',
      title: 'Retrato profissional · Juazeiro do Norte',
      alt: 'Retrato profissional em preto e branco de advogada de blazer em escritório, com olhar sereno para o lado',
      src: 'assets/img/portfolio/retrato-rafaela-pb.webp',
      width: 720,
      height: 1080
    },
    {
      id: 'arthur-formatura-ufca',
      client: 'Arthur Marques',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'formatura',
      service: 'Formatura',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (sem GPS EXIF e sem post público indexado)',
      title: 'Formatura · Cariri Cearense',
      alt: 'Formando de beca e capelo segurando o canudo de formatura da Universidade Federal do Cariri com sorriso aberto',
      src: 'assets/img/portfolio/formatura-arthur-ufca.webp',
      width: 720,
      height: 1080
    },
    {
      id: 'vanessa-lara-gestante',
      client: 'Vanessa/Lara',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'gestante',
      service: 'Gestante e família',
      city: 'Horto, Juazeiro do Norte',
      locationSource: 'Behance oficial (@tenoriofot): Gestação no Horto',
      title: 'Gestante e família · Horto, Juazeiro do Norte',
      alt: 'Gestante de vestido rosa segurando a barriga ao ar livre sob luz natural de fim de tarde',
      src: 'assets/img/portfolio/gestante-vanessa-lara.webp',
      width: 608,
      height: 1080
    },
    {
      id: 'edna-alexsandra-externo',
      client: 'Edna Alexsandra',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'retrato',
      service: 'Retrato externo',
      city: 'Horto, Juazeiro do Norte',
      locationSource: 'Confirmado pelo Pedro (Igreja do Horto)',
      title: 'Retrato externo · Horto, Juazeiro do Norte',
      alt: 'Mulher sorrindo de vestido verde em ensaio externo entre árvores sob luz dourada do fim da tarde',
      src: 'assets/img/portfolio/retrato-edna-externo.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'marcus-vasconcelos-casal',
      client: 'Marcus Vasconcelos',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'casal',
      service: 'Ensaio de casal',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (sem GPS EXIF e sem post público indexado)',
      title: 'Ensaio de casal · Cariri Cearense',
      alt: 'Casal de mãos dadas ao ar livre junto a cerca de madeira, trocando olhar sob luz suave de fim de tarde',
      src: 'assets/img/portfolio/casal-marcus-vasconcelos.webp',
      width: 900,
      height: 599
    },
    {
      id: 'pre-wedding-casal',
      client: 'Pre-Wedding',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'casal',
      service: 'Pré-wedding',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (sem GPS EXIF e sem post público indexado)',
      title: 'Pré-wedding · Cariri Cearense',
      alt: 'Noivos em roupas brancas frente a frente em corredor minimalista com luz natural lateral',
      src: 'assets/img/portfolio/pre-wedding-casal.webp',
      width: 720,
      height: 1080
    },
    {
      id: 'rafaela-retrato-escritorio',
      client: 'Rafaela',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'retrato',
      service: 'Retrato profissional',
      city: 'Juazeiro do Norte',
      locationSource: 'Behance oficial (@tenoriofot): Retrato profissional no Cariri',
      title: 'Retrato profissional · Juazeiro do Norte',
      alt: 'Retrato profissional de mulher de colete branco sentada em poltrona com mão apoiada no queixo',
      src: 'assets/img/portfolio/retrato-rafaela-escritorio.webp',
      width: 720,
      height: 1080
    },
    {
      id: 'vanessa-lara-detalhe',
      client: 'Vanessa/Lara',
      contractSigned: true,
      marketingConsent: true,
      containsMinor: false,
      category: 'gestante',
      service: 'Gestante e família',
      city: 'Horto, Juazeiro do Norte',
      locationSource: 'Behance oficial (@tenoriofot): Gestação no Horto',
      title: 'Gestante e família · Horto, Juazeiro do Norte',
      alt: 'Detalhe das mãos do casal sobre a barriga da gestante ao ar livre no fim da tarde',
      src: 'assets/img/portfolio/gestante-vanessa-familia.webp',
      width: 720,
      height: 1080
    }
  ]);

  /**
   * Normaliza texto para comparação insensível a acentos e maiúsculas na checagem de bloqueio.
   * Normalizes strings for accent- and case-insensitive blocklist matching.
   *
   * @llm-context Usado pelo filtro de consentimento para bloquear clientes não autorizados.
   * @llm-invariant Retorna sempre string minúscula sem diacríticos.
   * @llm-rule Nunca confiar em comparação exata de maiúsculas/minúsculas ao checar blockedClients.
   */
  function normalizeName(value) {
    return String(value || '')
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .trim();
  }

  /**
   * Verifica se uma fotografia possui consentimento contratual válido para exibição pública.
   * Checks whether a photograph has valid contractual consent for public gallery display.
   *
   * @llm-context Portão automático da galeria em assets/js/main.js e scripts/check-consent.mjs.
   * @llm-invariant Retorna true somente se marketingConsent===true, contractSigned===true, containsMinor===false e cliente não bloqueado.
   * @llm-rule Qualquer item ausente de aceite explícito é rejeitado automaticamente.
   */
  function isAuthorizedForPortfolio(item, policy) {
    var activePolicy = policy || CONSENT_POLICY;
    if (!item || typeof item !== 'object') {
      return false;
    }

    if (activePolicy.requireMarketingConsent && item.marketingConsent !== true) {
      return false;
    }

    if (activePolicy.requireSignedContract && item.contractSigned !== true) {
      return false;
    }

    if (!activePolicy.allowMinors && item.containsMinor !== false) {
      return false;
    }

    if (!item.src || typeof item.src !== 'string' || item.src.indexOf('assets/img/portfolio/') !== 0) {
      return false;
    }

    var clientNorm = normalizeName(item.client);
    if (!clientNorm) {
      return false;
    }

    var blocked = activePolicy.blockedClients || [];
    for (var i = 0; i < blocked.length; i++) {
      var blockedNorm = normalizeName(blocked[i]);
      if (blockedNorm && clientNorm.indexOf(blockedNorm) !== -1) {
        return false;
      }
    }

    return true;
  }

  /**
   * Filtra a lista de fotografias retornando exclusivamente os itens autorizados e da categoria pedida.
   * Filters the photograph list returning exclusively authorized entries matching the requested category.
   *
   * @llm-context Renderização automática da galeria #portfolio-grid.
   * @llm-invariant Nenhum item sem aceite de marketing passa por esta função.
   * @llm-rule Aceita categoria 'todos' ou o identificador da frente ('retrato', 'formatura', 'gestante', 'casal').
   */
  function filterAuthorizedPortfolio(items, category, policy) {
    var source = Array.isArray(items) ? items : PORTFOLIO_CONSENT_ITEMS;
    var activeCategory = (category || 'todos').toLowerCase();

    return source.filter(function (entry) {
      if (!isAuthorizedForPortfolio(entry, policy)) {
        return false;
      }
      if (activeCategory !== 'todos' && entry.category !== activeCategory) {
        return false;
      }
      return true;
    });
  }

  return {
    policy: CONSENT_POLICY,
    items: PORTFOLIO_CONSENT_ITEMS,
    isAuthorizedForPortfolio: isAuthorizedForPortfolio,
    filterAuthorizedPortfolio: filterAuthorizedPortfolio
  };
}));
