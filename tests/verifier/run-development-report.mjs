import { readFileSync } from 'node:fs';
import { assembleDevelopmentReport } from './development-report.mjs';

try {
  const input = JSON.parse(readFileSync(0, 'utf8'));
  process.stdout.write(assembleDevelopmentReport(input) + '\n');
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
