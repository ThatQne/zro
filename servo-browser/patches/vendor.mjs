// Recreate the patched engine crates: copy each crate's crates.io source
// from Cargo's registry into patches/<crate>/ and apply patches/<crate>.diff.
// Run once after cloning, and again after changing a .diff:
//   cargo fetch            (downloads the sources, if not yet done)
//   node patches/vendor.mjs
// The patched copies are not committed; the diffs are.
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const VERSION = '0.9.0';
const CRATES = ['servo-script', 'servo-script-bindings', 'servo-net', 'servo-storage', 'servo-allocator', 'servo-paint', 'servo-layout', 'servo-layout-api', 'servo-fonts', 'mozangle', 'stylo'];
// Crates that are not part of the Servo release keep their own version.
const VERSIONS = { mozangle: '0.7.1', stylo: '0.25.0' };
const force = process.argv.includes('--force');

const registry = join(process.env.CARGO_HOME || join(homedir(), '.cargo'), 'registry', 'src');
const versionOf = name => VERSIONS[name] || VERSION;
const source = name => {
  for (const index of existsSync(registry) ? readdirSync(registry) : []) {
    const dir = join(registry, index, `${name}-${versionOf(name)}`);
    if (existsSync(join(dir, 'Cargo.toml'))) return dir;
  }
  throw new Error(`${name} ${versionOf(name)} is not in ${registry}; run \`cargo fetch\` first`);
};

for (const name of CRATES) {
  const dest = join(here, name);
  const diff = join(here, `${name}.diff`);
  const marker = join(dest, '.zro-patched');
  if (existsSync(marker) && !force) {
    console.log(`${name}: already patched (use --force to redo)`);
    continue;
  }
  rmSync(dest, { recursive: true, force: true });
  cpSync(source(name), dest, { recursive: true });
  for (const f of ['Cargo.lock', '.cargo_vcs_info.json', '.cargo-ok']) rmSync(join(dest, f), { force: true });
  // Keep git from treating the zro checkout as the repository, so the diff's
  // paths are taken relative to the crate.
  execFileSync('git', ['apply', '--whitespace=nowarn', diff], {
    cwd: dest,
    stdio: 'inherit',
    env: { ...process.env, GIT_CEILING_DIRECTORIES: here },
  });
  writeFileSync(marker, `${versionOf(name)}\n`);
  console.log(`${name}: patched`);
}
