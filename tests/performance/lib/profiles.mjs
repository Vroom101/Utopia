// Mobile interaction profile validator. Profiles are definitions only; physical-device status stays NOT_RUN.
export function validateProfiles(doc) {
  const errors = [];
  if (doc?.schemaVersion !== 'mobile-profiles/1') errors.push('schemaVersion must be mobile-profiles/1');
  if (!Array.isArray(doc?.profiles) || doc.profiles.length === 0) return [...errors, 'profiles must be a non-empty array'];
  const ids = new Set();
  for (const [i, p] of doc.profiles.entries()) {
    const at = `profiles[${i}]`;
    if (!p.id || ids.has(p.id)) errors.push(`${at}.id missing or duplicate`);
    ids.add(p.id);
    if (!p.device) errors.push(`${at}.device missing`);
    if (!(p.viewport?.w > 0 && p.viewport?.h > 0)) errors.push(`${at}.viewport invalid`);
    if (!(p.dpr > 0)) errors.push(`${at}.dpr invalid`);
    if (!Array.isArray(p.orientations) || p.orientations.length === 0) errors.push(`${at}.orientations missing`);
    if (!Array.isArray(p.tasks) || p.tasks.length === 0) errors.push(`${at}.tasks must be non-empty`);
    if (p.status !== 'NOT_RUN') errors.push(`${at}.status must be NOT_RUN (physical devices not measured)`);
  }
  return errors;
}
