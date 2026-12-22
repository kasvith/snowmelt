import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  chmodSync,
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { binary, tool } from './packages';

const version = /^version = "(.*)"$/m.exec(readFileSync(join(tool, 'Cargo.toml'), 'utf8'))?.[1];
const temporary = mkdtempSync(join(tmpdir(), 'thence-npm-'));
afterAll(() => rmSync(temporary, { recursive: true, force: true }));

const run = (command: string, args: string[]) => {
  const { status, stdout, stderr } = spawnSync(command, args, { encoding: 'utf8' });
  return { status, stdout, stderr };
};

describe('the npm launcher', () => {
  const platform = `thence-${process.platform}-${process.arch}`;
  const file = process.platform === 'win32' ? 'thence.exe' : 'thence';

  /** A `node_modules/` with the launcher, as a package manager lays it out. */
  const project = (name: string) => {
    const modules = join(temporary, name, 'node_modules');
    cpSync(join(tool, 'npm/thence'), join(modules, 'thence'), { recursive: true });
    return modules;
  };
  const launch = (modules: string, ...args: string[]) =>
    run(process.execPath, [join(modules, 'thence/bin/thence.js'), ...args]);

  let installed: string;
  beforeAll(() => {
    installed = project('installed');
    mkdirSync(join(installed, platform, 'bin'), { recursive: true });
    copyFileSync(binary, join(installed, platform, 'bin', file));
  });

  it('runs the binary of this platform', () => {
    expect(launch(installed, '--version')).toStrictEqual({
      status: 0,
      stdout: `thence ${version}\n`,
      stderr: '',
    });
  });

  it('passes the exit status and the message of a failing command through', () => {
    for (const args of [['explain', 'missing.json', 'getPet'], ['--no-such-option']]) {
      const direct = run(binary, args);
      expect(direct.status).toBeGreaterThan(0);
      expect(direct.stderr).not.toBe('');
      expect(launch(installed, ...args)).toStrictEqual(direct);
    }
  });

  it('passes arguments with spaces through', () => {
    const definition = join(temporary, 'a pet store.json');
    copyFileSync(join(tool, 'tests/fixtures/petstore.json'), definition);
    const out = join(temporary, 'a data package');
    expect(launch(installed, 'build', definition, '--out', out).status).toBe(0);
    expect(existsSync(join(out, 'plan.json'))).toBe(true);
  });

  it('names the package that is missing', () => {
    const { status, stdout, stderr } = launch(project('without'), '--version');
    expect({ status, stdout }).toStrictEqual({ status: 1, stdout: '' });
    expect(stderr).toContain(`the package ${platform},`);
    expect(stderr).toContain('optional dependencies');
    expect(stderr).toContain('cargo install --git https://github.com/kasvith/thence');
  });

  it('says so when the binary cannot be started', () => {
    const modules = project('broken');
    mkdirSync(join(modules, platform, 'bin'), { recursive: true });
    writeFileSync(join(modules, platform, 'bin', file), '');
    const { status, stderr } = launch(modules, '--version');
    expect(status).toBe(1);
    expect(stderr).toContain('thence: cannot run ');
  });
});

const platforms = {
  'thence-darwin-arm64': ['darwin', 'arm64', 'thence-aarch64-apple-darwin.tar.gz'],
  'thence-darwin-x64': ['darwin', 'x64', 'thence-x86_64-apple-darwin.tar.gz'],
  'thence-linux-arm64': ['linux', 'arm64', 'thence-aarch64-unknown-linux-musl.tar.gz'],
  'thence-linux-x64': ['linux', 'x64', 'thence-x86_64-unknown-linux-musl.tar.gz'],
  'thence-win32-x64': ['win32', 'x64', 'thence-x86_64-pc-windows-msvc.zip'],
} as const;

let skipped = '';
if (process.platform === 'win32') skipped = ' (skipped: the release job packs on Linux)';
else if (spawnSync('zip', ['-v']).status !== 0) skipped = ' (skipped: zip is not installed)';

