import { join } from 'node:path';
import { MutationObserver, QueryClient, QueryObserver } from '@tanstack/query-core';
import { describe, expect, it } from 'vitest';
import { folder } from '../../e2e/packages';
import {
  createData,
  type Call,
  type Operations,
  type Plan,
  type Post,
  type Query,
} from './runtime';

type Loose = Record<string, ((input?: object) => Query<unknown>) & Post<object, unknown>>;

const operations: Operations = {
  getWallet: ['GET', '/api/wallets/{id}'],
  listWallets: ['GET', '/api/wallets'],
  listWalletTransactions: ['GET', '/api/wallets/{id}/transactions'],
  getPortfolio: ['GET', '/api/portfolios/{id}'],
  getPortfolioAnalytics: ['GET', '/api/portfolios/{id}/analytics'],
  listPortfolioTransactions: ['GET', '/api/portfolios/{id}/transactions'],
  getMergedPortfolioAnalytics: ['GET', '/api/merged-portfolios/{id}/analytics'],
  listWatchlists: ['GET', '/api/watchlists'],
  createWallet: ['POST', '/api/wallets'],
  depositToWallet: ['POST', '/api/wallets/{id}/deposit'],
  deleteWallet: ['DELETE', '/api/wallets/{id}'],
  updateWalletTransaction: ['PUT', '/api/wallets/{walletId}/transactions/{transactionId}'],
};

/** The facts the plan of `tests/fixtures/brokerage.json` has for these operations. */
const brokeragePlan: Plan = {
  version: 4,
  objects: {
    mergedPortfolio: { hasMany: ['portfolio', 'wallet'] },
    portfolio: { hasMany: ['position'], invalidates: ['mergedPortfolio'] },
    wallet: {
      belongsTo: ['portfolio'],
      hasMany: ['transaction'],
      invalidates: ['mergedPortfolio', 'portfolio'],
    },
    watchlist: { hasMany: ['item'] },
  },
  queries: {
    getWallet: { ids: { '/wallets/{}': ['input.id'], wallet: ['input.id', 'response.id'] } },
    listWallets: { collections: ['/wallets', 'wallet'], ids: { wallet: ['response[].id'] } },
    listWalletTransactions: {
      collections: ['transaction'],
      ids: {
        '/wallets/{}': ['input.id'],
        transaction: ['response.data[].transactionId'],
        wallet: ['input.id', 'response.data[].walletId'],
      },
    },
    getPortfolio: {
      ids: { '/portfolios/{}': ['input.id'], portfolio: ['input.id', 'response.id'] },
    },
    getPortfolioAnalytics: {
      ids: {
        '/portfolios/{}': ['input.id'],
        portfolio: ['input.id', 'input.portfolioIds'],
        position: ['input.positionIds'],
      },
    },
    listPortfolioTransactions: {
      collections: ['transaction'],
      ids: {
        '/portfolios/{}': ['input.id'],
        portfolio: [
          'input.id',
          'response.items[].portfolioId',
          'response.items[].sourcePortfolioId',
        ],
        position: ['input.positionId', 'response.items[].positionId'],
        transaction: ['response.items[].transactionId'],
        wallet: ['response.items[].walletId'],
      },
    },
    getMergedPortfolioAnalytics: {
      ids: { '/merged-portfolios/{}': ['input.id'], mergedPortfolio: ['input.id'] },
    },
    listWatchlists: {
      collections: ['/watchlists', 'watchlist'],
      ids: { watchlist: ['response[].id', 'response[].items[].watchlistId'] },
    },
  },
  mutations: {
    createWallet: {
      ids: {
        portfolio: ['input.body.portfolioId', 'response.portfolioId'],
        wallet: ['response.id'],
      },
      invalidates: ['/wallets', 'mergedPortfolio'],
    },
    depositToWallet: {
      ids: {
        '/wallets/{}': ['input.id'],
        portfolio: ['response.portfolioId'],
        wallet: ['input.id', 'response.id'],
      },
      invalidates: ['mergedPortfolio'],
    },
  },
};

