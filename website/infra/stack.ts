import { join } from 'node:path';

import { SrvHostServerless, type SrvCode } from '@srv-video/cdk';
import { CfnOutput, Stack, type StackProps } from 'aws-cdk-lib';
import { HostedZone } from 'aws-cdk-lib/aws-route53';
import type { Construct } from 'constructs';

import type { Config } from './config.ts';
import { Pages } from './pages.ts';
import { Transfer } from './transfer.ts';

export interface WebsiteProps extends StackProps {
  config: Config;
  /** The programs for the host of the example videos. */
  code: SrvCode;
  /** The built site. */
  folder?: string;
}

export class Website extends Stack {
  constructor(scope: Construct, id: string, { config, code, folder = join(import.meta.dirname, '../out'), ...props }: WebsiteProps) {
    super(scope, id, props);
    const { domain, admins, budget } = config;
    const zone = domain ? HostedZone.fromLookup(this, 'Zone', { domainName: domain }) : undefined;

    const videos = new SrvHostServerless(this, 'Videos', {
      admins, budget, code,
      ...(zone && { domain: { name: `videos.${zone.zoneName}`, hostedZone: zone } }),
    });
    const transfer = new Transfer(this, 'Transfer', { zone });
    const pages = new Pages(this, 'Site', { folder, zone, settings: { videos: videos.url, transfer: transfer.url } });

    new CfnOutput(this, 'Website', { value: pages.url });
    new CfnOutput(this, 'TransferServer', { value: transfer.url });
  }
}
