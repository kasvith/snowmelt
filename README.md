# snowmelt

[![CI](https://github.com/kasvith/snowmelt/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kasvith/snowmelt/actions/workflows/ci.yml)
[![npm](https://img.shields.io/npm/v/snowmelt)](https://www.npmjs.com/package/snowmelt)
[![Release](https://img.shields.io/github/v/release/kasvith/snowmelt)](https://github.com/kasvith/snowmelt/releases/latest)
[![License](https://img.shields.io/github/license/kasvith/snowmelt)](LICENSE)

Reads an API description (OpenAPI 3), works out at build time which cached queries each mutation
makes stale, and writes a typed TanStack Query package with a tiny run time. A screen calls the
mutation; the queries it made stale are fetched again, with no list of keys kept by hand.

- [Usage](#usage): commands, flags, exit codes and warnings
- [Settings](#snowmelttoml): every key of `snowmelt.toml`
- [Using the package](#using-the-package): queries, mutations, `invalidate`
- [Usage guide](https://github.com/kasvith/snowmelt/blob/main/docs/usage.md): each option in depth, with examples, and which one fixes what.
  **Coding agents: read it before you edit `snowmelt.toml` or write invalidation code.**
- [Agent skill](#agent-skill): the same for a coding agent, installed in your project
- [Connecting an API client](https://github.com/kasvith/snowmelt/blob/main/docs/api-client.md): the `request` function

## Install

Run it without installing it; the three lines do the same:

```sh
npx snowmelt build api.json --out src/data
pnpm dlx snowmelt build api.json --out src/data
bunx snowmelt build api.json --out src/data
```

Or pin it in a project, so its scripts and CI can call `snowmelt`:

```sh
pnpm add -D snowmelt    # or: npm install -D snowmelt, bun add -d snowmelt
```

The npm packages carry the same prebuilt binaries as the releases and need no install script.
Without Node, install the binary alone:

```sh
curl -fsSL https://raw.githubusercontent.com/kasvith/snowmelt/main/install.sh | sh
```

`SNOWMELT_VERSION` picks a version (default: the latest release), `SNOWMELT_INSTALL_DIR` the folder
(default: `~/.local/bin`). Prebuilt for Linux (x86_64, aarch64), macOS (Intel, Apple silicon) and
Windows (x86_64, through Git Bash). From source:

```sh
cargo install --git https://github.com/kasvith/snowmelt
```

## Usage

```sh
snowmelt build <definition> --out <folder>     # write the package, plan.json and REPORT.md
snowmelt explain <definition> <operation>      # one operation and every operation its plan joins
snowmelt check <definition> --out <folder>     # fail when the folder differs from what build writes
```

Try it on the example in this repository, a small brokerage API:

```sh
snowmelt explain tests/fixtures/brokerage.json depositToWallet --conventions tests/fixtures/brokerage.toml
```

The definition is OpenAPI 3 as JSON.

| Flag | Commands | What it does |
| --- | --- | --- |
| `--out <folder>` | `build`, `check` | The output folder. Required. |
| `--conventions <file>` | all | The settings file. Default: a `snowmelt.toml` beside the definition. |
| `--format <input>` | all | `openapi` or `model`. Default: the kind the text is. |
| `--target <output>` | all | `typescript-tanstack` (default) or `model`. |
| `--deny <warning kind>` | `build` | Fail when a warning of that kind exists. Repeat it for more kinds. |

Exit code 0 is success. 1 means that `check` found a difference or `--deny` found a warning. 2 means
that nothing was done: a wrong argument, an unreadable file or a refused setting.

After a build, read `REPORT.md` in the output folder: the objects, their relations and every warning
in full. Then ask `explain` about a mutation, correct the plan in [`snowmelt.toml`](#snowmelttoml),
and build again. Do not edit the generated files.

### Agent skill

[skills/snowmelt](https://github.com/kasvith/snowmelt/tree/main/skills/snowmelt) teaches a coding agent the commands, the settings and
the package. Add it to the project that uses snowmelt:

```sh
npx skills add kasvith/snowmelt
```

Or copy the folder to where your agent reads skills, such as `.claude/skills/`.

### Warnings

`build` prints each kind with a count, and `REPORT.md` lists every item.

| Kind | What it means | What to do |
| --- | --- | --- |
| `no-invalidation` | A mutation makes no query stale. | Name what it changes in `[invalidates]`, or list it in `queries` if it only reads. One that changes no cached data, such as sending a message, keeps this warning. |
| `no-response` | An operation describes no response: a query is typed `unknown`, and a mutation carries no id in its answer. | Describe the response in the API description. |
| `unmatched-id` | A field looks like an id and names no object. | Add the name to `keys`, or change `ids` if the API ends id names another way. |
| `loose-match` | An id name matched an object by its ending, such as `sourceWalletId` as `wallet`. | Check that the match is right. |
| `optional-id` | A mutation's only ids of an object are in request fields that may be left out, so the object's queries may not refresh. | Name the object in `[invalidates]`. |
| `bad-ref` | A `$ref` leads nowhere. | Fix the API description. |
| `cut` | A schema is too deep or too large to walk in full, so ids past the cut are not found. | Name what is missed in `[invalidates]`. |
| `name-clash` | Two names would be written as one, so one was changed. | Rename one in the API description if the new name matters. |
| `unknown-type` | A schema part says no type and is written as `unknown`. | Give it a type in the API description. |

## Using the package

The package makes no HTTP call. Give it one function, `request`, that sends a call with `fetch` or
with the API client you already have:

```ts
import { QueryClient, useMutation, useQuery } from '@tanstack/react-query';
import { createData, type Request } from './data/src'; // `src` in the folder of --out

const request: Request = async ({ method, path, body, signal }) => {
  const response = await fetch(`https://api.example.com${path}`, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? null : JSON.stringify(body),
    signal: signal ?? null,
  });
  if (!response.ok) throw new Error(`${method} ${path}: ${response.status}`);
  return response.json();
};

export const { api, mutationCache, invalidate } = createData({ request });
export const queryClient = new QueryClient({ mutationCache });

// In a component: the deposit makes the wallet stale, so it is fetched again.
const wallet = useQuery(api.getWallet({ id }));
const deposit = useMutation(api.depositToWallet);
// In a handler. The input is flat: path and query parameters by name, the body under `body`.
deposit.mutate({ id, body: { amount: 10 } });
```

The run time imports `@tanstack/query-core`: install it at the version of your framework's package.

- **Any option can be added or overridden:** `useQuery({ ...api.getWallet({ id }), staleTime: 60_000 })`.
- **A `POST` can run as a query:** `useQuery(api.screenStocks.query({ body }))`. Mutations make it stale
  only when `queries` in `snowmelt.toml` lists it; it is then `api.screenStocks({ body })`.
- **A change that no mutation made,** such as a socket message:
  `invalidate(queryClient, { wallet: ['w1'] })` refreshes what shows that wallet, by the same plan.
- **One call without snowmelt:** `meta: { snowmelt: false }`, see below.

A call also carries `operation`, `params` and `query`. [docs/api-client.md](https://github.com/kasvith/snowmelt/blob/main/docs/api-client.md)
describes every field, a complete `fetch` request, and how to forward to an existing client.

### What a mutation's answer shows at once

A refetch takes a round trip. Before it, the package uses what the mutation's answer already says:

- **A written record:** where the answer is a named record with an id, such as the `Wallet` a
  deposit answers with, it replaces every cached copy of that record with the same id, in a detail
  query and in lists. A copy of another record of the same object is left for the refetch.
- **A removed object:** after a `DELETE` on a path that ends in its only id, such as
  `DELETE /wallets/{id}`, the object's rows leave cached lists, and a query that asks for it by
  that id leaves the cache.

Every query the mutation makes stale is still fetched again, so the server has the last word. A
created object is not put into lists, where its place and the filters are not known: the refetch
shows it. A query the mutation resets or keeps is not touched.

A screen that keeps its own cache for one mutation, such as an optimistic update, turns all of
this off for that call (`[removes]` and `[writes]` in `snowmelt.toml` turn one of them off for
every call of a mutation):

```ts
useMutation({ ...api.renameWallet, meta: { snowmelt: false }, onMutate: /* its own */ });
```

## snowmelt.toml

Settings live in a `snowmelt.toml` beside the definition. Every key is optional. An unknown key,
operation or object in a table is refused. The tables hold exceptions that the description cannot say, never a full list of
mutations: see first what `explain` says the plan already finds.

| Key | Value | Use it when |
| --- | --- | --- |
| `package` | text, default `"data"` | The generated package needs a name. |
| `strip` | text, default none | Every path starts with a prefix, such as `/api`. |
| `ids` | two endings, default `["Id", "Ids"]` | Ids are named another way: `["_id", "_ids"]`. |
| `keys` | names, default none | An id has no such ending, such as `isbn`. Each is its own object. |
| `tenant` | objects, default `["user"]` | An object is on every record, so a field that names it is no link. |
| `queries` | `POST` operations | A `POST` only reads, such as a search. It is planned and written as a query. |
| `settled` | mutations | A mutation can change something and still fail. It refreshes then too. |
| `[invalidates]` | mutation → objects or queries | A mutation refreshes too little. Adds to what the plan finds, at every id. |
| `[resets]` | mutation → objects or queries | Old data must leave the screen at once. Drops it and shows loading. |
| `[keeps]` | mutation → objects or queries | A mutation refreshes a query it does not change. |
| `[only]` | mutation → objects or queries, or `[]` | You know all that a mutation changes. Replaces what the plan finds; `[]` refreshes nothing. |
| `[removes]` | mutation → objects, or `[]` | The plan missed what a `DELETE` removes, as on a path with two ids. `[]` turns off a removal it got wrong. |
| `[writes]` | mutation → `[]` | The answer of a mutation must not be written into cached queries. |

```toml
strip = "/api"
queries = ["screenStocks"]
settled = ["depositToWallet"]

[invalidates]
syncAccounts = ["wallet"]                # an object: every wallet, and what a wallet invalidates

[resets]
clearAccount = ["wallet"]

[keeps]
updateWalletTransaction = ["getPortfolioAnalytics"]   # a query: this one alone

[only]
renameMergedPortfolio = ["getMergedPortfolio"]

[removes]
removeWatchlistItem = ["item"]           # DELETE /watchlists/{watchlistId}/items/{itemId}

[writes]
depositToWallet = []
```

An operation is named by its `operationId`, an object as `REPORT.md` lists it. The
[usage guide](https://github.com/kasvith/snowmelt/blob/main/docs/usage.md#settings-snowmelttoml) has the rules of each key and what is refused.

## Adding an input or an output

The modules are `src/input/` (inputs), `src/model.rs` (the model), `src/analysis/` (the plan) and
`src/output/` (targets). No other file names an input or a target.

- **An input:** implement `Input` (`src/input/mod.rs`): `name` is what `--format` takes, `detects`
  says whether a text is of this kind, and `read` turns the text into a `Model` and the warnings of
  reading it (`Read { model, kind }`). Put it in `src/input/<name>.rs`, add one line to `INPUTS`.
- **An output:** implement `Output` (`src/output/mod.rs`): `name` is what `--target` takes, and
  `write` turns a `Compiled` into files and the warnings of writing them (`Written`). Put it in
  `src/output/<name>.rs` and add one line to `OUTPUTS`. Its reserved words and renames stay in it.
- **A fixed run time** (code the target copies as it is) lives in `runtime/<target>/`, read with
  `include_str!`, with its tests beside it; `src/output/typescript.rs` writes types and is shared.
- **For free, and not to be skipped:** `compile` checks every model whatever input read it
  (`Model::settle`: names, references, path fields, the body, loops of type aliases), and `emit`
  writes `plan.json` and `REPORT.md` for every target.
- **Tests:** rule tests in `tests/rules.rs`, a round trip through `--target model` in
  `tests/model.rs`, snapshots in `tests/snapshots.rs`.

## Development

Needs Rust, Node 22.13 or later and pnpm. Run `pnpm install` once, then:

```sh
pnpm test            # build the binary, then the Rust, run-time and end-to-end tests
pnpm lint            # clippy and oxlint
pnpm type-check      # tsc
pnpm format          # rustfmt and oxfmt; `pnpm format:check` only checks
```

The end-to-end tests use `target/release/snowmelt`, or the binary `SNOWMELT_BIN` names. [PLAN.md](PLAN.md)
says where the project is going, [AGENTS.md](AGENTS.md) how to work on it.

## When TanStack changes

- **Generated:** only `src/runtime.ts` and `package.json` name TanStack. The run time is
  `runtime/typescript-tanstack/runtime.ts`, copied byte for byte.
- **Rust:** only `src/output/typescript_tanstack.rs` names it. The peer range in the generated
  `package.json` is `QUERY_CORE` there.
- **A bump:** change `QUERY_CORE` and the `@tanstack/*` devDependencies in `package.json`. Keep the
  three `@tanstack/*` packages on one version, so there is one `@tanstack/query-core`.
- **Then run:** `cargo build --release` (the end-to-end tests use that binary), `cargo test`
  (`tests/snapshots.rs` holds `package.json`; `tests/typescript.rs` fails when another file names
  TanStack), `pnpm exec tsc --noEmit` (`runtime.test-d.ts`) and `pnpm exec vitest run` (the run
  time, its fuzz test, and `e2e/hooks.ts`: React and Vue take the queries and mutations as options).

## License

[Apache-2.0](LICENSE)
