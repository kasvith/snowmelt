# Working in this repository

Guidelines for people and coding agents.

## What snowmelt is

snowmelt reads an API description and writes a typed data package for an application.
It works out at build time which cached queries each mutation makes stale.
The generated package applies that plan, so the application holds no invalidation code.

## Layout

- `src/`: the compiler. `input/` reads descriptions, `analysis/` makes the plan, `output/` writes packages.
- `runtime/typescript-tanstack/`: the run time copied into every generated package, with its unit and fuzz tests.
- `e2e/`: end-to-end tests. They build packages with the release binary and type-check and run them.
- `tests/`: Rust tests, `fixtures/`, `snapshots/`, and `install.test.sh` for the install script.
- `npm/`: the npm launcher package, and `pack.mjs`, which makes the npm packages of a release.
- `docs/`: guides for users. `e2e/request.ts` holds the code of `docs/api-client.md`. Change them together.
- `skills/snowmelt/`: the skill for coding agents that use snowmelt in an application. A setting is named
  in `--help`, `README.md`, `docs/usage.md` and here; `tests/cli.rs` checks it.
- `install.sh`: installs a released binary on Linux, macOS and Windows (Git Bash).
- `.github/workflows/`: `ci.yml` checks every pull request, `release.yml` publishes a tag.

`README.md` describes the commands, `snowmelt.toml`, and how to add an input or an output. `PLAN.md`
says what works and what comes next.

## Design rules

- Decide at build time and keep the run time tiny. If the compiler can know it, the run time does not work it out.
- The plan is data. `plan.json` holds everything a run time in any language needs to apply it.
- Rules live in the compiler, in `src/analysis/`, never in generated code.
- Inputs and outputs are plug-ins behind the `Input` and `Output` traits. The analysis knows neither.
- Only the TanStack output and its run time name TanStack. Its version range is one constant,
  `QUERY_CORE` in `src/output/typescript_tanstack.rs`.
- The `[invalidates]` and `[resets]` tables of `snowmelt.toml` hold only exceptions the API description
  cannot say. They are never a general invalidation map.
- Do not guess effects the description does not show. Report what could not be planned.

## Names

Use standard technical terms for identifiers and schema keys: objects, queries, mutations,
invalidates, resets. Do not invent plain words for them.

## Code

- Write the minimum that works. No abstraction without a second user, no unused code or arguments.
- No new dependency for what a few lines do.
- Comments are one or two lines in the present tense that say why. No history of the change.
- Rust is formatted with `cargo fmt` (2 spaces), TypeScript with `oxfmt`.

## Tests

- Every rule has a unit test.
- The compiler and the run time each have a fuzz or property test. Its oracle is written from the
  rules and shares no code with what it tests.
- Show that a new test can fail: inject the bug, watch the test go red, restore the code.
- Review snapshot changes line by line. Leave no `*.snap.new` file.
- Keep `tests/fuzz_snowmelt.proptest-regressions`. It grows only by real findings.
- Fixtures are public examples only, never a real or private API description.

## Checks

Install the dependencies once with `pnpm install`, then run all of these before calling work done.
The end-to-end tests use the release binary, so build it first.

```sh
cargo build --release --locked
cargo test --locked
pnpm exec vitest run
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
pnpm exec oxlint .
pnpm exec oxfmt --check runtime e2e npm
pnpm exec tsc --noEmit
sh tests/install.test.sh
shellcheck install.sh tests/install.test.sh
```

`pnpm test`, `pnpm lint`, `pnpm format:check` and `pnpm type-check` group all but the last two.
`SNOWMELT_BIN` names an installed binary for the end-to-end tests to use instead.

## Public repository

Nothing private or related to a customer goes into code, tests, fixtures, documents or commit
messages. That includes company names, internal URLs and paths of your machine.

## Git

- Conventional Commits: `feat:`, `fix:`, `docs:`, `test:`, `ci:`, `chore:` and so on.
- Branches are named `feat/<name>` or `fix/<name>`.
- Agents commit and push only when asked.

## Releasing

1. Raise `version` in `Cargo.toml`, build so `Cargo.lock` follows, and merge.
2. Push the tag `v<version>`. The workflow refuses a tag that differs from `Cargo.toml`.
3. The workflow builds five targets on four machines, one per system; the macOS machine builds both
   of its targets. Before anything is published, each machine packs its binaries and installs them
   with `install.sh` from the packed files, and on Linux and macOS runs the end-to-end tests on the
   installed binary; on Windows it checks only `--version`. Then the workflow publishes the release
   and installs it once from GitHub, on Linux. If that fails, it deletes the release and keeps the tag.
4. When the repository variable `NPM_PUBLISH` is `true`, the workflow then publishes six packages to
   npm: `snowmelt` and one per platform under the scope `@kasvith`. It runs the published package with npx, and on Linux also with
   pnpm dlx and bunx.

npm trusts this workflow without a token, but only for packages that exist:

- The first npm version creates the six packages and is published by hand, after the GitHub release of
  that version exists. The platform packages go first, `snowmelt` last:

  ```sh
  gh release download v<version> --dir assets
  node npm/pack.mjs <version> assets out
  npm login
  for package in ./out/@kasvith/* ./out/snowmelt; do npm publish "$package" --access public || break; done
  ```

- Then, on npmjs.com, add `kasvith/snowmelt` with the workflow `release.yml` as trusted publisher on each
  of the six packages, and set the repository variable `NPM_PUBLISH` to `true`. Do it shortly before the
  next release: a new configuration expires unless it publishes within 2 days. From then on the
  workflow publishes to npm.

A released version is never replaced. To ship a change, raise the version. An npm version can never be
replaced or withdrawn, so npm comes after the release is known to install.

A version with a `-` (`0.2.0-rc.1`) is a prerelease. The workflow marks its GitHub release as one, so
`install.sh` serves it only when `SNOWMELT_VERSION` names it, and publishes it to npm under the tag
`next`, not `latest`. By hand, add `--tag next` to `npm publish`.

The asset names in `release.yml`, `install.sh` and `npm/pack.mjs` must agree. Change them together. The
platform table of the npm packages lives in `npm/pack.mjs` and must agree with the targets in `release.yml`.