function setup(responses: Record<string, unknown> = {}) {
  const calls: Call[] = [];
  const request = async (call: Call) => {
    calls.push(call);
    const response = responses[call.operation] ?? {};
    if (response instanceof Error) throw response;
    return response;
  };
  const data = createData<Loose, string>({ request, operations, plan: brokeragePlan });
  const client = new QueryClient({ mutationCache: data.mutationCache });
  const seed = (operation: string, input: object, response: unknown = {}) =>
    client.setQueryData(data.api[operation](input).queryKey, response);
  const mutate = (operation: string, input: object) =>
    new MutationObserver(client, data.api[operation]).mutate(input);
  /** `getWallet w1` for every cached query: invalidated ones, or the rest. */
  const keys = (invalidated: boolean) =>
    client
      .getQueryCache()
      .getAll()
      .filter((query) => query.state.isInvalidated === invalidated)
      .map(({ queryKey: [operation, input] }) => {
        const path = operations[String(operation)]?.[1] ?? '';
        const names = Array.from(path.matchAll(/\{([^}]*)\}/g), ([, name]) => name);
        return [operation, ...names.map((name) => Reflect.get(Object(input), name))].join(' ');
      })
      .sort();
  return { ...data, client, calls, seed, mutate, stale: () => keys(true), kept: () => keys(false) };
}

it('has the operations and the facts the compiler gives the brokerage fixture', async () => {
  const src = join(folder('brokerage'), 'src');
  const [built, { plan }] = await Promise.all([
    import(join(src, 'operations.ts')),
    import(join(src, 'plan.ts')),
  ]);
  expect(built.operations).toMatchObject(operations);
  for (const kind of ['objects', 'queries', 'mutations'] as const)
    for (const [name, facts] of Object.entries(brokeragePlan[kind])) {
      // The plan of these tests refreshes only; what an answer shows at once is in
      // `effects.test.ts`.
      const refresh = Object.fromEntries(
        Object.entries(plan[kind][name]).filter(
          ([fact]) => !['copies', 'records', 'writes', 'removes'].includes(fact),
        ),
      );
      expect(refresh, name).toStrictEqual(facts);
    }
});

describe('the deposit check', () => {
  it('refreshes the deposited wallet, its portfolio, every merge and collections of wallets, and nothing else', async () => {
    const run = setup({ depositToWallet: { id: 'w1', portfolioId: 'p1' } });
    run.seed('getWallet', { id: 'w1' }, { id: 'w1', portfolioId: 'p1' });
    run.seed('getWallet', { id: 'w2' }, { id: 'w2', portfolioId: 'p1' });
    run.seed('listWalletTransactions', { id: 'w2' }, []);
    run.seed('getWallet', { id: 'w3' }, { id: 'w3', portfolioId: 'p2' });
    run.seed('listWallets', {}, [{ id: 'w1' }, { id: 'w2' }, { id: 'w3' }]);
    run.seed('getPortfolio', { id: 'p1' }, { id: 'p1' });
    run.seed('getPortfolioAnalytics', { id: 'p1' });
    run.seed('getPortfolioAnalytics', { id: 'p2' });
    run.seed('listPortfolioTransactions', { id: 'p2' }, { items: [{ walletId: 'w1' }] });
    run.seed('getMergedPortfolioAnalytics', { id: 'm1' });
    run.seed('listWatchlists', {}, []);

    await run.mutate('depositToWallet', { id: 'w1', body: { amount: 10 } });

    expect(run.calls).toStrictEqual([
      {
        operation: 'depositToWallet',
        method: 'POST',
        path: '/api/wallets/w1/deposit',
        params: { id: 'w1' },
        body: { amount: 10 },
      },
    ]);
    expect(run.stale()).toStrictEqual([
      'getMergedPortfolioAnalytics m1',
      'getPortfolio p1',
      'getPortfolioAnalytics p1',
      'getWallet w1',
      'listPortfolioTransactions p2',
      'listWallets',
    ]);
    expect(run.kept()).toStrictEqual([
      'getPortfolioAnalytics p2',
      'getWallet w2',
      'getWallet w3',
      'listWalletTransactions w2',
      'listWatchlists',
    ]);
  });
});

