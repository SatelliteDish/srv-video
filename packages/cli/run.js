'use strict';
// Runs one of srv's programs. They aren't JavaScript: they're in a package for each kind of computer,
// of which npm only installs the one that fits.
const { spawn } = require('node:child_process');
const { existsSync } = require('node:fs');
const { constants } = require('node:os');
const { dirname, join } = require('node:path');

/** Where the programs for this computer are. `SRV_CLI_PROGRAMS` is for trying out ones you've built. */
function folder() {
  if (process.env.SRV_CLI_PROGRAMS) return process.env.SRV_CLI_PROGRAMS;
  const name = `@srv-video/cli-${process.platform}-${process.arch}`;
  try {
    return dirname(require.resolve(`${name}/package.json`));
  } catch {
    console.error(`srv's programs for this computer (${process.platform} ${process.arch}) aren't installed.

If there are some, they're in ${name}, which is an optional dependency, so install @srv-video/cli again
without leaving those out. Other ways to install srv: https://github.com/SatelliteDish/srv-video/releases`);
    return process.exit(1);
  }
}

module.exports = function run(program) {
  const path = join(folder(), program + (process.platform === 'win32' ? '.exe' : ''));
  if (!existsSync(path)) {
    console.error(`${path} is missing. Install @srv-video/cli again`);
    process.exit(1);
  }
  const child = spawn(path, process.argv.slice(2), { stdio: 'inherit' });
  // Ctrl-C reaches the program by itself, so this only has to wait for it to finish. Anything else is
  // only sent here, so it has to be passed on.
  process.on('SIGINT', () => {});
  for (const signal of ['SIGTERM', 'SIGHUP']) process.on(signal, () => child.kill(signal));
  child.on('error', (error) => {
    console.error(`Couldn't run ${path}: ${error.message}`);
    process.exit(1);
  });
  // As a shell would say it, if a signal was what ended it.
  child.on('exit', (code, signal) => process.exit(signal ? 128 + constants.signals[signal] : code));
};
