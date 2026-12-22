import { execFileSync } from 'node:child_process';
import { copyFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { describe, expect, it } from 'vitest';
import { names, tool, type Name } from './packages';

const tsc = createRequire(import.meta.url).resolve('typescript/bin/tsc');
const e2e = join(tool, 'target/e2e');

/** The strictest settings an app may turn on. */
const compilerOptions = {
  target: 'ES2022',
  module: 'ESNext',
  moduleResolution: 'bundler',
  lib: ['ES2022', 'DOM'],
  types: [],
  strict: true,
  noUncheckedIndexedAccess: true,
  exactOptionalPropertyTypes: true,
  noUnusedLocals: true,
  noUnusedParameters: true,
  noImplicitReturns: true,
  verbatimModuleSyntax: true,
  skipLibCheck: true,
  noEmit: true,
};

/** `tsc` on a package's `src` and the files beside it; it throws with the errors when there are any. */
function typeCheck(name: Name, beside: string[] = []) {
  const config = join(e2e, `tsconfig.${name}.json`);
  const include = [`${name}/src/**/*.ts`, ...beside];
  writeFileSync(config, JSON.stringify({ compilerOptions, include }));
  const started = performance.now();
  try {
    const output = execFileSync(process.execPath, [tsc, '-p', config, '--extendedDiagnostics'], {
      encoding: 'utf8',
    });
    return { output, seconds: (performance.now() - started) / 1000 };
  } catch (error) {
    throw new Error(String((error as { stdout?: unknown }).stdout ?? error));
  }
}

const count = (output: string, label: string) => Number(output.match(`${label}:\\s+(\\d+)`)?.[1]);

describe('the type checker', () => {
  it.each(names.filter((name) => name !== 'brokerage'))('accepts the %s package', (name) => {
    expect(typeCheck(name).seconds).toBeGreaterThan(0);
  });

  it('accepts the brokerage package, a screen that uses it and the requests of the guide, and refuses what the screen must not do', () => {
    copyFileSync(join(tool, 'e2e/screen.ts'), join(e2e, 'screen.ts'));
    copyFileSync(join(tool, 'e2e/request.ts'), join(e2e, 'request.ts'));
    const { output, seconds } = typeCheck('brokerage', ['screen.ts', 'request.ts']);
    const types = count(output, 'Types');
    const instantiations = count(output, 'Instantiations');
    console.info(
      `tsc on the brokerage package: ${seconds.toFixed(2)} s, ${types} types, ${instantiations} instantiations`,
    );
    expect(types).toBeGreaterThan(0);
    expect(instantiations).toBeGreaterThan(0);
  });

  it('lets React and Vue take a query and a mutation as options, with the data typed through the key', () => {
    copyFileSync(join(tool, 'e2e/hooks.ts'), join(e2e, 'hooks.ts'));
    expect(typeCheck('library', ['hooks.ts']).seconds).toBeGreaterThan(0);
  });
}, 120_000);
