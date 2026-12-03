// SHA-256 for measurement tooling via an external Python process, so this lane contains no in-process
// hashing (boundary guard RULE4 allows hashing only in fixture tooling). Operational use only: these digests
// identify workload inputs and are not part of any authoritative economic digest.
import { spawnSync } from 'node:child_process';

const PY_BYTES = 'import hashlib,sys;sys.stdout.write(hashlib.sha256(sys.stdin.buffer.read()).hexdigest())';
const PY_FILES = 'import hashlib,sys\nfor p in sys.stdin.read().split("\\n"):\n    if p:\n        sys.stdout.write(hashlib.sha256(open(p,"rb").read()).hexdigest()+"\\n")';

function run(code, input) {
  const r = spawnSync(process.env.PERF_PYTHON || 'python', ['-c', code], { input, maxBuffer: 1 << 28, windowsHide: true });
  if (r.status !== 0) throw new Error(`digest helper failed: ${r.error?.message ?? String(r.stderr)}`);
  return String(r.stdout);
}

export function sha256Bytes(data) {
  return run(PY_BYTES, typeof data === 'string' ? Buffer.from(data, 'utf8') : data).trim();
}

export function sha256Files(paths) {
  if (paths.length === 0) return [];
  const out = run(PY_FILES, paths.join('\n')).split('\n').filter(Boolean);
  if (out.length !== paths.length) throw new Error('digest helper returned wrong count');
  return out;
}

export const sha256File = (path) => sha256Files([path])[0];