describe.skipIf(skipped)(`npm/pack.mjs${skipped}`, () => {
  const release = join(temporary, 'release');
  const out = join(temporary, 'packed', 'out');
  const pack = (...args: string[]) => run(process.execPath, [join(tool, 'npm/pack.mjs'), ...args]);
  const manifest = (name: string) =>
    JSON.parse(readFileSync(join(out, name, 'package.json'), 'utf8'));

  beforeAll(() => {
    const built = join(temporary, 'built');
    mkdirSync(built);
    mkdirSync(release);
    for (const [name, [, , asset]] of Object.entries(platforms)) {
      const windows = asset.endsWith('.zip');
      const file = windows ? 'thence.exe' : 'thence';
      copyFileSync(binary, join(built, file));
      // Each asset holds other bytes, so a package with the binary of another platform shows.
      writeFileSync(join(built, file), name, { flag: 'a' });
      chmodSync(join(built, file), 0o755);
      const at = join(release, asset);
      if (windows) execFileSync('zip', ['-qj', at, join(built, file)]);
      else {
        const env = { ...process.env, COPYFILE_DISABLE: '1' };
        execFileSync('tar', ['-czf', at, '-C', built, file], { env });
      }
      const sum = createHash('sha256').update(readFileSync(at)).digest('hex');
      writeFileSync(`${at}.sha256`, `${sum}  ${asset}\n`);
    }
    expect(pack('1.2.3', release, out)).toStrictEqual({ status: 0, stdout: '', stderr: '' });
  });

  it('writes the launcher and one package per platform, and nothing beside them', () => {
    expect(readdirSync(out).sort()).toStrictEqual(['thence', ...Object.keys(platforms)]);
    expect(readdirSync(join(out, '..'))).toStrictEqual(['out']);
  });

  it.each(Object.entries(platforms))('writes %s', (name, [os, cpu]) => {
    expect(manifest(name)).toStrictEqual({
      name,
      version: '1.2.3',
      description: `The thence binary for ${os} ${cpu}`,
      license: 'Apache-2.0',
      repository: { type: 'git', url: 'git+https://github.com/kasvith/thence.git' },
      os: [os],
      cpu: [cpu],
      files: ['bin/'],
      preferUnplugged: true,
    });
    const file = join(out, name, 'bin', os === 'win32' ? 'thence.exe' : 'thence');
    expect(statSync(file).mode & 0o777).toBe(0o755);
    expect(readFileSync(file).subarray(-name.length).toString()).toBe(name);
  });

  it('pins the platform packages in the launcher, which has no install script', () => {
    const checkedIn = JSON.parse(readFileSync(join(tool, 'npm/thence/package.json'), 'utf8'));
    expect(checkedIn).not.toHaveProperty('scripts');
    expect(manifest('thence')).toStrictEqual({
      ...checkedIn,
      version: '1.2.3',
      optionalDependencies: Object.fromEntries(
        Object.keys(platforms).map((name) => [name, '1.2.3']),
      ),
    });
  });

  it('makes npm publish the binary or the launcher and no stray file', () => {
    for (const name of readdirSync(out)) {
      // `./`: npm reads a bare `a/b` as a GitHub repository.
      const packed = execFileSync('npm', ['pack', './', '--dry-run', '--json'], {
        cwd: join(out, name),
        encoding: 'utf8',
        stdio: 'pipe',
      });
      const [{ files }] = Object.values(JSON.parse(packed)) as [{ files: { path: string }[] }];
      const file = { thence: 'thence.js', 'thence-win32-x64': 'thence.exe' }[name] ?? 'thence';
      expect(files.map(({ path }) => path).sort(), name).toStrictEqual([
        'LICENSE',
        'README.md',
        `bin/${file}`,
        'package.json',
      ]);
    }
  });

  const asset = platforms['thence-win32-x64'][2];
  it.each<[string, string, (release: string) => void]>([
    [
      'a wrong sum',
      'does not match its sha256 sum',
      (at) => writeFileSync(join(at, `${asset}.sha256`), `${'0'.repeat(64)}  ${asset}\n`),
    ],
    [
      'an empty sum',
      'does not match its sha256 sum',
      (at) => writeFileSync(join(at, `${asset}.sha256`), ''),
    ],
    ['a missing asset', 'is missing', (at) => rmSync(join(at, asset))],
  ])('stops at %s and leaves nothing', (name, message, damage) => {
    const damaged = join(temporary, name, 'release');
    cpSync(release, damaged, { recursive: true });
    damage(damaged);
    const { status, stderr } = pack('1.2.3', damaged, join(temporary, name, 'out'));
    expect(status).toBe(1);
    expect(stderr).toContain(`${asset} ${message}`);
    expect(readdirSync(join(temporary, name))).toStrictEqual(['release']);
  });

  it('refuses an out folder that exists, an unknown argument and a wrong version', () => {
    const before = readFileSync(join(out, 'thence/package.json'), 'utf8');
    expect(pack('1.2.4', release, out)).toMatchObject({
      status: 1,
      stderr: `pack: ${out} exists already\n`,
    });
    expect(readFileSync(join(out, 'thence/package.json'), 'utf8')).toBe(before);

    const other = join(temporary, 'other');
    expect(pack('1.2.3', release, other, '--force')).toMatchObject({
      status: 1,
      stderr: 'pack: unknown argument --force\n',
    });
    expect(pack('v1.2.3', release, other)).toMatchObject({
      status: 1,
      stderr: 'pack: v1.2.3 is not a version\n',
    });
    expect(pack('1.2.3', release).status).toBe(1);
    expect(existsSync(other)).toBe(false);
  });
});
