// Makes the npm packages of a release, each folder ready for `npm publish`:
//   node npm/pack.mjs <version> <assets folder> <out folder>
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/** Release target to npm `os` and `cpu`. The targets are those of `release.yml`. */
const platforms = {
  'x86_64-unknown-linux-musl': ['linux', 'x64'],
  'aarch64-unknown-linux-musl': ['linux', 'arm64'],
  'x86_64-apple-darwin': ['darwin', 'x64'],
  'aarch64-apple-darwin': ['darwin', 'arm64'],
  'x86_64-pc-windows-msvc': ['win32', 'x64'],
};

const root = fileURLToPath(new URL('..', import.meta.url));
const launcher = JSON.parse(fs.readFileSync(join(root, 'npm/thence/package.json'), 'utf8'));

function writePackage(folder, manifest, readme) {
  fs.writeFileSync(join(folder, 'package.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  fs.writeFileSync(join(folder, 'README.md'), readme);
  fs.copyFileSync(join(root, 'LICENSE'), join(folder, 'LICENSE'));
}

/** The path of an asset whose bytes match its `.sha256`. */
function checked(assets, asset) {
  const path = join(assets, asset);
  for (const file of [path, `${path}.sha256`]) {
    if (!fs.existsSync(file)) throw new Error(`${file} is missing`);
  }
  const [want] = fs.readFileSync(`${path}.sha256`, 'utf8').split(/\s/);
  const got = createHash('sha256').update(fs.readFileSync(path)).digest('hex');
  if (want !== got) throw new Error(`${path} does not match its sha256 sum`);
  return path;
}

function pack(version, assets, out) {
  const names = [];
  for (const [target, [os, cpu]] of Object.entries(platforms)) {
    const name = `thence-${os}-${cpu}`;
    const bin = join(out, name, 'bin');
    fs.mkdirSync(bin, { recursive: true });
    const windows = os === 'win32';
    const binary = windows ? 'thence.exe' : 'thence';
    const asset = checked(assets, `thence-${target}${windows ? '.zip' : '.tar.gz'}`);
    if (windows) execFileSync('unzip', ['-q', asset, binary, '-d', bin]);
    else execFileSync('tar', ['-xzf', asset, '-C', bin, binary]);
    fs.chmodSync(join(bin, binary), 0o755);

    const { license, repository } = launcher;
    const description = `The thence binary for ${os} ${cpu}`;
    writePackage(
      join(out, name),
      {
        name,
        version,
        description,
        license,
        repository,
        os: [os],
        cpu: [cpu],
        files: ['bin/'],
        // Yarn Plug'n'Play keeps packages zipped, and a zipped binary cannot be run.
        preferUnplugged: true,
      },
      `${description}.\nInstall [thence](https://www.npmjs.com/package/thence), which picks the right one.\n`,
    );
    names.push(name);
  }

  const optionalDependencies = Object.fromEntries(names.map((name) => [name, version]));
  fs.cpSync(join(root, 'npm/thence'), join(out, 'thence'), { recursive: true });
  writePackage(
    join(out, 'thence'),
    { ...launcher, version, optionalDependencies },
    fs.readFileSync(join(root, 'README.md'), 'utf8'),
  );
}

function main([version, assets, out, ...extra]) {
  if (!out) throw new Error('usage: node npm/pack.mjs <version> <assets folder> <out folder>');
  if (extra.length > 0) throw new Error(`unknown argument ${extra[0]}`);
  if (!/^\d+\.\d+\.\d+(-[\w.-]+)?$/.test(version)) throw new Error(`${version} is not a version`);
  if (fs.existsSync(out)) throw new Error(`${out} exists already`);

  // Renamed when complete, so a run that stops leaves no folder to publish by mistake.
  fs.mkdirSync(dirname(resolve(out)), { recursive: true });
  const unfinished = fs.mkdtempSync(`${resolve(out)}.unfinished-`);
  try {
    pack(version, assets, unfinished);
    fs.renameSync(unfinished, out);
  } finally {
    fs.rmSync(unfinished, { recursive: true, force: true });
  }
}

try {
  main(process.argv.slice(2));
} catch (error) {
  console.error(`pack: ${error.message}`);
  process.exitCode = 1;
}
