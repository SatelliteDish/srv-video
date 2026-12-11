import { join } from 'node:path';

import { Annotations, CfnOutput, CustomResource, Duration, Names, RemovalPolicy, Stack, Token } from 'aws-cdk-lib';
import { CfnBudget } from 'aws-cdk-lib/aws-budgets';
import { Certificate, CertificateValidation, type ICertificate } from 'aws-cdk-lib/aws-certificatemanager';
import {
  AllowedMethods, CachePolicy, Distribution, HttpVersion, KeyGroup, OriginRequestPolicy, PriceClass, PublicKey, ResponseHeadersPolicy, ViewerProtocolPolicy,
  type BehaviorOptions, type IOrigin,
} from 'aws-cdk-lib/aws-cloudfront';
import { S3BucketOrigin } from 'aws-cdk-lib/aws-cloudfront-origins';
import { CfnCluster } from 'aws-cdk-lib/aws-dsql';
import { IpAddresses, SubnetType, Vpc, type IVpc } from 'aws-cdk-lib/aws-ec2';
import { Cluster, type ICluster } from 'aws-cdk-lib/aws-ecs';
import { Rule, RuleTargetInput, Schedule } from 'aws-cdk-lib/aws-events';
import { LambdaFunction } from 'aws-cdk-lib/aws-events-targets';
import { Policy, PolicyStatement, type IRole } from 'aws-cdk-lib/aws-iam';
import { Code, Function as LambdaFunctionResource, Runtime } from 'aws-cdk-lib/aws-lambda';
import { LogGroup, RetentionDays } from 'aws-cdk-lib/aws-logs';
import { ARecord, AaaaRecord, RecordTarget, type IHostedZone } from 'aws-cdk-lib/aws-route53';
import { CloudFrontTarget } from 'aws-cdk-lib/aws-route53-targets';
import { BlockPublicAccess, Bucket, HttpMethods, type CorsRule, type IBucket } from 'aws-cdk-lib/aws-s3';
import { StringParameter } from 'aws-cdk-lib/aws-ssm';
import type { StateMachine } from 'aws-cdk-lib/aws-stepfunctions';
import { Construct, type IDependable } from 'constructs';

import { SrvCode, type BoundCode } from './code';
import { Conversion, type ConversionOptions } from './conversion';
import { SrvDatabase } from './database';

/** An address of your own for a host. */
export interface DomainOptions {
  /** Such as `videos.example.com`. Choose it before anyone follows a feed, as it's part of every link. */
  readonly name: string;
  /** Where the domain is managed in Route 53. With this, its DNS records are made for you. */
  readonly hostedZone?: IHostedZone;
  /**
   * A certificate for the domain, which has to be in us-east-1, as CloudFront only uses those.
   * @default - made for you, if there's a `hostedZone` and the stack is in us-east-1
   */
  readonly certificate?: ICertificate;
}

/** Emails a warning about spending. It's for the whole AWS account, and doesn't stop anything. */
export interface BudgetOptions {
  readonly email: string;
  /** The warning comes at 80% of this, in US dollars. */
  readonly monthlyUsd: number;
}

/** What every kind of host can be given. Only `admins` is needed. */
export interface SrvHostBaseProps {
  /**
   * The fingerprints of the srv accounts that manage this host: they can create feeds. An account's
   * fingerprint is on the account page in the apps, and `srv-host account` shows it.
   */
  readonly admins: string[];
  /**
   * Where to keep video. It's best for this to be the only thing in it.
   * @default - a new private bucket
   */
  readonly bucket?: IBucket;
  /**
   * Where to keep everything else.
   * @default - a new Aurora DSQL cluster, which costs nothing while it isn't used
   */
  readonly database?: SrvDatabase;
  /**
   * An address of your own.
   * @default - one from CloudFront, such as https://d111111abcdef8.cloudfront.net
   */
  readonly domain?: DomainOptions;
  /**
   * Where containers run.
   * @default - a new one, with no NAT gateway, so it's free
   */
  readonly vpc?: IVpc;
  /** The size of the container each video is converted in. */
  readonly conversion?: ConversionOptions;
  /** @default - no warning */
  readonly budget?: BudgetOptions;
  /** @default RetentionDays.TWO_WEEKS */
  readonly logRetention?: RetentionDays;
  /**
   * What happens to the video and database this makes when they're removed from the stack, or the
   * stack is deleted. `DESTROY` deletes every video.
   * @default RemovalPolicy.RETAIN
   */
  readonly removalPolicy?: RemovalPolicy;
  /** Where srv's programs come from. @default - already built, the same version as this package */
  readonly code?: SrvCode;
}

