#!/usr/bin/env node
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) {
  console.error('Usage: pnpm version:set <major.minor.patch>, e.g. pnpm version:set 0.9.0');
  process.exit(1);
}

const frontend = join(dirname(fileURLToPath(import.meta.url)), '..');
const files = [
  [join(frontend, 'package.json'), /^(  "version": ")[^"]+(",)$/m],
  [join(frontend, 'src-tauri', 'tauri.conf.json'), /^(    "version": ")[^"]+(",)$/m],
  [join(frontend, 'src-tauri', 'Cargo.toml'), /^(\[package\]\r?\nname = "ru-meet"\r?\nversion = ")[^"]+(")/m],
  [join(frontend, '..', 'Cargo.lock'), /^(name = "ru-meet"\r?\nversion = ")[^"]+(")/m],
];

for (const [path, pattern] of files) {
  const text = readFileSync(path, 'utf8');
  if (!pattern.test(text)) {
    console.error(`Version not found in ${path}; nothing was changed in it.`);
    process.exitCode = 1;
    continue;
  }
  writeFileSync(path, text.replace(pattern, `$1${version}$2`));
  console.log(`${version}  ${path}`);
}
