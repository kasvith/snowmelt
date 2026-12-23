import { execFile } from 'node:child_process';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, sep } from 'node:path';
import { promisify } from 'node:util';
import { type MutationCache, MutationObserver, QueryClient } from '@tanstack/query-core';
import { describe, expect, it, vi } from 'vitest';
import type { Call, Operations, Plan, Post, Query } from '../runtime/typescript-tanstack/runtime';
import { binary, folder, names, packages, snowmelt, tool, type Name } from './packages';

type Loose = Record<string, ((input?: object) => Query<unknown>) & Partial<Post<object, unknown>>>;
interface Package {
  createData(options: { request: (call: Call) => Promise<unknown> }): {
    api: Loose;
    mutationCache: MutationCache;
  };
  operations: Operations;
  plan: Plan;
}

/** The built package, through its own files: `index.ts` binds `operations.ts` and `plan.ts`. */
async function load(name: Name): Promise<Package> {
  const src = join(folder(name), 'src');
  const [index, operations, plan] = await Promise.all([
    import(join(src, 'index.ts')),
    import(join(src, 'operations.ts')),
    import(join(src, 'plan.ts')),
  ]);
  return { createData: index.createData, operations: operations.operations, plan: plan.plan };
}

function files(at: string): string[] {
  return readdirSync(at, { recursive: true, encoding: 'utf8' })
    .filter((path) => statSync(join(at, path)).isFile())
    .map((path) => path.replaceAll(sep, '/'))
    .sort();
}

describe.each(names)('the %s package', (name) => {
  it('is the eight files build writes, and passes its own check', () => {
    expect(files(folder(name))).toStrictEqual([
      'REPORT.md',
      'package.json',
      'plan.json',
      'src/index.ts',
      'src/operations.ts',
      'src/plan.ts',
      'src/runtime.ts',
      'src/types.ts',
    ]);
    expect(snowmelt('check', name)).toBe('  check    8 files are up to date\n');
  });

  it('has an api entry of the right kind for every operation', async () => {
    const { createData, operations } = await load(name);
    const { api } = createData({ request: async () => null });
    expect(Object.keys(api)).toStrictEqual(Object.keys(operations));
    expect(Object.keys(operations).length).toBeGreaterThan(0);
    for (const [operation, [method]] of Object.entries(operations)) {
      const entry = api[operation];
      if (method === 'GET') {
        expect(typeof entry, operation).toBe('function');
        expect(entry?.mutationFn, operation).toBeUndefined();
      } else {
        expect(typeof entry?.mutationFn, operation).toBe('function');
        expect(typeof entry?.query, operation).toBe(method === 'POST' ? 'function' : 'undefined');
      }
    }
  });

  it('plans every GET as a query and every other operation as a mutation', async () => {
    const { operations, plan } = await load(name);
    const all = Object.entries(operations);
    const gets = all.filter(([, [method]]) => method === 'GET').map(([operation]) => operation);
    const others = all.filter(([, [method]]) => method !== 'GET').map(([operation]) => operation);
    expect(Object.keys(plan.queries).sort()).toStrictEqual(gets.sort());
    expect(Object.keys(plan.mutations).sort()).toStrictEqual(others.sort());
  });

  it('writes the same bytes when built again', () => {
    const again = `${folder(name)}-again`;
    snowmelt('build', name, again);
    expect(files(again)).toStrictEqual(files(folder(name)));
    for (const file of files(again)) {
      expect(readFileSync(join(again, file)), file).toStrictEqual(
        readFileSync(join(folder(name), file)),
      );
    }
  });

  it('exports the plan of plan.json', async () => {
    const { plan } = await load(name);
    const json: unknown = JSON.parse(readFileSync(join(folder(name), 'plan.json'), 'utf8'));
    // As text: `toStrictEqual` compares `.constructor`, which an object or an operation can be named.
    expect(JSON.stringify(plan)).toBe(JSON.stringify(json));
  });
});

/** `input.id`, `input.portfolioIds`, `input.body.items[].walletId`, `response[].accounts[].walletId`. */
function validPlace(place: string): boolean {
  const [root = '', ...fields] = place.split('.');
  const fieldOk = (field: string) => {
    const name = field.endsWith('[]') ? field.slice(0, -2) : field;
    return name.length > 0 && !/[[\]]/.test(name);
  };
  if (fields.length === 0 || !fields.every(fieldOk)) return false;
  if (root === 'response' || root === 'response[]') return true;
  const [first = '', ...rest] = fields;
  const body = first === 'body' || first === 'body[]';
  return root === 'input' && (body ? rest.length > 0 : rest.length === 0 && !first.endsWith('[]'));
}

