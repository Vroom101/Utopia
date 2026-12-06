import { createServer } from 'node:http';
import { Readable } from 'node:stream';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { createAdmissionHandler } from './admission-http.mjs';
import { openAdmissionService } from './admission.mjs';

/** Same-origin backend entry point; authentication and Seat assignment remain trusted adapters. */
export async function startAdmissionServer({ filename, origin, authenticate, clientForChain,
  verifyAccount, approvedRegistries, readAuthority, host = '127.0.0.1', port = 8787,
  clock, challengeTtlSeconds, maxOutstandingChallenges, challengeRateLimit }) {
  const site = new URL(origin);
  if (site.origin !== origin || site.username || site.password ||
      site.protocol !== 'https:' && !(site.protocol === 'http:' && ['localhost', '127.0.0.1', '[::1]'].includes(site.hostname))) {
    throw new Error('Admission origin must be an exact HTTPS origin, or localhost for development.');
  }
  if (typeof authenticate !== 'function' || typeof verifyAccount !== 'function') {
    throw new Error('A trusted participant/scheduler session adapter and explicit Account authorization adapter are required.');
  }
  const service = openAdmissionService(filename, { clientForChain, verifyAccount, approvedRegistries,
    readAuthority, clock, challengeTtlSeconds, maxOutstandingChallenges, challengeRateLimit });
  const handle = createAdmissionHandler(service, { authenticate, origin });
  const server = createServer(async (incoming, outgoing) => {
    try {
      if (Number(incoming.headers['content-length'] ?? 0) > 96 * 1024) {
        outgoing.writeHead(413, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
        outgoing.end(JSON.stringify({ status: 'REJECTED', reason: 'REQUEST_TOO_LARGE' }));
        incoming.resume(); return;
      }
      if (incoming.headers['content-encoding'] && incoming.headers['content-encoding'] !== 'identity') {
        outgoing.writeHead(415).end(); incoming.resume(); return;
      }
      const method = incoming.method ?? 'GET';
      const request = new Request(new URL(incoming.url ?? '/', origin), {
        method, headers: incoming.headers,
        ...(['GET', 'HEAD'].includes(method) ? {} : { body: Readable.toWeb(incoming), duplex: 'half' }),
      });
      const response = await handle(request);
      outgoing.writeHead(response.status, Object.fromEntries(response.headers));
      outgoing.end(Buffer.from(await response.arrayBuffer()));
    } catch {
      if (!outgoing.headersSent) outgoing.writeHead(503, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      outgoing.end(JSON.stringify({ status: 'REJECTED', reason: 'ADMISSION_SERVICE_UNAVAILABLE' }));
    }
  });
  server.requestTimeout = 15_000;
  server.headersTimeout = 10_000;
  server.keepAliveTimeout = 5_000;
  await new Promise((accept, reject) => server.once('error', reject).listen(port, host, accept)).catch(error => { service.close(); throw error; });
  return {
    service, server,
    url: `http://${host}:${server.address().port}`,
    close: async () => { await new Promise((accept, reject) => server.close(error => error ? reject(error) : accept())); service.close(); },
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  // Module location is operator configuration, never a browser-supplied path.
  const adapter = process.env.UTOPIA_ADMISSION_ADAPTER;
  if (!adapter) throw new Error('Set UTOPIA_ADMISSION_ADAPTER to the trusted server configuration module.');
  const config = await import(pathToFileURL(resolve(adapter)).href);
  if (typeof config.createAdmissionConfig !== 'function') throw new Error('Adapter must export createAdmissionConfig().');
  const running = await startAdmissionServer(await config.createAdmissionConfig());
  process.stdout.write(`Utopia admission listening at ${running.url}\n`);
  for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => {
    void running.close().then(() => process.exit(0), () => process.exit(1));
  });
}
