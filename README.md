# thence

[![CI](https://github.com/kasvith/thence/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/kasvith/thence/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/kasvith/thence)](LICENSE)

Reads an API description (OpenAPI 3), works out at build time which cached queries each mutation
makes stale, and writes a typed TanStack Query package with a tiny run time. A screen calls the
mutation; the queries it made stale are fetched again, with no list of keys kept by hand.

## Install

Run it without installing it; the three lines do the same:

```sh
npx thence build api.json --out src/data
pnpm dlx thence build api.json --out src/data
bunx thence build api.json --out src/data
```

Or pin it in a project, so its scripts and CI can call `thence`:

```sh
pnpm add -D thence    # or: npm install -D thence, bun add -d thence
```

The npm packages carry the same prebuilt binaries as the releases and need no install script.
Without Node, install the binary alone:

```sh
curl -fsSL https://raw.githubusercontent.com/kasvith/thence/main/install.sh | sh
```

`THENCE_VERSION` picks a version (default: the latest release), `THENCE_INSTALL_DIR` the folder
(default: `~/.local/bin`). Prebuilt for Linux (x86_64, aarch64), macOS (Intel, Apple silicon) and
Windows (x86_64, through Git Bash). From source:

```sh
cargo install --git https://github.com/kasvith/thence
```

## Usage

```sh
thence build <definition> --out <folder>     # write the package, plan.json and REPORT.md
thence explain <definition> <operation>      # one operation and every operation its plan joins
thence check <definition> --out <folder>     # fail when the folder differs from what build writes
```

Try it on the example in this repository, a small brokerage API:

```sh
thence explain tests/fixtures/brokerage.json depositToWallet --conventions tests/fixtures/brokerage.toml
```

Each takes `--conventions <file>` (default: a `thence.toml` beside the definition), `--format <input>`
(default: the kind the text is) and `--target <output>` (default: `typescript-tanstack`). `build`
also takes `--deny <warning kind>`. `thence build --help` lists the names.

## Using the package

The package makes no HTTP call. Give it one function, `request`, that sends a call with `fetch` or
with the API client you already have:

```ts
import { QueryClient, useMutation, useQuery } from '@tanstack/react-query';
import { createData, type Request } from './data';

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

export const { api, mutationCache } = createData({ request });
export const queryClient = new QueryClient({ mutationCache });

// In a component: the deposit makes the wallet stale, so it is fetched again.
const wallet = useQuery(api.getWallet({ id }));
const deposit = useMutation(api.depositToWallet);
```

A call also carries `operation`, `params` and `query`. [docs/api-client.md](docs/api-client.md)
describes every field, a complete `fetch` request, and how to forward to an existing client.

## thence.toml

Every key is optional.

- `package`: the name of the generated package.
- `strip`: a prefix removed from every path before objects are found.
- `ids`: how an id name ends, one then many (default: `["Id", "Ids"]`).
- `keys`: names that are ids as they are, each its own object.
- `tenant`: objects that are on every record, so a field that names one is no link (default: `["user"]`).
- `[invalidates]`: mutation → objects it makes stale at every id, beside what the plan finds.
- `[resets]`: mutation → objects whose queries are reset.

```toml
[invalidates]
syncShelves = ["book", "shelf"]

[resets]
clearLibrary = ["book", "loan"]
```

Both tables also reach every object that a listed object invalidates. Invalidate when the data is
out of date: it stays on screen while it is fetched again. Reset when the mutation replaced it: the
cached data is dropped, so the screen shows loading until the new answer. Either way a fetch in
flight when the mutation succeeds is aborted; after an invalidation it is sent again, and whoever
awaits it gets the new answer.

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

The end-to-end tests use `target/release/thence`, or the binary `THENCE_BIN` names. [PLAN.md](PLAN.md)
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
