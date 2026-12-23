import { MutationObserver, QueryClient, QueryObserver } from '@tanstack/query-core';
import { describe, expect, it } from 'vitest';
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
  getWallet: ['GET', '/wallets/{id}'],
  listWallets: ['GET', '/wallets'],
  searchWallets: ['GET', '/wallets/search'],
  listWalletTransactions: ['GET', '/wallets/{id}/transactions'],
  getPortfolio: ['GET', '/portfolios/{id}'],
  depositToWallet: ['POST', '/wallets/{id}/deposit'],
  deleteWallet: ['DELETE', '/wallets/{id}'],
  sendReply: ['POST', '/wallets/{id}/replies'],
  closeWallet: ['DELETE', '/wallets/{id}/open'],
  listWalletNames: ['GET', '/wallets/names'],
  quietDeposit: ['POST', '/wallets/{id}/quiet-deposit'],
  quietDelete: ['DELETE', '/wallets/{id}/quiet'],
  moveAndDelete: ['DELETE', '/wallets/{id}/move'],
};

const plan: Plan = {
  version: 4,
  objects: { portfolio: {}, wallet: { belongsTo: ['portfolio'] } },
  queries: {
    getWallet: {
      ids: { wallet: ['input.id', 'response.id'] },
      copies: { wallet: ['response.id'] },
      records: { Wallet: ['response.id'] },
    },
    listWallets: {
      collections: ['wallet'],
      ids: { wallet: ['response[].id'] },
      copies: { wallet: ['response[].id'] },
      records: { Wallet: ['response[].id'] },
    },
    searchWallets: {
      ids: { wallet: ['response.page.rows[].id'] },
      copies: { wallet: ['response.page.rows[].id'] },
      records: { Wallet: ['response.page.rows[].id'] },
    },
    // Rows of another record of the same object: a name, without the balance.
    listWalletNames: {
      collections: ['wallet'],
      ids: { wallet: ['response[].id'] },
      copies: { wallet: ['response[].id'] },
    },
    listWalletTransactions: { ids: { wallet: ['input.id'] } },
    // A portfolio names its wallet, and holds no copy of it.
    getPortfolio: { ids: { portfolio: ['input.id'], wallet: ['response.walletId'] } },
  },
  mutations: {
    depositToWallet: {
      ids: { wallet: ['input.id', 'response.id'] },
      writes: { Wallet: ['response.id'] },
    },
    deleteWallet: { ids: { wallet: ['input.id'] }, removes: { wallet: ['input.id'] } },
    // A deposit whose screen wants the list as it is.
    quietDeposit: {
      ids: { wallet: ['input.id', 'response.id'] },
      writes: { Wallet: ['response.id'] },
      keeps: ['listWallets'],
    },
    // It names a second wallet, which it does not delete.
    moveAndDelete: {
      ids: { wallet: ['input.body.moveTo', 'input.id'] },
      removes: { wallet: ['input.id'] },
    },
    quietDelete: {
      ids: { wallet: ['input.id'] },
      removes: { wallet: ['input.id'] },
      keeps: ['listWallets'],
    },
    sendReply: { ids: { wallet: ['input.id'] }, settled: true },
    closeWallet: {
      ids: { wallet: ['input.id'] },
      removes: { wallet: ['input.id'] },
      settled: true,
    },
  },
};

function setup(responses: Record<string, unknown> = {}) {
  const calls: Call[] = [];
  const request = async (call: Call) => {
    calls.push(call);
    const response = responses[call.operation] ?? {};
    if (response instanceof Error) throw response;
    if (typeof response === 'function') return response();
    return response;
  };
  const data = createData<Loose, string>({ request, operations, plan });
  const client = new QueryClient({ mutationCache: data.mutationCache });
  const key = (operation: string, input: object) => data.api[operation](input).queryKey;
  return {
    client,
    calls,
    seed: (operation: string, input: object, response: unknown) =>
      client.setQueryData(key(operation, input), response, { updatedAt: 1 }),
    read: (operation: string, input: object) => client.getQueryData(key(operation, input)),
    state: (operation: string, input: object) => client.getQueryState(key(operation, input)),
    watch: (operation: string, input: object) =>
      new QueryObserver(client, { ...data.api[operation](input), staleTime: Infinity }).subscribe(
        () => {},
      ),
    mutate: (operation: string, input: object, meta?: Record<string, unknown>) =>
      new MutationObserver(client, { ...data.api[operation], ...(meta ? { meta } : {}) }).mutate(
        input,
      ),
  };
}

const w1 = { id: 'w1', balance: 10 };
const w2 = { id: 'w2', balance: 20 };
const after = { id: 'w1', balance: 15 };

