// Time one async operation. Failures and timeouts are recorded, never thrown.
export async function measure(fn, { clock = () => performance.now(), timeoutMs = null } = {}) {
  const start = clock();
  let timer;
  try {
    const work = Promise.resolve().then(fn);
    const guarded = timeoutMs == null ? work : Promise.race([
      work,
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(Object.assign(new Error(`timeout after ${timeoutMs} ms`), { timedOut: true })), timeoutMs);
      }),
    ]);
    const value = await guarded;
    return { ok: true, durationMs: clock() - start, error: null, timedOut: false, value };
  } catch (error) {
    return { ok: false, durationMs: clock() - start, error: String(error?.message ?? error), timedOut: error?.timedOut === true, value: undefined };
  } finally {
    clearTimeout(timer);
  }
}