describe('the plan of the brokerage description', () => {
  type Spec = { paths: Record<string, Record<string, { operationId?: string }>> };
  const [definition = ''] = packages.brokerage;
  const spec = JSON.parse(readFileSync(definition, 'utf8')) as Spec;
  const plan = JSON.parse(readFileSync(join(folder('brokerage'), 'plan.json'), 'utf8')) as Plan;

  it('has every GET as a query and every other operation as a mutation', () => {
    const queries: unknown[] = [];
    const mutations: unknown[] = [];
    for (const item of Object.values(spec.paths)) {
      for (const [method, op] of Object.entries(item)) {
        if (method === 'get') queries.push(op.operationId);
        if (['post', 'put', 'patch', 'delete'].includes(method)) mutations.push(op.operationId);
      }
    }
    expect(queries.length).toBeGreaterThan(0);
    expect(mutations.length).toBeGreaterThan(0);
    expect(Object.keys(plan.queries).sort()).toStrictEqual(queries.sort());
    expect(Object.keys(plan.mutations).sort()).toStrictEqual(mutations.sort());
  });

  it('knows every object and gives every place a valid root', () => {
    const known = (object: string) => object.startsWith('/') || Object.hasOwn(plan.objects, object);
    const check = (operation: string, places: Record<string, readonly string[]> = {}) => {
      for (const [object, at] of Object.entries(places)) {
        expect(known(object), `${operation}: ${object} is not an object`).toBe(true);
        expect(at.length, `${operation}: ${object} has no place`).toBeGreaterThan(0);
        for (const place of at) expect(validPlace(place), `${operation}: ${place}`).toBe(true);
      }
    };
    for (const [name, object] of Object.entries(plan.objects)) {
      expect(name.startsWith('/'), `${name} is a path place in objects`).toBe(false);
      for (const other of [
        ...(object.belongsTo ?? []),
        ...(object.hasMany ?? []),
        ...(object.invalidates ?? []),
      ]) {
        expect(Object.hasOwn(plan.objects, other), `${name}: ${other} is not an object`).toBe(true);
      }
      expect(object.invalidates ?? [], `${name} invalidates itself`).not.toContain(name);
    }
    for (const [name, query] of Object.entries(plan.queries)) {
      check(name, query.ids);
      expect((query.collections ?? []).every(known), `${name} collects an unknown object`).toBe(
        true,
      );
    }
    for (const [name, mutation] of Object.entries(plan.mutations)) {
      check(name, mutation.ids);
      expect(
        (mutation.invalidates ?? []).every(known),
        `${name} invalidates an unknown object`,
      ).toBe(true);
      expect((mutation.resets ?? []).every(known), `${name} resets an unknown object`).toBe(true);
    }
  });

  it('is checked by a place check that refuses bad places', () => {
    const good = [
      'input.id',
      'input.walletIds',
      'input.body.items[].walletId',
      'input.body[].id',
      'response[].accounts[].walletId',
      'response.id',
    ];
    const bad = [
      'id',
      'input',
      'input.a.b',
      'input.a[]',
      'input.body',
      'input.body.[]',
      'path.id',
      'header.x',
      'response..id',
      'response.a[b]',
      'response[][].id',
    ];
    expect(good.filter((place) => !validPlace(place))).toStrictEqual([]);
    expect(bad.filter(validPlace)).toStrictEqual([]);
  });
});

it('fills in every path parameter of every petstore GET', async () => {
  const { createData, operations } = await load('petstore');
  const paths: string[] = [];
  const { api } = createData({
    request: async (call) => {
      paths.push(call.path);
      return null;
    },
  });
  const gets = Object.entries(operations).filter(([, [method]]) => method === 'GET');
  for (const [operation, [, path]] of gets) {
    const input = Object.fromEntries(
      Array.from(path.matchAll(/\{([^}]*)\}/g), ([, key]) => [key, 'x']),
    );
    await api[operation]?.(input).queryFn({});
  }
  expect(paths).toHaveLength(gets.length);
  expect(paths.filter((path) => path.includes('{'))).toStrictEqual([]);
  expect(paths).toContain('/pet/x');
});