describe('a mutation that answers with the object', () => {
  it('replaces its copy in a detail query, a list and a nested list at once, and still marks them stale', async () => {
    const run = setup({ depositToWallet: after });
    run.seed('getWallet', { id: 'w1' }, w1);
    run.seed('listWallets', {}, [w1, w2]);
    run.seed('searchWallets', { q: 'w' }, { page: { rows: [w2, w1], total: 2 } });
    await run.mutate('depositToWallet', { id: 'w1', body: { amount: 5 } });
    expect(run.read('getWallet', { id: 'w1' })).toStrictEqual(after);
    expect(run.read('listWallets', {})).toStrictEqual([after, w2]);
    expect(run.read('searchWallets', { q: 'w' })).toStrictEqual({
      page: { rows: [w2, after], total: 2 },
    });
    expect(run.state('getWallet', { id: 'w1' })?.isInvalidated).toBe(true);
    expect(run.state('listWallets', {})?.isInvalidated).toBe(true);
    // Nothing is on screen, so the answer alone did this.
    expect(run.calls.map(({ operation }) => operation)).toStrictEqual(['depositToWallet']);
  });

  it('keeps every other row and query as the same value, so nothing else renders again', async () => {
    const run = setup({ depositToWallet: after });
    run.seed('getWallet', { id: 'w2' }, w2);
    run.seed('listWallets', {}, [w1, w2]);
    const portfolio = { id: 'p1', walletId: 'w1' };
    run.seed('getPortfolio', { id: 'p1' }, portfolio);
    await run.mutate('depositToWallet', { id: 'w1', body: { amount: 5 } });
    expect(run.read('getWallet', { id: 'w2' })).toBe(w2);
    // Not written at all: a write would give it the time of the mutation.
    expect(run.state('getWallet', { id: 'w2' })?.dataUpdatedAt).toBe(1);
    expect(run.state('getPortfolio', { id: 'p1' })?.dataUpdatedAt).toBe(1);
    expect(Reflect.get(Object(run.read('listWallets', {})), 1)).toBe(w2);
    // It names the wallet without a copy of it: stale, and not written.
    expect(run.read('getPortfolio', { id: 'p1' })).toBe(portfolio);
    expect(run.state('getPortfolio', { id: 'p1' })?.isInvalidated).toBe(true);
  });

  it('shows the answer on screen before the query is fetched again, then the fetched data', async () => {
    let answer: (wallet: unknown) => void = () => {};
    const fetched = new Promise((resolve) => (answer = resolve));
    const run = setup({ depositToWallet: after, getWallet: () => fetched });
    run.seed('getWallet', { id: 'w1' }, w1);
    const stop = run.watch('getWallet', { id: 'w1' });
    await run.mutate('depositToWallet', { id: 'w1', body: { amount: 5 } });
    expect(run.state('getWallet', { id: 'w1' })?.fetchStatus).toBe('fetching');
    expect(run.read('getWallet', { id: 'w1' })).toStrictEqual(after);
    answer({ id: 'w1', balance: 16 });
    await new Promise((done) => setTimeout(done));
    expect(run.read('getWallet', { id: 'w1' })).toStrictEqual({ id: 'w1', balance: 16 });
    stop();
  });
});

describe('a mutation that removes the object', () => {
  it('takes its row out of lists and drops every query that asks for it by id', async () => {
    const run = setup();
    run.seed('getWallet', { id: 'w1' }, w1);
    run.seed('getWallet', { id: 'w2' }, w2);
    run.seed('listWalletTransactions', { id: 'w1' }, []);
    run.seed('listWallets', {}, [w1, w2]);
    run.seed('searchWallets', { q: 'w' }, { page: { rows: [w1], total: 1 } });
    run.seed('getPortfolio', { id: 'p1' }, { id: 'p1', walletId: 'w1' });
    await run.mutate('deleteWallet', { id: 'w1' });
    // It names the deleted wallet in its answer and asks for a portfolio: kept, and stale.
    expect(run.state('getPortfolio', { id: 'p1' })?.isInvalidated).toBe(true);
    expect(run.state('getWallet', { id: 'w1' })).toBeUndefined();
    expect(run.state('listWalletTransactions', { id: 'w1' })).toBeUndefined();
    expect(run.read('getWallet', { id: 'w2' })).toBe(w2);
    expect(run.read('listWallets', {})).toStrictEqual([w2]);
    expect(run.read('searchWallets', { q: 'w' })).toStrictEqual({ page: { rows: [], total: 1 } });
    expect(run.state('listWallets', {})?.isInvalidated).toBe(true);
  });

  it('never asks the server again for the deleted object, though its query is on screen', async () => {
    const run = setup({ getWallet: w1 });
    run.seed('getWallet', { id: 'w1' }, w1);
    const stop = run.watch('getWallet', { id: 'w1' });
    await run.mutate('deleteWallet', { id: 'w1' });
    await new Promise((done) => setTimeout(done));
    expect(run.calls.map(({ operation }) => operation)).toStrictEqual(['deleteWallet']);
    stop();
  });
});

