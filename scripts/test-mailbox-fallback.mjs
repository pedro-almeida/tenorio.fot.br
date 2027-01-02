/*
 * [PT-BR]: Testes 100% offline para o contrato de fallback da caixa pedro (issue #178), sem DNS nem e-mail real.
 * [EN-GB]: 100% offline tests for the missing pedro mailbox fallback contract (issue #178), with zero DNS or real email.
 * [AI-CTX]:
 * @llm-context: Verification script at scripts/test-mailbox-fallback.mjs using node:assert and local in-memory mocks/fixtures only.
 * @llm-invariant: Covers primary path, missing-mailbox fallback, total failure contingency, invalid input, timeout/retry, idempotency, and PII/secret redaction.
 * @llm-security: Zero external network, DNS, credentials, or production access.
 */

import assert from 'node:assert/strict';
import {
  FALLBACK_ERROR_CODES,
  deliverWithMailboxFallback,
} from './mailbox-fallback.mjs';

function makeEnvelope(overrides = {}) {
  return {
    mailbox: 'pedro@tenorio.fot.br',
    messageId: 'msg-fixture-001',
    idempotencyKey: 'idem-fixture-001',
    subject: 'Fixture subject - never log',
    body: 'Sensitive fixture body content - secret-token-value',
    ...overrides,
  };
}

let passed = 0;

async function runTest(name, fn) {
  await fn();
  passed += 1;
  console.log(`PASS: ${name}`);
}

await runTest('happy path delivers to primary mailbox without fallback', async () => {
  const logs = [];
  let fallbackCalls = 0;
  const store = new Map();

  const result = await deliverWithMailboxFallback(makeEnvelope(), {
    idempotencyStore: store,
    logger: (entry) => logs.push(entry),
    primaryDeliver: async (env) => ({ accepted: true, persistedId: `primary:${env.messageId}` }),
    fallbackDeliver: async () => {
      fallbackCalls += 1;
      return { accepted: true, persistedId: 'should-not-run' };
    },
  });

  assert.equal(result.status, 'delivered');
  assert.equal(result.route, 'primary');
  assert.equal(result.attempts, 1);
  assert.equal(result.fallbackReason, null);
  assert.equal(result.deduplicated, false);
  assert.equal(result.persistedId, 'primary:msg-fixture-001');
  assert.equal(result.errorCode, null);
  assert.equal(fallbackCalls, 0);
  assert.equal(logs.length, 1);
  assert.equal(logs[0].event, 'mailbox_primary_delivered');
});

await runTest('missing pedro mailbox triggers fallback without retry', async () => {
  let primaryCalls = 0;
  let fallbackReasonSeen = null;

  const result = await deliverWithMailboxFallback(makeEnvelope({ mailbox: 'pedro' }), {
    maxRetries: 2,
    primaryDeliver: async () => {
      primaryCalls += 1;
      const err = new Error('550 user unknown');
      err.status = 550;
      throw err;
    },
    fallbackDeliver: async (env, { reason }) => {
      fallbackReasonSeen = reason;
      return { accepted: true, persistedId: `safe-queue:${env.messageId}` };
    },
  });

  assert.equal(primaryCalls, 1);
  assert.equal(fallbackReasonSeen, FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND);
  assert.equal(result.status, 'fallback_delivered');
  assert.equal(result.route, 'fallback');
  assert.equal(result.attempts, 2);
  assert.equal(result.fallbackReason, FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND);
  assert.equal(result.persistedId, 'safe-queue:msg-fixture-001');
  assert.equal(result.errorCode, null);
});

await runTest('total failure (primary and fallback fail) returns explicit contingency_required', async () => {
  const store = new Map();
  const result = await deliverWithMailboxFallback(makeEnvelope(), {
    idempotencyStore: store,
    maxRetries: 0,
    primaryDeliver: async () => {
      const err = new Error('mailbox missing');
      err.code = FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND;
      throw err;
    },
    fallbackDeliver: async () => {
      throw new Error('fallback storage unavailable - sk_live_should_not_leak');
    },
  });

  assert.equal(result.status, 'contingency_required');
  assert.equal(result.route, 'none');
  assert.equal(result.attempts, 2);
  assert.equal(result.fallbackReason, FALLBACK_ERROR_CODES.MAILBOX_NOT_FOUND);
  assert.equal(result.persistedId, null);
  assert.equal(result.errorCode, FALLBACK_ERROR_CODES.CONTINGENCY_REQUIRED);
  assert.equal(store.size, 0, 'failed contingency must not poison idempotency store');
});

