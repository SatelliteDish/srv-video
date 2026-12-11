const { mkdtempSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');

const { App, Stack } = require('aws-cdk-lib');
const { Template } = require('aws-cdk-lib/assertions');
const { ContainerImage } = require('aws-cdk-lib/aws-ecs');
const { SrvCode, SrvHost, SrvHostServerless } = require('..');

const ADMIN = 'a1'.repeat(32);
const zip = join(mkdtempSync(join(tmpdir(), 'srv-cdk-')), 'lambda.zip');
writeFileSync(zip, 'not really a zip');

/** Programs that were built already, so nothing here needs Docker. */
const code = SrvCode.custom(zip, ContainerImage.fromRegistry('example/srv-aws:1'));
const KINDS = { SrvHost, SrvHostServerless };

/**
 * How the CDK behaves in a new project, or with `SRV_CDK_FLAGS=none`, in an old one that never turned
 * anything on. These have to work either way.
 */
const context = process.env.SRV_CDK_FLAGS === 'none' ? {} : require('aws-cdk-lib/recommended-feature-flags.json');
const app = () => new App({ context });

/** A stack with one host in it. `props` can be a function, for what needs the stack. */
function host(Kind, props = {}, stackProps = {}) {
  const stack = new Stack(app(), 'Videos', stackProps);
  const made = new Kind(stack, 'Srv', { admins: [ADMIN], code, ...(typeof props === 'function' ? props(stack) : props) });
  return { stack, host: made, template: Template.fromStack(stack) };
}

/** The resources of a type, as [logical id, resource]. */
const all = (template, type) => Object.entries(template.findResources(type));

/** Every statement that says what a role can do. */
function permissions(template, roleId) {
  return all(template, 'AWS::IAM::Policy')
    .filter(([, policy]) => policy.Properties.Roles.some((role) => role.Ref === roleId))
    .flatMap(([, policy]) => policy.Properties.PolicyDocument.Statement);
}

const container = (template, name) => {
  const [id, task] = all(template, 'AWS::ECS::TaskDefinition').find(([, t]) => t.Properties.ContainerDefinitions[0].Name === name);
  const { Environment = [], ...definition } = task.Properties.ContainerDefinitions[0];
  return { id, task: task.Properties, ...definition, environment: Object.fromEntries(Environment.map((e) => [e.Name, e.Value])) };
};

module.exports = { ADMIN, KINDS, all, app, context, code, container, host, permissions };