describe('a query', () => {
  it('is keyed [operation, input] with the input as the caller wrote it', () => {
    const { api } = setup();
    expect(api.getWallet({ id: 'w1' }).queryKey).toStrictEqual(['getWallet', { id: 'w1' }]);
    expect(api.listWallets().queryKey).toStrictEqual(['listWallets', {}]);
    expect(api.listWallets({ currency: 'EUR' }).queryKey).toStrictEqual([
      'listWallets',
      { currency: 'EUR' },
    ]);
    expect(api.createWallet.query({ body: { name: 'cash' } }).queryKey).toStrictEqual([
      'createWallet',
      { body: { name: 'cash' } },
    ]);
  });

  it('has [operation] as the prefix of every instance', () => {
    const { client, seed } = setup();
    seed('getWallet', { id: 'w1' });
    seed('getWallet', { id: 'w2', expand: true });
    seed('listWallets', {});
    seed('listWallets', { currency: 'EUR' });
    const found = client.getQueryCache().findAll({ queryKey: ['getWallet'] });
    expect(found.map((query) => query.queryKey[1])).toStrictEqual([
      { id: 'w1' },
      { id: 'w2', expand: true },
    ]);
    expect(client.getQueryCache().findAll({ queryKey: ['listWallets'] })).toHaveLength(2);
  });

  it('passes the signal TanStack gives it to request', async () => {
    const signals: (AbortSignal | undefined)[] = [];
    const { api } = createData<Loose, string>({
      request: (call) => {
        signals.push(call.signal);
        return new Promise(() => {});
      },
      operations,
      plan: brokeragePlan,
    });
    const client = new QueryClient();
    const pending = client.fetchQuery(api.getWallet({ id: 'w1' })).catch(() => 'cancelled');
    await Promise.resolve();
    expect(signals).toHaveLength(1);
    expect(signals[0]).toBeInstanceOf(AbortSignal);
    expect(signals[0]?.aborted).toBe(false);
    await client.cancelQueries();
    expect(await pending).toBe('cancelled');
    expect(signals[0]?.aborted).toBe(true);
  });

  it('is a function for a GET; a POST is a mutation with query; PUT and DELETE are mutations only', async () => {
    const run = setup({ createWallet: [{ id: 'w1' }] });
    expect(typeof run.api.getWallet).toBe('function');
    expect(run.api.createWallet.mutationKey).toStrictEqual(['createWallet']);
    expect(typeof run.api.createWallet.query).toBe('function');
    expect(Object.keys(run.api.deleteWallet).sort()).toStrictEqual(['mutationFn', 'mutationKey']);
    expect(Object.keys(run.api.updateWalletTransaction).sort()).toStrictEqual([
      'mutationFn',
      'mutationKey',
    ]);
    const response = await run.client.fetchQuery(
      run.api.createWallet.query({ dryRun: true, body: { name: 'cash' } }),
    );
    expect(response).toStrictEqual([{ id: 'w1' }]);
    expect(run.calls).toStrictEqual([
      {
        operation: 'createWallet',
        method: 'POST',
        path: '/api/wallets',
        query: { dryRun: true },
        body: { name: 'cash' },
        signal: expect.any(AbortSignal),
      },
    ]);
  });

  it('is a function for a POST too, where the plan has it as a query, and sends its body', async () => {
    const calls: Call[] = [];
    const { api } = createData<Loose, string>({
      request: async (call) => (calls.push(call), [{ id: 'w1' }]),
      operations: { searchWallets: ['POST', '/api/wallets/search'] },
      plan: { version: 4, objects: {}, queries: { searchWallets: {} }, mutations: {} },
    });
    const options = api.searchWallets({ body: { name: 'cash' } });
    expect(options.queryKey).toStrictEqual(['searchWallets', { body: { name: 'cash' } }]);
    expect(await new QueryClient().fetchQuery(options)).toStrictEqual([{ id: 'w1' }]);
    expect(calls).toStrictEqual([
      {
        operation: 'searchWallets',
        method: 'POST',
        path: '/api/wallets/search',
        body: { name: 'cash' },
        signal: expect.any(AbortSignal),
      },
    ]);
  });
});

