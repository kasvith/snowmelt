import { existsSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { binary, names, snowmelt, tool } from './packages';

/** Builds the packages once per run with a binary built or installed beforehand; it never compiles. */
export default function setup() {
  if (!existsSync(binary)) {
    const message = `${binary} is missing: run \`cargo build --release\` first, or set SNOWMELT_BIN to a snowmelt binary.`;
    throw Object.assign(new Error(message), { stack: message });
  }
  rmSync(join(tool, 'target/e2e'), { recursive: true, force: true });
  for (const name of names) snowmelt('build', name);
}
