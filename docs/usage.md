# Usage guide

What each option of snowmelt does and when to use it. For people and coding agents.

- [The loop](#the-loop)
- [What to change for what you see](#what-to-change-for-what-you-see)
- [Commands](#commands)
- [Files that `build` writes](#files-that-build-writes)
- [Names](#names)
- [Reading `explain`](#reading-explain)
- [Settings: `snowmelt.toml`](#settings-snowmelttoml)
- [The generated package](#the-generated-package)

The examples use the small brokerage API of this repository, `tests/fixtures/brokerage.json`.

## The loop

1. **Build.** `snowmelt build api.json --out src/data`. The description is OpenAPI 3 as JSON; convert
   YAML or Swagger 2 first.
2. **Read `src/data/REPORT.md`.** It lists the objects that were found, how they are linked, and every
   item of every warning. The terminal shows only the first item of each kind.
3. **Ask about one operation.** `snowmelt explain api.json <operation>` prints what a mutation makes
   stale, or which mutations make a query stale.
4. **Correct the plan** where it is wrong, in a `snowmelt.toml` beside the description. Fix the
   description instead when it is what is wrong: a missing response, a missing id, a bad `$ref`.
5. **Build again**, and commit the output with the settings.
6. **Guard it in CI.** `snowmelt check api.json --out src/data` fails when the output is out of date.

Never edit the generated files, and do not call `invalidateQueries` in screens for what a mutation
makes stale. Both are what the plan is for: change `snowmelt.toml` and build again.

## What to change for what you see

| What you see | What to use |
| --- | --- |
| A mutation refreshes too little | [`[invalidates]`](#invalidates) |
| Old data must not stay on screen while it is fetched again | [`[resets]`](#resets) |
| A mutation refreshes a query it does not change | [`[keeps]`](#keeps) |
| A mutation refreshes far too much, and you know the few it changes | [`[only]`](#only) |
| A `POST` only reads: a search, a check, a preview | [`queries`](#queries) |
| A mutation can fail after it changed something | [`settled`](#settled) |
| A deleted row stays in a list until the refetch | [`[removes]`](#removes) |
| A row leaves a list though the mutation did not delete it | [`[removes]`](#removes) with an empty list |
| A mutation answers with a record that should not be shown, such as a preview | [`[writes]`](#writes) |
| Few or no links are found, and ids are named `book_id` | [`ids`](#ids) |
| An id has no ending, such as `isbn` or `symbol` | [`keys`](#keys) |
| Everything is linked to one object, such as the account that owns every record | [`tenant`](#tenant) |
| Every path starts with `/api` or `/v2` | [`strip`](#strip) |
| One screen does its own optimistic update | [`meta: { snowmelt: false }`](#one-call-without-snowmelt) |
| Data changed without a mutation: a socket message, a push | [`invalidate`](#invalidate) |

## Commands

The README lists the [commands, flags and exit codes](https://github.com/kasvith/snowmelt#usage) and
the [warning kinds](https://github.com/kasvith/snowmelt#warnings). More about some of them:

`check` prints one line per file: `missing`, `different`, or `extra` for a file that `build` does not
write. `build` never deletes a file, so remove an `extra` one by hand. Give `check` the same
`--conventions` and `--target` as `build`.

`--target model` writes `model.json`, the description as snowmelt understood it. Every command
reads that file in place of a description.

In CI:

```sh
snowmelt build api.json --out src/data --deny bad-ref --deny optional-id
snowmelt check api.json --out src/data
```

The first line is for a job that builds, the second for one that verifies what is committed.

## Files that `build` writes

| File | What it holds |
| --- | --- |
| `REPORT.md` | Objects, their relations, what `snowmelt.toml` declares, every warning in full. |
| `plan.json` | The plan as data: for each query its objects and where its ids are, for each mutation what it makes stale. |
| `src/index.ts` | The entry point: `createData` and every type. |
| `src/types.ts` | `Api` with one member per operation, the types of the description, `ObjectName`. |
| `src/operations.ts`, `src/plan.ts`, `src/runtime.ts` | What `createData` runs on. |
| `package.json` | The name, the entry point and the TanStack version the run time needs. |

## Names

Settings name two things. An operation that does not exist is refused with the closest names.

- **An operation** by its `operationId`: `depositToWallet`. Without one, the name is made from the method
  and the path. `src/operations.ts` lists every name with its method and path.
- **An object** by its singular name in camel case, as `## Objects` in `REPORT.md` lists it:
  `/merged-portfolios/{id}` is `mergedPortfolio`.

Where a list takes "an object or a query", a name that is both means the object.

## Reading `explain`

```sh
snowmelt explain tests/fixtures/brokerage.json renamePortfolio --conventions tests/fixtures/brokerage.toml
```

```text
renamePortfolio                     PATCH /api/portfolios/{id}
  ids          /portfolios/{}   input.id
  ids          portfolio        input.id, response.id
  invalidates  mergedPortfolio
  writes       Portfolio        response.id
  by id        getPortfolio                   input.id, response.id          /portfolios/{}, portfolio
  …
  all          getMergedPortfolio                                            mergedPortfolio
  all          listPortfolios                                                collection portfolio
  7 queries: 4 by id, 3 whole
```

The first rows say what the operation is, the rows after them which queries it reaches and through
which object.

| Row | Meaning |
| --- | --- |
| `ids` | Where an id of the object is, in the input or the response. A name with a `/` is a place in the URL, not an object. |
| `collections` | On a query: it lists the object, so any change to one makes it stale. |
| `invalidates`, `resets` | The objects it makes stale, or resets, at every id. |
| `writes` | The record its answer holds, written over cached copies at once. |
| `removes` | The object it deletes, taken out of the cache at once. |
| `keeps` | A query it leaves as it is. |
| `by id` | This query is stale only where an id matches. |
| `all` | This query is stale whatever its ids. |
| `reset` | This query is reset. |

## Settings: `snowmelt.toml`

Put it beside the description, or name another file with `--conventions`. Every key is optional. An
unknown key stops the build, and so does an unknown operation, object or query in `queries`,
`settled` or a table. A name in `keys` or `tenant` is not checked.

A file that uses every setting on the brokerage API:

```toml
# Keys come before the first table.
package = "@app/data"
strip = "/api"
ids = ["Id", "Ids"]
keys = ["symbol"]
tenant = ["user"]
queries = ["screenStocks"]
settled = ["depositToWallet"]

[invalidates]
syncAccounts = ["wallet", "screenStocks"]

[resets]
clearAccount = ["wallet"]

[keeps]
updateWalletTransaction = ["getPortfolioAnalytics"]

[only]
renameMergedPortfolio = ["getMergedPortfolio"]

[removes]
removeWatchlistItem = ["item"]

[writes]
depositToWallet = []
```

The tables hold exceptions that the description cannot say. They are not a list of every mutation:
check with `explain` what the plan already finds before you add a line. Nothing warns about an
`[invalidates]` line that the plan already covers.

### How names are read

#### `package`

Text, default `"data"`. The `name` in the generated `package.json`.

#### `strip`

Text, default empty. A prefix removed from every path before objects are found, in whole segments:
`/api` changes `/api/wallets` and not `/apis`. The calls still use the full path.

#### `ids`

Two texts, default `["Id", "Ids"]`. How the name of one id ends, then the name of many. For
`book_id` and `book_ids`:

```toml
ids = ["_id", "_ids"]
```

With the wrong endings the plan has few links and nothing warns, because no field looks like an id.
Look at the `found` line of `build`: `0 belongs-to links` in an API whose records name each other
is the sign.

#### `keys`

A list, default empty. Names that are ids as they are, each its own object: `keys = ["isbn"]` makes
`isbn` an object, and `isbns` a list of its ids. A key cannot start with `/`.

#### `tenant`

A list of objects, default `["user"]`. Objects that are on every record. A `userId` on every row
would link everything to the user, so a field that names one of these is no link. Your list replaces
the default: write `["user", "organization"]` to add one, `[]` for none.

### What an operation is

#### `queries`

A list of operations, default empty. A `POST` that only reads. It is planned and written as a query:
it refreshes nothing, mutations make it stale, and the package has it as `api.screenStocks(input)`.
Only a `POST` can be listed.

#### `settled`

A list of mutations, default empty. A listed one refreshes when it fails too, because the server may have
changed something before it refused. There is no answer then, so only the ids of its input count.
Nothing is written or removed after a failure.

### What a mutation makes stale

#### `[invalidates]`

Mutation → objects or queries, beside what the plan finds.

```toml
[invalidates]
# Every wallet, with every object a wallet invalidates, and this one query.
syncAccounts = ["wallet", "listWatchlists"]
```

An object goes stale at every id, with each object in its `Invalidates` column in `REPORT.md`. A
query's name makes that one query stale. Stale data stays on screen while it is fetched again.

#### `[resets]`

Mutation → objects or queries, as in `[invalidates]`. The cached data is dropped, so the screen shows
loading until the new answer. Use it where the mutation replaced the data, such as a switch of
account. What is in both tables is reset.

Either way a fetch in flight when the mutation succeeds is aborted; after an invalidation it is sent
again, and whoever awaits it gets the new answer.

#### `[keeps]`

Mutation → objects or queries that it leaves as they are, whatever the plan finds.

```toml
[keeps]
depositToWallet = ["getPortfolioAnalytics"]   # this one query
renamePortfolio = ["position"]                # every query that lists or has ids of a position
```

A line that keeps nothing the mutation would make stale is refused, so one that is no longer needed
is found.

#### `[only]`

Mutation → the only objects or queries it makes stale, in place of what the plan finds.

```toml
[only]
renameMergedPortfolio = ["getMergedPortfolio"]
renamePortfolio = []                          # refreshes nothing
```

Each is stale at every id, and an object here does not bring the objects it invalidates. A query
added to the API later is not refreshed either, so prefer `[keeps]` when only a few queries are
wrong. A mutation here cannot be in `[invalidates]`, `[resets]` or `[keeps]`.

### What the answer shows at once

Before any refetch the package writes the record a mutation answers with over its cached copies, and
takes what a `DELETE` removed out of the cache. These two tables correct that. They do not change
what the mutation makes stale.

#### `[removes]`

Mutation → the objects it deletes, each by the id in the mutation's path.

```toml
[removes]
removeWatchlistItem = ["item"]   # DELETE /watchlists/{watchlistId}/items/{itemId}
deleteWallet = []                # turns off the removal the plan found
```

The plan finds a removal itself only for a `DELETE` on a path that ends in its only id. An object with no
id in the path is refused, and so is an empty list where the plan found no removal.

#### `[writes]`

Mutation → an empty list, the only value it takes. It keeps the answer out of every cached query.
It is refused where the plan writes nothing.

```toml
[writes]
depositToWallet = []
```

## The generated package

The run time imports `@tanstack/query-core`. Install it beside your framework's package, at the same
version; the generated `package.json` says the range.

Import from the `src` folder of the output, as in `./data/src`. In a workspace, add the output
folder as a package and import it by its `package` name. It is TypeScript source, so it needs a
bundler (`"moduleResolution": "bundler"`).

```ts
import { QueryClient } from '@tanstack/react-query';
import { createData } from './data/src';
import { request } from './request'; // docs/api-client.md

export const { api, mutationCache, invalidate } = createData({ request });
export const queryClient = new QueryClient({ mutationCache });
```

Without `mutationCache` in the `QueryClient`, no mutation refreshes anything.
[Connecting an API client](https://github.com/kasvith/snowmelt/blob/main/docs/api-client.md) describes `request`.

| Operation | In `api` | Use |
| --- | --- | --- |
| `GET`, or a `POST` in `queries` | a function that returns query options | `useQuery(api.getWallet({ id }))` |
| `PUT`, `PATCH`, `DELETE` | mutation options | `useMutation(api.deleteWallet)` |
| any other `POST` | mutation options with `.query(input)` | `useMutation(api.depositToWallet)`, `useQuery(api.screenStocks.query({ body }))` |

- **The input is one flat object:** path and query parameters by name, and the body under `body`:
  `deposit.mutate({ id, body: { amount: 10 } })`.
- **Options are plain TanStack options.** Spread them to add or override any:
  `useQuery({ ...api.getWallet({ id }), staleTime: 60_000 })`. Keep `mutationKey` and `queryKey`: the
  plan finds an operation by them.
- **A query key is `[operation, input]`,** typed with its data, so
  `queryClient.getQueryData(api.getWallet({ id }).queryKey)` is a `Wallet | undefined`.
- **`.query()` is not planned.** No mutation makes such a query stale. List the `POST` in
  [`queries`](#queries) when one should.

### `invalidate`

For a change that no mutation of this client made, such as a message on a socket. It takes object
names and ids and follows the same plan:

```ts
invalidate(queryClient, { wallet: ['w1'] });
```

This makes stale every query that shows wallet `w1`, every list of wallets, and every query of the
objects a wallet invalidates. Name such an object too, to narrow it to its own ids:
`{ wallet: ['w1'], portfolio: ['p1'] }`.

### One call without snowmelt

A mutation with this `meta` refreshes, writes and removes nothing, so the screen does it all itself:

```ts
useMutation({ ...api.renamePortfolio, meta: { snowmelt: false }, onMutate: /* its own */ });
```
