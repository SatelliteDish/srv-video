import { join } from 'node:path';

import { Duration, RemovalPolicy } from 'aws-cdk-lib';
import { DomainName, WebSocketApi, WebSocketStage } from 'aws-cdk-lib/aws-apigatewayv2';
import { WebSocketLambdaIntegration } from 'aws-cdk-lib/aws-apigatewayv2-integrations';
import { Certificate, CertificateValidation } from 'aws-cdk-lib/aws-certificatemanager';
import { AttributeType, BillingMode, Table } from 'aws-cdk-lib/aws-dynamodb';
import { Architecture, Runtime } from 'aws-cdk-lib/aws-lambda';
import { NodejsFunction, OutputFormat } from 'aws-cdk-lib/aws-lambda-nodejs';
import { LogGroup, RetentionDays } from 'aws-cdk-lib/aws-logs';
import { ARecord, RecordTarget, type IHostedZone } from 'aws-cdk-lib/aws-route53';
import { ApiGatewayv2DomainProperties } from 'aws-cdk-lib/aws-route53-targets';
import { Construct } from 'constructs';

const site = join(import.meta.dirname, '..');

/** The transfer server, in relay/. It costs nothing while nobody's using it. */
export class Transfer extends Construct {
  readonly url: string;

  constructor(scope: Construct, id: string, { zone }: { zone?: IHostedZone }) {
    super(scope, id);
    const table = new Table(this, 'Sessions', {
      partitionKey: { name: 'pk', type: AttributeType.STRING },
      billingMode: BillingMode.PAY_PER_REQUEST,
      timeToLiveAttribute: 'expires',
      // They last ten minutes.
      removalPolicy: RemovalPolicy.DESTROY,
    });

    const handler = new NodejsFunction(this, 'Handler', {
      description: 'Passes encrypted messages between two devices',
      entry: join(site, 'relay/lambda.ts'),
      projectRoot: site,
      depsLockFilePath: join(site, 'pnpm-lock.yaml'),
      runtime: Runtime.NODEJS_22_X,
      architecture: Architecture.ARM_64,
      memorySize: 256,
      timeout: Duration.seconds(10),
      environment: { TABLE: table.tableName },
      bundling: { format: OutputFormat.ESM, minify: true, target: 'node22' },
      logGroup: new LogGroup(this, 'Logs', { retention: RetentionDays.ONE_WEEK, removalPolicy: RemovalPolicy.DESTROY }),
    });
    table.grantReadWriteData(handler);

    const integration = (name: string) => ({ integration: new WebSocketLambdaIntegration(name, handler) });
    const api = new WebSocketApi(this, 'Api', { description: 'The srv transfer server', defaultRouteOptions: integration('Message'), disconnectRouteOptions: integration('Disconnect') });

    const name = zone && `transfer.${zone.zoneName}`;
    const domain = name ? new DomainName(this, 'Domain', { domainName: name, certificate: new Certificate(this, 'Certificate', { domainName: name, validation: CertificateValidation.fromDns(zone) }) }) : undefined;
    const stage = new WebSocketStage(this, 'Stage', {
      webSocketApi: api,
      stageName: 'v1',
      autoDeploy: true,
      // Stops a flood of messages from turning into a large bill.
      throttle: { rateLimit: 50, burstLimit: 100 },
      ...(domain && { domainMapping: { domainName: domain } }),
    });
    stage.grantManagementApiAccess(handler);
    handler.addEnvironment('API_ENDPOINT', stage.callbackUrl);

    if (zone && domain) {
      new ARecord(this, 'Address', { zone, recordName: `${name}.`, target: RecordTarget.fromAlias(new ApiGatewayv2DomainProperties(domain.regionalDomainName, domain.regionalHostedZoneId)) });
    }
    this.url = name ? `wss://${name}` : stage.url;
  }
}
