// Validates JSON files against the frozen schemas with the repository's Ajv validator.
// Usage: node schema-check.mjs <schema> <file> [<schema> <file> ...]
import { readFileSync } from 'node:fs';
import { validateJson } from '../schema/validate.mjs';

const args = process.argv.slice(2);
if (args.length === 0 || args.length % 2 !== 0) {
  console.error('usage: schema-check.mjs <schema> <file> [<schema> <file> ...]');
  process.exit(2);
}
let failed = false;
for (let index = 0; index < args.length; index += 2) {
  try {
    validateJson(args[index], readFileSync(args[index + 1]));
  } catch (error) {
    failed = true;
    console.error(`${args[index]} ${args[index + 1]}: ${error.message}`);
  }
}
process.exit(failed ? 1 : 0);
