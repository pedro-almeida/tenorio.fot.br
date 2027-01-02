/*
 * [PT-BR]: Contrato isolado e offline de fallback para caixa de e-mail inexistente (ex.: pedro), sem DNS nem envio real.
 * [EN-GB]: Isolated offline mailbox-fallback contract for missing mailboxes (e.g. pedro), with zero DNS or real email sending.
 * [AI-CTX]:
 * @llm-context: Standalone ES module at scripts/mailbox-fallback.mjs implementing issue #178 without modifying PR #186 mailflow files.
 * @llm-invariant: Fail-closed validation, bounded retries/timeout, explicit contingency state (no silent loss), idempotent replay, redacted logs only.
 * @llm-security: Never logs credentials, tokens, raw mailbox addresses, or message body/subject contents; performs zero network/DNS calls.
 */

export const FALLBACK_DEFAULTS = Object.freeze({
  timeoutMs: 250,
  maxRetries: 1,
  maxAllowedRetries: 3,
  maxTimeoutMs: 30_000,
});

export const FALLBACK_ERROR_CODES = Object.freeze({
  INVALID_INPUT: 'INVALID_INPUT',
  MAILBOX_NOT_FOUND: 'MAILBOX_NOT_FOUND',
  PROVIDER_TIMEOUT: 'PROVIDER_TIMEOUT',
  PROVIDER_ERROR: 'PROVIDER_ERROR',
  FALLBACK_FAILED: 'FALLBACK_FAILED',
  CONTINGENCY_REQUIRED: 'CONTINGENCY_REQUIRED',
});

const MAILBOX_PATTERN = /^[a-z0-9._+-]{1,64}(?:@[a-z0-9.-]{1,253})?$/i;
const CONTROL_CHAR_PATTERN = /[\u0000-\u001f\u007f]/;

function isNonEmptySafeString(value, maxLength = 256) {
  return (
    typeof value === 'string' &&
    value.trim().length > 0 &&
    value.length <= maxLength &&
    !CONTROL_CHAR_PATTERN.test(value)
  );
}

function classifyProviderError(err) {
  if (!err || typeof err !== 'object') {
    return FALLBACK_ERROR_CODES.PROVIDER_ERROR;
  }

  const code = typeof err.code === 'string' ? err.code.toUpperCase() : '';
  const status = Number(err.status ?? err.statusCode ?? err.smtpCode);

  if (code === FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND || status === 404 || status === 550) {
    return FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND;
  }
  if (code === FALLBACK_ERROR_CODES.PROVIDER_TIMEOUT || code === 'ETIMEDOUT' || err.name === 'AbortError') {
    return FALLBACK_ERROR_CODES.PROVIDER_TIMEOUT;
  }
  return FALLBACK_ERROR_CODES.PROVIDER_ERROR;
}

function shouldRetryPrimary(errorCode) {
  return (
    errorCode === FALLBACK_ERROR_CODES.PROVIDER_TIMEOUT ||
    errorCode === FALLBACK_ERROR_CODES.PROVIDER_ERROR
  );
}

function mailboxTag(mailbox) {
  const local = String(mailbox).trim().split('@')[0].toLowerCase();
  return local ? `${local.slice(0, 2)}***` : 'redacted';
}

function emitLog(logger, entry) {
  if (typeof logger !== 'function') return;
  logger(Object.freeze({
    timestamp: new Date().toISOString(),
    event: entry.event,
    messageId: entry.messageId,
    mailboxHint: entry.mailboxHint,
    route: entry.route,
    attempts: entry.attempts,
    reason: entry.reason ?? null,
    errorCode: entry.errorCode ?? null,
  }));
}

async function runWithTimeout(task, timeoutMs) {
  const controller = new AbortController();
  let timer = null;

  const timeoutPromise = new Promise((_, reject) => {
    timer = setTimeout(() => {
      controller.abort();
      const timeoutError = new Error('provider timeout');
      timeoutError.code = FALLBACK_ERROR_CODES.PROVIDER_TIMEOUT;
      reject(timeoutError);
    }, timeoutMs);
  });

  try {
    return await Promise.race([
      Promise.resolve().then(() => task({ signal: controller.signal })),
      timeoutPromise,
    ]);
  } finally {
    if (timer) clearTimeout(timer);
  }
}

function validateRequest(request) {
  if (!request || typeof request !== 'object') {
    return false;
  }
  if (!isNonEmptySafeString(request.mailbox, 320)) {
    return false;
  }
  const trimmedMailbox = request.mailbox.trim();
  if (!MAILBOX_PATTERN.test(trimmedMailbox)) {
    return false;
  }
  if (!isNonEmptySafeString(request.messageId, 128)) {
    return false;
  }
  if (!isNonEmptySafeString(request.idempotencyKey, 128)) {
    return false;
  }
  if (request.subject !== undefined && typeof request.subject !== 'string') {
    return false;
  }
  if (request.body !== undefined && typeof request.body !== 'string') {
    return false;
  }
  return true;
}

