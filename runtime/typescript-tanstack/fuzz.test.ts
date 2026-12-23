import { hashKey, QueryClient, QueryObserver } from '@tanstack/query-core';
import { expect, it } from 'vitest';
import { createData, type Mutation, type Operations, type Plan } from './runtime';

const CASES = 3000;
const FIRST_SEED = 1;

const OBJECTS = ['a', 'b', 'constructor', '/r/{}'];
const QUERIES = ['r0', 'r1', 'r2', 'toString'];
const MUTATIONS = ['s0', 's1'];
const FIELDS = ['id', 'ids', 'items', 'more', 'deep'];
const PLACES = [
  'input.id',
  'input.other',
  'input.ids',
  'input.body.id',
  'input.body.items[].id',
  'response.id',
  'response[].id',
  'response.items[].id',
  'response.items[].more[].id',
  'response.deep.id',
];
const IDS: (string | number)[] = ['1', '2', 1, 2, 'x', ''];

/** A fetch in flight when the mutation succeeds, of a query with or without cached data. */
type Flight = { onScreen: boolean; loaded: boolean } | undefined;

interface Case {
  seed: number;
  operations: Operations;
  plan: Plan;
  cache: [key: unknown[], response: unknown, flight: Flight][];
  mutation:
    | { invalidate: Record<string, (string | number)[]> }
    | { key: unknown[] | undefined; input: unknown; response: unknown };
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** `b` over `a`, field by field where both are records. */
const merge = (a: unknown, b: unknown): unknown =>
  isRecord(a) && isRecord(b)
    ? Object.fromEntries(
        [...new Set([...Object.keys(a), ...Object.keys(b)])].map((key) => [
          key,
          Object.hasOwn(b, key) ? merge(a[key], b[key]) : a[key],
        ]),
      )
    : b;

/** mulberry32: the same seed gives the same case. */
function generator(seed: number) {
  let state = seed >>> 0;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), state | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const one = <T>(from: readonly T[]): T => from[Math.floor(next() * from.length)] as T;
  const some = <T>(from: readonly T[], chance = 0.35) => from.filter(() => next() < chance);
  const many = <T>(make: () => T, least = 0) =>
    Array.from({ length: least + Math.floor(next() * 3) }, make);
  const pool = [one(IDS), one(IDS)];
  // Sometimes a value that is no id sits at id places on both sides, so it must never match.
  const shared = next() < 0.3 ? [...pool, one([true, false, {}, [{}], { id: '1' }])] : pool;
  const id = (): unknown => (next() < 0.8 ? one(shared) : junk(2));
  const junk = (depth = 0): unknown => {
    const roll = next();
    if (depth > 3 || roll < 0.15) return one([null, true, 0, 'x', 3.5, '1', 2]);
    if (roll < 0.45) return id();
    if (roll < 0.65) return many(() => junk(depth + 1));
    return Object.fromEntries(some(FIELDS, 0.5).map((field) => [field, junk(depth + 1)]));
  };
  /** A value with ids at `steps`: a list, sometimes nested, at each `[]`. */
  const shaped = (steps: string[], list: boolean): unknown => {
    if (list) return many(() => (next() < 0.1 ? [shaped(steps, false)] : shaped(steps, false)), 1);
    const [step, ...rest] = steps;
    if (step === undefined) return next() < 0.2 ? many(id, 1) : id();
    const around = next() < 0.3 ? { [one(FIELDS)]: junk(2) } : {};
    return { ...around, [step.replace('[]', '')]: shaped(rest, step.endsWith('[]')) };
  };
  /** `{ input, response }` with ids at some of `places`. */
  const source = (places: readonly string[]) => {
    const parts: Record<string, unknown> = {};
    for (const place of some(places, 0.6)) {
      const [root = '', ...rest] = place.split('.');
      const name = root.replace('[]', '');
      parts[name] = merge(parts[name], shaped(rest, root.endsWith('[]')));
    }
    return parts;
  };
  const places = () =>
    Object.fromEntries(
      some(OBJECTS, 0.5).map((object) => [object, [one(PLACES), ...some(PLACES, 0.15)]]),
    );
  return { next, one, some, many, junk, pool, source, places };
}

