#!/usr/bin/env node
// Runs the binary of the platform package that the package manager installed beside this one.
const { spawnSync } = require('node:child_process');

const platform = `${process.platform}-${process.arch}`;
const file = process.platform === 'win32' ? 'snowmelt.exe' : 'snowmelt';

let binary;
try {
  binary = require.resolve(`@kasvith/snowmelt-${platform}/bin/${file}`);
} catch {
  console.error(`snowmelt: the package @kasvith/snowmelt-${platform}, which holds the binary for ${platform}, is not installed.
Usually the install left out optional dependencies: install again with them.
If there is no such package for this system, use the install script or build from source:
  curl -fsSL https://raw.githubusercontent.com/kasvith/snowmelt/main/install.sh | sh
  cargo install --git https://github.com/kasvith/snowmelt`);
}

// Not process.exit(): it can cut off a message still being written to a pipe.
process.exitCode = 1;
if (binary) {
  const { error, status } = spawnSync(binary, process.argv.slice(2), { stdio: 'inherit' });
  if (error) console.error(`snowmelt: cannot run ${binary}: ${error.message}`);
  // The status is null when a signal ended the binary.
  process.exitCode = status ?? 1;
}
