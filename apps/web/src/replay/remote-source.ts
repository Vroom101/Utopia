export async function fetchReplayJson(
  input: string,
  maxBytes: number,
  signal?: AbortSignal,
  fetcher: typeof fetch = fetch,
): Promise<unknown> {
  let url: URL;
  try { url = new URL(input.trim()); }
  catch { throw new Error('Enter a complete HTTP or HTTPS JSON URL.'); }
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) {
    throw new Error('Replay URLs must use HTTP or HTTPS and must not contain embedded credentials.');
  }
  const response = await fetcher(url.href, {
    method: 'GET', credentials: 'omit', cache: 'no-store', referrerPolicy: 'no-referrer',
    headers: { Accept: 'application/json' }, signal,
  });
  if (!response.ok) throw new Error(`Replay endpoint returned HTTP ${response.status}.`);
  const announced = Number(response.headers.get('content-length') ?? 0);
  if (announced > maxBytes) throw new Error(`JSON exceeds the ${Math.ceil(maxBytes / 1024 / 1024)} MB size limit.`);
  if (!response.body) throw new Error('Replay endpoint returned an empty response.');

  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > maxBytes) {
        await reader.cancel();
        throw new Error(`JSON exceeds the ${Math.ceil(maxBytes / 1024 / 1024)} MB size limit.`);
      }
      chunks.push(value);
    }
  } finally { reader.releaseLock(); }

  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.byteLength; }
  try { return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes)); }
  catch { throw new Error('Replay endpoint did not return valid UTF-8 JSON.'); }
}