describe('the requests of the guide, under the brokerage package', () => {
  type Request = (call: Call) => Promise<unknown>;
  // A path the type checker does not follow: the file imports a package that is built by the tests.
  const guide = (): Promise<{
    fetchRequest(baseUrl: string, token: () => string | null): Request;
    clientRequest(client: Record<string, (...given: unknown[]) => Promise<unknown>>): Request;
  }> => import(join(tool, 'e2e/request.ts'));
  const run = async (request: Request) => {
    const { createData } = await load('brokerage');
    const { api } = createData({ request });
    const wallet = await api.getWallet!({ id: 'w 1', from: ['a', 'b'] }).queryFn({});
    const deposit = await api.depositToWallet!.mutationFn!({ id: 'w1', body: { amount: 10 } });
    return [wallet, deposit];
  };

  it('fetch: the URL, the JSON body, the token, and an error when the answer is not 2xx', async () => {
    const sent: [string, RequestInit][] = [];
    let status = 200;
    vi.stubGlobal('fetch', async (url: URL, init: RequestInit) => {
      sent.push([String(url), init]);
      return new Response(JSON.stringify({ id: 'w1' }), { status });
    });
    try {
      const { fetchRequest } = await guide();
      const request = fetchRequest('https://example.test', () => 'secret');
      expect(await run(request)).toStrictEqual([{ id: 'w1' }, { id: 'w1' }]);
      expect(sent).toStrictEqual([
        [
          'https://example.test/api/wallets/w%201?from=a&from=b',
          { method: 'GET', headers: { authorization: 'Bearer secret' }, body: null, signal: null },
        ],
        [
          'https://example.test/api/wallets/w1/deposit',
          {
            method: 'POST',
            headers: { 'content-type': 'application/json', authorization: 'Bearer secret' },
            body: '{"amount":10}',
            signal: null,
          },
        ],
      ]);
      status = 500;
      await expect(run(request)).rejects.toThrow('GET /api/wallets/w%201: 500');
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('an existing client: the config for a GET, the body then the config for the rest', async () => {
    const sent: unknown[][] = [];
    const method =
      (name: string) =>
      async (...given: unknown[]) => {
        sent.push([name, ...given]);
        return name;
      };
    const { clientRequest } = await guide();
    const request = clientRequest({
      getWallet: method('getWallet'),
      depositToWallet: method('depositToWallet'),
    });
    expect(await run(request)).toStrictEqual(['getWallet', 'depositToWallet']);
    expect(sent).toStrictEqual([
      ['getWallet', { params: { id: 'w 1' }, queries: { from: ['a', 'b'] }, signal: undefined }],
      [
        'depositToWallet',
        { amount: 10 },
        { params: { id: 'w1' }, queries: undefined, signal: undefined },
      ],
    ]);
    await expect(clientRequest({})({ operation: 'x', method: 'GET', path: '/x' })).rejects.toThrow(
      'the client has no x',
    );
  });
});

describe('the deposit check, through the package built from the brokerage description', () => {
  it('refreshes the deposited wallet, its portfolio, every merge and collections of wallets, and nothing else', async () => {
    const calls: Call[] = [];
    const { createData } = await load('brokerage');
    const { api, mutationCache } = createData({
      request: async (call) => {
        calls.push(call);
        return call.operation === 'depositToWallet' ? { id: 'w1', portfolioId: 'p1' } : {};
      },
    });
    const client = new QueryClient({ mutationCache });
    const seed = (operation: string, input: object, response: unknown) =>
      client.setQueryData(api[operation]!(input).queryKey, response);
    seed('getWallet', { id: 'w1' }, { id: 'w1', portfolioId: 'p1' });
    seed('getWallet', { id: 'w2' }, { id: 'w2', portfolioId: 'p1' });
    seed('getWallet', { id: 'w3' }, { id: 'w3', portfolioId: 'p2' });
    seed('listWalletTransactions', { id: 'w2' }, []);
    seed('listWallets', {}, [{ id: 'w1' }, { id: 'w2' }, { id: 'w3' }]);
    seed('getPortfolio', { id: 'p1' }, { id: 'p1' });
    seed('getPortfolioAnalytics', { id: 'p1' }, {});
    seed('getPortfolioAnalytics', { id: 'p2' }, {});
    seed('listPortfolioTransactions', { id: 'p2' }, { items: [{ walletId: 'w1' }] });
    seed('getMergedPortfolioAnalytics', { id: 'm1' }, {});
    seed('listWatchlists', {}, []);

    const deposit = api.depositToWallet as Post<object, unknown>;
    await new MutationObserver(client, deposit).mutate({ id: 'w1', body: { amount: 10 } });

    expect(calls).toStrictEqual([
      {
        operation: 'depositToWallet',
        method: 'POST',
        path: '/api/wallets/w1/deposit',
        params: { id: 'w1' },
        body: { amount: 10 },
      },
    ]);
    /** `getWallet w1` for each cached query that is stale, or that stays. */
    const queries = (stale: boolean) =>
      client
        .getQueryCache()
        .getAll()
        .filter((query) => query.state.isInvalidated === stale)
        .map(({ queryKey: [operation, input] }) =>
          [operation, ...Object.values(input as object)].join(' '),
        )
        .sort();
    expect(queries(true)).toStrictEqual([
      'getMergedPortfolioAnalytics m1',
      'getPortfolio p1',
      'getPortfolioAnalytics p1',
      'getWallet w1',
      'listPortfolioTransactions p2',
      'listWallets',
    ]);
    expect(queries(false)).toStrictEqual([
      'getPortfolioAnalytics p2',
      'getWallet w2',
      'getWallet w3',
      'listWalletTransactions w2',
      'listWatchlists',
    ]);
  });
});

/** What `snowmelt explain` prints for a mutation: each query it joins, `all`, `by id` or `reset`. */
async function explained(name: Name, mutation: string): Promise<Map<string, string>> {
  const [definition = '', ...rest] = packages[name];
  const { stdout } = await promisify(execFile)(binary, ['explain', definition, mutation, ...rest]);
  const kinds = new Map<string, string>();
  for (const line of stdout.split('\n')) {
    const [, kind = '', query = ''] = /^ {2}(by id|all|reset) +(\S+)/.exec(line) ?? [];
    if (query) kinds.set(query, kind);
  }
  return kinds;
}

/** `{ input, response }` with `id` at every place; a list is left out, `pick` reads through both. */
function filled(places: Record<string, readonly string[]>, id: string): Record<string, unknown> {
  const from: Record<string, unknown> = {};
  for (const place of Object.values(places).flat()) {
    const steps = place.replaceAll('[]', '').split('.');
    const last = steps.pop() ?? '';
    let at = from;
    for (const step of steps) {
      const next = at[step];
      at = typeof next === 'object' && next !== null ? (next as typeof at) : (at[step] = {});
    }
    at[last] = id;
  }
  return from;
}

/** Whether the instance whose ids match the mutation is stale, then the one whose ids differ. A
 * reset query that is not on screen has no data. */
const expected: Record<string, string> = {
  all: 'true true',
  'by id': 'true false',
  reset: 'reset reset',
  none: 'false false',
};

describe.each(names)('the run time of the %s package', (name) => {
  it('refreshes after each mutation exactly the queries explain names, all, by id or reset', async () => {
    const { createData, plan } = await load(name);
    const mutations = Object.keys(plan.mutations);
    const said: Map<string, string>[] = [];
    // Eight at a time: one process per mutation.
    for (let at = 0; at < mutations.length; at += 8) {
      said.push(...(await Promise.all(mutations.slice(at, at + 8).map((m) => explained(name, m)))));
    }
    const wrong: string[] = [];
    for (const [n, mutation] of mutations.entries()) {
      const given = filled(plan.mutations[mutation]?.ids ?? {}, 'm');
      const { api, mutationCache } = createData({ request: async () => given.response });
      const client = new QueryClient({ mutationCache });
      const keys = new Map<string, readonly unknown[]>();
      for (const [query, facts] of Object.entries(plan.queries)) {
        for (const id of ['m', 'd']) {
          const shown = filled(facts.ids ?? {}, id);
          const key = api[query]!({ ...(shown.input as object), instance: id }).queryKey;
          client.setQueryData(key, shown.response ?? null);
          keys.set(`${query} ${id}`, key);
        }
      }
      await new MutationObserver(client, api[mutation] as Post<object, unknown>).mutate(
        given.input ?? {},
      );
      const stale = (key: string) => {
        const queryKey = keys.get(key) ?? [];
        const state = client.getQueryCache().find({ queryKey, exact: true })?.state;
        return state?.data === undefined ? 'reset' : state.isInvalidated;
      };
      const removes = Object.keys(plan.mutations[mutation]?.removes ?? {});
      for (const [query, facts] of Object.entries(plan.queries)) {
        const kind = said[n]?.get(query) ?? 'none';
        const found = `${stale(`${query} m`)} ${stale(`${query} d`)}`;
        // A query that asks for the removed object by its id leaves the cache, which reads as a
        // reset here; one the mutation does not join is kept.
        const gone =
          kind !== 'none' &&
          removes.some((object) => facts.ids?.[object]?.some((place) => place.startsWith('input')));
        const [, other = ''] = (expected[kind] ?? '').split(' ');
        if (found !== (gone ? `reset ${other}` : expected[kind])) {
          wrong.push(
            `${mutation} → ${query}: explain says ${kind}; stale, matching and not: ${found}`,
          );
        }
      }
    }
    expect(wrong.slice(0, 20)).toStrictEqual([]);
    expect(said.some((kinds) => kinds.size > 0)).toBe(true);
  }, 120_000);
});
