/*
[PT-BR]: Fluxo público opcional de reserva online (default-OFF) com resumo calculado pelo servidor, autorização explícita SIM/NÃO de imagem e campos dinâmicos de responsável legal para menores de 18 anos.
[EN-GB]: Optional default-OFF public online booking flow with server-computed pricing summary, explicit SIM/NÃO image-use consent, and dynamic legal guardian fields for minors under 18.
[AI-CTX]:
@llm-context: Standalone vanilla JS module at assets/js/public-booking.js loaded with defer in index.html.
@llm-invariant: Stays hidden and makes zero write calls unless bookingApiUrl is configured and GET /api/booking/config returns booking_public_enabled===true; never trusts or accepts client-editable totals; never uses innerHTML or window.location.href.
@llm-ui: Enforces unchecked SIM/NÃO image-use consent, dynamic <18 guardian fields, WCAG 2.1 AA feedback, and WhatsApp human fallback preservation.
*/
(function () {
  'use strict';

  var KNOWN_CODES = ['essencial', 'completo', 'premium'];

  function formatCentsBrl(cents) {
    if (typeof cents !== 'number' || !Number.isInteger(cents) || cents <= 0) return null;
    var reais = Math.floor(cents / 100);
    var centavos = String(cents % 100).padStart(2, '0');
    return 'R$ ' + String(reais).replace(/\B(?=(\d{3})+(?!\d))/g, '.') + ',' + centavos;
  }

  function bookingEndpoint(baseUrl, pathSuffix) {
    var clean = String(baseUrl || '').trim().replace(/\/+$/, '');
    if (!clean) return '';
    return clean + pathSuffix;
  }

  function calculateAgeYears(birthDateIso, referenceDate) {
    var match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(birthDateIso || '').trim());
    if (!match) return null;
    var year = parseInt(match[1], 10);
    var month = parseInt(match[2], 10);
    var day = parseInt(match[3], 10);
    var ref = referenceDate instanceof Date ? referenceDate : new Date();
    var refYear = ref.getUTCFullYear();
    var refMonth = ref.getUTCMonth() + 1;
    var refDay = ref.getUTCDate();
    var age = refYear - year;
    if (refMonth < month || (refMonth === month && refDay < day)) {
      age -= 1;
    }
    if (age < 0 || age > 120) return null;
    return age;
  }

  function isMinorBirthDate(birthDateIso, referenceDate) {
    var age = calculateAgeYears(birthDateIso, referenceDate);
    return age !== null && age < 18;
  }

  function validateBookingConfigPayload(payload) {
    if (!payload || typeof payload !== 'object' || Array.isArray(payload)) return null;
    if (typeof payload.booking_public_enabled !== 'boolean') return null;
    if (!Array.isArray(payload.packages)) return null;
    var byCode = {};
    for (var i = 0; i < payload.packages.length; i += 1) {
      var pkg = payload.packages[i];
      if (!pkg || typeof pkg !== 'object') return null;
      if (KNOWN_CODES.indexOf(pkg.package_code) === -1 || byCode[pkg.package_code]) return null;
      if (
        typeof pkg.name !== 'string' ||
        !pkg.name.trim() ||
        !Number.isInteger(pkg.treated_photos) ||
        pkg.treated_photos <= 0 ||
        !Number.isInteger(pkg.pix_price_cents) ||
        pkg.pix_price_cents <= 0 ||
        !Number.isInteger(pkg.card_price_cents) ||
        pkg.card_price_cents <= 0 ||
        !Number.isInteger(pkg.deposit_card_base_cents) ||
        pkg.deposit_card_base_cents <= 0
      ) {
        return null;
      }
      byCode[pkg.package_code] = {
        package_code: pkg.package_code,
        name: pkg.name.trim(),
        treated_photos: pkg.treated_photos,
        pix_price_cents: pkg.pix_price_cents,
        card_price_cents: pkg.card_price_cents,
        deposit_card_base_cents: pkg.deposit_card_base_cents
      };
    }
    for (var j = 0; j < KNOWN_CODES.length; j += 1) {
      if (!byCode[KNOWN_CODES[j]]) return null;
    }
    var extraCents = Number.isInteger(payload.extra_photo_cents) && payload.extra_photo_cents > 0
      ? payload.extra_photo_cents
      : 1000;
    return {
      booking_public_enabled: payload.booking_public_enabled,
      autentique_enabled: Boolean(payload.autentique_enabled),
      infinitepay_enabled: Boolean(payload.infinitepay_enabled),
      pix_discount_configured: Boolean(payload.pix_discount_configured),
      hold_signature_ttl_hours: Number.isInteger(payload.hold_signature_ttl_hours)
        ? payload.hold_signature_ttl_hours
        : 24,
      hold_deposit_ttl_hours: Number.isInteger(payload.hold_deposit_ttl_hours)
        ? payload.hold_deposit_ttl_hours
        : 24,
      extra_photo_cents: extraCents,
      packages: KNOWN_CODES.map(function (c) { return byCode[c]; }),
      packageMap: byCode
    };
  }

  function generateClientIdempotencyKey() {
    if (typeof crypto === 'object' && crypto && typeof crypto.randomUUID === 'function') {
      return 'hold-' + crypto.randomUUID();
    }
    return 'hold-' + Date.now() + '-' + Math.random().toString(36).slice(2, 12);
  }

  function updateServerSummaryDom(doc, bookingCfg, selectedCode) {
    if (!doc || !bookingCfg) return;
    var code = bookingCfg.packageMap[selectedCode] ? selectedCode : 'essencial';
    var pkg = bookingCfg.packageMap[code];
    var elPkg = doc.getElementById('resumo-pacote');
    var elTable = doc.getElementById('resumo-tabela');
    var elDeposit = doc.getElementById('resumo-sinal');
    var elExtra = doc.getElementById('resumo-extra');
    if (elPkg) {
      elPkg.textContent = pkg.name + ' (' + pkg.treated_photos + ' fotos tratadas em alta resolução)';
    }
    if (elTable) {
      elTable.textContent = formatCentsBrl(pkg.pix_price_cents) + ' no Pix / ' + formatCentsBrl(pkg.card_price_cents) + ' no cartão';
    }
    if (elDeposit) {
      elDeposit.textContent = formatCentsBrl(pkg.deposit_card_base_cents) + ' (50% calculado pelo servidor sobre a tabela cartão)';
    }
    if (elExtra) {
      elExtra.textContent = formatCentsBrl(bookingCfg.extra_photo_cents) + ' por foto extra (somente no acerto pós-ensaio)';
    }
  }

  function syncGuardianVisibility(doc, referenceDate) {
    if (!doc) return false;
    var birthInput = doc.getElementById('reserva-nascimento');
    var guardianGroup = doc.getElementById('reserva-responsavel-grupo');
    if (!birthInput || !guardianGroup) return false;
    var minor = isMinorBirthDate(birthInput.value, referenceDate);
    if (minor) {
      guardianGroup.removeAttribute('hidden');
    } else {
      guardianGroup.setAttribute('hidden', '');
    }
    return minor;
  }

  function renderBookingHoldOutcome(doc, container, bookingResp, bookingCfg) {
    if (!doc || !container || !bookingResp) return;
    container.textContent = '';
    container.removeAttribute('hidden');

    var title = doc.createElement('h4');
    title.textContent = 'Pré-reserva registrada (bloqueio temporário)';
    container.appendChild(title);

    var meta = doc.createElement('p');
    meta.textContent =
      'Código: ' +
      String(bookingResp.order_nsu || '') +
      ' · Status: ' +
      String(bookingResp.booking_status || '') +
      ' · Sinal calculado pelo servidor: ' +
      (formatCentsBrl(bookingResp.expected_deposit_cents) || '') +
      '. A data só é confirmada após contrato assinado e sinal confirmado.';
    container.appendChild(meta);

    var actions = doc.createElement('div');
    actions.className = 'form-actions';

    if (bookingResp.signature_url && /^https:\/\//.test(bookingResp.signature_url)) {
      var signLink = doc.createElement('a');
      signLink.className = 'btn btn-primary';
      signLink.href = bookingResp.signature_url;
      signLink.target = '_blank';
      signLink.rel = 'noopener noreferrer';
      signLink.textContent = 'Assinar contrato digital';
      actions.appendChild(signLink);
    }

    if (bookingResp.checkout_url && /^https:\/\//.test(bookingResp.checkout_url)) {
      var payLink = doc.createElement('a');
      payLink.className = 'btn btn-primary';
      payLink.href = bookingResp.checkout_url;
      payLink.target = '_blank';
      payLink.rel = 'noopener noreferrer';
      payLink.textContent = 'Pagar sinal de 50%';
      actions.appendChild(payLink);
    }

    if (!bookingCfg.autentique_enabled || !bookingCfg.infinitepay_enabled) {
      var note = doc.createElement('p');
      note.className = 'form-privacy';
      note.textContent =
        'Pré-reserva registrada. Caso alguma etapa externa ainda esteja desativada, finalize o atendimento direto com Pedro pelo WhatsApp acima.';
      container.appendChild(note);
    }

    if (actions.childNodes.length > 0) {
      container.appendChild(actions);
    }
  }

  function loadBookingConfig(siteConfig, doc, fetchImpl) {
    var cfg = siteConfig || (typeof window !== 'undefined' ? window.TENORIO_SITE_CONFIG : null) || {};
    var endpoint = bookingEndpoint(cfg.bookingApiUrl, '/api/booking/config');
    var fn = fetchImpl || (typeof fetch === 'function' ? fetch : null);
    if (!endpoint || !fn) {
      return Promise.resolve({ enabled: false, reason: 'disabled' });
    }
    var timeoutMs = typeof cfg.bookingTimeoutMs === 'number' && cfg.bookingTimeoutMs > 0
      ? cfg.bookingTimeoutMs
      : 4000;
    var controller = typeof AbortController === 'function' ? new AbortController() : null;
    var timerId = controller ? setTimeout(function () { controller.abort(); }, timeoutMs) : null;
    var options = { method: 'GET', credentials: 'omit', headers: { Accept: 'application/json' } };
    if (controller) options.signal = controller.signal;

    return Promise.resolve()
      .then(function () { return fn(endpoint, options); })
      .then(function (resp) {
        if (!resp || resp.status !== 200) return { enabled: false, reason: 'http_error' };
        return resp.json().then(function (raw) {
          var parsed = validateBookingConfigPayload(raw);
          if (!parsed) return { enabled: false, reason: 'invalid_payload' };
          var panel = doc ? doc.getElementById('reserva-online') : null;
          if (!parsed.booking_public_enabled) {
            if (panel) panel.setAttribute('hidden', '');
            return { enabled: false, reason: 'flag_off', config: parsed };
          }
          if (panel) panel.removeAttribute('hidden');
          var pkgSelect = doc ? doc.getElementById('reserva-pacote') : null;
          if (pkgSelect) {
            parsed.packages.forEach(function (pkg) {
              var opt = doc.querySelector('[data-booking-option="' + pkg.package_code + '"]');
              if (opt) {
                opt.textContent =
                  pkg.name +
                  ' — ' +
                  formatCentsBrl(pkg.pix_price_cents) +
                  ' Pix / ' +
                  formatCentsBrl(pkg.card_price_cents) +
                  ' cartão';
              }
            });
            updateServerSummaryDom(doc, parsed, pkgSelect.value || 'essencial');
          }
          return { enabled: true, config: parsed };
        });
      })
      .catch(function () {
        var panel = doc ? doc.getElementById('reserva-online') : null;
        if (panel) panel.setAttribute('hidden', '');
        return { enabled: false, reason: 'network_error' };
      })
      .finally(function () {
        if (timerId !== null) clearTimeout(timerId);
      });
  }

  function collectAndValidateBookingForm(doc, referenceDate) {
    var feedbackEl = doc.getElementById('reserva-aviso');
    function setError(msg, targetEl) {
      if (feedbackEl) {
        feedbackEl.textContent = msg;
        feedbackEl.classList.remove('is-success');
        feedbackEl.classList.add('is-error');
      }
      if (targetEl && typeof targetEl.focus === 'function') targetEl.focus();
      return null;
    }

    var requiredIds = [
      'reserva-pacote',
      'reserva-servico',
      'reserva-cidade',
      'reserva-inicio',
      'reserva-nome',
      'reserva-cpf',
      'reserva-email',
      'reserva-telefone',
      'reserva-nascimento'
    ];
    for (var i = 0; i < requiredIds.length; i += 1) {
      var el = doc.getElementById(requiredIds[i]);
      if (!el) continue;
      var empty = !String(el.value || '').trim();
      el.setAttribute('aria-invalid', empty ? 'true' : 'false');
      if (empty) {
        return setError('Preenche todos os dados obrigatórios da pré-reserva.', el);
      }
    }

    var birthVal = String(doc.getElementById('reserva-nascimento').value || '').trim();
    var age = calculateAgeYears(birthVal, referenceDate);
    if (age === null) {
      var birthEl = doc.getElementById('reserva-nascimento');
      birthEl.setAttribute('aria-invalid', 'true');
      return setError('Informa uma data de nascimento válida.', birthEl);
    }

    var minor = age < 18;
    var guardianPayload = null;
    if (minor) {
      var gNameEl = doc.getElementById('responsavel-nome');
      var gCpfEl = doc.getElementById('responsavel-cpf');
      var gRelEl = doc.getElementById('responsavel-parentesco');
      var gEmailEl = doc.getElementById('responsavel-email');
      var gPhoneEl = doc.getElementById('responsavel-telefone');

      var gName = String(gNameEl && gNameEl.value || '').trim();
      var gCpf = String(gCpfEl && gCpfEl.value || '').trim();
      var gRel = String(gRelEl && gRelEl.value || '').trim();
      var gEmail = String(gEmailEl && gEmailEl.value || '').trim();
      var gPhone = String(gPhoneEl && gPhoneEl.value || '').trim();

      if (!gName) {
        if (gNameEl) gNameEl.setAttribute('aria-invalid', 'true');
        return setError('Menores de 18 anos precisam dos dados completos do responsável legal.', gNameEl);
      }
      if (!gCpf) {
        if (gCpfEl) gCpfEl.setAttribute('aria-invalid', 'true');
        return setError('Informa o CPF (11 dígitos) do responsável legal.', gCpfEl);
      }
      if (!gRel) {
        if (gRelEl) gRelEl.setAttribute('aria-invalid', 'true');
        return setError('Informa o vínculo ou parentesco do responsável legal.', gRelEl);
      }
      if (!gEmail && !gPhone) {
        if (gEmailEl) gEmailEl.setAttribute('aria-invalid', 'true');
        return setError('Informa e-mail ou telefone do responsável legal para assinatura do contrato.', gEmailEl);
      }
      guardianPayload = {
        name: gName,
        cpf: gCpf,
        relationship: gRel,
        email: gEmail || null,
        phone: gPhone || null
      };
    }

    var simRadio = doc.getElementById('imagem-sim');
    var naoRadio = doc.getElementById('imagem-nao');
    var consentValue = null;
    if (simRadio && simRadio.checked) consentValue = 'SIM';
    else if (naoRadio && naoRadio.checked) consentValue = 'NÃO';

    if (!consentValue) {
      return setError(
        'Escolhe expressamente SIM ou NÃO na autorização de uso de imagem (nenhuma opção vem pré-marcada).',
        simRadio
      );
    }

    var termsCheckbox = doc.getElementById('reserva-termos');
    if (!termsCheckbox || !termsCheckbox.checked) {
      return setError('Confirma a leitura dos termos da pré-reserva para continuar.', termsCheckbox);
    }

    var rawStart = String(doc.getElementById('reserva-inicio').value || '').trim();
    var parsedStart = new Date(rawStart);
    if (Number.isNaN(parsedStart.getTime())) {
      var startEl = doc.getElementById('reserva-inicio');
      startEl.setAttribute('aria-invalid', 'true');
      return setError('Escolhe uma data e horário válidos para o ensaio.', startEl);
    }

    return {
      idempotency_key: generateClientIdempotencyKey(),
      package_code: String(doc.getElementById('reserva-pacote').value || '').trim(),
      service_kind: String(doc.getElementById('reserva-servico').value || '').trim(),
      city: String(doc.getElementById('reserva-cidade').value || '').trim(),
      slot_start_at: parsedStart.toISOString(),
      notes: String((doc.getElementById('reserva-observacoes') || {}).value || '').trim(),
      client_name: String(doc.getElementById('reserva-nome').value || '').trim(),
      client_cpf: String(doc.getElementById('reserva-cpf').value || '').trim(),
      client_email: String(doc.getElementById('reserva-email').value || '').trim(),
      client_phone: String(doc.getElementById('reserva-telefone').value || '').trim(),
      client_birth_date: birthVal,
      guardian: guardianPayload,
      image_use_consent: consentValue,
      terms_accepted: true
    };
  }

  function initPublicBookingFlow(siteConfig, doc, fetchImpl) {
    var activeDoc = doc || (typeof document !== 'undefined' ? document : null);
    if (!activeDoc) return Promise.resolve({ enabled: false, reason: 'no_dom' });
    var form = activeDoc.getElementById('form-reserva-publica');
    var birthInput = activeDoc.getElementById('reserva-nascimento');
    var pkgSelect = activeDoc.getElementById('reserva-pacote');
    var feedbackEl = activeDoc.getElementById('reserva-aviso');
    var stepsEl = activeDoc.getElementById('reserva-etapas');
    if (!form) return Promise.resolve({ enabled: false, reason: 'no_form' });

    if (birthInput) {
      birthInput.addEventListener('change', function () { syncGuardianVisibility(activeDoc); });
      birthInput.addEventListener('input', function () { syncGuardianVisibility(activeDoc); });
    }

    return loadBookingConfig(siteConfig, activeDoc, fetchImpl).then(function (state) {
      if (!state.enabled || !state.config) return state;
      var activeCfg = siteConfig || (typeof window !== 'undefined' ? window.TENORIO_SITE_CONFIG : null) || {};
      var fn = fetchImpl || (typeof fetch === 'function' ? fetch : null);

      if (pkgSelect) {
        pkgSelect.addEventListener('change', function () {
          updateServerSummaryDom(activeDoc, state.config, pkgSelect.value);
        });
      }

      form.addEventListener('submit', function (event) {
        event.preventDefault();
        var payload = collectAndValidateBookingForm(activeDoc);
        if (!payload || !fn) return;

        var submitBtn = activeDoc.getElementById('btn-reservar-horario');
        if (submitBtn) submitBtn.disabled = true;
        if (feedbackEl) {
          feedbackEl.textContent = 'Registrando pré-reserva segura no servidor...';
          feedbackEl.classList.remove('is-error', 'is-success');
        }

        var holdsUrl = bookingEndpoint(activeCfg.bookingApiUrl, '/api/booking/holds');
        fn(holdsUrl, {
          method: 'POST',
          credentials: 'omit',
          headers: {
            'Content-Type': 'application/json',
            Accept: 'application/json',
            'Idempotency-Key': payload.idempotency_key
          },
          body: JSON.stringify(payload)
        })
          .then(function (resp) {
            return resp.json().then(function (body) {
              if (resp.status !== 200 && resp.status !== 201) {
                throw new Error(body && body.error ? body.error : 'Não foi possível criar a pré-reserva.');
              }
              return body;
            });
          })
          .then(function (holdResp) {
            var chain = Promise.resolve(holdResp);
            if (state.config.autentique_enabled) {
              var contractUrl = bookingEndpoint(
                activeCfg.bookingApiUrl,
                '/api/booking/holds/' + holdResp.booking_id + '/contract'
              );
              chain = chain.then(function () {
                return fn(contractUrl, {
                  method: 'POST',
                  credentials: 'omit',
                  headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'Idempotency-Key': 'contract-' + holdResp.booking_id
                  },
                  body: JSON.stringify({ idempotency_key: 'contract-' + holdResp.booking_id })
                }).then(function (r) { return r.status === 200 ? r.json() : holdResp; });
              });
            }
            if (state.config.infinitepay_enabled) {
              var checkoutUrl = bookingEndpoint(
                activeCfg.bookingApiUrl,
                '/api/booking/holds/' + holdResp.booking_id + '/checkout'
              );
              chain = chain.then(function (prevResp) {
                return fn(checkoutUrl, {
                  method: 'POST',
                  credentials: 'omit',
                  headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'Idempotency-Key': 'checkout-' + holdResp.booking_id
                  },
                  body: JSON.stringify({ idempotency_key: 'checkout-' + holdResp.booking_id })
                }).then(function (r) { return r.status === 200 ? r.json() : prevResp; });
              });
            }
            return chain;
          })
          .then(function (finalResp) {
            if (feedbackEl) {
              feedbackEl.textContent = 'Pré-reserva criada. Conclua o contrato e o sinal abaixo para confirmar a data.';
              feedbackEl.classList.remove('is-error');
              feedbackEl.classList.add('is-success');
            }
            renderBookingHoldOutcome(activeDoc, stepsEl, finalResp, state.config);
          })
          .catch(function (err) {
            if (feedbackEl) {
              feedbackEl.textContent =
                (err && err.message ? err.message : 'Falha ao comunicar com o servidor.') +
                ' Você pode concluir normalmente pelo formulário de WhatsApp acima.';
              feedbackEl.classList.remove('is-success');
              feedbackEl.classList.add('is-error');
            }
          })
          .finally(function () {
            if (submitBtn) submitBtn.disabled = false;
          });
      });

      return state;
    });
  }

  if (typeof document !== 'undefined') {
    document.addEventListener('DOMContentLoaded', function () {
      initPublicBookingFlow();
    });
  }

  if (typeof module === 'object' && module.exports) {
    module.exports = {
      formatCentsBrl: formatCentsBrl,
      bookingEndpoint: bookingEndpoint,
      calculateAgeYears: calculateAgeYears,
      isMinorBirthDate: isMinorBirthDate,
      validateBookingConfigPayload: validateBookingConfigPayload,
      updateServerSummaryDom: updateServerSummaryDom,
      syncGuardianVisibility: syncGuardianVisibility,
      collectAndValidateBookingForm: collectAndValidateBookingForm,
      loadBookingConfig: loadBookingConfig,
      initPublicBookingFlow: initPublicBookingFlow
    };
  }
})();