/** Where the host keeps files, all of which only open with a link it's signed. */
const FILES = ['videos/*', 'cache/*', 'thumbnails/*', 'feed-images/*'];

const FINGERPRINT = /^[0-9a-f]{64}$/i;

function checkAdmins(admins: string[]): void {
  const help = 'An account\'s fingerprint is 64 letters and numbers. "srv-host account" shows yours, and so does the account page in the apps';
  if (Token.isUnresolved(admins)) return;
  if (admins.length === 0) throw new Error(`A host needs at least one admin, or nobody can create a feed. ${help}`);
  for (const admin of admins) if (!Token.isUnresolved(admin) && !FINGERPRINT.test(admin)) throw new Error(`"${admin}" isn't an account's fingerprint. ${help}`);
}

/**
 * What every host has, whatever answers its requests: somewhere to keep things, CloudFront in front,
 * and conversions. The ids of what's made here are the same for every kind of host, so changing from
 * one kind to another keeps everything.
 */
export abstract class SrvHostBase extends Construct {
  /** Where the host is, such as `https://videos.example.com`. It's what to connect to from the apps. */
  readonly url: string;
  /** Where video is kept. */
  readonly bucket: IBucket;
  /** Where everything else is kept. */
  readonly database: SrvDatabase;
  readonly distribution: Distribution;
  /** Where containers run. */
  readonly vpc: IVpc;
  /** Converts videos. */
  readonly stateMachine: StateMachine;

  /** @internal */
  protected readonly _code: BoundCode;
  /** @internal */
  protected readonly _cluster: ICluster;
  /** @internal */
  protected readonly _logRetention: RetentionDays;
  /** The header that proves a request came through CloudFront. @internal */
  protected readonly _originHeaders: Record<string, string>;
  /** Settings for the program, whatever its role. @internal */
  protected readonly _environment: Record<string, string>;

  /** What a server reads when it starts, so has to be there first. @internal */
  protected readonly _settings: IDependable[];

  readonly #names: string;

  /** @internal */
  protected get _originSecretName(): string {
    return `${this.#names}/origin-secret`;
  }