function generate(seed: number): Case {
  const { next, one, some, many, junk, pool, source, places } = generator(seed);
  const operations: Operations = {};
  for (const query of QUERIES) {
    if (next() < 0.9) operations[query] = ['GET', one(['/r/{id}', '/r', '/r/{id}/{other}'])];
  }
  for (const mutation of MUTATIONS) {
    operations[mutation] = [
      one(['POST', 'PUT', 'PATCH', 'DELETE']),
      one(['/s/{id}', '/s', '/s/{id}/x/{other}']),
    ];
  }
  const plan: Plan = {
    version: 4,
    objects: Object.fromEntries(
      OBJECTS.slice(0, 3).map((object) => [
        object,
        next() < 0.5 ? { invalidates: some(OBJECTS) } : {},
      ]),
    ),
    queries: Object.fromEntries(
      some(QUERIES, 0.8).map((query) => [
        query,
        { ids: places(), collections: some(OBJECTS, 0.2) },
      ]),
    ),
    mutations: Object.fromEntries(
      some(MUTATIONS, 0.8).map((mutation) => [
        mutation,
        { ids: places(), invalidates: some(OBJECTS, 0.2), resets: some(OBJECTS, 0.1) },
      ]),
    ),
  };
  const placesOf = (facts: Record<string, readonly string[]> | undefined) => [
    ...Object.values(facts ?? {}).flat(),
    ...some(PLACES, 0.2),
  ];
  const entries = Array.from({ length: Math.floor(next() * 9) }, (): [unknown[], unknown] => {
    const operation = next() < 0.8 ? one(QUERIES) : one(['other', 'constructor', 7, null]);
    const shape = next();
    if (shape < 0.1) return [[operation], junk() ?? null];
    if (shape < 0.25) return [[operation, junk(2)], junk() ?? null];
    const facts = typeof operation === 'string' ? plan.queries[operation]?.ids : undefined;
    const { response = junk(), input = {} } = source(placesOf(facts));
    return [[operation, input], response ?? null];
  });
  const cache = entries.map(([key, response]): Case['cache'][number] => [
    key,
    response,
    next() < 0.5 ? { onScreen: next() < 0.5, loaded: next() < 0.5 } : undefined,
  ]);
  if (next() < 0.25) {
    const invalidate = some([...OBJECTS, 'unknown']).map((object) => [
      object,
      many(() => one(pool)),
    ]);
    return {
      seed,
      operations,
      plan,
      cache,
      mutation: { invalidate: Object.fromEntries(invalidate) },
    };
  }
  const operation = next() < 0.8 ? one(MUTATIONS) : one(['other', 'constructor', 5]);
  const { input, response = junk() } = source(placesOf(plan.mutations[operation]?.ids));
  const flat = { ...(isRecord(input) && input), ...(next() < 0.3 && { extra: undefined }) };
  return {
    seed,
    operations,
    plan,
    cache,
    mutation: {
      key: one([[operation], [operation], [operation], [operation], [], undefined]),
      input: next() < 0.9 ? flat : junk(2),
      response: next() < 0.1 ? undefined : response,
    },
  };
}

/** The ids at a place: lists flatten anywhere, only strings and numbers count. */
function idsAt(value: unknown, steps: string[]): string[] {
  if (Array.isArray(value)) return value.flatMap((item) => idsAt(item, steps));
  if (steps.length === 0) {
    return typeof value === 'string' || typeof value === 'number' ? [String(value)] : [];
  }
  if (typeof value !== 'object' || value === null) return [];
  const [step = '', ...rest] = steps;
  return idsAt((value as Record<string, unknown>)[step.replace('[]', '')], rest);
}

type Cached = { hash: string; key: readonly unknown[]; data: unknown; fetching: boolean };

