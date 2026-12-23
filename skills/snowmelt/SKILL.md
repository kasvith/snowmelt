---
name: snowmelt
description: Use snowmelt, the CLI that turns an OpenAPI description into a typed TanStack Query package that refreshes stale queries by itself. Use this skill whenever a project has a snowmelt.toml, a snowmelt script or a generated folder with plan.json and REPORT.md, and the task touches fetching, mutations, cache invalidation, optimistic updates, stale or missing data on screen, or a changed API description, even if the user does not name snowmelt. Also use it to set snowmelt up in a project.
---

# snowmelt

snowmelt reads an OpenAPI 3 description (JSON) and writes a package of query and mutation options. It
works out at build time which cached queries each mutation makes stale, and the package refreshes them.

So a wrong refresh is a wrong plan. Correct the plan in `snowmelt.toml` and build again. An
`invalidateQueries` call in a screen hides the mistake from every other screen, and an edit to a
generated file is lost at the next build.

## The loop

Find how the project runs it first: a script in `package.json`, the description, the output folder and
any `--conventions` file. Without an installed binary, use `npx snowmelt`.

```sh
snowmelt build api.json --out src/data        # writes the package, plan.json, REPORT.md
snowmelt explain api.json depositToWallet     # what a mutation makes stale, or what makes a query stale
snowmelt check api.json --out src/data        # exit 1 when the output is out of date, for CI
```

1. Run `explain` on the operation in question before you change anything: the plan often has it already.
2. If it is wrong, fix the description when that is at fault (no response schema, a missing id, a bad
   `$ref`). Otherwise add the one line to `snowmelt.toml` that says the exception.
3. Build, run `explain` again to see the change, and read `REPORT.md` for the warnings.
4. Commit the settings and the output together.

Give every command the same `--conventions` and `--target`. `snowmelt build --help` has the other
flags. Exit code 2 means nothing was done, and stderr says why.

## Settings

`snowmelt.toml` sits beside the description. Plain keys come before the first table. Name an operation
by its `operationId` and an object as `## Objects` in `REPORT.md` lists it (`/merged-portfolios` is
`mergedPortfolio`).

| What you see | Setting |
| --- | --- |
| A mutation refreshes too little | `[invalidates]` `syncAccounts = ["wallet"]`: an object with all it is linked to, or one query by name |
| Old data must leave the screen at once, as after a switch of account | `[resets]` `clearAccount = ["wallet"]` |
| A mutation refreshes a query it does not change | `[keeps]` `depositToWallet = ["getPortfolioAnalytics"]` |
| A mutation refreshes far too much, and you know all it changes | `[only]` `renamePortfolio = ["getPortfolio"]`, or `[]` for nothing |
| A deleted row stays until the refetch, on a path with two ids | `[removes]` `removeWatchlistItem = ["item"]` |
| A row leaves the cache though it was not deleted | `[removes]` `deleteWallet = []` |
| A mutation's answer must not be shown, as for a preview | `[writes]` `depositToWallet = []`, the only value it takes |
| A `POST` only reads, such as a search | `queries = ["screenStocks"]` |
| A mutation can change something and still fail | `settled = ["depositToWallet"]` |
| Almost no links are found, and ids are named `book_id` | `ids = ["_id", "_ids"]` |
| An id has no such ending, such as `isbn` | `keys = ["isbn"]` |
| Everything is linked to the object that owns every record | `tenant = ["user", "organization"]`, which replaces the default `["user"]` |
| Every path starts with a prefix | `strip = "/api"` |
| The package needs a name | `package = "@app/data"` |

Prefer `[keeps]` to `[only]`: a query added to the API later is not refreshed by an `[only]` mutation.
A mutation that changes no cached data keeps its `no-invalidation` warning. Leave it, and do not
invent an effect to silence it.

## The package

```ts
import { createData } from './data/src'; // `src` in the output folder

const { api, mutationCache, invalidate } = createData({ request }); // `request` sends each call
const queryClient = new QueryClient({ mutationCache }); // without it nothing is refreshed

useQuery({ ...api.getWallet({ id }), staleTime: 60_000 }); // spread to add or override options
const deposit = useMutation(api.depositToWallet);
deposit.mutate({ id, body: { amount: 10 } }); // path and query parameters by name, then `body`
useQuery(api.screenStocks.query({ body })); // a POST as a query; `queries` makes mutations refresh it
```

- Keep `queryKey` and `mutationKey` as they are. The plan finds an operation by them.
- Install `@tanstack/query-core` at the version of the framework's package.
- For a change that no mutation made, such as a socket message, call
  `invalidate(queryClient, { wallet: ['w1'] })`. It follows the same plan.
- For a screen that does its own optimistic update, turn snowmelt off for that call with
  `useMutation({ ...api.renamePortfolio, meta: { snowmelt: false }, onMutate })`. It then refreshes
  nothing, so the screen does that too.

## More

- Each setting in depth, and how to read `explain`:
  https://github.com/kasvith/snowmelt/blob/main/docs/usage.md
- Writing `request` around `fetch` or an existing client:
  https://github.com/kasvith/snowmelt/blob/main/docs/api-client.md
