import {
  MutationCache,
  type DataTag,
  type MutationFunctionContext,
  type QueryClient,
  type QueryFilters,
} from '@tanstack/query-core';

export type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';
/** One call to the server. `path` is filled in and encoded; `params` holds the same ids as given,
 * for a client that fills in the path itself. */
export interface Call {
  operation: string;
  method: Method;
  path: string;
  params?: Record<string, unknown>;
  query?: Record<string, unknown>;
  body?: unknown;
  signal?: AbortSignal;
}
export type Request = (call: Call) => Promise<unknown>;
export type Operations = Record<string, readonly [method: Method, path: string]>;
type Objects = readonly string[];
type Places = Record<string, readonly string[]>;
export interface Plan {
  version: 4;
  objects: Record<string, { belongsTo?: Objects; hasMany?: Objects; invalidates?: Objects }>;
  queries: Record<
    string,
    {
      ids?: Places;
      collections?: Objects;
      /** Object → the own ids of its copies in the answer: a removed object leaves these. */
      copies?: Places;
      /** Named record → the own ids of its copies in the answer: a written record replaces these. */
      records?: Places;
    }
  >;
  mutations: Record<
    string,
    {
      ids?: Places;
      invalidates?: Objects;
      resets?: Objects;
      /** Queries it leaves as they are. */
      keeps?: Objects;
      /** Named record → the own ids of the copies its answer holds. */
      writes?: Places;
      /** Object → where the id of the one it deletes is. */
      removes?: Places;
      /** Its queries are stale when it fails too. */
      settled?: true;
    }
  >;
}
/** TanStack Query options: a caller spreads them and overrides any. The key carries the type of
 * the data, as `queryOptions()` tags it, so `getQueryData` and `setQueryData` know it. */
export interface Query<Data> {
  queryKey: DataTag<readonly [operation: string, input: Record<string, unknown>], Data, Error>;
  queryFn: (context: { signal?: AbortSignal }) => Promise<Data>;
}
export interface Mutation<Input, Data> {
  mutationKey: readonly [operation: string];
  mutationFn: (input: Input) => Promise<Data>;
}
/** A POST can also be run as a query: a search with a body. */
export interface Post<Input, Data> extends Mutation<Input, Data> {
  query(input: Input): Query<Data>;
}

// A name never spans a `/` or a brace: the compiler types `{id}` alone in `/{/a/{id}`.
const PARAMETER = /\{([^/{}]*)\}/g;

/** What is at `place`, through lists at any depth. */
function walk(from: unknown, place: string): unknown[] {
  let found: unknown[] = [from];
  for (const part of place.split('.')) {
    const key = part.replace('[]', '');
    found = found.flatMap((one) =>
      typeof one === 'object' && one !== null ? [Reflect.get(one, key)].flat(Infinity) : [],
    );
  }
  return found;
}

/** The ids at `place` as strings; only strings and numbers are ids. */
function pick(from: unknown, place: string): string[] {
  return walk(from, place)
    .filter((id) => typeof id === 'string' || typeof id === 'number')
    .map(String);
}

/** `from` with each object at `parts` put through `change`. `undefined` takes a row out of its
 * list and leaves an object outside a list as it is. Nothing changed returns `from` itself. */
function patch(from: unknown, parts: string[], change: (copy: unknown) => unknown): unknown {
  const [part, ...rest] = parts;
  if (part === undefined) return change(from);
  if (typeof from !== 'object' || from === null) return from;
  const key = part.replace('[]', '');
  const value: unknown = Reflect.get(from, key);
  let next: unknown;
  if (Array.isArray(value)) {
    const rows = value.flatMap((row) => {
      const changed = patch(row, rest, change);
      return changed === undefined ? [] : [changed];
    });
    const same = rows.length === value.length && rows.every((row, at) => row === value[at]);
    next = same ? value : rows;
  } else next = patch(value, rest, change) ?? value;
  return next === value ? from : { ...from, [key]: next };
}

/** The caller's input without its `undefined` fields: a query's key, and the root of `input.` places. */
function defined(input: unknown): Record<string, unknown> {
  return Object.fromEntries(Object.entries(input ?? {}).filter(([, value]) => value !== undefined));
}

function add(index: Map<string, string[]>, object: string, query: string) {
  const queries = index.get(object);
  if (queries) queries.push(query);
  else index.set(object, [query]);
}

