import { Duration, RemovalPolicy } from 'aws-cdk-lib';
import { SecurityGroup, SubnetType, type ISecurityGroup, type IVpc, type SubnetSelection } from 'aws-cdk-lib/aws-ec2';
import { FargatePlatformVersion, FargateTaskDefinition, LogDrivers, OperatingSystemFamily, type ICluster } from 'aws-cdk-lib/aws-ecs';
import { PolicyStatement } from 'aws-cdk-lib/aws-iam';
import type { IKey } from 'aws-cdk-lib/aws-kms';
import type { IFunction } from 'aws-cdk-lib/aws-lambda';
import { LogGroup, type RetentionDays } from 'aws-cdk-lib/aws-logs';
import type { IBucket } from 'aws-cdk-lib/aws-s3';
import { DefinitionBody, IntegrationPattern, JsonPath, StateMachine, TaskInput, Timeout } from 'aws-cdk-lib/aws-stepfunctions';
import { EcsFargateLaunchTarget, EcsRunTask, LambdaInvoke } from 'aws-cdk-lib/aws-stepfunctions-tasks';
import { Construct } from 'constructs';

import type { BoundCode } from './code';

/** How big a container to convert each video in. Bigger is quicker, for about the same money. */
export interface ConversionOptions {
  /**
   * In thousandths of a core. Has to be a size Fargate has.
   * @default 4096
   */
  readonly cpu?: number;
  /**
   * Has to suit `cpu`.
   * @default 8192
   */
  readonly memoryLimitMiB?: number;
  /**
   * Has to fit a video several times over, so this limits how big they can be. From 21 to 200.
   * @default 100
   */
  readonly diskGiB?: number;
}

/** Subnets containers can reach the internet from, and whether they need addresses of their own to. */
export function containerSubnets(vpc: IVpc): { subnets: SubnetSelection; assignPublicIp: boolean } {
  if (vpc.privateSubnets.length > 0) return { subnets: { subnetType: SubnetType.PRIVATE_WITH_EGRESS }, assignPublicIp: false };
  if (vpc.publicSubnets.length > 0) return { subnets: { subnetType: SubnetType.PUBLIC }, assignPublicIp: true };
  throw new Error('The vpc needs subnets that can reach the internet: public ones, or private ones with a NAT gateway');
}

export interface ConversionProps {
  readonly vpc: IVpc;
  readonly cluster: ICluster;
  readonly bucket: IBucket;
  readonly encryptionKey?: IKey;
  readonly code: BoundCode;
  /** Hears how each conversion went. */
  readonly results: IFunction;
  readonly logRetention: RetentionDays;
  readonly options: ConversionOptions;
}

/** Converts videos, each in a container of its own that's only there while it's needed. */
export class Conversion extends Construct {
  readonly stateMachine: StateMachine;
  readonly securityGroup: ISecurityGroup;

  constructor(scope: Construct, id: string, { vpc, cluster, bucket, encryptionKey, code, results, logRetention, options }: ConversionProps) {
    super(scope, id);

    const task = new FargateTaskDefinition(this, 'Task', {
      cpu: options.cpu ?? 4096,
      memoryLimitMiB: options.memoryLimitMiB ?? 8192,
      ephemeralStorageGiB: options.diskGiB ?? 100,
      runtimePlatform: { cpuArchitecture: code.cpuArchitecture, operatingSystemFamily: OperatingSystemFamily.LINUX },
    });
    // What ffmpeg's process can do, if an upload ever talks it into something: only what it's for. No
    // database, and no secrets.
    task.taskRole.addToPrincipalPolicy(new PolicyStatement({ actions: ['s3:GetObject'], resources: [bucket.arnForObjects('videos/*')] }));
    task.taskRole.addToPrincipalPolicy(new PolicyStatement({
      actions: ['s3:PutObject', 's3:AbortMultipartUpload'],
      resources: ['videos/*', 'cache/*', 'conversions/*'].map((path) => bucket.arnForObjects(path)),
    }));
    encryptionKey?.grantEncryptDecrypt(task.taskRole);

    const container = task.addContainer('convert', {
      image: code.image,
      entryPoint: ['srv-convert'],
      environment: { SRV_BUCKET: bucket.bucketName },
      logging: LogDrivers.awsLogs({ streamPrefix: 'convert', logGroup: new LogGroup(this, 'Logs', { retention: logRetention, removalPolicy: RemovalPolicy.DESTROY }) }),
    });

    this.securityGroup = new SecurityGroup(this, 'Firewall', { vpc, description: 'Lets conversions reach out, and nothing reach them' });
    const { subnets, assignPublicIp } = containerSubnets(vpc);
    const convert = new EcsRunTask(this, 'Convert', {
      integrationPattern: IntegrationPattern.RUN_JOB,
      cluster,
      taskDefinition: task,
      launchTarget: new EcsFargateLaunchTarget({ platformVersion: FargatePlatformVersion.LATEST }),
      subnets,
      assignPublicIp,
      securityGroups: [this.securityGroup],
      containerOverrides: [{
        containerDefinition: container,
        environment: [
          { name: 'SRV_VIDEO_ID', value: JsonPath.stringAt('$.id') },
          { name: 'SRV_INPUT_KEY', value: JsonPath.stringAt('$.input_key') },
        ],
      }],
      resultPath: JsonPath.DISCARD,
      taskTimeout: Timeout.duration(Duration.hours(22)),
    });

    const report = (name: string, crashed: boolean) =>
      new LambdaInvoke(this, name, {
        lambdaFunction: results,
        payload: TaskInput.fromObject({ id: JsonPath.stringAt('$.id'), input_key: JsonPath.stringAt('$.input_key'), ...(crashed ? { crashed } : {}) }),
        payloadResponseOnly: true,
        retryOnServiceExceptions: false,
      }).addRetry({ errors: ['States.ALL'], interval: Duration.seconds(5), maxAttempts: 4, backoffRate: 3 });

    this.stateMachine = new StateMachine(this, 'Machine', {
      comment: 'Runs a conversion, then tells the host how it went.',
      definitionBody: DefinitionBody.fromChainable(
        convert.addCatch(report('ReportCrash', true), { errors: ['States.ALL'], resultPath: JsonPath.DISCARD }).next(report('Report', false)),
      ),
      timeout: Duration.hours(23),
    });
  }
}

