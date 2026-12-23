# Plan

## Goal

One compiler turns an API description into a typed data package. It answers "which queries does this
mutation make stale?" at build time, from the graph of objects in the description, so applications
stop writing invalidation code by hand. The same plan is meant to drive TypeScript, Rust and Swift
clients.

## Works today

- **Input:** OpenAPI 3.
- **Output:** TypeScript for TanStack Query. It has query options a caller can spread and override,
  typed keys, and one `MutationCache` handler.
- **Analysis:** finds objects from paths and id fields, and belongs-to and has-many links between
  them. It locates ids in inputs and responses. Three join rules decide what a mutation does to a
  query: every copy is stale, the copies with a matching id are stale, or it is untouched. The
  result is `plan.json`, plan version 4.
- **Shown at once:** a record a mutation answers with replaces its cached copies, and an object a
  `DELETE` removes leaves lists and the cache, before any refetch. `meta: { snowmelt: false }`
  turns the package off for one call.
- **`snowmelt.toml`:** `package`, `strip`, `ids`, `keys`, `tenant`, `queries` and `settled`, and the tables `[invalidates]`
  and `[resets]` for account-wide mutations the description cannot express. Either table takes a
  query's name too, for a link to one query. `[keeps]` names the queries a mutation leaves as they
  are, and `[only]` the only ones it makes stale. `[removes]` and `[writes]` correct what
  the plan found a mutation's answer shows at once.
- **API client:** the package sends every call through one `request` function, written around
  `fetch` or an existing client ([docs/api-client.md](docs/api-client.md)).
- **Run time:** after a successful mutation, matching queries are invalidated or reset. A fetch in
  flight is aborted and sent again, so an answer from before the change is not kept. A first load
  whose ids are only in its answer is treated as a match.
- **Commands:** `build`, `explain` and `check`, and a report (`REPORT.md`) of what could not be planned.
- **Tests:** unit tests per rule, property tests for the compiler, a 3,000-case fuzz of the run time
  against an independent oracle, and end-to-end builds of example APIs type-checked with React and Vue.
- **Releases:** a workflow for Linux, macOS and Windows, an install script, and npm packages for
  `npx`, `pnpm dlx` and `bunx`.

Measured on one production API description with 634 operations:

- 271 of 283 mutations are planned, with 5,515 links from a mutation to a query.
- The generated package can replace about 10,000 lines of hand-written data-layer code.

## Next, in order

1. **Adopt it in a real application.** Generate the package in CI with `snowmelt check`. Move one
   screen, then one feature at a time. Measure what is deleted.
2. **Close the gaps** found by reading the output for the production API by hand:
   - A response without a schema becomes `Query<unknown>`. The report undercounts these, because it
     does not list non-JSON responses.
   - Every POST gets `.query()`. A search is told from a command only where `queries` in
    `snowmelt.toml` declares it.
   - Streams, exports and downloads are emitted as ordinary queries and mutations.
   - Header and cookie parameters are dropped without a line in the report.
   - A call does not carry the media type of its body, so `request` cannot tell JSON from a form.
   - Some object names are wrong: bad singulars (`series`), path words read as objects (`sync`,
     `default`, `upcoming`), and two objects that share one name.
   - A mutation whose path ends in such a word can refresh nothing.
   - A refused declaration is reported under the path of the description, not of the settings file.
   - Nothing warns about a declaration the plan already covers.
3. **Close or document the run-time limits:**
   - two answers delivered in the same tick;
   - a reset entry that is off screen is not garbage collected until it is observed again;
   - a query hydrated without a fetch function cannot be sent again;
   - persisted caches miss when key shapes change.
4. **Declared effects in the description:** an `x-invalidates` extension as an alternative to the
   settings table.
5. **Inputs:** GraphQL.
6. **Outputs:** a Rust run time and a Swift run time that load the same plan and apply the same rules.
7. **Distribution:** crates.io and a PowerShell installer.

## Not planned

- Guessing account-wide effects.
- Invalidation maps kept by hand.
- Deciding at run time what the compiler can decide.