describe('the flat input', () => {
  it('splits path names into path, body into body and every other key into query', async () => {
    const run = setup();
    await run.mutate('updateWalletTransaction', {
      walletId: 'w1',
      transactionId: 't1',
      force: true,
      body: { amount: 5 },
    });
    expect(run.calls).toStrictEqual([
      {
        operation: 'updateWalletTransaction',
        method: 'PUT',
        path: '/api/wallets/w1/transactions/t1',
        params: { walletId: 'w1', transactionId: 't1' },
        query: { force: true },
        body: { amount: 5 },
      },
    ]);
    expect(run.api.getWallet({ id: 'w1', from: '2026-01-01' }).queryKey).toStrictEqual([
      'getWallet',
      { id: 'w1', from: '2026-01-01' },
    ]);
  });

  it('fills in a name in braces inside a segment, never one that spans a slash', async () => {
    const calls: Call[] = [];
    const { api } = createData<Loose, string>({
      request: async (call) => calls.push(call),
      operations: { file: ['GET', '/{/a/{id}.json'] },
      plan: { version: 4, objects: {}, queries: {}, mutations: {} },
    });
    const query = api.file({ id: 'w1' });
    await query.queryFn({});
    expect(query.queryKey).toStrictEqual(['file', { id: 'w1' }]);
    expect(calls.map((call) => call.path)).toStrictEqual(['/{/a/w1.json']);
  });

  it('encodes path values and keeps them raw in the key', async () => {
    const run = setup();
    const query = run.api.getWallet({ id: 'a/b c?#%' });
    await run.client.fetchQuery(query);
    await run.client.fetchQuery(run.api.getWallet({ id: 5 }));
    expect(query.queryKey).toStrictEqual(['getWallet', { id: 'a/b c?#%' }]);
    expect(run.calls.map((call) => call.path)).toStrictEqual([
      '/api/wallets/a%2Fb%20c%3F%23%25',
      '/api/wallets/5',
    ]);
  });

  it('drops undefined values, so they neither key nor reach request', async () => {
    const run = setup();
    expect(run.api.listWallets({ currency: undefined }).queryKey).toStrictEqual([
      'listWallets',
      {},
    ]);
    expect(
      run.api.getWallet({ id: 'w1', from: undefined, body: undefined }).queryKey,
    ).toStrictEqual(['getWallet', { id: 'w1' }]);
    await run.mutate('deleteWallet', { id: 'w1', force: undefined, body: undefined });
    expect(run.calls).toStrictEqual([
      {
        operation: 'deleteWallet',
        method: 'DELETE',
        path: '/api/wallets/w1',
        params: { id: 'w1' },
      },
    ]);
  });
});

describe('a mutation', () => {
  it('refreshes nothing when it fails', async () => {
    const run = setup({ depositToWallet: new Error('declined') });
    run.seed('getWallet', { id: 'w1' }, { id: 'w1' });
    run.seed('listWallets', {}, []);
    await expect(run.mutate('depositToWallet', { id: 'w1', body: { amount: 1 } })).rejects.toThrow(
      'declined',
    );
    expect(run.stale()).toStrictEqual([]);
  });

  it('is ignored when its key is not in the plan', async () => {
    const run = setup({ deleteWallet: { id: 'w1' } });
    run.seed('getWallet', { id: 'w1' }, { id: 'w1' });
    run.seed('listWallets', {}, []);
    await run.mutate('deleteWallet', { id: 'w1' });
    const cache = run.client.getMutationCache();
    await cache
      .build(run.client, { mutationKey: ['constructor'], mutationFn: async () => 1 })
      .execute({});
    await cache.build(run.client, { mutationFn: async () => 2 }).execute({});
    expect(run.stale()).toStrictEqual([]);
  });

  it('compares ids as strings', async () => {
    const run = setup({ depositToWallet: { id: '5', portfolioId: null } });
    run.seed('getWallet', { id: 5 });
    run.seed('getWallet', { id: 6 });
    run.seed('listWalletTransactions', { id: '6' }, { data: [{ walletId: 5 }] });
    await run.mutate('depositToWallet', { id: '5', body: {} });
    expect(run.stale()).toStrictEqual(['getWallet 5', 'listWalletTransactions 6']);
    expect(run.kept()).toStrictEqual(['getWallet 6']);
  });

  it('counts only strings and numbers as ids, so true, {} and [{}] match nothing', async () => {
    for (const junk of [true, {}, [{}]]) {
      const run = setup({ depositToWallet: { id: junk, portfolioId: junk } });
      run.seed('getWallet', { id: 'w1' }, { id: junk });
      run.seed('listPortfolioTransactions', { id: 'p1' }, { items: [{ portfolioId: junk }] });
      await run.mutate('depositToWallet', { id: 'w9', body: {} });
      expect(run.stale(), JSON.stringify(junk)).toStrictEqual([]);
    }
  });

  it('reads a place through lists at every step, nested lists included', async () => {
    const run = setup({ depositToWallet: { id: 'w1', portfolioId: 'p9' } });
    run.seed('listPortfolioTransactions', { id: 'p1' }, { items: [[{ walletId: 'w1' }]] });
    run.seed('listPortfolioTransactions', { id: 'p2' }, { items: [{ walletId: ['x', ['w1']] }] });
    run.seed('listPortfolioTransactions', { id: 'p3' }, [{ items: [{ walletId: 'w1' }] }]);
    run.seed('listPortfolioTransactions', { id: 'p4' }, { items: [{ walletId: 'w2' }, null, 7] });
    run.seed('listPortfolioTransactions', { id: 'p5' }, { items: { walletId: { id: 'w1' } } });
    await run.mutate('depositToWallet', { id: 'w1', body: {} });
    expect(run.stale()).toStrictEqual([
      'listPortfolioTransactions p1',
      'listPortfolioTransactions p2',
      'listPortfolioTransactions p3',
    ]);
  });
});

