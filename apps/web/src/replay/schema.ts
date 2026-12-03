import Ajv2020 from 'ajv/dist/2020.js';
import common from '../../../../schemas/common.schema.json' with { type: 'json' };
import event from '../../../../schemas/event.schema.json' with { type: 'json' };
import state from '../../../../schemas/game-state.schema.json' with { type: 'json' };
import manifest from '../../../../schemas/match-manifest.schema.json' with { type: 'json' };
import evidence from '../../../../schemas/evidence-manifest.schema.json' with { type: 'json' };
import report from '../../../../schemas/verification-report.schema.json' with { type: 'json' };
import runtime from '../../../../schemas/runtime-message.schema.json' with { type: 'json' };
import replay from '../../../../schemas/replay-viewer-input.schema.json' with { type: 'json' };

const ajv = new Ajv2020({
  ownProperties: true,
  schemas: [common, event, state, manifest, evidence, report, runtime, replay],
});

export const replayShape = ajv.getSchema(replay.$id)!;
