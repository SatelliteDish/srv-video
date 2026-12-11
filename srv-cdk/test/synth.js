// Writes templates of everything to a folder, for checking with other tools. Not a test itself.
//
//   node test/synth.js FOLDER
const { App, RemovalPolicy, Stack } = require('aws-cdk-lib');
const { HostedZone } = require('aws-cdk-lib/aws-route53');
const { ADMIN, KINDS, code, context } = require('./helpers');

if (process.argv[2]) {
  const app = new App({ outdir: process.argv[2], context });
  for (const [name, Kind] of Object.entries(KINDS)) {
    new Kind(new Stack(app, name), 'Srv', { admins: [ADMIN], code });
    const stack = new Stack(app, `${name}Full`, { env: { account: '111111111111', region: 'us-east-1' } });
    new Kind(stack, 'Srv', {
      admins: [ADMIN, 'b2'.repeat(32)],
      code,
      domain: { name: 'videos.example.com', hostedZone: HostedZone.fromHostedZoneAttributes(stack, 'Zone', { hostedZoneId: 'Z0123456789', zoneName: 'example.com' }) },
      budget: { email: 'me@example.com', monthlyUsd: 10 },
      conversion: { cpu: 2048, memoryLimitMiB: 4096, diskGiB: 50 },
      removalPolicy: RemovalPolicy.DESTROY,
      ...(name === 'SrvHost' ? { minTasks: 2, maxTasks: 4 } : {}),
    });
  }
  app.synth();
}