describe('invalidate', () => {
  it('refreshes what a mutation with ids of the object would, with what the object invalidates', () => {
    const run = setup();
    run.seed('getWallet', { id: 'w1' }, { id: 'w1' });
    run.seed('getWallet', { id: 'w2' }, { id: 'w2' });
    run.seed('listWallets', {}, []);
    run.seed('getPortfolio', { id: 'p7' });
    run.seed('getMergedPortfolioAnalytics', { id: 'm1' });
    run.seed('listWatchlists', {}, []);
    run.invalidate(run.client, { wallet: ['w1'] });
    expect(run.stale()).toStrictEqual([
      'getMergedPortfolioAnalytics m1',
      'getPortfolio p7',
      'getWallet w1',
      'listWallets',
    ]);
  });

  it('refreshes only by id when the object invalidates nothing, and compares ids as strings', () => {
    const run = setup();
    run.seed('getMergedPortfolioAnalytics', { id: '7' });
    run.seed('getMergedPortfolioAnalytics', { id: 7, from: '2026-01-01' });
    run.seed('getMergedPortfolioAnalytics', { id: 8 });
    run.seed('getPortfolio', { id: '7' });
    run.seed('listWallets', {}, []);
    run.invalidate(run.client, { mergedPortfolio: [7] });
    expect(run.stale()).toStrictEqual([
      'getMergedPortfolioAnalytics 7',
      'getMergedPortfolioAnalytics 7',
    ]);
  });

  it("invalidating a wallet and its portfolio leaves another portfolio's query; the wallet alone does not", () => {
    const run = setup();
    run.seed('getPortfolio', { id: 'p1' });
    run.seed('getPortfolio', { id: 'p2' });
    run.invalidate(run.client, { wallet: ['w1'], portfolio: ['p1'] });
    expect(run.stale()).toStrictEqual(['getPortfolio p1']);
    run.invalidate(run.client, { wallet: ['w1'] });
    expect(run.stale()).toStrictEqual(['getPortfolio p1', 'getPortfolio p2']);
  });
});

