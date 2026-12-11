import { Duration, RemovalPolicy } from 'aws-cdk-lib';
import { OriginProtocolPolicy, type IOrigin } from 'aws-cdk-lib/aws-cloudfront';
import { VpcOrigin } from 'aws-cdk-lib/aws-cloudfront-origins';
import { Peer, Port, SecurityGroup, SubnetType, type IVpc, type SubnetSelection } from 'aws-cdk-lib/aws-ec2';
import { FargateService, FargateTaskDefinition, LogDrivers, OperatingSystemFamily, type ICluster } from 'aws-cdk-lib/aws-ecs';
import { ApplicationLoadBalancer, ApplicationProtocol } from 'aws-cdk-lib/aws-elasticloadbalancingv2';
import { LogGroup } from 'aws-cdk-lib/aws-logs';
import type { Construct } from 'constructs';

import { SrvHostBase, type SrvHostBaseProps } from './base';
import { containerSubnets } from './conversion';

export interface SrvHostProps extends SrvHostBaseProps {
  /**
   * For each container that answers requests, in thousandths of a core. They don't convert video, so
   * they don't need to be big.
   * @default 256
   */
  readonly cpu?: number;
  /**
   * Has to suit `cpu`.
   * @default 512
   */
  readonly memoryLimitMiB?: number;
  /** @default 1 */
  readonly minTasks?: number;
  /**
   * More are started when they're busy, up to this many.
   * @default - the same as `minTasks`
   */
  readonly maxTasks?: number;
  /** A cluster to run containers in, which has to be in `vpc`. @default - a new one */
  readonly cluster?: ICluster;
}

const PORT = 8080;

/** Where the load balancer goes: anywhere the internet can't reach. */
function insideSubnets(vpc: IVpc): SubnetSelection {
  if (vpc.isolatedSubnets.length > 0) return { subnetType: SubnetType.PRIVATE_ISOLATED };
  if (vpc.privateSubnets.length > 0) return { subnetType: SubnetType.PRIVATE_WITH_EGRESS };
  throw new Error('The vpc needs private or isolated subnets in two availability zones, for the load balancer. CloudFront reaches it from inside');
}

/**
 * A srv video host that's always running, in containers on ECS Fargate.
 *
 * It answers straight away however long it's been, and costs the same whether or not anyone's watching.
 * `SrvHostServerless` costs almost nothing while it's quiet.
 */
export class SrvHost extends SrvHostBase {
  /** Answers requests. */
  // Only declared, as it's set while the base class is being made, and a field of its own would undo that.
  declare readonly service: FargateService;

  constructor(scope: Construct, id: string, props: SrvHostProps) {
    if (props.cluster && !props.vpc) throw new Error("cluster needs its vpc as well: vpc: cluster.vpc");
    const min = props.minTasks ?? 1;
    if (min < 1) throw new Error('minTasks has to be at least 1. For a host that stops when nobody is using it, use SrvHostServerless');
    if ((props.maxTasks ?? min) < min) throw new Error("maxTasks can't be less than minTasks");
    super(scope, id, props, props.cluster);
    // A server that can't find out where it is doesn't start, and ECS would give up on it long before
    // CloudFront has an address. Only for the service itself, as CloudFront is waiting for the rest.
    this.service.node.findChild('Service').node.addDependency(...this._settings);
  }

  /** @internal */
  protected _origin(props: SrvHostProps): IOrigin {
    const { vpc } = this;
    const task = new FargateTaskDefinition(this, 'Task', {
      cpu: props.cpu ?? 256,
      memoryLimitMiB: props.memoryLimitMiB ?? 512,
      runtimePlatform: { cpuArchitecture: this._code.cpuArchitecture, operatingSystemFamily: OperatingSystemFamily.LINUX },
    });
    task.addContainer('srv', {
      image: this._code.image,
      environment: { ...this._environment, SRV_AWS_ROLE: 'server', SRV_PORT: String(PORT), SRV_ORIGIN_SECRET_PARAM: this._originSecretName },
      portMappings: [{ containerPort: PORT }],
      logging: LogDrivers.awsLogs({ streamPrefix: 'srv', logGroup: new LogGroup(this, 'ServerLogs', { retention: this._logRetention, removalPolicy: RemovalPolicy.DESTROY }) }),
    });
    this._grantHost('ServerAccess', task.taskRole);

    const { subnets, assignPublicIp } = containerSubnets(vpc);
    const min = props.minTasks ?? 1;
    const max = props.maxTasks ?? min;
    const service = new FargateService(this, 'Service', {
      cluster: this._cluster,
      taskDefinition: task,
      desiredCount: min,
      // A new one has to be working before the old one goes.
      minHealthyPercent: 100,
      maxHealthyPercent: 200,
      circuitBreaker: { rollback: true },
      vpcSubnets: subnets,
      assignPublicIp,
      healthCheckGracePeriod: Duration.minutes(2),
    });
    (this as { service: FargateService }).service = service;
    if (max > min) service.autoScaleTaskCount({ minCapacity: min, maxCapacity: max }).scaleOnCpuUtilization('Busy', { targetUtilizationPercent: 60 });

    const firewall = new SecurityGroup(this, 'Door', { vpc, description: 'Lets CloudFront reach the load balancer', allowAllOutbound: false });
    // It's inside, so only CloudFront's connection to here and what's in the network can get to it at
    // all. Anything that didn't come through CloudFront is refused, as it doesn't have the secret header.
    firewall.addIngressRule(Peer.anyIpv4(), Port.tcp(80), 'From CloudFront, or inside the network');
    const balancer = new ApplicationLoadBalancer(this, 'Balancer', { vpc, internetFacing: false, vpcSubnets: insideSubnets(vpc), securityGroup: firewall });
    balancer.addListener('Http', { port: 80, protocol: ApplicationProtocol.HTTP, open: false }).addTargets('Servers', {
      port: PORT,
      protocol: ApplicationProtocol.HTTP,
      targets: [service],
      healthCheck: { path: '/healthy', interval: Duration.seconds(15), healthyThresholdCount: 2 },
      deregistrationDelay: Duration.seconds(30),
    });
    return VpcOrigin.withApplicationLoadBalancer(balancer, { httpPort: 80, protocolPolicy: OriginProtocolPolicy.HTTP_ONLY, customHeaders: this._originHeaders });
  }
}
