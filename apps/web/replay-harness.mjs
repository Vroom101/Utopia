// Node harness for the replay viewer core. One JSON request on stdin, one JSON response on stdout.
// Runs the TypeScript core directly through Node's native type stripping.
import { readFileSync } from 'node:fs';
import { ReplayError, ReplayPlayer } from './src/replay/index.ts';

const fail = (code, reason) => ({ ok: false, error: { code, reason } });

function handle(request) {
  const player = new ReplayPlayer();
  switch (request.op) {
    case 'load':
      player.load(request.input);
      return { ok: true, output: {} };
    case 'seek':
      player.load(request.input.replay);
      return { ok: true, output: player.seek(request.input.turn) };
    default:
      return fail('UNSUPPORTED_OP', `Unsupported op ${JSON.stringify(request.op)}.`);
  }
}

let response;
try {
  response = handle(JSON.parse(readFileSync(0, 'utf8')));
} catch (error) {
  response = error instanceof ReplayError ? fail(error.code, error.message) : fail('INTERNAL_ERROR', String(error?.message ?? error));
}
process.stdout.write(JSON.stringify(response));