/** The join, resets first, then rule by rule, sharing nothing with the run time. */
function oracle(test: Case, cached: Cached[]) {
  const { plan } = test;
  const named: Record<string, string[]> = {};
  let invalidates: readonly string[] = [];
  let resets: readonly string[] = [];
  if ('invalidate' in test.mutation) {
    for (const [object, ids] of Object.entries(test.mutation.invalidate)) {
      named[object] = ids.map(String);
      if (Object.hasOwn(plan.objects, object))
        invalidates = [...invalidates, ...(plan.objects[object]?.invalidates ?? [])];
    }
    invalidates = invalidates.filter((object) => !Object.hasOwn(named, object));
  } else {
    const operation = test.mutation.key?.[0];
    if (typeof operation !== 'string' || !Object.hasOwn(plan.mutations, operation)) {
      return {
        stale: [],
        reset: [],
        byRuleOne: [],
        byRuleTwo: [],
        byRuleThree: [],
        unanswered: [],
      };
    }
    const source = { input: test.mutation.input, response: test.mutation.response };
    const facts = plan.mutations[operation];
    for (const [object, places] of Object.entries(facts?.ids ?? {})) {
      named[object] = places.flatMap((place) => idsAt(source, place.split('.')));
    }
    invalidates = facts?.invalidates ?? [];
    resets = facts?.resets ?? [];
  }
  const reset: string[] = [];
  const byRuleOne: string[] = [];
  const byRuleTwo: string[] = [];
  const byRuleThree: string[] = [];
  const unanswered: string[] = [];
  for (const { hash, key, data, fetching } of cached) {
    const operation = key[0];
    if (typeof operation !== 'string' || !Object.hasOwn(plan.queries, operation)) continue;
    const query = plan.queries[operation];
    const ids = query?.ids ?? {};
    if ([...(query?.collections ?? []), ...Object.keys(ids)].some((o) => resets.includes(o))) {
      reset.push(hash);
      continue;
    }
    const ruleOne =
      (query?.collections ?? []).some(
        (object) => Object.hasOwn(named, object) || invalidates.includes(object),
      ) || Object.keys(ids).some((object) => invalidates.includes(object));
    const source = { input: key[1], response: data };
    const ruleTwo = Object.keys(named).some(
      (object) =>
        Object.hasOwn(ids, object) &&
        (ids[object] ?? []).some((place) =>
          idsAt(source, place.split('.')).some((id) => named[object]?.includes(id)),
        ),
    );
    // A first load in flight may answer with any id, so an id found of an object it answers with is enough.
    const mayAnswer =
      fetching &&
      data === undefined &&
      Object.entries(named).some(
        ([object, found]) =>
          found.length > 0 &&
          Object.hasOwn(ids, object) &&
          ids[object]?.some((place) => /^response\b/.test(place)),
      );
    if (ruleOne) byRuleOne.push(hash);
    else if (ruleTwo) byRuleTwo.push(hash);
    else if (mayAnswer) unanswered.push(hash);
    else if (Object.keys(named).some((object) => Object.hasOwn(ids, object)))
      byRuleThree.push(hash);
  }
  const stale = [...byRuleOne, ...byRuleTwo, ...unanswered].sort();
  return { stale, reset: reset.sort(), byRuleOne, byRuleTwo, byRuleThree, unanswered };
}

/** Runs a case through a real client and the oracle. */
async function check(test: Case) {
  // Of two entries with one key, the last counts.
  const entries = new Map(test.cache.map((entry) => [hashKey(entry[0]), entry]));
  const cached = Array.from(entries, ([hash, [key, response, flight]]): Cached => ({
    hash,
    key,
    data: flight?.loaded === false ? undefined : response,
    fetching: flight !== undefined,
  }));
  const { stale, reset, byRuleOne, byRuleTwo, byRuleThree, unanswered } = oracle(test, cached);
  const idle = (hash: string) => !entries.get(hash)?.[2];
  const expected = {
    stale: stale.filter(idle),
    reset: reset.filter(idle),
    idleRequests: 0,
    flights: Array.from(entries, ([hash, [, , flight]]) => {
      if (!flight) return [];
      const again = stale.includes(hash) || (reset.includes(hash) && flight.onScreen);
      if (again) return [hash, 'aborted', 'open', 'after'];
      return reset.includes(hash) ? [hash, 'aborted', 'none'] : [hash, 'open', 'before'];
    }),
  };
  const result = {
    problem: undefined as string | undefined,
    ruleOne: byRuleOne.length,
    ruleTwo: byRuleTwo.length,
    ruleThree: byRuleThree.length,
    unanswered: unanswered.length,
    reset: reset.length,
  };
  try {
    const data = createData<Record<string, Mutation<unknown, unknown>>, string>({
      request: async () => ('invalidate' in test.mutation ? undefined : test.mutation.response),
      operations: test.operations,
      plan: test.plan,
    });
    // Only an idle query has the default `queryFn`; none is on screen, so none may be fetched.
    let idleRequests = 0;
    const real = new QueryClient({
      mutationCache: data.mutationCache,
      defaultOptions: { queries: { queryFn: () => ++idleRequests } },
    });
    const sent = new Map<string, { signal: AbortSignal; answer: (marker: string) => void }[]>();
    for (const { hash, key, data: response } of cached) {
      if (response !== undefined) real.setQueryData(key, response);
      const flight = entries.get(hash)?.[2];
      if (!flight) continue;
      const requests: { signal: AbortSignal; answer: (marker: string) => void }[] = [];
      sent.set(hash, requests);
      const options = {
        queryKey: key,
        queryFn: ({ signal }: { signal: AbortSignal }) =>
          new Promise<unknown>((answer) => requests.push({ signal, answer })),
      };
      if (flight.onScreen) new QueryObserver(real, options).subscribe(() => {});
      else real.fetchQuery(options).catch(() => {});
    }
    if ('invalidate' in test.mutation) {
      data.invalidate(real, test.mutation.invalidate);
    } else {
      const { key, input, response } = test.mutation;
      const operation = key?.[0];
      const mutationFn =
        typeof operation === 'string' && Object.hasOwn(data.api, operation)
          ? data.api[operation]?.mutationFn
          : async () => response;
      await real.getMutationCache().build(real, { mutationKey: key, mutationFn }).execute(input);
    }
    // An aborted request answers all the same: its answer must not be cached.
    const aborted = new Map(
      Array.from(sent, ([hash, requests]) => [hash, requests.map(({ signal }) => signal.aborted)]),
    );
    for (const requests of sent.values())
      requests.forEach(({ answer }, at) => answer(at ? 'after' : 'before'));
    if (sent.size > 0) await new Promise((resolve) => setImmediate(resolve));
    const all = real.getQueryCache().getAll();
    const quiet = all.filter((query) => !sent.has(query.queryHash));
    const hashes = (found: typeof all) => found.map((query) => query.queryHash).sort();
    const actual = {
      stale: hashes(quiet.filter((query) => query.state.isInvalidated)),
      // Every idle query starts with data, so only a reset leaves one without any.
      reset: hashes(quiet.filter((query) => query.state.data === undefined)),
      idleRequests,
      flights: Array.from(entries.keys(), (hash) => {
        const data = all.find((query) => query.queryHash === hash)?.state.data;
        const requests = aborted.get(hash)?.map((one) => (one ? 'aborted' : 'open'));
        return requests ? [hash, ...requests, data ?? 'none'] : [];
      }),
    };
    if (JSON.stringify(actual) !== JSON.stringify(expected)) {
      return {
        ...result,
        problem: `left ${JSON.stringify(actual)}, expected ${JSON.stringify(expected)}`,
      };
    }
    return result;
  } catch (error) {
    return { ...result, problem: `threw ${String(error)}` };
  }
}