describe('the three rules', () => {
  const ruleOperations: Operations = { r: ['GET', '/r/{id}'], s: ['POST', '/s'] };
  function rule(plan: Omit<Plan, 'version' | 'objects'>, response: unknown = {}) {
    const data = createData<Loose, string>({
      request: async () => response,
      operations: ruleOperations,
      plan: { version: 4, objects: {}, ...plan },
    });
    const client = new QueryClient({ mutationCache: data.mutationCache });
    for (const id of ['1', '2']) client.setQueryData(data.api.r({ id }).queryKey, { id });
    client.setQueryData(['other', { id: '1' }], { id: '1' });
    return async () => {
      await new MutationObserver(client, data.api.s).mutate({});
      return client
        .getQueryCache()
        .getAll()
        .filter((query) => query.state.isInvalidated)
        .map((query) => query.queryHash)
        .sort();
    };
  }
  const both = ['["r",{"id":"1"}]', '["r",{"id":"2"}]'];

  it('1: a query that collects an object the mutation has ids of is stale, whatever its ids', async () => {
    const run = rule({
      queries: { r: { collections: ['a'] } },
      mutations: { s: { ids: { a: ['response.id'] } } },
    });
    expect(await run()).toStrictEqual(both);
  });

  it('1: a query that collects an object the mutation invalidates is stale', async () => {
    const run = rule({
      queries: { r: { collections: ['b'] } },
      mutations: { s: { invalidates: ['b'] } },
    });
    expect(await run()).toStrictEqual(both);
  });

  it('1: a query with ids of an object the mutation invalidates is stale, whatever its ids', async () => {
    const run = rule({
      queries: { r: { ids: { b: ['input.id'] } } },
      mutations: { s: { invalidates: ['b'] } },
    });
    expect(await run()).toStrictEqual(both);
  });

  it('1: a query that collects a path place the mutation invalidates is stale', async () => {
    const run = rule({
      queries: { r: { collections: ['/r'] } },
      mutations: { s: { invalidates: ['/r'] } },
    });
    expect(await run()).toStrictEqual(both);
  });

  it('2: a query with ids of an object the mutation has ids of is stale only where an id matches', async () => {
    const run = rule(
      {
        queries: { r: { ids: { a: ['response.id'] } } },
        mutations: { s: { ids: { a: ['response.ids[]'] } } },
      },
      { ids: ['2', '9'] },
    );
    expect(await run()).toStrictEqual(['["r",{"id":"2"}]']);
  });

  it('3: the same id under another object, or a mutation that finds no id, refreshes nothing', async () => {
    const otherObject = rule(
      {
        queries: { r: { ids: { a: ['input.id'] } } },
        mutations: { s: { ids: { b: ['response.id'] } } },
      },
      { id: '1' },
    );
    expect(await otherObject()).toStrictEqual([]);
    const noId = rule(
      {
        queries: { r: { ids: { a: ['input.id'] } } },
        mutations: { s: { ids: { a: ['response.id'] } } },
      },
      { id: null },
    );
    expect(await noId()).toStrictEqual([]);
  });
});

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('a fetch in flight', () => {
  /** A GET waits in `sent` for its answer; a mutation is answered with `response` at once. */
  function flights(response: unknown = { id: 'w1', portfolioId: 'p1' }) {
    const sent: {
      path: string;
      signal: AbortSignal | undefined;
      answer: (response: unknown) => void;
      fail: (error: Error) => void;
    }[] = [];
    const data = createData<Loose, string>({
      request: async ({ method, path, signal }) => {
        if (method === 'GET')
          return new Promise((answer, fail) => sent.push({ path, signal, answer, fail }));
        if (response instanceof Error) throw response;
        return response;
      },
      operations,
      plan: brokeragePlan,
    });
    const client = new QueryClient({ mutationCache: data.mutationCache });
    return {
      ...data,
      client,
      sent,
      /** The path of every request, with whether it was aborted. */
      requests: () => sent.map(({ path, signal }) => [path, signal?.aborted]),
      mutate: (operation: string, input: object) =>
        new MutationObserver(client, data.api[operation]).mutate(input),
    };
  }
  const deposit = { id: 'w1', body: { amount: 10 } };

  it.each([
    ['on', 'with data'],
    ['on', 'on its first load'],
    ['off', 'with data'],
    ['off', 'on its first load'],
  ])('is aborted and sent again %s screen, %s', async (screen, cached) => {
    const { api, client, sent, requests, mutate } = flights();
    const query = api.getPortfolioAnalytics({ id: 'p1' });
    if (cached === 'with data') client.setQueryData(query.queryKey, 'cached');
    const caller = screen === 'off' ? client.fetchQuery(query) : undefined;
    const close = caller ? undefined : new QueryObserver(client, query).subscribe(() => {});
    await settled();
    await mutate('depositToWallet', deposit);
    await settled();
    sent[0]?.answer('from before');
    await settled();
    for (const { answer } of sent.slice(1)) answer('from after');
    await settled();
    expect(requests()).toStrictEqual([
      ['/api/portfolios/p1/analytics', true],
      ['/api/portfolios/p1/analytics', false],
    ]);
    expect(client.getQueryState(query.queryKey)).toMatchObject({
      data: 'from after',
      isInvalidated: false,
      fetchStatus: 'idle',
    });
    if (caller) expect(await caller).toBe('from after');
    close?.();
  });

  it('leaves the old data stale when the request sent again fails', async () => {
    const { api, client, sent, mutate } = flights();
    const query = api.getPortfolioAnalytics({ id: 'p1' });
    client.setQueryData(query.queryKey, 'cached');
    const caller = client.fetchQuery({ ...query, retry: false }).catch(String);
    await mutate('depositToWallet', deposit);
    sent[0]?.answer('from before');
    sent[1]?.fail(new Error('down'));
    expect(await caller).toBe('Error: down');
    expect(client.getQueryState(query.queryKey)).toMatchObject({
      data: 'cached',
      isInvalidated: true,
    });
  });

  it('is left alone when the mutation does not affect its query', async () => {
    const { api, client, sent, requests, mutate } = flights();
    const caller = client.fetchQuery(api.listWatchlists());
    await mutate('depositToWallet', deposit);
    await settled();
    sent[0]?.answer('from before');
    expect(await caller).toBe('from before');
    expect(requests()).toStrictEqual([['/api/watchlists', false]]);
    expect(client.getQueryData(api.listWatchlists().queryKey)).toBe('from before');
  });

  it('is sent again only where the mutation names its id', async () => {
    const { api, client, requests, mutate } = flights();
    for (const id of ['p1', 'p2']) void client.fetchQuery(api.getPortfolioAnalytics({ id }));
    await mutate('depositToWallet', deposit);
    await settled();
    expect(requests()).toStrictEqual([
      ['/api/portfolios/p1/analytics', true],
      ['/api/portfolios/p2/analytics', false],
      ['/api/portfolios/p1/analytics', false],
    ]);
  });

  it.each([
    ['an id', { id: 'w1' }, [true, false]],
    ['no id', {}, [false]],
  ])(
    'on its first load, of an object only its answer names, follows a mutation that found %s',
    async (_found, response, aborted) => {
      const { api, client, requests, mutate } = flights(response);
      void client.fetchQuery(api.listPortfolioTransactions({ id: 'p2' }));
      await mutate('createWallet', {});
      await settled();
      expect(requests()).toStrictEqual(
        aborted.map((one) => ['/api/portfolios/p2/transactions', one]),
      );
    },
  );

  it('with data that names other ids is left alone, and so is an idle query', async () => {
    const { api, client, requests, mutate } = flights({ id: 'w1' });
    const [idle, busy] = ['p2', 'p3'].map((id) => api.listPortfolioTransactions({ id }));
    for (const query of [idle, busy])
      client.setQueryData(query!.queryKey, { items: [{ walletId: 'w2' }] });
    void client.fetchQuery(busy!);
    await mutate('createWallet', {});
    await settled();
    expect(client.getQueryState(idle!.queryKey)?.isInvalidated).toBe(false);
    expect(requests()).toStrictEqual([['/api/portfolios/p3/transactions', false]]);
  });

  it('that is answered before the mutation leaves a query off screen stale, not sent again', async () => {
    const { api, client, sent, requests, mutate } = flights();
    const query = api.getPortfolioAnalytics({ id: 'p1' });
    const caller = client.fetchQuery(query);
    sent[0]?.answer('from before');
    await caller;
    await mutate('depositToWallet', deposit);
    await settled();
    expect(requests()).toStrictEqual([['/api/portfolios/p1/analytics', false]]);
    expect(client.getQueryState(query.queryKey)).toMatchObject({
      data: 'from before',
      isInvalidated: true,
      fetchStatus: 'idle',
    });
  });

  it('is sent again by invalidate too', async () => {
    const { api, client, requests, invalidate } = flights();
    void client.fetchQuery(api.getPortfolioAnalytics({ id: 'p1' }));
    invalidate(client, { portfolio: ['p1'] });
    await settled();
    expect(requests()).toStrictEqual([
      ['/api/portfolios/p1/analytics', true],
      ['/api/portfolios/p1/analytics', false],
    ]);
  });

  it('is left alone when the mutation fails', async () => {
    const { api, client, requests, mutate } = flights(new Error('declined'));
    void client.fetchQuery(api.getPortfolioAnalytics({ id: 'p1' }));
    await expect(mutate('depositToWallet', deposit)).rejects.toThrow('declined');
    await settled();
    expect(requests()).toStrictEqual([['/api/portfolios/p1/analytics', false]]);
  });
});

