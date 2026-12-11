// The two srv packages aren't on npm yet, so this site uses the ones in this repo. npm copies them as
// they are, even if they haven't been built, and doesn't notice when they change.
//
//   node setup.js          builds the React components, and installs everything
//   node setup.js check    says what's missing, which happens before `npm run dev` and `npm run build`
const { execSync } = require('node:child_process');
const { existsSync, readdirSync, rmSync } = require('node:fs');
const { join } = require('node:path');

const react = join(__dirname, '../../../srv-react');
const installed = join(__dirname, 'node_modules/@srv-video');

function stop(message) {
  console.error(`\n${message}\n`);
  process.exit(1);
}

if (process.argv[2] === 'check') {
  if (!existsSync(join(installed, 'react/dist/index.js'))) stop("The srv packages aren't installed, or weren't built first. Run: npm run setup");
} else {
  if (!readdirSync(join(__dirname, '../..')).some((file) => file.endsWith('.node'))) {
    stop("The srv addon hasn't been built. In srv-node, run: npm install && npm run build:debug");
  }
  const run = (command, cwd) => execSync(command, { cwd, stdio: 'inherit' });
  run('npm ci --no-audit --no-fund', react);
  run('npm run build', react);
  // Or npm keeps the copies it already has.
  rmSync(installed, { recursive: true, force: true });
  run('npm install --no-audit --no-fund', __dirname);
}
