import Ajv2020 from 'ajv/dist/2020.js';
import common from '../../../../schemas/common.schema.json' with { type: 'json' };
import retailCommon from '../../../../schemas/retail/common.schema.json' with { type: 'json' };
import event from '../../../../schemas/retail/event.schema.json' with { type: 'json' };
import state from '../../../../schemas/retail/game-state.schema.json' with { type: 'json' };
import manifest from '../../../../schemas/retail/match-manifest.schema.json' with { type: 'json' };
import report from '../../../../schemas/retail/verification-report.schema.json' with { type: 'json' };
import runtime from '../../../../schemas/retail/runtime-message.schema.json' with { type: 'json' };
import replay from '../../../../schemas/retail/replay-viewer-input.schema.json' with { type: 'json' };

const ajv = new Ajv2020({
  ownProperties: true,
  schemas: [common, retailCommon, event, state, manifest, report, runtime, replay],
});

export const retailReplayShape = ajv.getSchema(replay.$id)!;
export const retailReportShape = ajv.getSchema(report.$id)!;
