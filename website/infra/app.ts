// The whole website on AWS. See README.md.
import { resolve } from 'node:path';

import { SrvCode } from '@srv-video/cdk';
import { App } from 'aws-cdk-lib';

import { loadConfig } from './config.ts';
import { Website } from './stack.ts';

new Website(new App(), 'SrvWebsite', {
  // CloudFront only uses certificates from here.
  env: { account: process.env.CDK_DEFAULT_ACCOUNT, region: 'us-east-1' },
  config: loadConfig(),
  // The video host's programs are built from what's here, so they're the same version as everything else.
  code: SrvCode.fromSource(resolve(import.meta.dirname, '../..')),
});
