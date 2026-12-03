// Texture memory computed from atlas metadata. Limits are PROVISIONAL TARGETS (ART-4), not achievements.
export const TARGETS = Object.freeze({ maxPageDimension: 2048, desktopBytes: 64 * 1024 * 1024, mobileBytes: 32 * 1024 * 1024, dprCap: 2 });
const BYTES_PER_PIXEL = { RGBA8: 4, RGB8: 3, RG8: 2, R8: 1 };

function pageBytes(width, height, bpp, mipmaps) {
  let total = 0;
  for (let w = width, h = height; ; w = Math.max(1, w >> 1), h = Math.max(1, h >> 1)) {
    total += w * h * bpp;
    if (!mipmaps || (w === 1 && h === 1)) break;
  }
  return total;
}

export function textureBudget(meta, { renderTarget = null } = {}) {
  const bpp = BYTES_PER_PIXEL[meta.format];
  if (!bpp) throw new RangeError(`unsupported texture format ${meta.format}`);
  let residentBytes = 0;
  const pageViolations = [];
  for (const p of meta.pages) {
    if (!Number.isInteger(p.width) || !Number.isInteger(p.height) || p.width < 1 || p.height < 1) throw new RangeError(`bad page ${p.id}`);
    residentBytes += pageBytes(p.width, p.height, bpp, meta.mipmaps === true);
    if (p.width > TARGETS.maxPageDimension || p.height > TARGETS.maxPageDimension) pageViolations.push(p.id);
  }
  const effectiveDpr = renderTarget ? Math.min(renderTarget.dpr, TARGETS.dprCap) : null;
  const renderTargetBytes = renderTarget
    ? Math.round(renderTarget.cssWidth * effectiveDpr) * Math.round(renderTarget.cssHeight * effectiveDpr) * 4 : null;
  return {
    targetStatus: 'PROVISIONAL_TARGET_NOT_ACHIEVEMENT',
    format: meta.format, mipmaps: meta.mipmaps === true, pages: meta.pages.length,
    residentBytes, pageViolations,
    desktop: { limitBytes: TARGETS.desktopBytes, within: residentBytes <= TARGETS.desktopBytes },
    mobile: { limitBytes: TARGETS.mobileBytes, within: residentBytes <= TARGETS.mobileBytes },
    effectiveDpr, renderTargetBytes,
  };
}
