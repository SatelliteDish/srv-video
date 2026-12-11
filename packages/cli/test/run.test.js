const assert = require('node:assert/strict');
const { spawn, spawnSync } = require('node:child_process');
const { chmodSync, mkdtempSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { test } = require('node:test');

const { bin } = require('../package.json');

const skip = process.platform === 'win32' && 'the stand-ins are shell scripts';

/** Runs a tool with `script` standing in for its program. */
function tool(name, script) {
  const programs = mkdtempSync(join(tmpdir(), 'srv-cli-'));
  writeFileSync(join(programs, name), `#!/bin/sh\n${script}\n`);
  chmodSync(join(programs, name), 0o755);
  return { command: join(__dirname, '..', bin[name]), env: { ...process.env, SRV_CLI_PROGRAMS: programs } };
}

test('passes on arguments, input, output and how it ended', { skip }, () => {
  for (const name of Object.keys(bin)) {
    const { command, env } = tool(name, 'echo "$# $2"; cat; echo oops >&2; exit 3');
    const { stdout, stderr, status } = spawnSync(command, ['a', "b  'c'"], { env, input: 'typed', encoding: 'utf8' });
    assert.deepEqual([stdout, stderr, status], ["2 b  'c'\ntyped", 'oops\n', 3], name);
  }
});

test('lets the program decide what to do about being stopped', { skip }, async () => {
  const { command, env } = tool('srv-daemon', 'trap "echo stopping; exit 7" TERM; echo ready; while :; do sleep 0.05; done');
  const child = spawn(command, { env });
  let out = '';
  child.stdout.on('data', (data) => { out += data; if (out === 'ready\n') child.kill('SIGTERM'); });
  const code = await new Promise((resolve) => child.on('exit', resolve));
  assert.deepEqual([out, code], ['ready\nstopping\n', 7]);
});

test('says when a signal ended it', { skip }, () => {
  const { command, env } = tool('srv-host', 'kill -KILL $$');
  assert.equal(spawnSync(command, { env }).status, 137);
});

test("says what to do when there's nothing to run", () => {
  const { stderr, status } = spawnSync(process.execPath, [join(__dirname, '..', bin['srv-host'])], { encoding: 'utf8', env: { ...process.env, SRV_CLI_PROGRAMS: '' } });
  assert.equal(status, 1);
  assert.match(stderr, new RegExp(`@srv-video/cli-${process.platform}-${process.arch}.*optional`, 's'));
});