describe('a mutation that resets', () => {
  /** Members are not reset. The mutation would also invalidate a book, whole and by id. */
  function library() {
    const calls: string[] = [];
    const answers: ((response: unknown) => void)[] = [];
    const data = createData<Loose, string>({
      request: ({ operation }) => {
        calls.push(operation);
        if (operation === 'clearLibrary') return Promise.resolve({ bookId: 'b1', memberId: 'm1' });
        return new Promise((resolve) => answers.push(resolve));
      },
      operations: {
        getBook: ['GET', '/books/{id}'],
        listBooks: ['GET', '/books'],
        getMember: ['GET', '/members/{id}'],
        clearLibrary: ['POST', '/clear'],
      },
      plan: {
        version: 4,
        objects: { book: {}, member: {} },
        queries: {
          getBook: { ids: { book: ['input.id'] } },
          listBooks: { collections: ['book'] },
          getMember: { ids: { member: ['input.id'] } },
        },
        mutations: {
          clearLibrary: {
            ids: { book: ['response.bookId'], member: ['response.memberId'] },
            invalidates: ['book'],
            resets: ['book'],
          },
        },
      },
    });
    const client = new QueryClient({ mutationCache: data.mutationCache });
    const { getBook, listBooks, getMember, clearLibrary } = data.api;
    return {
      client,
      calls,
      answers,
      book: getBook({ id: 'b1' }),
      books: listBooks(),
      member: (id: string) => getMember({ id }),
      clear: () => new MutationObserver(client, clearLibrary).mutate({}),
    };
  }
  it('cancels a fetch in flight, whose late answer is never cached', async () => {
    const { client, answers, books, clear } = library();
    const screen = new QueryObserver(client, books);
    const close = screen.subscribe(() => {});
    await settled();
    await clear();
    await settled();
    expect(answers).toHaveLength(2);
    answers[0]?.('from before');
    await settled();
    expect(client.getQueryData(books.queryKey)).toBeUndefined();
    answers[1]?.('from after');
    await settled();
    expect(client.getQueryData(books.queryKey)).toBe('from after');
    close();
  });

  it('drops the data of a query on screen and fetches it once, though it is also stale whole and by id', async () => {
    const { client, calls, answers, book, books, clear } = library();
    const closes = [book, books].map((query) => {
      client.setQueryData(query.queryKey, 'from before');
      return new QueryObserver(client, { ...query, staleTime: 60_000 }).subscribe(() => {});
    });
    await clear();
    await settled();
    expect(client.getQueryData(book.queryKey)).toBeUndefined();
    expect(client.getQueryData(books.queryKey)).toBeUndefined();
    for (const answer of answers) answer('from after');
    await settled();
    expect(calls).toStrictEqual(['clearLibrary', 'getBook', 'listBooks']);
    expect(client.getQueryData(book.queryKey)).toBe('from after');
    for (const close of closes) close();
  });

  it('drops the data of a query that is not on screen and does not fetch it', async () => {
    const { client, calls, book, clear } = library();
    client.setQueryData(book.queryKey, 'from before');
    await clear();
    await settled();
    expect(client.getQueryState(book.queryKey)).toMatchObject({
      data: undefined,
      isInvalidated: false,
      fetchStatus: 'idle',
    });
    expect(calls).toStrictEqual(['clearLibrary']);
  });

  it('keeps the data of any other query, stale only where an id matches', async () => {
    const { client, calls, member, clear } = library();
    client.setQueryData(member('m1').queryKey, 'one');
    client.setQueryData(member('m2').queryKey, 'two');
    await clear();
    await settled();
    expect(client.getQueryState(member('m1').queryKey)).toMatchObject({
      data: 'one',
      isInvalidated: true,
    });
    expect(client.getQueryState(member('m2').queryKey)).toMatchObject({
      data: 'two',
      isInvalidated: false,
    });
    expect(calls).toStrictEqual(['clearLibrary']);
  });
});

