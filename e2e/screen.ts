import { MutationObserver, QueryClient, QueryObserver } from '@tanstack/query-core';
import { createData, type Request } from './brokerage/src/index';

const request: Request = async () => null;
const filters = { filters: [] };

const { api, mutationCache, invalidate } = createData({ request });
const client = new QueryClient({ mutationCache });
const wallet = new QueryObserver(client, api.getWallet({ id: 'w1' }));
export const name: string | undefined = wallet.getCurrentResult().data?.name;
const deposit = new MutationObserver(client, api.depositToWallet);
void deposit.mutate({ id: 'w1', body: { amount: 10 } });
export const rows = new QueryObserver(client, api.screenStocks.query({ body: filters }));
invalidate(client, { wallet: ['w1'] });

// @ts-expect-error an id is a string
api.getWallet({ id: 1 });
// @ts-expect-error a deposit needs an amount
void deposit.mutate({ id: 'w1', body: {} });
// @ts-expect-error no operation has this name
api.getEveryWallet();
// @ts-expect-error `wallets` is not an object
invalidate(client, { wallets: ['w1'] });
// @ts-expect-error only a POST can be run as a query
api.deleteWallet.query({ id: 'w1' });
// @ts-expect-error a wallet has no colour
export const colour = wallet.getCurrentResult().data?.colour;
