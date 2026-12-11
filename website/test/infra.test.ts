import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { SrvCode } from '@srv-video/cdk';
import { App } from 'aws-cdk-lib';
import { Match, Template } from 'aws-cdk-lib/assertions';
import { ContainerImage } from 'aws-cdk-lib/aws-ecs';

import { loadConfig, type Config } from '../infra/config.ts';
import { Website } from '../infra/stack.ts';

// Stand-ins for what takes a long time to build.
const folder = mkdtempSync(join(tmpdir(), 'srv-site-'));
mkdirSync(join(folder, 'ns'));
mkdirSync(join(folder, '_next/static'), { recursive: true });
writeFileSync(join(folder, 'ns/1.0.html'), 'x');
writeFileSync(join(folder, '_next/static/a.js'), 'x');
writeFileSync(join(folder, 'lambda.zip'), 'x');
const code = SrvCode.custom(join(folder, 'lambda.zip'), ContainerImage.fromRegistry('example/srv:1'));

const { context } = JSON.parse(readFileSync(join(import.meta.dirname, '../cdk.json'), 'utf8')) as { context: Record<string, unknown> };
const details: Config = { admins: ['a1'.repeat(32)], budget: { email: 'me@example.com', monthlyUsd: 5 } };
const make = (config: Config) => new Website(new App({ context }), 'Site', { env: { account: '123456789012', region: 'us-east-1' }, config, code, folder });

const templates = { 'with a domain': Template.fromStack(make({ ...details, domain: 'example.org' })), 'without one': Template.fromStack(make(details)) };

for (const [name, template] of Object.entries(templates)) {
  test(`${name}, nothing costs money just for being there`, () => {
    for (const type of ['AWS::EC2::NatGateway', 'AWS::EC2::Instance', 'AWS::EC2::EIP', 'AWS::ElasticLoadBalancingV2::LoadBalancer', 'AWS::ECS::Service', 'AWS::WAFv2::WebACL', 'AWS::CloudFront::AnycastIpList', 'AWS::KMS::Key', 'AWS::SecretsManager::Secret']) {
      template.resourceCountIs(type, 0);
    }
    const distributions = Object.values(template.findResources('AWS::CloudFront::Distribution'));
    assert.equal(distributions.length, 2);
    for (const { Properties: { DistributionConfig: settings } } of distributions) {
      assert.equal(settings.WebACLId, undefined);
      assert.ok([undefined, 'sni-only'].includes(settings.ViewerCertificate?.SslSupportMethod), 'anything else is $600 a month');
    }
    for (const { Properties } of Object.values(template.findResources('AWS::DynamoDB::Table'))) assert.equal(Properties.BillingMode, 'PAY_PER_REQUEST');
    for (const { Properties } of Object.values(template.findResources('AWS::Lambda::Function'))) assert.equal(Properties.ProvisionedConcurrencyConfig, undefined);
    template.hasResourceProperties('AWS::Budgets::Budget', { Budget: { BudgetLimit: { Amount: 5 } } });
  });

  test(`${name}, the transfer server is limited and forgets`, () => {
    template.hasResourceProperties('AWS::ApiGatewayV2::Stage', { StageName: 'v1', DefaultRouteSettings: Match.objectLike({ ThrottlingRateLimit: 50 }) });
    template.hasResourceProperties('AWS::DynamoDB::Table', { TimeToLiveSpecification: { AttributeName: 'expires', Enabled: true } });
    const routes = Object.values(template.findResources('AWS::ApiGatewayV2::Route')).map((r) => r.Properties.RouteKey as string);
    assert.deepEqual(routes.filter((r) => ['$disconnect', '$connect'].includes(r)), ['$disconnect']);
  });

  test(`${name}, the site's files aren't public by themselves`, () => {
    for (const { Properties } of Object.values(template.findResources('AWS::S3::Bucket'))) assert.equal(Properties.PublicAccessBlockConfiguration.RestrictPublicBuckets, true);
  });
}

test('everything has an address on the domain', () => {
  const records = Object.values(templates['with a domain'].findResources('AWS::Route53::RecordSet')).map((r) => `${r.Properties.Type} ${r.Properties.Name}`);
  assert.deepEqual(records.sort(), ['A example.org.', 'A transfer.example.org.', 'A videos.example.org.', 'A www.example.org.', 'AAAA example.org.', 'AAAA videos.example.org.', 'AAAA www.example.org.']);
  templates['without one'].resourceCountIs('AWS::Route53::RecordSet', 0);
});

test('it says what is missing', () => {
  const empty = mkdtempSync(join(tmpdir(), 'srv-config-'));
  assert.throws(() => loadConfig(empty), /config\.example\.json/);
  const load = (value: unknown) => { writeFileSync(join(empty, 'config.local.json'), JSON.stringify(value)); return loadConfig(empty); };
  assert.deepEqual(load(details), { ...details, domain: undefined });
  const example = JSON.parse(readFileSync(join(import.meta.dirname, '../infra/config.example.json'), 'utf8')) as Config;
  assert.throws(() => load(example), /your email/, 'the example has to be filled in');
  assert.throws(() => load({ budget: details.budget }), /"admins"/);
  assert.throws(() => make({ ...details, admins: example.admins }), /isn't an account's fingerprint/);
});
