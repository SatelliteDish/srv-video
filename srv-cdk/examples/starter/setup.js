// Only for using this project inside srv's repository, where @srv-video/cdk has to be built first. In a
// project of your own, npm install is enough.
//
//   node setup.js          builds @srv-video/cdk, and installs everything
//   node setup.js check    says if that hasn't been done, which happens before `npm run deploy`
const { execSync } = require('node:child_process');
const { existsSync, rmSync } = require('node:fs');
const { join } = require('node:path');

const installed = join(__dirname, 'node_modules/@srv-video/cdk');

if (process.argv[2] === 'check') {
  if (!existsSync(join(installed, 'lib/index.js'))) {
    console.error("\n@srv-video/cdk isn't installed, or wasn't built first. Run: npm run setup\n");
    process.exit(1);
  }
} else {
  const source = join(__dirname, '../..');
  const run = (command, cwd) => execSync(command, { cwd, stdio: 'inherit' });
  run('npm ci --no-audit --no-fund', source);
  run('npm run build', source);
  // Or npm keeps the copy it already has.
  rmSync(installed, { recursive: true, force: true });
  run('npm install --no-audit --no-fund', __dirname);
}
