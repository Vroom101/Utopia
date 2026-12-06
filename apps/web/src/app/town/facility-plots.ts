import type { RetailPosition } from '../../replay/retail-position.ts';

export const FACILITY_ROLES = ['Producer', 'Manufacturer', 'Trader'] as const;
export type FacilityRole = typeof FACILITY_ROLES[number];
export type PlotState = 'empty' | 'pending' | 'active';

/**
 * Industrial plot states from the recorded facility totals (all seats summed). The replay records no facility location, so
 * plots are filled in a fixed order: active facilities first, then those under construction. Extra facilities beyond the
 * plots available are counted in the panels but not drawn.
 */
export function facilityPlotStates(seats: RetailPosition['seats'], plotsPerRole: number): Record<FacilityRole, PlotState[]> {
  const total = (role: FacilityRole, key: 'activeFacilities' | 'pendingFacilities') =>
    seats.reduce((n, seat) => n + Number(seat[key][role]), 0);
  return Object.fromEntries(FACILITY_ROLES.map((role) => {
    const active = total(role, 'activeFacilities'), pending = total(role, 'pendingFacilities');
    return [role, Array.from({ length: plotsPerRole }, (_, i): PlotState => i < active ? 'active' : i < active + pending ? 'pending' : 'empty')];
  })) as Record<FacilityRole, PlotState[]>;
}