  /** @internal */
  protected constructor(scope: Construct, id: string, props: SrvHostBaseProps, cluster?: ICluster) {
    super(scope, id);
    checkAdmins(props.admins);
    const stack = Stack.of(this);
    const removalPolicy = props.removalPolicy ?? RemovalPolicy.RETAIN;
    this._logRetention = props.logRetention ?? RetentionDays.TWO_WEEKS;
    this._code = (props.code ?? SrvCode.default())._bind();

    // ---- Where everything's kept

    this.bucket = this.#storage(props.bucket, removalPolicy);
    this.database = props.database ?? this.#newDatabase(removalPolicy);

    // Named here, rather than by CloudFormation, so that what reads them can be told without waiting
    // for them. That avoids a circle: CloudFront needs the host, and the host needs CloudFront's address.
    this.#names = `/srv/${stack.stackName}/${Names.uniqueResourceName(this, { maxLength: 80 })}`;
    const secrets = this.#secrets();
    this._originHeaders = { 'x-srv-origin': secrets.getAttString('OriginSecret') };

    const linkKey = new PublicKey(this, 'LinkKey', { encodedKey: secrets.getAttString('PublicKey'), comment: 'Checks links to video' });

    this._environment = {
      SRV_ADMINS: stack.toJsonString(props.admins),
      SRV_BUCKET: this.bucket.bucketName,
      // With a domain this is known already, and then changing it restarts whatever uses it.
      ...(props.domain
        ? { SRV_PUBLIC_URL: `https://${props.domain.name}`, SRV_CDN_URL: `https://${props.domain.name}` }
        : { SRV_PUBLIC_URL_PARAM: `${this.#names}/public-url`, SRV_CDN_URL_PARAM: `${this.#names}/public-url` }),
      SRV_STATE_MACHINE_ARN_PARAM: `${this.#names}/state-machine`,
      SRV_SECRET_PARAM: `${this.#names}/secret`,
      SRV_CDN_PRIVATE_KEY_PARAM: `${this.#names}/cdn-private-key`,
      SRV_CDN_KEY_ID: linkKey.publicKeyId,
      ...this.database._environment(this),
    };

    // ---- Converting

    this.vpc = props.vpc ?? new Vpc(this, 'Network', {
      ipAddresses: IpAddresses.cidr('10.42.0.0/16'),
      maxAzs: 2,
      // Containers go in the public subnets, as a NAT gateway would cost money all the time. Nothing
      // can reach in: their firewalls see to that.
      natGateways: 0,
      subnetConfiguration: [
        { name: 'containers', subnetType: SubnetType.PUBLIC, cidrMask: 20 },
        { name: 'inside', subnetType: SubnetType.PRIVATE_ISOLATED, cidrMask: 24 },
      ],
      // Which would need a function of its own to do, for firewalls nothing here uses.
      restrictDefaultSecurityGroup: false,
    });
    this._cluster = cluster ?? new Cluster(this, 'Cluster', { vpc: this.vpc });

    const results = new LambdaFunctionResource(this, 'Results', {
      ...this._functionProps('results'),
      description: 'Hears how srv conversions went, and tidies up',
      timeout: Duration.minutes(5),
    });
    const conversion = new Conversion(this, 'Conversion', {
      vpc: this.vpc,
      cluster: this._cluster,
      bucket: this.bucket,
      encryptionKey: this.bucket.encryptionKey,
      code: this._code,
      results,
      logRetention: this._logRetention,
      options: props.conversion ?? {},
    });
    this.stateMachine = conversion.stateMachine;
    const stateMachineName = new StringParameter(this, 'StateMachineName', { parameterName: `${this.#names}/state-machine`, stringValue: this.stateMachine.stateMachineArn });
    this._grantHost('ResultsAccess', results.role!);

    // Clears out abandoned uploads, and retries any video whose conversion couldn't be started.
    new Rule(this, 'Tidying', {
      schedule: Schedule.rate(Duration.hours(1)),
      targets: [new LambdaFunction(results, { event: RuleTargetInput.fromObject({ sweep: true }) })],
    });

    // ---- The front door: one address for the API and for video

    const certificate = this.#certificate(props.domain);
    const origin = this._origin(props);
    this.distribution = new Distribution(this, 'Distribution', {
      comment: `srv: ${this.node.path}`.slice(0, 128),
      httpVersion: HttpVersion.HTTP2_AND_3,
      priceClass: PriceClass.PRICE_CLASS_100,
      ...(props.domain ? { domainNames: [props.domain.name], certificate } : {}),
      defaultBehavior: {
        origin,
        viewerProtocolPolicy: ViewerProtocolPolicy.HTTPS_ONLY,
        allowedMethods: AllowedMethods.ALLOW_ALL,
        compress: false,
        cachePolicy: CachePolicy.CACHING_DISABLED,
        originRequestPolicy: OriginRequestPolicy.ALL_VIEWER_EXCEPT_HOST_HEADER,
      },
      additionalBehaviors: this.#files(new KeyGroup(this, 'LinkKeys', { items: [linkKey] })),
    });
    this.url = `https://${props.domain?.name ?? this.distribution.distributionDomainName}`;
    const publicUrl = new StringParameter(this, 'PublicUrl', { parameterName: `${this.#names}/public-url`, stringValue: this.url });

    this._settings = [stateMachineName, publicUrl];

    if (props.domain?.hostedZone) {
      const record = { zone: props.domain.hostedZone, recordName: `${props.domain.name}.`, target: RecordTarget.fromAlias(new CloudFrontTarget(this.distribution)) };
      new ARecord(this, 'Address4', record);
      new AaaaRecord(this, 'Address6', record);
    }

    if (props.budget) this.#budget(props.budget);

    new CfnOutput(this, 'Address', { description: 'Connect to this from the srv apps', value: this.url });
    if (props.domain && !props.domain.hostedZone) {
      new CfnOutput(this, 'PointDomainAt', { description: `Make a CNAME record for ${props.domain.name} with this`, value: this.distribution.distributionDomainName });
    }
    if (removalPolicy !== RemovalPolicy.DESTROY) {
      if (!props.bucket) new CfnOutput(this, 'KeptBucket', { description: 'Where videos are. Kept if this is deleted', value: this.bucket.bucketName });
    }
  }

