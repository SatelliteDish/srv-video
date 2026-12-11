const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { describe, test } = require('node:test');

const { RemovalPolicy, Stack } = require('aws-cdk-lib');
const { Annotations, Match, Template } = require('aws-cdk-lib/assertions');
const { Certificate } = require('aws-cdk-lib/aws-certificatemanager');
const { SubnetType, Vpc } = require('aws-cdk-lib/aws-ec2');
const { Cluster } = require('aws-cdk-lib/aws-ecs');
const { Key } = require('aws-cdk-lib/aws-kms');
const { RetentionDays } = require('aws-cdk-lib/aws-logs');
const { HostedZone } = require('aws-cdk-lib/aws-route53');
const { Bucket } = require('aws-cdk-lib/aws-s3');
const { StringParameter } = require('aws-cdk-lib/aws-ssm');
const { SrvDatabase, SrvHost, SrvHostServerless } = require('..');
const { ADMIN, KINDS, all, app, code, container, host, permissions } = require('./helpers');

const US_EAST_1 = { env: { account: '111111111111', region: 'us-east-1' } };

for (const [name, Kind] of Object.entries(KINDS)) {
  describe(name, () => {
    test('needs nothing but an admin', () => {
      const { template, host: made } = host(Kind);
      for (const type of ['AWS::S3::Bucket', 'AWS::DSQL::Cluster', 'AWS::CloudFront::Distribution', 'AWS::StepFunctions::StateMachine', 'AWS::EC2::VPC']) template.resourceCountIs(type, 1);
      template.resourceCountIs('AWS::EC2::NatGateway', 0);
      template.hasOutput('*', { Description: 'Connect to this from the srv apps' });
      assert.match(made.feedUrl('cats'), /^https:\/\/.+\/feeds\/cats\.xml$/);
      for (const part of ['url', 'bucket', 'database', 'distribution', 'vpc', 'stateMachine', name === 'SrvHost' ? 'service' : 'handler']) assert.ok(made[part], part);
    });

    test("says what's wrong with an admin", () => {
      assert.throws(() => host(Kind, { admins: [] }), /at least one admin.*srv-host account/);
      assert.throws(() => host(Kind, { admins: [ADMIN, 'michael'] }), /"michael" isn't an account's fingerprint.*srv-host account/);
    });

    test('never loses video unless asked to', () => {
      const kept = host(Kind).template;
      for (const type of ['AWS::S3::Bucket', 'AWS::DSQL::Cluster']) kept.hasResource(type, { DeletionPolicy: 'Retain', UpdateReplacePolicy: 'Retain' });
      const gone = host(Kind, { removalPolicy: RemovalPolicy.DESTROY }).template;
      for (const type of ['AWS::S3::Bucket', 'AWS::DSQL::Cluster']) gone.hasResource(type, { DeletionPolicy: 'Delete' });
      gone.resourceCountIs('Custom::S3AutoDeleteObjects', 1);
    });

    test('only opens video with a signed link', () => {
      const { template } = host(Kind);
      template.hasResourceProperties('AWS::S3::Bucket', {
        PublicAccessBlockConfiguration: { BlockPublicAcls: true, BlockPublicPolicy: true, IgnorePublicAcls: true, RestrictPublicBuckets: true },
        CorsConfiguration: { CorsRules: [{ AllowedMethods: ['PUT'], AllowedOrigins: ['*'], AllowedHeaders: ['*'], ExposedHeaders: ['ETag'] }] },
        LifecycleConfiguration: { Rules: [Match.objectLike({ AbortIncompleteMultipartUpload: { DaysAfterInitiation: 8 } })] },
      });
      const [[, { Properties: { DistributionConfig: cdn } }]] = all(template, 'AWS::CloudFront::Distribution');
      assert.deepEqual(cdn.CacheBehaviors.map((b) => b.PathPattern), ['/videos/*', '/cache/*', '/thumbnails/*', '/feed-images/*']);
      const files = new Set(cdn.CacheBehaviors.map((b) => b.TargetOriginId));
      for (const behavior of cdn.CacheBehaviors) {
        assert.equal(behavior.TrustedKeyGroups.length, 1);
        assert.ok(behavior.ResponseHeadersPolicyId, 'other websites can play it');
        assert.deepEqual([behavior.ViewerProtocolPolicy, behavior.Compress], ['https-only', false]);
      }
      // Everything else goes to the host, with nothing cached.
      assert.equal(files.has(cdn.DefaultCacheBehavior.TargetOriginId), false);
      assert.equal(cdn.DefaultCacheBehavior.AllowedMethods.length, 7);
      const origin = cdn.Origins.find((o) => o.Id === cdn.DefaultCacheBehavior.TargetOriginId);
      assert.equal(origin.OriginCustomHeaders[0].HeaderName, 'x-srv-origin');
      for (const o of cdn.Origins.filter((o) => o.Id !== origin.Id)) assert.ok(o.OriginAccessControlId && !o.OriginCustomHeaders, 'the bucket never sees the secret');
    });

    test("conversions can't reach the database, secrets or the rest of the bucket", () => {
      const { template } = host(Kind);
      const { id, task, environment, EntryPoint } = container(template, 'convert');
      assert.ok(id);
      assert.deepEqual(EntryPoint, ['srv-convert']);
      assert.deepEqual(Object.keys(environment), ['SRV_BUCKET']);
      const statements = permissions(template, task.TaskRoleArn['Fn::GetAtt'][0]);
      const actions = statements.flatMap((s) => s.Action);
      assert.deepEqual([...new Set(actions)].sort(), ['s3:AbortMultipartUpload', 's3:GetObject', 's3:PutObject']);
      for (const resource of statements.flatMap((s) => s.Resource)) assert.match(JSON.stringify(resource), /\/(videos|cache|conversions)\/\*/);
      // Nothing can connect to one either.
      const firewall = all(template, 'AWS::EC2::SecurityGroup').find(([, g]) => /conversions/.test(g.Properties.GroupDescription))[1];
      assert.equal(firewall.Properties.SecurityGroupIngress, undefined);
    });

    test('whatever runs the host gets what the program asks for', () => {
      const { template } = host(Kind);
      const program = readFileSync(join(__dirname, '../programs/aws/src/main.rs'), 'utf8');
      const results = all(template, 'AWS::Lambda::Function').map(([, f]) => f.Properties).find((f) => f.Environment?.Variables.SRV_AWS_ROLE === 'results');
      const answers = name === 'SrvHost' ? container(template, 'srv').environment : all(template, 'AWS::Lambda::Function').map(([, f]) => f.Properties.Environment?.Variables).find((v) => v?.SRV_AWS_ROLE === 'api');
      for (const environment of [results.Environment.Variables, answers]) {
        for (const setting of Object.keys(environment)) assert.ok(program.includes(`"${setting.replace(/_PARAM$/, '')}"`), `${setting} isn't a setting`);
        for (const needed of ['SRV_PUBLIC_URL', 'SRV_SECRET', 'SRV_ADMINS', 'SRV_BUCKET', 'SRV_CDN_PRIVATE_KEY', 'SRV_CDN_URL', 'SRV_CDN_KEY_ID', 'SRV_STATE_MACHINE_ARN', 'SRV_DSQL_ENDPOINT']) {
          assert.ok(needed in environment || `${needed}_PARAM` in environment, needed);
        }
        assert.deepEqual(JSON.parse(environment.SRV_ADMINS), [ADMIN]);
      }
      // Without this, anyone could go around CloudFront.
      assert.ok(answers.SRV_ORIGIN_SECRET_PARAM);
      // Secrets are only ever named, never given.
      for (const value of Object.values(answers)) assert.doesNotMatch(JSON.stringify(value), /OriginSecret|PRIVATE KEY/);
    });

    test("doesn't let the host do anything outside of itself", () => {
      const { template } = host(Kind);
      for (const [id] of all(template, 'AWS::IAM::Role')) {
        for (const statement of permissions(template, id)) {
          const actions = [statement.Action].flat();
          assert.ok(actions.every((action) => !action.endsWith(':*') && action !== '*'), `${id} can do ${actions}`);
          // These are the only ones AWS doesn't let be narrowed down.
          if ([statement.Resource].flat().includes('*')) assert.ok(actions.every((action) => /^ecs:(StopTask|DescribeTasks)$|^ecr:GetAuthorizationToken$/.test(action)), `${id} can ${actions} on anything`);
        }
      }
    });

    test('says how conversions went, and tidies up', () => {
      const { template } = host(Kind);
      const [[, machine]] = all(template, 'AWS::StepFunctions::StateMachine');
      const definition = JSON.parse(machine.Properties.DefinitionString['Fn::Join'][1].map((part) => (typeof part === 'string' ? part : 'X')).join(''));
      const { Convert, Report, ReportCrash } = definition.States;
      assert.equal(definition.StartAt, 'Convert');
      assert.match(Convert.Resource, /ecs:runTask\.sync$/);
      assert.equal(Convert.Next, 'Report');
      assert.deepEqual([Convert.ResultPath, Convert.Catch[0].Next, Convert.Catch[0].ResultPath, Convert.Catch[0].ErrorEquals], [null, 'ReportCrash', null, ['States.ALL']]);
      assert.deepEqual(Convert.Parameters.Overrides.ContainerOverrides[0].Environment, [{ Name: 'SRV_VIDEO_ID', 'Value.$': '$.id' }, { Name: 'SRV_INPUT_KEY', 'Value.$': '$.input_key' }]);
      assert.deepEqual(Report.Parameters, { 'id.$': '$.id', 'input_key.$': '$.input_key' });
      assert.deepEqual(ReportCrash.Parameters, { 'id.$': '$.id', 'input_key.$': '$.input_key', crashed: true });
      for (const state of [Report, ReportCrash]) assert.equal(state.Retry[0].MaxAttempts, 4);
      template.hasResourceProperties('AWS::Events::Rule', { ScheduleExpression: 'rate(1 hour)', Targets: [Match.objectLike({ Input: '{"sweep":true}' })] });
    });

    test('two can go in one stack', () => {
      const stack = new Stack(app(), 'Videos');
      new Kind(stack, 'Cats', { admins: [ADMIN], code });
      new Kind(stack, 'Dogs', { admins: [ADMIN], code });
      const names = all(Template.fromStack(stack), 'AWS::SSM::Parameter').map(([, p]) => JSON.stringify(p.Properties.Name));
      assert.equal(new Set(names).size, 4);
    });

    test('takes a bucket from the same app, and sets it up', () => {
      const { template, stack } = host(Kind, (stack) => ({ bucket: new Bucket(stack, 'Mine', { encryptionKey: new Key(stack, 'Key') }) }));
      template.resourceCountIs('AWS::S3::Bucket', 1);
      template.hasResourceProperties('AWS::S3::Bucket', { CorsConfiguration: { CorsRules: [Match.objectLike({ AllowedMethods: ['PUT'] })] } });
      template.hasResourceProperties('AWS::S3::BucketPolicy', { PolicyDocument: { Statement: Match.arrayWith([Match.objectLike({ Action: 's3:GetObject', Principal: { Service: 'cloudfront.amazonaws.com' } })]) } });
      const task = container(template, 'convert').task.TaskRoleArn['Fn::GetAtt'][0];
      assert.ok(permissions(template, task).some((s) => [s.Action].flat().includes('kms:Decrypt')));
      Annotations.fromStack(stack).hasNoWarning('*', Match.stringLikeRegexp('CORS rule'));
    });

    test("says what a bucket from somewhere else needs", () => {
      const { template, stack } = host(Kind, (stack) => ({ bucket: Bucket.fromBucketName(stack, 'Theirs', 'theirs') }));
      template.resourceCountIs('AWS::S3::Bucket', 0);
      Annotations.fromStack(stack).hasWarning('*', Match.stringLikeRegexp('CORS rule.*\n.*AllowedMethods'));
    });

    test('takes a database', () => {
      const dsql = host(Kind, { database: SrvDatabase.dsql('abc123') }, US_EAST_1).template;
      dsql.resourceCountIs('AWS::DSQL::Cluster', 0);
      assert.match(JSON.stringify(dsql.toJSON()), /abc123\.dsql\.us-east-1\.on\.aws/);
      assert.match(JSON.stringify(all(dsql, 'AWS::IAM::Policy')), /:dsql:us-east-1:111111111111:cluster\/abc123/);

      const postgres = host(Kind, (stack) => ({ database: SrvDatabase.postgres(StringParameter.fromSecureStringParameterAttributes(stack, 'Url', { parameterName: '/neon/url' })) })).template;
      postgres.resourceCountIs('AWS::DSQL::Cluster', 0);
      const text = JSON.stringify(postgres.toJSON());
      assert.match(text, /"SRV_DATABASE_URL_PARAM":"\/neon\/url"|"Name":"SRV_DATABASE_URL_PARAM","Value":"\/neon\/url"/);
      assert.match(text, /parameter\/neon\/url/);
      assert.doesNotMatch(text, /dsql/i);
    });

    test('takes a domain', () => {
      const zone = (stack) => HostedZone.fromHostedZoneAttributes(stack, 'Zone', { hostedZoneId: 'Z1', zoneName: 'example.com' });
      const { template, host: made } = host(Kind, (stack) => ({ domain: { name: 'videos.example.com', hostedZone: zone(stack) } }), US_EAST_1);
      assert.equal(made.url, 'https://videos.example.com');
      template.hasResourceProperties('AWS::CloudFront::Distribution', { DistributionConfig: { Aliases: ['videos.example.com'] } });
      template.resourceCountIs('AWS::CertificateManager::Certificate', 1);
      assert.deepEqual(all(template, 'AWS::Route53::RecordSet').map(([, r]) => [r.Properties.Name, r.Properties.Type]).sort(), [['videos.example.com.', 'A'], ['videos.example.com.', 'AAAA']]);
      // Given outright, so that changing it restarts what uses it.
      assert.match(JSON.stringify(template.toJSON()), /"SRV_PUBLIC_URL"(:|,"Value":)"https:\/\/videos\.example\.com"/);

      const certificate = (stack) => Certificate.fromCertificateArn(stack, 'Cert', 'arn:aws:acm:us-east-1:111111111111:certificate/x');
      const elsewhere = { env: { account: '111111111111', region: 'eu-west-1' } };
      const given = host(Kind, (stack) => ({ domain: { name: 'videos.example.com', certificate: certificate(stack) } }), elsewhere).template;
      given.resourceCountIs('AWS::Route53::RecordSet', 0);
      given.hasOutput('*', { Description: Match.stringLikeRegexp('CNAME') });

      assert.throws(() => host(Kind, { domain: { name: 'videos.example.com' } }), /needs a certificate.*us-east-1/);
      assert.throws(() => host(Kind, (stack) => ({ domain: { name: 'videos.example.com', hostedZone: zone(stack) } }), elsewhere), /this stack is in eu-west-1/);
      assert.throws(() => host(Kind, (stack) => ({ domain: { name: 'videos.example.com', hostedZone: zone(stack) } })), /doesn't say which region/);
    });

    test('takes a network, and stays off the internet if it can', () => {
      const { template } = host(Kind, (stack) => ({ vpc: new Vpc(stack, 'Mine', { natGateways: 1 }) }));
      template.resourceCountIs('AWS::EC2::VPC', 1);
      const definition = JSON.stringify(all(template, 'AWS::StepFunctions::StateMachine'));
      assert.doesNotMatch(definition, /AssignPublicIp\\":\\"ENABLED/);
      assert.match(definition, /MinePrivateSubnet1/);
      assert.match(JSON.stringify(all(host(Kind).template, 'AWS::StepFunctions::StateMachine')), /AssignPublicIp\\":\\"ENABLED/);
      assert.throws(() => host(Kind, (stack) => ({ vpc: new Vpc(stack, 'Mine', { natGateways: 0, subnetConfiguration: [{ name: 'x', subnetType: SubnetType.PRIVATE_ISOLATED }] }) })), /subnets that can reach the internet/);
    });

    test('takes everything else', () => {
      const { template } = host(Kind, { conversion: { cpu: 8192, memoryLimitMiB: 16384, diskGiB: 200 }, budget: { email: 'me@example.com', monthlyUsd: 25 }, logRetention: RetentionDays.ONE_WEEK });
      const { task } = container(template, 'convert');
      assert.deepEqual([task.Cpu, task.Memory, task.EphemeralStorage], ['8192', '16384', { SizeInGiB: 200 }]);
      template.hasResourceProperties('AWS::Budgets::Budget', { Budget: { BudgetLimit: { Amount: 25, Unit: 'USD' } } });
      for (const [id, group] of all(template, 'AWS::Logs::LogGroup')) assert.equal(group.Properties.RetentionInDays, 7, id);
      host(Kind).template.resourceCountIs('AWS::Budgets::Budget', 0);
    });
  });
}

test('changing from one kind to the other keeps everything', () => {
  const [a, b] = [host(SrvHostServerless).template.toJSON().Resources, host(SrvHost).template.toJSON().Resources];
  // Replacing any of these would lose something, or break every link.
  const matters = ['AWS::S3::Bucket', 'AWS::S3::BucketPolicy', 'AWS::DSQL::Cluster', 'Custom::SrvSecrets', 'AWS::CloudFront::PublicKey', 'AWS::CloudFront::KeyGroup', 'AWS::EC2::VPC', 'AWS::EC2::Subnet', 'AWS::ECS::Cluster', 'AWS::SSM::Parameter', 'AWS::StepFunctions::StateMachine'];
  const pick = (resources) => Object.fromEntries(Object.entries(resources).filter(([, r]) => matters.includes(r.Type)));
  assert.deepEqual(pick(a), pick(b));
  const distribution = (resources) => Object.keys(resources).filter((id) => resources[id].Type === 'AWS::CloudFront::Distribution');
  assert.deepEqual(distribution(a), distribution(b));
});

describe('SrvHostServerless', () => {
  test('only answers through CloudFront, and not without limit', () => {
    const { template } = host(SrvHostServerless);
    template.hasResourceProperties('AWS::ApiGatewayV2::Stage', { StageName: '$default', AutoDeploy: true, DefaultRouteSettings: { ThrottlingRateLimit: 50, ThrottlingBurstLimit: 100 } });
    template.hasResourceProperties('AWS::ApiGatewayV2::Integration', { PayloadFormatVersion: '2.0' });
    template.hasResourceProperties('AWS::Lambda::Function', { Runtime: 'provided.al2023', Timeout: 29, MemorySize: 512 });
    const more = host(SrvHostServerless, { memorySize: 1024, throttle: { rateLimit: 500 } }).template;
    more.hasResourceProperties('AWS::Lambda::Function', { Timeout: 29, MemorySize: 1024 });
    more.hasResourceProperties('AWS::ApiGatewayV2::Stage', { DefaultRouteSettings: { ThrottlingRateLimit: 500, ThrottlingBurstLimit: 100 } });
  });
});

describe('SrvHost', () => {
  test('is only reachable by CloudFront', () => {
    const { template } = host(SrvHost);
    template.hasResourceProperties('AWS::ElasticLoadBalancingV2::LoadBalancer', { Scheme: 'internal' });
    template.resourceCountIs('AWS::CloudFront::VpcOrigin', 1);
    // Servers have addresses of their own, so it matters that only the load balancer can connect.
    const [ingress] = all(template, 'AWS::EC2::SecurityGroupIngress').map(([, i]) => i.Properties);
    assert.ok(ingress.SourceSecurityGroupId && !ingress.CidrIp);
    assert.deepEqual([ingress.FromPort, ingress.ToPort], [8080, 8080]);
  });

  test("doesn't start until it can find out where it is", () => {
    const { template } = host(SrvHost);
    const [[, service]] = all(template, 'AWS::ECS::Service');
    const parameters = all(template, 'AWS::SSM::Parameter').map(([id]) => id);
    assert.equal(parameters.length, 2);
    for (const id of parameters) assert.ok(service.DependsOn.includes(id), id);
  });

  test('checks on it where the program answers', () => {
    const { template } = host(SrvHost);
    template.hasResourceProperties('AWS::ElasticLoadBalancingV2::TargetGroup', { HealthCheckPath: '/healthy', Port: 8080 });
    assert.ok(readFileSync(join(__dirname, '../programs/aws/src/main.rs'), 'utf8').includes('HEALTH_PATH: &str = "/healthy"'));
    assert.deepEqual([container(template, 'srv').task.Cpu, container(template, 'srv').task.Memory], ['256', '512']);
  });

  test('can have more than one, and more when busy', () => {
    host(SrvHost).template.resourceCountIs('AWS::ApplicationAutoScaling::ScalableTarget', 0);
    const { template } = host(SrvHost, { minTasks: 2, maxTasks: 6, cpu: 512, memoryLimitMiB: 1024 });
    template.hasResourceProperties('AWS::ECS::Service', { DesiredCount: 2 });
    template.hasResourceProperties('AWS::ApplicationAutoScaling::ScalableTarget', { MinCapacity: 2, MaxCapacity: 6 });
    assert.throws(() => host(SrvHost, { minTasks: 0 }), /SrvHostServerless/);
    assert.throws(() => host(SrvHost, { minTasks: 3, maxTasks: 2 }), /less than minTasks/);
  });

  test('takes a cluster, with its network', () => {
    const { template } = host(SrvHost, (stack) => {
      const cluster = new Cluster(stack, 'Mine', { vpc: new Vpc(stack, 'Net', { natGateways: 1 }) });
      return { cluster, vpc: cluster.vpc };
    });
    template.resourceCountIs('AWS::ECS::Cluster', 1);
    assert.throws(() => host(SrvHost, (stack) => ({ cluster: new Cluster(stack, 'Mine') })), /vpc: cluster\.vpc/);
    assert.throws(() => host(SrvHost, (stack) => ({ vpc: new Vpc(stack, 'Net', { natGateways: 0, subnetConfiguration: [{ name: 'x', subnetType: SubnetType.PUBLIC }] }) })), /private or isolated subnets/);
  });
});