/** Smaller cases: one cache entry, query, mutation or object fewer. */
function smaller(test: Case): Case[] {
  const without = <T>(map: Record<string, T>, cut: string) =>
    Object.fromEntries(Object.entries(map).filter(([key]) => key !== cut));
  const { cache, plan } = test;
  return [
    ...cache.map((entry) => ({ ...test, cache: cache.filter((other) => other !== entry) })),
    ...Object.keys(plan.queries).map((cut) => ({
      ...test,
      plan: { ...plan, queries: without(plan.queries, cut) },
    })),
    ...Object.keys(plan.mutations).map((cut) => ({
      ...test,
      plan: { ...plan, mutations: without(plan.mutations, cut) },
    })),
    ...Object.keys(plan.objects).map((cut) => ({
      ...test,
      plan: { ...plan, objects: without(plan.objects, cut) },
    })),
  ];
}

async function shrink(test: Case): Promise<Case> {
  for (const candidate of smaller(test)) {
    if ((await check(candidate)).problem) return shrink(candidate);
  }
  return test;
}

it(`resets and invalidates exactly what the plan and the three rules say over ${CASES} random cases, and never throws`, async () => {
  const started = performance.now();
  let first: Case | undefined;
  let failures = 0;
  const reached = { ruleOne: 0, ruleTwo: 0, ruleThree: 0, unanswered: 0, reset: 0 };
  for (let seed = FIRST_SEED; seed < FIRST_SEED + CASES; seed++) {
    const test = generate(seed);
    const { problem, ...counts } = await check(test);
    if (problem) {
      failures++;
      first ??= test;
    }
    for (const rule of ['ruleOne', 'ruleTwo', 'ruleThree', 'unanswered', 'reset'] as const) {
      if (counts[rule] > 0) reached[rule]++;
    }
  }
  if (first) {
    const smallest = await shrink(first);
    console.error(
      `${failures} of ${CASES} cases failed. First seed: ${first.seed}. Smallest case:\n` +
        `${JSON.stringify(smallest, null, 2)}\n${(await check(smallest)).problem}`,
    );
  }
  const took = Math.round(performance.now() - started);
  console.log(`${CASES} cases in ${took} ms; cases that decide a query by each rule:`, reached);
  expect(failures).toBe(0);
  // A generator that seldom reaches a rule would pass a run time that breaks it.
  // A first load that no other rule decides is rarer.
  for (const [rule, cases] of Object.entries(reached))
    expect(cases / CASES, rule).toBeGreaterThan(rule === 'unanswered' ? 0.02 : 0.05);
});