  /** The address of one of this host's feeds, for `@srv-video/react` or anything else. */
  feedUrl(slug: string): string {
    return `${this.url}/feeds/${slug}.xml`;
  }

  /** Makes what answers requests, and says where CloudFront can find it. @internal */
  protected abstract _origin(props: SrvHostBaseProps): IOrigin;

  /** @internal */
  protected _functionProps(role: 'api' | 'results') {
    return {
      runtime: Runtime.PROVIDED_AL2023,
      architecture: this._code.lambdaArchitecture,
      handler: 'bootstrap',
      code: this._code.lambda,
      memorySize: 512,
      environment: { ...this._environment, SRV_AWS_ROLE: role },
      logGroup: new LogGroup(this, role === 'api' ? 'ApiLogs' : 'ResultsLogs', { retention: this._logRetention, removalPolicy: RemovalPolicy.DESTROY }),
    };
  }

  /** Lets a role run the host: everything the program needs, and nothing else. @internal */
  protected _grantHost(id: string, role: IRole): void {
    const stack = Stack.of(this);
    const grant = (actions: string[], resources: string[]) => role.addToPrincipalPolicy(new PolicyStatement({ actions, resources }));
    grant(['s3:GetObject', 's3:PutObject', 's3:DeleteObject', 's3:AbortMultipartUpload', 's3:ListMultipartUploadParts'], [this.bucket.arnForObjects('*')]);
    grant(['s3:ListBucket'], [this.bucket.bucketArn]);
    this.bucket.encryptionKey?.grantEncryptDecrypt(role);
    grant(['ssm:GetParameter'], [stack.formatArn({ service: 'ssm', resource: 'parameter', resourceName: `${this.#names.slice(1)}/*` })]);
    this.database._grant(this, role);
    // On its own, as the function that hears about conversions is part of what converts them, so it
    // can't wait for permission to use that before it's made.
    new Policy(this, id, {
      roles: [role],
      statements: [new PolicyStatement({ actions: ['states:StartExecution'], resources: [this.stateMachine.stateMachineArn] })],
    });
  }