await runTest('invalid input fails closed without calling providers', async () => {
  let calls = 0;
  const result = await deliverWithMailboxFallback(
    { mailbox: 'bad mailbox\r\nheader', messageId: '', idempotencyKey: '' },
    {
      primaryDeliver: async () => {
        calls += 1;
        return { accepted: true };
      },
      fallbackDeliver: async () => {
        calls += 1;
        return { accepted: true };
      },
    },
  );

  assert.equal(calls, 0);
  assert.equal(result.status, 'rejected');
  assert.equal(result.route, 'none');
  assert.equal(result.attempts, 0);
  assert.equal(result.errorCode, FALLBACK_ERROR_CODES.INVALID_INPUT);
});

await runTest('provider timeout retries up to maxRetries then succeeds via fallback', async () => {
  let primaryCalls = 0;

  const result = await deliverWithMailboxFallback(makeEnvelope(), {
    timeoutMs: 25,
    maxRetries: 1,
    primaryDeliver: async () => {
      primaryCalls += 1;
      await new Promise((resolve) => setTimeout(resolve, 100));
      return { accepted: true };
    },
    fallbackDeliver: async (env) => ({ accepted: true, persistedId: `timeout-fb:${env.messageId}` }),
  });

  assert.equal(primaryCalls, 2);
  assert.equal(result.status, 'fallback_delivered');
  assert.equal(result.route, 'fallback');
  assert.equal(result.fallbackReason, FALLBACK_ERROR_CODES.PROVIDER_TIMEOUT);
  assert.equal(result.attempts, 3);
});

await runTest('duplicate idempotencyKey returns cached safe result without re-dispatch', async () => {
  const store = new Map();
  let primaryCalls = 0;
  const envelope = makeEnvelope({ idempotencyKey: 'idem-dup-001' });

  const first = await deliverWithMailboxFallback(envelope, {
    idempotencyStore: store,
    primaryDeliver: async () => {
      primaryCalls += 1;
      const err = new Error('not found');
      err.status = 404;
      throw err;
    },
    fallbackDeliver: async (env) => ({ accepted: true, persistedId: `fb:${env.messageId}` }),
  });

  const second = await deliverWithMailboxFallback(envelope, {
    idempotencyStore: store,
    primaryDeliver: async () => {
      primaryCalls += 1;
      return { accepted: true };
    },
  });

  assert.equal(primaryCalls, 1);
  assert.equal(first.status, 'fallback_delivered');
  assert.equal(first.deduplicated, false);
  assert.equal(second.status, 'fallback_delivered');
  assert.equal(second.deduplicated, true);
  assert.equal(second.persistedId, first.persistedId);
});

await runTest('logs and returned results never expose secrets, raw mailbox, or body content', async () => {
  const logs = [];
  const result = await deliverWithMailboxFallback(
    makeEnvelope({
      mailbox: 'pedro@tenorio.fot.br',
      subject: 'TOP-SECRET-SUBJECT',
      body: 'TOP-SECRET-BODY Bearer fake-secret-token',
    }),
    {
      logger: (entry) => logs.push(entry),
      primaryDeliver: async () => {
        throw new Error('upstream Bearer fake-secret-token');
      },
      fallbackDeliver: async () => {
        throw new Error('sink password=fake-password');
      },
    },
  );

  const serialized = JSON.stringify({ logs, result });
  for (const forbidden of [
    'pedro@tenorio.fot.br',
    'TOP-SECRET-SUBJECT',
    'TOP-SECRET-BODY',
    'fake-secret-token',
    'fake-password',
  ]) {
    assert.equal(serialized.includes(forbidden), false, `leaked forbidden string: ${forbidden}`);
  }
});

console.log(`ALL ${passed} mailbox fallback offline tests passed.`);
