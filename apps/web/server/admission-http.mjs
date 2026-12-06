const routes = new Map([
  ['/api/admission/challenge', 'issue'],
  ['/api/admission/submit', 'admit'],
]);
const maxBody = 96 * 1024;
const json = (value, status) => Response.json(value, { status, headers: { 'Cache-Control': 'no-store' } });

/** Mount behind the same site as the viewer with the competition's session adapter. */
export function createAdmissionHandler(service, { authenticate, origin }) {
  return async (request) => {
    const action = routes.get(new URL(request.url).pathname);
    if (!action) return json({ status: 'REJECTED', reason: 'UNKNOWN_ROUTE' }, 404);
    if (request.method !== 'POST') return json({ status: 'REJECTED', reason: 'METHOD_NOT_ALLOWED' }, 405);
    if (origin !== request.headers.get('origin') || !/^application\/json(?:;|$)/i.test(request.headers.get('content-type') ?? '')) {
      return json({ status: 'REJECTED', reason: 'INVALID_REQUEST' }, 403);
    }
    try {
      const session = await authenticate(request);
      if (!session) return json({ status: 'REJECTED', reason: 'AUTHENTICATION_REQUIRED' }, 401);
      const reader = request.body?.getReader();
      if (!reader) return json({ status: 'REJECTED', reason: 'INVALID_REQUEST' }, 400);
      const decoder = new TextDecoder('utf-8', { fatal: true });
      let body = '';
      let size = 0;
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        size += value.byteLength;
        if (size > maxBody) {
          await reader.cancel();
          return json({ status: 'REJECTED', reason: 'REQUEST_TOO_LARGE' }, 413);
        }
        body += decoder.decode(value, { stream: true });
      }
      let data;
      try { data = JSON.parse(body + decoder.decode()); }
      catch { return json({ status: 'REJECTED', reason: 'INVALID_JSON' }, 400); }
      if (!data || typeof data !== 'object' || Array.isArray(data)) {
        return json({ status: 'REJECTED', reason: 'INVALID_REQUEST' }, 400);
      }
      const result = await service[action](session, data);
      return json(result, result.status === 'REJECTED' ? 422 : 200);
    } catch {
      return json({ status: 'REJECTED', reason: 'ADMISSION_SERVICE_UNAVAILABLE' }, 503);
    }
  };
}
