# Connecting an API client

The generated package makes no HTTP call. It builds each call and hands it to one function that you
give it, `request`. That function is the only place that knows your server: its address, the
sign-in, the errors. Write it once, around `fetch` or around a client you already have.

```ts
import { QueryClient } from '@tanstack/query-core'; // or from the React, Vue, Solid… package
import { createData } from './data/src'; // `src` in the folder of `snowmelt build --out`

export const { api, mutationCache, invalidate } = createData({ request });
export const queryClient = new QueryClient({ mutationCache });
```

`mutationCache` is what refreshes the stale queries after each mutation, so the `QueryClient` must
be made with it.

## What `request` gets

`request` is `(call: Call) => Promise<unknown>`. Both types are exported by the package.

| Field       | What it holds                                                                    |
| ----------- | -------------------------------------------------------------------------------- |
| `operation` | The name of the operation, as in `api.<operation>`.                              |
| `method`    | `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.                                       |
| `path`      | The path of the description with its parameters filled in and encoded.           |
| `params`    | The path parameters as the caller gave them. Absent when the path has none.      |
| `query`     | The query parameters. Absent when the caller gave none.                          |
| `body`      | The body. Absent when the caller gave none.                                      |
| `signal`    | Aborts the call when TanStack Query cancels the query. Absent for a mutation.    |

For `api.depositToWallet` called with `{ id: 'w1', body: { amount: 10 } }`:

```ts
{
  operation: 'depositToWallet',
  method: 'POST',
  path: '/api/wallets/w1/deposit',
  params: { id: 'w1' },
  body: { amount: 10 },
}
```

Use `path` when you send the HTTP call yourself. Use `operation` and `params` when a client fills
in the path itself.

## What `request` must do

- **Return the parsed answer.** It becomes the data of the query, and the run time reads ids from
  the answer of a mutation to find the queries to refresh.
- **Throw when the call fails.** A mutation that throws refreshes nothing. `fetch` does not throw
  for a 4xx or 5xx answer, so check `response.ok`.
- **Pass `signal` on.** After a mutation the run time aborts a fetch that is still in flight and
  sends it again, so an answer from before the change is not kept. Without the signal the old
  call runs to its end for nothing.

## With `fetch`

```ts
import type { Request } from './data/src';

export const fetchRequest =
  (baseUrl: string, token: () => string | null): Request =>
  async ({ method, path, query, body, signal }) => {
    const url = new URL(path, baseUrl);
    for (const [name, value] of Object.entries(query ?? {})) {
      for (const one of [value].flat()) url.searchParams.append(name, String(one));
    }
    const bearer = token();
    const response = await fetch(url, {
      method,
      headers: {
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
        ...(bearer ? { authorization: `Bearer ${bearer}` } : {}),
      },
      body: body === undefined ? null : JSON.stringify(body),
      signal: signal ?? null,
    });
    if (!response.ok) throw new Error(`${method} ${path}: ${response.status}`);
    return response.status === 204 ? null : response.json();
  };

const request = fetchRequest('https://api.example.com', () => localStorage.getItem('token'));
```

`baseUrl` is the origin: `path` starts with `/` and replaces any path in it. A list in the query is
sent as a repeated name (`?tag=a&tag=b`); change that line if your server reads lists another way.

## With a client you already have

Keep a client that already signs in, retries, validates answers and maps errors. When it has one
method per operation, named as in the description, `request` only forwards:

```ts
import type { Request } from './data/src';

interface Config {
  params: Record<string, unknown> | undefined;
  queries: Record<string, unknown> | undefined;
  signal: AbortSignal | undefined;
}
/** A client with one method per operation: a GET takes the config, any other the body first. */
export type Client = Record<string, (first: unknown, config?: Config) => Promise<unknown>>;

export const clientRequest =
  (client: Client): Request =>
  async ({ operation, method, params, query, body, signal }) => {
    const send = client[operation];
    if (!send) throw new Error(`the client has no ${operation}`);
    const config = { params, queries: query, signal };
    return method === 'GET' ? send(config) : send(body, config);
  };
```

Change the two calls of `send` to the argument order of your client. The types of `api` come from
the description, not from the client, so both must be generated from the same description.

A client built on an HTTP library with no method per operation (an `axios` or `ky` instance) is the
`fetch` case: send `method`, `path`, `query` and `body` through it.

## Limits

- Header and cookie parameters of the description are not part of the input of an operation. Set
  such a header in `request`.
- A call does not say the media type of its body. A `request` that sends both JSON and a form has
  to tell them apart by the value, for example `body instanceof FormData`.
