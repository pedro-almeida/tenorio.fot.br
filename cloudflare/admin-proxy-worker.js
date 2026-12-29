/**
 * [PT-BR]: Cloudflare Worker proxy reverso para tenorio.fot.br/api/v1/* encaminhando apenas prefixos permitidos do painel administrativo para a origem protegida.
 * [EN-GB]: Cloudflare Worker reverse proxy for tenorio.fot.br/api/v1/* forwarding only allowlisted admin dashboard API prefixes to the protected origin.
 * [AI-CTX]:
 * @llm-context: Worker script at cloudflare/admin-proxy-worker.js paired with scripts/deploy-admin.sh.
 * @llm-invariant: Uses env.ORIGIN_HOST and env.ORIGIN_SECRET bindings (never hardcoded or logged); preserves method, body, Cookie, Set-Cookie, and X-Requested-With; enforces no-store/noindex; returns 404 for non-allowlisted paths.
 * @llm-security: Keeps exact same ALLOWED_API_PREFIXES as scripts/deploy-admin.sh (verified by scripts/test-deploy-toolkit.mjs).
 */

export const ALLOWED_API_PREFIXES = [
  '/api/v1/auth/',
  '/api/v1/users',
  '/api/v1/admin/vault/',
  '/api/v1/whatsapp/conversations',
  '/api/v1/finance/',
  '/api/v1/booking/',
  '/api/v1/catalogo/auditoria',
  '/api/v1/galleries/',
  '/api/v1/jobs',
  '/api/v1/study/',
];

const SECURITY_HEADERS = {
  'Cache-Control': 'no-store',
  'X-Robots-Tag': 'noindex, nofollow, noarchive',
  'X-Content-Type-Options': 'nosniff',
};

export function isAllowedPath(pathname) {
  return ALLOWED_API_PREFIXES.some((prefix) => pathname.startsWith(prefix));
}

function withSecurityHeaders(response) {
  const headers = new Headers(response.headers);
  for (const [key, value] of Object.entries(SECURITY_HEADERS)) {
    headers.set(key, value);
  }
  return new Response(response.body, {
    status: response.status,
    statusText: response.statusText,
    headers,
  });
}

function notFound() {
  return new Response(JSON.stringify({ error: 'Not Found' }), {
    status: 404,
    headers: {
      'Content-Type': 'application/json; charset=utf-8',
      ...SECURITY_HEADERS,
    },
  });
}

export default {
  async fetch(request, env) {
    const incomingUrl = new URL(request.url);

    if (!isAllowedPath(incomingUrl.pathname)) {
      return notFound();
    }

    if (!env || !env.ORIGIN_HOST || !env.ORIGIN_SECRET) {
      return new Response(
        JSON.stringify({ error: 'Proxy origin configuration missing' }),
        {
          status: 500,
          headers: {
            'Content-Type': 'application/json; charset=utf-8',
            ...SECURITY_HEADERS,
          },
        }
      );
    }

    const originHost = String(env.ORIGIN_HOST).replace(/^https?:\/\//, '').replace(/\/+$/, '');
    const targetUrl = new URL(`https://${originHost}${incomingUrl.pathname}${incomingUrl.search}`);

    const upstreamHeaders = new Headers(request.headers);
    upstreamHeaders.set('Host', originHost);
    upstreamHeaders.set('X-Tenorio-Origin-Secret', env.ORIGIN_SECRET);

    const hasBody = request.method !== 'GET' && request.method !== 'HEAD';
    const upstreamResponse = await fetch(targetUrl.toString(), {
      method: request.method,
      headers: upstreamHeaders,
      body: hasBody ? request.body : undefined,
      redirect: 'manual',
    });

    return withSecurityHeaders(upstreamResponse);
  },
};
