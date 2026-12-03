// Module resolve hook: when a bare package (e.g. ajv) is absent from the successor workspace (no node_modules),
// resolve it READ-ONLY from an existing install. Never installs or writes anything.
import { resolve as resolvePath } from 'node:path';
import { pathToFileURL } from 'node:url';

const FALLBACK_PARENT = process.env.W3_PERF_NODE_MODULES_PARENT
  ? pathToFileURL(resolvePath(process.env.W3_PERF_NODE_MODULES_PARENT)).href
  : new URL('../../../apps/web/package.json', import.meta.url).href;

export async function resolve(specifier, context, nextResolve) {
  try {
    return await nextResolve(specifier, context);
  } catch (error) {
    if (error?.code === 'ERR_MODULE_NOT_FOUND' && !specifier.startsWith('.') && !specifier.startsWith('/') && !specifier.startsWith('node:') && !specifier.startsWith('file:')) {
      return nextResolve(specifier, { ...context, parentURL: FALLBACK_PARENT });
    }
    throw error;
  }
}