describe('a mutation that keeps a query', () => {
  it('leaves it fresh and with its data, though it would be stale whole, by id or reset', async () => {
    const data = createData<Loose, string>({
      request: () => Promise.resolve({}),
      operations: {
        getBook: ['GET', '/books/{id}'],
        getCover: ['GET', '/books/{id}/cover'],
        listBooks: ['GET', '/books'],
        getMember: ['GET', '/members/{id}'],
        getCard: ['GET', '/members/{id}/card'],
        renameBook: ['PATCH', '/books/{id}'],
      },
      plan: {
        version: 4,
        objects: { book: {}, member: {} },
        queries: {
          getBook: { ids: { book: ['input.id'] } },
          getCover: { ids: { book: ['input.id'] } },
          listBooks: { collections: ['book'] },
          getMember: { ids: { member: ['input.id'] } },
          getCard: { ids: { member: ['input.id'] } },
        },
        mutations: {
          renameBook: {
            ids: { book: ['input.id'] },
            resets: ['member'],
            keeps: ['getCover', 'listBooks', 'getCard'],
          },
        },
      },
    });
    const client = new QueryClient({ mutationCache: data.mutationCache });
    const { getBook, getCover, listBooks, getMember, getCard, renameBook } = data.api;
    const queries = [getBook, getCover, getMember, getCard].map((query) => query({ id: 'b1' }));
    for (const query of [...queries, listBooks()]) client.setQueryData(query.queryKey, 'before');
    await new MutationObserver(client, renameBook).mutate({ id: 'b1' });
    await settled();
    const state = (query: { queryKey: readonly unknown[] }) => {
      const { data, isInvalidated } = client.getQueryState(query.queryKey) ?? {};
      return [data, isInvalidated];
    };
    expect(queries.map(state)).toStrictEqual([
      ['before', true],
      ['before', false],
      [undefined, false],
      ['before', false],
    ]);
    expect(state(listBooks())).toStrictEqual(['before', false]);
  });
});