  #storage(given: IBucket | undefined, removalPolicy: RemovalPolicy): IBucket {
    // Uploads go straight to the bucket, from anywhere, using links the host signs.
    const uploads: CorsRule = { allowedMethods: [HttpMethods.PUT], allowedOrigins: ['*'], allowedHeaders: ['*'], exposedHeaders: ['ETag'] };
    if (given) {
      if ('addCorsRule' in given) (given as Bucket).addCorsRule(uploads);
      else {
        Annotations.of(this).addWarningV2('@srv-video/cdk:importedBucket', `${given.node.path} was made somewhere else, so this can't change its settings. It needs two things, or the host won't work:

1. This CORS rule, for uploads from a browser or phone:
${JSON.stringify({ AllowedMethods: ['PUT'], AllowedOrigins: ['*'], AllowedHeaders: ['*'], ExposeHeaders: ['ETag'] })}

2. This in its bucket policy, for watching, with the id of the distribution this makes:
${JSON.stringify({ Effect: 'Allow', Principal: { Service: 'cloudfront.amazonaws.com' }, Action: 's3:GetObject', Resource: 'arn:aws:s3:::YOUR-BUCKET/*', Condition: { StringEquals: { 'AWS:SourceArn': 'arn:aws:cloudfront::YOUR-ACCOUNT:distribution/DISTRIBUTION-ID' } } })}
`);
      }
      return given;
    }
    return new Bucket(this, 'Media', {
      blockPublicAccess: BlockPublicAccess.BLOCK_ALL,
      enforceSSL: true,
      removalPolicy,
      autoDeleteObjects: removalPolicy === RemovalPolicy.DESTROY,
      cors: [uploads],
      lifecycleRules: [{ id: 'AbandonedUploads', abortIncompleteMultipartUploadAfter: Duration.days(8) }],
    });
  }

  #newDatabase(removalPolicy: RemovalPolicy): SrvDatabase {
    const cluster = new CfnCluster(this, 'Database', { deletionProtectionEnabled: false });
    cluster.applyRemovalPolicy(removalPolicy);
    if (removalPolicy !== RemovalPolicy.DESTROY) {
      new CfnOutput(this, 'KeptDatabase', { description: 'The Aurora DSQL cluster. Kept if this is deleted', value: cluster.attrIdentifier });
    }
    return SrvDatabase.dsql(cluster.attrIdentifier);
  }

  #secrets(): CustomResource {
    const maker = new LambdaFunctionResource(this, 'SecretMaker', {
      description: 'Makes the secrets a srv host needs, once',
      runtime: Runtime.NODEJS_22_X,
      handler: 'index.handler',
      code: Code.fromAsset(join(__dirname, 'secrets')),
      timeout: Duration.minutes(2),
      logGroup: new LogGroup(this, 'SecretMakerLogs', { retention: this._logRetention, removalPolicy: RemovalPolicy.DESTROY }),
    });
    maker.addToRolePolicy(new PolicyStatement({
      actions: ['ssm:GetParameter', 'ssm:PutParameter', 'ssm:DeleteParameter'],
      resources: ['secret', 'origin-secret', 'cdn-private-key'].map((name) => Stack.of(this).formatArn({ service: 'ssm', resource: 'parameter', resourceName: `${this.#names.slice(1)}/${name}` })),
    }));
    return new CustomResource(this, 'Secrets', { serviceToken: maker.functionArn, resourceType: 'Custom::SrvSecrets', properties: { Prefix: this.#names } });
  }

  #certificate(domain: DomainOptions | undefined): ICertificate | undefined {
    if (!domain || domain.certificate) return domain?.certificate;
    const { region } = Stack.of(this);
    if (!domain.hostedZone) throw new Error(`domain needs a certificate for ${domain.name}, from us-east-1, or a hostedZone so that one can be made`);
    if (region !== 'us-east-1') {
      const where = Token.isUnresolved(region) ? "this stack doesn't say which region it's in" : `this stack is in ${region}`;
      throw new Error(`CloudFront only uses certificates from us-east-1, and ${where}. Set the stack's env to us-east-1, or make a certificate there and pass it as domain.certificate`);
    }
    return new Certificate(this, 'Certificate', { domainName: domain.name, validation: CertificateValidation.fromDns(domain.hostedZone) });
  }

  #files(keys: KeyGroup): Record<string, BehaviorOptions> {
    // So players on other websites can read files, as the API allows for everything else viewers see. A
    // link still has to be signed.
    const otherWebsites = new ResponseHeadersPolicy(this, 'OtherWebsites', {
      corsBehavior: {
        accessControlAllowOrigins: ['*'],
        accessControlAllowMethods: ['GET', 'HEAD'],
        accessControlAllowHeaders: ['Range'],
        accessControlExposeHeaders: ['Accept-Ranges', 'Content-Range', 'ETag'],
        accessControlAllowCredentials: false,
        originOverride: true,
      },
    });
    const behavior: BehaviorOptions = {
      origin: S3BucketOrigin.withOriginAccessControl(this.bucket),
      viewerProtocolPolicy: ViewerProtocolPolicy.HTTPS_ONLY,
      compress: false,
      // So files are cached however their links were signed.
      cachePolicy: CachePolicy.CACHING_OPTIMIZED,
      responseHeadersPolicy: otherWebsites,
      trustedKeyGroups: [keys],
    };
    return Object.fromEntries(FILES.map((path) => [`/${path}`, behavior]));
  }

  #budget({ email, monthlyUsd }: BudgetOptions): void {
    new CfnBudget(this, 'Budget', {
      budget: { budgetType: 'COST', timeUnit: 'MONTHLY', budgetLimit: { amount: monthlyUsd, unit: 'USD' } },
      notificationsWithSubscribers: [{
        notification: { notificationType: 'ACTUAL', comparisonOperator: 'GREATER_THAN', threshold: 80 },
        subscribers: [{ subscriptionType: 'EMAIL', address: email }],
      }],
    });
  }
}
