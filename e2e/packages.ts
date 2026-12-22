import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The repository root. */
export const tool = fileURLToPath(new URL('..', import.meta.url));
/** An installed release when `SNOWMELT_BIN` names one, else what `cargo build --release` makes here. */
export const binary =
  process.env.SNOWMELT_BIN ??
  join(tool, 'target/release', process.platform === 'win32' ? 'snowmelt.exe' : 'snowmelt');

/** The packages the end-to-end tests build, each from a fixture. */
export const packages = {
  brokerage: [
    join(tool, 'tests/fixtures/brokerage.json'),
    '--conventions',
    join(tool, 'tests/fixtures/brokerage.toml'),
  ],
  petstore: [join(tool, 'tests/fixtures/petstore.json')],
  library: [
    join(tool, 'tests/fixtures/library.json'),
    '--conventions',
    join(tool, 'tests/fixtures/library.toml'),
  ],
  // Operations and schemas named like keywords, `Object` members and the generated types.
  odd: [join(tool, 'tests/fixtures/odd.json')],
};
export type Name = keyof typeof packages;
export const names = Object.keys(packages) as Name[];

/** Inside `target/`, so `@tanstack/query-core` resolves from here and nothing is left in the repo. */
export const folder = (name: Name) => join(tool, 'target/e2e', name);

/** Runs the built binary; `build` and `check` take the definition first, then `--out`. */
export const snowmelt = (command: 'build' | 'check', name: Name, out = folder(name)) => {
  const [definition = '', ...rest] = packages[name];
  return execFileSync(binary, [command, definition, '--out', out, ...rest], {
    encoding: 'utf8',
  });
};
