import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

import { Duration, RemovalPolicy } from 'aws-cdk-lib';
import { Certificate, CertificateValidation } from 'aws-cdk-lib/aws-certificatemanager';
import {
  Distribution, Function as EdgeFunction, FunctionCode, FunctionEventType, FunctionRuntime, HeadersFrameOption, HeadersReferrerPolicy, HttpVersion, PriceClass,
  ResponseHeadersPolicy, ViewerProtocolPolicy,
} from 'aws-cdk-lib/aws-cloudfront';
import { S3BucketOrigin } from 'aws-cdk-lib/aws-cloudfront-origins';
import { ARecord, AaaaRecord, RecordTarget, type IHostedZone } from 'aws-cdk-lib/aws-route53';
import { CloudFrontTarget } from 'aws-cdk-lib/aws-route53-targets';
import { BlockPublicAccess, Bucket } from 'aws-cdk-lib/aws-s3';
import { BucketDeployment, CacheControl, Source } from 'aws-cdk-lib/aws-s3-deployment';
import { Construct } from 'constructs';

import type { SiteSettings } from '../lib/site.ts';

export interface PagesProps {
  /** The built site. */
  folder: string;
  /** Where the rest is, for the pages to find. */
  settings: SiteSettings;
  zone?: IHostedZone;
}

/** The site itself, which is only files. CloudFront is pay as you go, so it has no monthly fee. */
export class Pages extends Construct {
  readonly url: string;

  constructor(scope: Construct, id: string, { folder, settings, zone }: PagesProps) {
    super(scope, id);
    if (!existsSync(join(folder, 'ns/1.0.html'))) throw new Error(`The site hasn't been built yet, as there's nothing in ${folder}. Run: pnpm build`);

    // It can all be made again, so nothing is kept.
    const bucket = new Bucket(this, 'Files', {
      blockPublicAccess: BlockPublicAccess.BLOCK_ALL, enforceSSL: true, removalPolicy: RemovalPolicy.DESTROY, autoDeleteObjects: true,
    });
    const names = zone ? [zone.zoneName, `www.${zone.zoneName}`] : [];

    const distribution = new Distribution(this, 'Distribution', {
      comment: 'The srv website',
      httpVersion: HttpVersion.HTTP2_AND_3,
      priceClass: PriceClass.PRICE_CLASS_100,
      ...(zone && {
        domainNames: names,
        certificate: new Certificate(this, 'Certificate', { domainName: names[0], subjectAlternativeNames: names.slice(1), validation: CertificateValidation.fromDns(zone) }),
      }),
      defaultBehavior: {
        origin: S3BucketOrigin.withOriginAccessControl(bucket),
        viewerProtocolPolicy: ViewerProtocolPolicy.REDIRECT_TO_HTTPS,
        functionAssociations: [{
          eventType: FunctionEventType.VIEWER_REQUEST,
          function: new EdgeFunction(this, 'Router', {
            comment: 'Finds the file for an address',
            runtime: FunctionRuntime.JS_2_0,
            code: FunctionCode.fromInline(readFileSync(join(import.meta.dirname, 'router.js'), 'utf8')),
          }),
        }],
        responseHeadersPolicy: new ResponseHeadersPolicy(this, 'Headers', {
          securityHeadersBehavior: {
            contentTypeOptions: { override: true },
            // The examples are in frames on this site.
            frameOptions: { frameOption: HeadersFrameOption.SAMEORIGIN, override: true },
            referrerPolicy: { referrerPolicy: HeadersReferrerPolicy.STRICT_ORIGIN_WHEN_CROSS_ORIGIN, override: true },
            strictTransportSecurity: { accessControlMaxAge: Duration.days(365), override: true },
          },
        }),
      },
      // S3 says 403 about files that aren't there, to anyone who can't list them.
      errorResponses: [403, 404].map((httpStatus) => ({ httpStatus, responseHttpStatus: 404, responsePagePath: '/404.html', ttl: Duration.minutes(1) })),
    });

    // Files with their contents in their names never change. They're kept when the site does, for anyone
    // who still has an old page open.
    const named = new BucketDeployment(this, 'NamedFiles', {
      destinationBucket: bucket,
      sources: [Source.asset(folder, { exclude: ['*', '!_next', '!_next/static', '!_next/static/**'] })],
      cacheControl: [CacheControl.fromString('public, max-age=31536000, immutable')],
      prune: false,
    });
    const pages = new BucketDeployment(this, 'Pages', {
      destinationBucket: bucket,
      sources: [Source.asset(folder, { exclude: ['_next/static', 'site.json'] }), Source.jsonData('site.json', settings)],
      cacheControl: [CacheControl.fromString('public, max-age=300')],
      exclude: ['_next/static/*'],
      distribution,
      distributionPaths: ['/*'],
    });
    pages.node.addDependency(named);

    if (zone) {
      for (const [i, name] of names.entries()) {
        const record = { zone, recordName: `${name}.`, target: RecordTarget.fromAlias(new CloudFrontTarget(distribution)) };
        new ARecord(this, `Address4${i || ''}`, record);
        new AaaaRecord(this, `Address6${i || ''}`, record);
      }
    }
    this.url = `https://${zone?.zoneName ?? distribution.distributionDomainName}`;
  }
}
