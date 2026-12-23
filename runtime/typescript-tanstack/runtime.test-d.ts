import { MutationObserver, QueryClient, QueryObserver } from '@tanstack/query-core';
import { expectTypeOf } from 'vitest';
import { createData, type Mutation, type Post, type Query } from './runtime';

interface Wallet {
  id: string;
  portfolioId: string | null;
}
interface DepositInput {
  id: string;
  body: { amount: number; description?: string };
}
interface Api {
  getWallet(input: { id: string }): Query<Wallet>;
  listWallets(input?: { currency?: string }): Query<Wallet[]>;
  walletsDeposit: Post<DepositInput, Wallet>;
  walletsDelete: Mutation<{ id: string }, void>;
}

const { api, mutationCache, invalidate } = createData<Api, 'portfolio' | 'wallet'>({
  request: async () => null,
  operations: {},
  plan: { version: 4, objects: {}, queries: {}, mutations: {} },
});
const client = new QueryClient({ mutationCache });

const one = new QueryObserver(client, api.getWallet({ id: 'w1' }));
expectTypeOf(one.getCurrentResult().data).toEqualTypeOf<Wallet | undefined>();
// The key carries the type of its data, as `queryOptions()` tags it.
const key = api.getWallet({ id: 'w1' }).queryKey;
expectTypeOf(client.getQueryData(key)).toEqualTypeOf<Wallet | undefined>();
const all = new QueryObserver(client, api.listWallets());
expectTypeOf(all.getCurrentResult().data).toEqualTypeOf<Wallet[] | undefined>();
const asked = new QueryObserver(
  client,
  api.walletsDeposit.query({ id: 'w1', body: { amount: 1 } }),
);
expectTypeOf(asked.getCurrentResult().data).toEqualTypeOf<Wallet | undefined>();

const deposit = new MutationObserver(client, api.walletsDeposit);
expectTypeOf(deposit.mutate).parameter(0).toEqualTypeOf<DepositInput>();
expectTypeOf(deposit.getCurrentResult().data).toEqualTypeOf<Wallet | undefined>();
void deposit.mutate({ id: 'w1', body: { amount: 10 } });
const remove = new MutationObserver(client, api.walletsDelete);
expectTypeOf(remove.getCurrentResult().data).toEqualTypeOf<void | undefined>();
void remove.mutate({ id: 'w1' });
invalidate(client, { wallet: ['w1', 2] });

// @ts-expect-error an id is a string
api.getWallet({ id: 1 });
// @ts-expect-error a deposit's body needs an amount
void deposit.mutate({ id: 'w1', body: {} });
// @ts-expect-error `watchlist` is not an object
invalidate(client, { watchlist: ['l1'] });
// @ts-expect-error only a POST can be run as a query
api.walletsDelete.query({ id: 'w1' });