export function createData<Api, ObjectName extends string>({
  request,
  operations,
  plan,
}: {
  request: Request;
  operations: Operations;
  plan: Plan;
}): {
  api: Api;
  mutationCache: MutationCache;
  invalidate(
    client: QueryClient,
    objects: Partial<Record<ObjectName, readonly (string | number)[]>>,
  ): void;
} {
  const api: Record<string, unknown> = {};
  for (const [operation, [method, path]] of Object.entries(operations)) {
    const names = new Set(Array.from(path.matchAll(PARAMETER), ([, name]) => name));
    const pieces = path.split(PARAMETER);
    // Only the request knows which field of the input goes in the path, the query or the body.
    const call = (input: Record<string, unknown>): Call => {
      const params = Object.entries(input).filter(([key]) => names.has(key));
      const query = Object.entries(input).filter(([key]) => !names.has(key) && key !== 'body');
      return {
        operation,
        method,
        path: pieces
          .map((piece, at) => (at % 2 ? encodeURIComponent(String(input[piece])) : piece))
          .join(''),
        ...(params.length > 0 ? { params: Object.fromEntries(params) } : {}),
        ...(query.length > 0 ? { query: Object.fromEntries(query) } : {}),
        ...('body' in input ? { body: input.body } : {}),
      };
    };
    const query = (input?: unknown) => {
      const key = defined(input);
      return {
        queryKey: [operation, key],
        // Without a signal the key is left out: `exactOptionalPropertyTypes` refuses `undefined`.
        queryFn: ({ signal }: { signal?: AbortSignal }) =>
          request(signal ? { ...call(key), signal } : call(key)),
      };
    };
    const mutation = {
      mutationKey: [operation],
      mutationFn: (input: unknown) => request(call(defined(input))),
    };
    // A POST is a query where the plan has it as one: the conventions declared it.
    if (method === 'GET' || Object.hasOwn(plan.queries, operation)) api[operation] = query;
    else if (method === 'POST') api[operation] = { ...mutation, query };
    else api[operation] = mutation;
  }

  const queries = new Map<unknown, Map<string, Objects>>();
  const collectedBy = new Map<string, string[]>();
  const identifiedBy = new Map<string, string[]>();
  for (const [query, facts] of Object.entries(plan.queries)) {
    const places = new Map(Object.entries(facts.ids ?? {}));
    queries.set(query, places);
    for (const object of facts.collections ?? []) add(collectedBy, object, query);
    for (const object of places.keys()) add(identifiedBy, object, query);
  }
  /** Rule 1: the queries that are stale whatever their ids. */
  const whole = (named: Objects, invalidates: Objects) =>
    new Set<unknown>([
      ...[...named, ...invalidates].flatMap((object) => collectedBy.get(object) ?? []),
      ...invalidates.flatMap((object) => identifiedBy.get(object) ?? []),
    ]);
  const mutations = new Map<
    unknown,
    {
      ids: [string, Objects][];
      whole: Set<unknown>;
      reset: Set<unknown>;
      /** Not refreshed: what it resets, and what the plan says it keeps. */
      left: Set<unknown>;
      writes: [string, Objects][];
      removes: [string, Objects][];
      settled: boolean;
    }
  >();
  for (const [mutation, facts] of Object.entries(plan.mutations)) {
    const ids = Object.entries(facts.ids ?? {});
    const reset = whole([], facts.resets ?? []);
    for (const query of facts.keeps ?? []) reset.delete(query);
    mutations.set(mutation, {
      ids,
      writes: Object.entries(facts.writes ?? {}),
      removes: Object.entries(facts.removes ?? {}),
      settled: facts.settled ?? false,
      whole: whole(Object.keys(facts.ids ?? {}), facts.invalidates ?? []),
      reset,
      left: new Set([...reset, ...(facts.keeps ?? [])]),
    });
  }
  const invalidatesOf = new Map(
    Object.entries(plan.objects).map(([object, facts]) => [object, facts.invalidates ?? []]),
  );

  /** Rules 2 and 3: a query outside `stale` is stale only when an id it shows is one of `ids`.
   * A query in `left` is left out: its reset fetches it, or the plan says the mutation keeps it. */
  function refresh(
    client: QueryClient,
    stale: Set<unknown>,
    ids: [string, Set<string>][],
    left?: Set<unknown>,
  ) {
    const affected: NonNullable<QueryFilters['predicate']> = ({
      queryKey: [operation, input],
      state,
    }) => {
      if (left?.has(operation)) return false;
      if (stale.has(operation)) return true;
      const places = queries.get(operation);
      if (!places) return false;
      const from = { input, response: state.data };
      // The ids in the answer of a first load are not known yet: any of them may be wanted.
      const unanswered = state.fetchStatus === 'fetching' && state.data === undefined;
      return ids.some(([object, wanted]) =>
        places
          .get(object)
          ?.some((place) =>
            unanswered && place.startsWith('response')
              ? wanted.size > 0
              : pick(from, place).some((id) => wanted.has(id)),
          ),
      );
    };
    // A fetch in flight may answer from before the change. The silent cancel lets its caller wait
    // for the next fetch; `invalidateQueries` starts one only for a query on screen.
    const fetching = client
      .getQueryCache()
      .findAll({ predicate: affected, fetchStatus: 'fetching' });
    for (const query of fetching) void query.cancel({ silent: true });
    // Not awaited: a sheet closes on success while its queries refetch behind it.
    void client.invalidateQueries({ predicate: affected });
    for (const query of fetching) query.fetch().catch(() => {});
  }

  /** Shows what the mutation's answer already tells, before any query is fetched again: the
   * object it answers with replaces its copies, and what it deleted leaves the cache. */
  function show(
    client: QueryClient,
    written: [string, unknown[]][],
    removed: [string, Set<string>][],
    left: Set<unknown>,
  ) {
    for (const query of client.getQueryCache().getAll()) {
      const [operation, input] = query.queryKey;
      // `hasOwn`: an operation may be named `constructor`.
      // A query the mutation resets or keeps is not touched.
      if (!Object.hasOwn(plan.queries, String(operation)) || left.has(operation)) continue;
      const facts = plan.queries[String(operation)];
      if (!facts) continue;
      // A query that asks for a deleted object by id has nothing left to fetch. Only `input`
      // places can match: the answer is not given to `pick`.
      const gone = removed.some(([object, ids]) =>
        facts.ids?.[object]?.some((place) => pick({ input }, place).some((id) => ids.has(id))),
      );
      if (gone) {
        client.removeQueries({ queryKey: query.queryKey, exact: true });
        continue;
      }
      if (query.state.data === undefined) continue;
      const before = { response: query.state.data };
      let after: unknown = before;
      const each = (
        places: Objects | undefined,
        change: (copy: unknown, id: string, field: string) => unknown,
      ) => {
        for (const place of places ?? []) {
          const parts = place.split('.');
          const field = parts.pop() ?? '';
          after = patch(after, parts, (copy) => change(copy, pick(copy, field)[0] ?? '', field));
        }
      };
      for (const [object, ids] of removed)
        each(facts.copies?.[object], (copy, id) => (ids.has(id) ? undefined : copy));
      for (const [record, answers] of written)
        each(
          facts.records?.[record],
          (copy, id, field) => answers.find((answer) => pick(answer, field)[0] === id) ?? copy,
        );
      if (after !== before)
        client.setQueryData(query.queryKey, Reflect.get(Object(after), 'response'));
    }
  }

  const settle = (
    response: unknown,
    input: unknown,
    { client, mutationKey, meta }: MutationFunctionContext,
    failed: boolean,
  ) => {
    // A screen that keeps its own cache for one mutation opts out with `meta: { snowmelt: false }`.
    if (meta?.snowmelt === false) return;
    const mutation = mutations.get(mutationKey?.[0]);
    if (!mutation || (failed && !mutation.settled)) return;
    const from = { input, response };
    const ids = mutation.ids.map(([object, places]): [string, Set<string>] => [
      object,
      new Set(places.flatMap((place) => pick(from, place))),
    ]);
    // The mutation replaced this data: a reset drops it, where `refresh` shows it until the
    // next answer.
    void client.resetQueries({
      predicate: ({ queryKey: [query] }) => mutation.reset.has(query),
    });
    if (!failed)
      show(
        client,
        mutation.writes.map(([record, places]) => [
          record,
          // The copy is what holds the id: the place without its last part.
          places.flatMap((place) => walk(from, place.slice(0, place.lastIndexOf('.')))),
        ]),
        mutation.removes.map(([object, places]): [string, Set<string>] => [
          object,
          new Set(places.flatMap((place) => pick(from, place))),
        ]),
        mutation.left,
      );
    refresh(client, mutation.whole, ids, mutation.left);
  };
  const mutationCache = new MutationCache({
    // Holes skip two arguments: a named unused one fails `noUnusedParameters`.
    onSuccess: (...[response, input, , , context]) => settle(response, input, context, false),
    onError: (...[, input, , , context]) => settle(undefined, input, context, true),
  });

  return {
    api: api as Api,
    mutationCache,
    invalidate: (client, objects: Partial<Record<string, readonly (string | number)[]>>) => {
      const named = Object.keys(objects);
      // Without it, an object named with ids that another named object invalidates goes stale at every id.
      const invalidates = named
        .flatMap((object) => invalidatesOf.get(object) ?? [])
        .filter((object) => !named.includes(object));
      const ids = Object.entries(objects).map(([object, given]): [string, Set<string>] => [
        object,
        new Set(given?.map(String)),
      ]);
      refresh(client, whole(named, invalidates), ids);
    },
  };
}
