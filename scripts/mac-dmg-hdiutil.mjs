#!/usr/bin/env node
import assert from 'node:assert/strict';
import { realpathSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

// Tauri 2.12.2 passes its regenerated .app to hdiutil create -srcfolder.
export function dmgToolArgs(args, rebuiltApp, stapledApp) {
  if (args[0] !== 'create') return args;
  const index = args.indexOf('-srcfolder');
  assert(index > 0 && args[index + 1], 'Tauri DMG creation must specify its source folder');
  assert.equal(realpathSync(args[index + 1]), realpathSync(rebuiltApp), 'Unexpected Tauri DMG source folder');
  return args.toSpliced(index + 1, 1, stapledApp);
}

// Compare paths rather than rely on import.meta.main, which older Node 24 releases lack: a
// wrapper that silently skipped hdiutil would leave Tauri's DMG step failing without a cause.
const invoked = process.argv[1] && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url));
if (invoked) {
  assert.equal(typeof process.execve, 'function', 'This Node release cannot replace itself with hdiutil');
  const args = dmgToolArgs(process.argv.slice(2), process.env.MDASH_REBUILT_APP, process.env.MDASH_STAPLED_APP);
  process.execve('/usr/bin/hdiutil', ['hdiutil', ...args], process.env);
}