function normalizeConfig(deps) {
  const rawTimeout = deps?.timeoutMs ?? FALLBACK_DEFAULTS.timeoutMs;
  const timeoutMs =
    Number.isInteger(rawTimeout) && rawTimeout > 0
      ? Math.min(rawTimeout, FALLBACK_DEFAULTS.maxTimeoutMs)
      : FALLBACK_DEFAULTS.timeoutMs;

  const rawRetries = deps?.maxRetries ?? FALLBACK_DEFAULTS.maxRetries;
  const maxRetries =
    Number.isInteger(rawRetries) && rawRetries >= 0
      ? Math.min(rawRetries, FALLBACK_DEFAULTS.maxAllowedRetries)
      : FALLBACK_DEFAULTS.maxRetries;

  return { timeoutMs, maxRetries };
}

/**
 * Deliver a message envelope using a primary mailbox provider with a safe
 * offline-testable fallback sink when the mailbox is missing or unavailable.
 */
export async function deliverWithMailboxFallback(request, deps = {}) {
  const logger = deps.logger;
  const idempotencyStore = deps.idempotencyStore;
  const { timeoutMs, maxRetries } = normalizeConfig(deps);

  if (!validateRequest(request)) {
    emitLog(logger, {
      event: 'mailbox_fallback_rejected',
      messageId: null,
      mailboxHint: 'invalid',
      route: 'none',
      attempts: 0,
      errorCode: FALLBACK_ERROR_CODES.INVALID_INPUT,
    });
    return {
      status: 'rejected',
      route: 'none',
      attempts: 0,
      fallbackReason: null,
      deduplicated: false,
      persistedId: null,
      errorCode: FALLBACK_ERROR_CODES.INVALID_INPUT,
    };
  }

  const envelope = Object.freeze({
    mailbox: request.mailbox.trim().toLowerCase(),
    messageId: request.messageId.trim(),
    idempotencyKey: request.idempotencyKey.trim(),
    subject: request.subject ?? '',
    body: request.body ?? '',
  });
  const hint = mailboxTag(envelope.mailbox);

  if (idempotencyStore && typeof idempotencyStore.has === 'function' && idempotencyStore.has(envelope.idempotencyKey)) {
    const previous = idempotencyStore.get(envelope.idempotencyKey);
    emitLog(logger, {
      event: 'mailbox_fallback_deduplicated',
      messageId: envelope.messageId,
      mailboxHint: hint,
      route: previous.route,
      attempts: 0,
      reason: previous.fallbackReason,
      errorCode: previous.errorCode,
    });
    return {
      ...previous,
      deduplicated: true,
    };
  }

  let attempts = 0;
  let lastReason = FALLBACK_ERROR_CODES.PROVIDER_ERROR;

  if (typeof deps.primaryDeliver === 'function') {
    for (let attempt = 0; attempt <= maxRetries; attempt += 1) {
      attempts += 1;
      try {
        const primaryResult = await runWithTimeout(
          ({ signal }) => deps.primaryDeliver(envelope, { signal }),
          timeoutMs,
        );
        if (primaryResult && primaryResult.accepted === true) {
          const result = {
            status: 'delivered',
            route: 'primary',
            attempts,
            fallbackReason: null,
            deduplicated: false,
            persistedId: primaryResult.persistedId ?? envelope.messageId,
            errorCode: null,
          };
          if (idempotencyStore && typeof idempotencyStore.set === 'function') {
            idempotencyStore.set(envelope.idempotencyKey, result);
          }
          emitLog(logger, {
            event: 'mailbox_primary_delivered',
            messageId: envelope.messageId,
            mailboxHint: hint,
            route: 'primary',
            attempts,
          });
          return result;
        }
        lastReason = FALLBACK_ERROR_CODES.PROVIDER_ERROR;
      } catch (err) {
        lastReason = classifyProviderError(err);
      }

      if (!shouldRetryPrimary(lastReason)) {
        break;
      }
    }
  } else {
    lastReason = FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND;
  }

  if (typeof deps.fallbackDeliver === 'function') {
    attempts += 1;
    try {
      const fallbackResult = await runWithTimeout(
        ({ signal }) => deps.fallbackDeliver(envelope, { reason: lastReason, signal }),
        timeoutMs,
      );
      if (fallbackResult && fallbackResult.accepted === true) {
        const result = {
          status: 'fallback_delivered',
          route: 'fallback',
          attempts,
          fallbackReason: lastReason,
          deduplicated: false,
          persistedId: fallbackResult.persistedId ?? `fallback:${envelope.messageId}`,
          errorCode: null,
        };
        if (idempotencyStore && typeof idempotencyStore.set === 'function') {
          idempotencyStore.set(envelope.idempotencyKey, result);
        }
        emitLog(logger, {
          event: 'mailbox_fallback_delivered',
          messageId: envelope.messageId,
          mailboxHint: hint,
          route: 'fallback',
          attempts,
          reason: lastReason,
        });
        return result;
      }
    } catch (_err) {
      // Fall through to explicit contingency_required without leaking raw error details.
    }
  }

  emitLog(logger, {
    event: 'mailbox_contingency_required',
    messageId: envelope.messageId,
    mailboxHint: hint,
    route: 'none',
    attempts,
    reason: lastReason,
    errorCode: FALLBACK_ERROR_CODES.CONTINGENCY_REQUIRED,
  });

  return {
    status: 'contingency_required',
    route: 'none',
    attempts,
    fallbackReason: lastReason,
    deduplicated: false,
    persistedId: null,
    errorCode: FALLBACK_ERROR_CODES.CONTINGENCY_REQUIRED,
  };
}
