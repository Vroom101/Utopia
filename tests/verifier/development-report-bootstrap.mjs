import { createHash } from 'node:crypto';

const SIZE = 2000;
const CLUSTERS = 24;
const SEATS = 6;
const CELLS = 18;
const PAIRS = [[0, 1], [0, 2], [1, 2]];

export function ratio(n, d) {
  let a = n < 0n ? -n : n;
  let b = d;
  while (b !== 0n) [a, b] = [b, a % b];
  return { numerator: String(n / a), denominator: String(d / a) };
}

function splitMix64(stream) {
  const domain = `AgentCapital/econ-development/dev-seed-64/${stream}/0`;
  let state = createHash('sha256').update(domain, 'ascii').digest().readBigUInt64BE();
  return (bound) => {
    const n = BigInt(bound);
    const range = 1n << 64n;
    const limit = range - range % n;
    for (;;) {
      state = BigInt.asUintN(64, state + 0x9e3779b97f4a7c15n);
      let word = state;
      word = BigInt.asUintN(64, (word ^ (word >> 30n)) * 0xbf58476d1ce4e5b9n);
      word = BigInt.asUintN(64, (word ^ (word >> 27n)) * 0x94d049bb133111ebn);
      word ^= word >> 31n;
      if (word < limit) return Number(word % n);
    }
  };
}

const vector = (size) => Array(size).fill(0n);
const total = (values) => values.reduce((a, b) => a + b, 0n);
const abs = (value) => value < 0n ? -value : value;
const max = (values) => values.reduce((a, b) => a > b ? a : b, 0n);

function seatMaxima(sums) {
  return Array.from({ length: CELLS }, (_, cell) => {
    const seats = sums.slice(cell * SEATS, (cell + 1) * SEATS);
    const combined = total(seats);
    return max(seats.map((value) => abs(6n * value - combined)));
  });
}

function quantiles(values, denominator, first = 5, last = 95) {
  values.sort((a, b) => a < b ? -1 : Number(a > b));
  const get = (pct) => ratio(values[Math.floor((SIZE - 1) * pct / 100)], denominator);
  return { [`p${String(first).padStart(2, '0')}`]: get(first), [`p${last}`]: get(last) };
}

export function scenarioDiagnostics(matches) {
  const clusters = Array.from({ length: CLUSTERS }, () => ({ seats: vector(CELLS * SEATS), credit: vector(CELLS) }));
  for (const match of matches) {
    const cluster = clusters[Number(match.scenarioIndex)];
    const base = Number(match.tierId) * SEATS;
    for (const row of match.rows) {
      const cell = base + Number(row.lineupSlot);
      cluster.seats[cell * SEATS + Number(row.seatId)] += BigInt(row.profitMgc);
      cluster.credit[cell] += BigInt(row.firstPlaceCredit);
    }
  }

  const sample = splitMix64(19);
  const shuffle = splitMix64(20);
  const bootstrapDraws = [];
  const seatPermutations = [];
  const means = Array.from({ length: CELLS }, () => []);
  const credit = Array.from({ length: CELLS }, () => []);
  const seatMax = Array.from({ length: CELLS }, () => []);
  const differences = Array.from({ length: CELLS }, () => []);
  const globalMax = [];
  const nullMax = [];
  const observed = vector(CELLS * SEATS);
  for (const cluster of clusters) {
    cluster.seats.forEach((value, i) => { observed[i] += value; });
  }

  for (let i = 0; i < SIZE; i++) {
    const draws = Array.from({ length: CLUSTERS }, () => sample(CLUSTERS));
    bootstrapDraws.push(draws);
    const sums = vector(CELLS * SEATS);
    const credits = vector(CELLS);
    for (const draw of draws) {
      clusters[draw].seats.forEach((value, j) => { sums[j] += value; });
      clusters[draw].credit.forEach((value, j) => { credits[j] += value; });
    }
    const maxima = seatMaxima(sums);
    const combined = means.map((_, j) => total(sums.slice(j * SEATS, (j + 1) * SEATS)));
    globalMax.push(max(maxima));
    for (let j = 0; j < CELLS; j++) {
      means[j].push(combined[j]);
      credit[j].push(credits[j]);
      seatMax[j].push(maxima[j]);
    }
    for (const [pairIndex, [a, b]] of PAIRS.entries()) {
      for (let slot = 0; slot < SEATS; slot++) {
        differences[pairIndex * SEATS + slot].push(combined[b * SEATS + slot] - combined[a * SEATS + slot]);
      }
    }

    const nullSeats = vector(CELLS * SEATS);
    const orders = clusters.map(({ seats }) => {
      const order = [0, 1, 2, 3, 4, 5];
      for (let j = SEATS - 1; j > 0; j--) {
        const k = shuffle(j + 1);
        [order[j], order[k]] = [order[k], order[j]];
      }
      for (let cell = 0; cell < CELLS; cell++) {
        const offset = cell * SEATS;
        order.forEach((source, target) => { nullSeats[offset + target] += seats[offset + source]; });
      }
      return order;
    });
    seatPermutations.push(orders);
    nullMax.push(max(seatMaxima(nullSeats)));
  }
  return {
    seed: '64', seedLabel: 'dev-seed-64', bootstrapStream: '19', permutationStream: '20',
    quantile: 'floor((N - 1) * percent / 100)', bootstrapDraws, seatPermutations,
    policyTiers: means.map((values, index) => ({
      tierId: String(Math.floor(index / SEATS)), lineupSlot: String(index % SEATS),
      meanProfitMgc: quantiles(values, 144n), firstPlaceCredit: quantiles(credit[index], 1n),
      firstPlaceShare: quantiles([...credit[index]], 8640n),
      maxAbsoluteSeatDeviationMgc: quantiles(seatMax[index], 144n),
    })),
    pairedTiers: PAIRS.flatMap(([a, b], pairIndex) => Array.from({ length: SEATS }, (_, slot) => ({
      lowerTierId: String(a), upperTierId: String(b), lineupSlot: String(slot),
      meanDifferenceMgc: quantiles(differences[pairIndex * SEATS + slot], 144n),
    }))),
    bootstrapMaxMgc: quantiles(globalMax, 144n), nullMaxMgc: quantiles(nullMax, 144n, 50, 95),
    observedMaxMgc: ratio(max(seatMaxima(observed)), 144n),
  };
}