describe('a mutation marked settled', () => {
  it('refreshes by the ids of its input when it fails', async () => {
    const run = setup({ sendReply: new Error('closed') });
    run.seed('getWallet', { id: 'w1' }, w1);
    run.seed('getWallet', { id: 'w2' }, w2);
    await expect(run.mutate('sendReply', { id: 'w1' })).rejects.toThrow('closed');
    expect(run.state('getWallet', { id: 'w1' })?.isInvalidated).toBe(true);
    expect(run.state('getWallet', { id: 'w2' })?.isInvalidated).toBe(false);
  });

  it('removes nothing when it fails: the object may still be there', async () => {
    const run = setup({ closeWallet: new Error('busy') });
    run.seed('getWallet', { id: 'w1' }, w1);
    run.seed('listWallets', {}, [w1, w2]);
    await expect(run.mutate('closeWallet', { id: 'w1' })).rejects.toThrow('busy');
    expect(run.read('getWallet', { id: 'w1' })).toBe(w1);
    expect(run.read('listWallets', {})).toStrictEqual([w1, w2]);
    expect(run.state('listWallets', {})?.isInvalidated).toBe(true);
  });

  it('is the only kind that does: another failing mutation refreshes and writes nothing', async () => {
    const run = setup({ depositToWallet: new Error('declined') });
    run.seed('getWallet', { id: 'w1' }, w1);
    await expect(run.mutate('depositToWallet', { id: 'w1' })).rejects.toThrow('declined');
    expect(run.read('getWallet', { id: 'w1' })).toBe(w1);
    expect(run.state('getWallet', { id: 'w1' })?.isInvalidated).toBe(false);
  });
});

describe('a mutation with meta snowmelt false', () => {
  it('is left to the screen: nothing is written, removed or refreshed', async () => {
    const run = setup({ depositToWallet: after });
    run.seed('getWallet', { id: 'w1' }, w1);
    run.seed('listWallets', {}, [w1]);
    await run.mutate('depositToWallet', { id: 'w1' }, { snowmelt: false });
    await run.mutate('deleteWallet', { id: 'w1' }, { snowmelt: false });
    expect(run.read('getWallet', { id: 'w1' })).toBe(w1);
    expect(run.read('listWallets', {})).toStrictEqual([w1]);
    expect(run.state('listWallets', {})?.isInvalidated).toBe(false);
  });

  it('and any other meta changes nothing', async () => {
    const run = setup({ depositToWallet: after });
    run.seed('getWallet', { id: 'w1' }, w1);
    await run.mutate('depositToWallet', { id: 'w1' }, { snowmelt: true, other: false });
    expect(run.read('getWallet', { id: 'w1' })).toStrictEqual(after);
  });
});

describe('a copy of another record of the same object', () => {
  const names = [
    { id: 'w1', name: 'Main' },
    { id: 'w2', name: 'Spare' },
  ];
  it('is not replaced by a written record, which may hold other fields', async () => {
    const run = setup({ depositToWallet: after });
    run.seed('listWalletNames', {}, names);
    await run.mutate('depositToWallet', { id: 'w1', body: { amount: 5 } });
    expect(run.read('listWalletNames', {})).toStrictEqual(names);
    expect(run.state('listWalletNames', {})?.isInvalidated).toBe(true);
  });

  it('leaves the list when its object is removed', async () => {
    const run = setup();
    run.seed('listWalletNames', {}, names);
    await run.mutate('deleteWallet', { id: 'w1' });
    expect(run.read('listWalletNames', {})).toStrictEqual([names[1]]);
  });
});

describe('a query the mutation keeps', () => {
  it('gets no written copy and loses no removed row, where another query does', async () => {
    const run = setup({ quietDeposit: after });
    run.seed('getWallet', { id: 'w1' }, w1);
    run.seed('listWallets', {}, [w1, w2]);
    await run.mutate('quietDeposit', { id: 'w1' });
    expect(run.read('getWallet', { id: 'w1' })).toStrictEqual(after);
    expect(run.read('listWallets', {})).toStrictEqual([w1, w2]);
    run.seed('listWalletNames', {}, [{ id: 'w1' }, { id: 'w2' }]);
    await run.mutate('quietDelete', { id: 'w1' });
    expect(run.read('listWalletNames', {})).toStrictEqual([{ id: 'w2' }]);
    expect(run.read('listWallets', {})).toStrictEqual([w1, w2]);
    expect(run.state('listWallets', {})?.isInvalidated).toBe(false);
  });
});

describe('a mutation that removes one object and names another', () => {
  it('removes only the one whose id is where the plan says', async () => {
    const run = setup();
    run.seed('listWallets', {}, [w1, w2]);
    run.seed('getWallet', { id: 'w2' }, w2);
    await run.mutate('moveAndDelete', { id: 'w1', body: { moveTo: 'w2' } });
    expect(run.read('listWallets', {})).toStrictEqual([w2]);
    expect(run.read('getWallet', { id: 'w2' })).toStrictEqual(w2);
    expect(run.state('getWallet', { id: 'w2' })?.isInvalidated).toBe(true);
  });
});
