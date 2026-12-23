/*
[PT-BR]: Módulo de registro e filtragem automática de consentimento das fotografias autorizadas pelo Pedro (A01 e A03–A12) em tenorio.fot.br.
[EN-GB]: Consent registry and automatic filtering module governing Pedro-authorized portfolio photographs (A01 and A03–A12) on tenorio.fot.br.
[AI-CTX]:
@llm-context: UMD consent gate module at assets/js/consent-registry.js consumed by browser main.js and Node scripts/check-consent.mjs.
@llm-invariant: Rejects any image lacking marketingConsent===true, valid signed contract or documented Pedro authorization, any minor (containsMinor!==false), or any blocked client; never guesses unverified photo locations.
@llm-consent: Enforces signed-contract or explicit Pedro marketing authorization strictly before any photograph reaches the DOM.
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
   * Política de consentimento de imagem e registro das fotos autorizadas (A01 e A03–A12).
   * Image consent policy and registry of authorized portfolio photos (A01 and A03–A12).
   *
   * @llm-context Fonte única de verdade para exibição automática da galeria em tenorio.fot.br.
   * @llm-invariant Foto sem aceite de marketing, sem autorização válida, com criança ou de cliente bloqueado nunca entra.
   * @llm-rule Manter sincronizado com assets/data/consent-registry.json e validar com scripts/check-consent.mjs.
   */
  var CONSENT_POLICY = Object.freeze({
    requireMarketingConsent: true,
    requireSignedContract: true,
    allowExplicitPedroAuthorization: true,
    allowMinors: false,
    blockedClients: Object.freeze([
      'Dayane Holanda',
      'Carla Luiza',
      'Magda',
      'Agna',
      'Rafaela',
      'Arthur Marques',
      'Marcus Vasconcelos',
      'Pre-Wedding',
      'Suynara',
      'Talitha',
      'Denise',
      'Jaleco',
      'Evo',
      'Batismo'
    ]),
    notes: 'Somente fotografias com aceite expresso de marketing em contrato assinado ou autorização explícita documentada do Pedro (A01 e A03–A12; A02 excluída) entram na galeria. Crianças e clientes bloqueados são rejeitados automaticamente. Locais seguem EXIF GPS, confirmação oficial ou fallback \'Cariri Cearense\'.'
  });

  var PORTFOLIO_CONSENT_ITEMS = Object.freeze([
    {
      id: 'a01',
      instagramCode: 'A01',
      client: 'Talita Duarte',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Ensaio externo',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Ensaio externo · Cariri Cearense',
      alt: 'Mulher sorrindo de vestido branco rendado e tiara clara sentada em poltrona sob luz suave',
      src: 'assets/img/portfolio/a01.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'a03',
      instagramCode: 'A03',
      client: 'Tatila Duarte',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Ensaio em café',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Ensaio em café · Cariri Cearense',
      alt: 'Mulher de blusa vermelha de um ombro só sentada em sofá de cafeteria segurando copo de café',
      src: 'assets/img/portfolio/a03.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'a04',
      instagramCode: 'A04',
      client: 'Tatila Duarte',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Ensaio em café',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Ensaio em café · Cariri Cearense',
      alt: 'Mulher de conjunto jeans sentada em poltrona preta de cafeteria com bolsa de corrente sob luz quente',
      src: 'assets/img/portfolio/a04.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'a05',
      instagramCode: 'A05',
      client: 'Lyhdyane',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Retrato',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Retrato · Cariri Cearense',
      alt: 'Retrato de mulher de cabelos cacheados e vestido preto refletida em espelho de moldura dourada',
      src: 'assets/img/portfolio/a05.webp',
      width: 1080,
      height: 1080
    },
    {
      id: 'a06',
      instagramCode: 'A06',
      client: 'Ednna Oliveira',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Ensaio noturno',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Ensaio noturno · Cariri Cearense',
      alt: 'Mulher segurando com as duas mãos uma pequena torta com vela faísca acesa em primeiro plano',
      src: 'assets/img/portfolio/a06.webp',
      width: 810,
      height: 1080
    },
    {
      id: 'a07',
      instagramCode: 'A07',
      client: 'Mabe Rocha',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Retrato profissional',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Retrato profissional · Cariri Cearense',
      alt: 'Retrato profissional em fundo neutro de mulher de blusa preta sorrindo para a câmera',
      src: 'assets/img/portfolio/a07.webp',
      width: 1080,
      height: 1080
    },
    {
      id: 'a08',
      instagramCode: 'A08',
      client: 'Ensaio externo',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Ensaio externo',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Ensaio externo · Cariri Cearense',
      alt: 'Mulher de cabelos cacheados e vestido bege em perfil sob luz natural diante de árvore com flores laranjas',
      src: 'assets/img/portfolio/a08.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'a09',
      instagramCode: 'A09',
      client: 'Anna Luiza',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      authorizationNotes: 'Uso registrado por autorização explícita do Pedro em 2026-12-11/2026-12-12; contrato assinado no Drive ainda não localizado para arquivamento.',
      category: 'retrato',
      service: 'Retrato',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Retrato · Cariri Cearense',
      alt: 'Retrato externo de mulher sorrindo com blusa roxa de um ombro só em alameda arborizada',
      src: 'assets/img/portfolio/a09.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'a10',
      instagramCode: 'A10',
      client: 'Retrato corporativo',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'retrato',
      service: 'Retrato corporativo',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Retrato corporativo · Cariri Cearense',
      alt: 'Pessoa em movimento de camisa amarela e calça branca passando diante de fachada azul com porta e janela brancas',
      src: 'assets/img/portfolio/a10.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'a11',
      instagramCode: 'A11',
      client: 'Wanessa Bandeira',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro em 2026-12-11 (A01, A03–A12) e confirmação de publicação em 2026-12-12',
      category: 'gestante',
      service: 'Gestante e família',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico não verificado em EXIF ou post)',
      title: 'Gestante e família · Cariri Cearense',
      alt: 'Casal sorrindo em ensaio gestante ao ar livre na grama sob luz dourada de fim de tarde',
      src: 'assets/img/portfolio/a11.webp',
      width: 988,
      height: 658
    },
    {
      id: 'a12',
      instagramCode: 'A12',
      client: 'Edna Alexsandra',
      contractSigned: true,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'contrato_marketing',
      authorizationSource: 'Contrato assinado conferido em 2026-12-11 + autorização explícita do Pedro em 2026-12-11/2026-12-12 (A01, A03–A12)',
      category: 'retrato',
      service: 'Ensaio externo',
      city: 'Horto, Juazeiro do Norte',
      locationSource: 'Confirmado pelo Pedro (Horto, Juazeiro do Norte)',
      title: 'Ensaio externo · Horto, Juazeiro do Norte',
      alt: 'Mulher sorrindo de vestido verde em ensaio externo entre árvores no Horto sob luz dourada de fim de tarde',
      src: 'assets/img/portfolio/a12.webp',
      width: 864,
      height: 1080
    },
    {
      id: 'formatura-arthur',
      instagramCode: 'IMG_0111',
      sourceFile: 'IMG_0111.jpg',
      client: 'Arthur',
      contractSigned: false,
      pedroAuthorized: true,
      marketingConsent: true,
      containsMinor: false,
      authorizationType: 'autorizacao_pedro',
      authorizationSource: 'Autorização explícita do Pedro para foto de formatura (IMG_0111.jpg)',
      consentDate: 'PENDENTE_CONFIRMACAO_PEDRO',
      consentDocumentRef: 'PENDENTE_CONFIRMACAO_PEDRO',
      category: 'formatura',
      service: 'Formatura',
      city: 'Cariri Cearense',
      locationSource: 'Fallback Cariri Cearense (local específico pendente de confirmação pelo Pedro)',
      title: 'Formatura · Cariri Cearense',
      alt: 'Arthur sorrindo de capelo preto e beca preta com jabô branco e laço azul, segurando o canudo de formatura da Universidade Federal do Cariri em primeiro plano',
      src: 'assets/img/portfolio/formatura-arthur.webp',
      width: 809,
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
   * Verifica se uma fotografia possui autorização válida para exibição pública.
   * Checks whether a photograph has valid contractual or Pedro-documented consent for public gallery display.
   *
   * @llm-context Portão automático da galeria em assets/js/main.js e scripts/check-consent.mjs.
   * @llm-invariant Retorna true somente se marketingConsent===true, containsMinor===false, contrato assinado ou autorização explícita documentada do Pedro e cliente não bloqueado.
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

    if (!activePolicy.allowMinors && item.containsMinor !== false) {
      return false;
    }

    var hasSignedContract = item.contractSigned === true;
    var hasPedroAuth =
      activePolicy.allowExplicitPedroAuthorization === true &&
      item.pedroAuthorized === true &&
      item.authorizationType === 'autorizacao_pedro' &&
      Boolean(item.authorizationSource);

    if (activePolicy.requireSignedContract && !hasSignedContract && !hasPedroAuth) {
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
