const assert = require('node:assert/strict');
const { existsSync } = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');

const { App, Stack } = require('aws-cdk-lib');
const { Template } = require('aws-cdk-lib/assertions');
const { SrvCode, SrvHostServerless } = require('..');
const { ADMIN, container } = require('./helpers');

// Building is turned off here, as it is for any stack that isn't being deployed.
const template = (code) => {
  const stack = new Stack(new App({ context: { 'aws:cdk:bundling-stacks': [] } }), 'Videos');
  new SrvHostServerless(stack, 'Srv', { admins: [ADMIN], code });
  return Template.fromStack(stack);
};

test("builds from source inside srv's own repository", { skip: existsSync(join(__dirname, '../assets/lambda.zip')) }, () => {
  assert.match(JSON.stringify(container(template(undefined), 'convert').Image), /cdk-hnb659fds-container-assets/);
});

test("says when there's nothing to run", { skip: existsSync(join(__dirname, '../assets/lambda.zip')) }, () => {
  // Nor does it matter that this is run from inside the repository.
  assert.throws(() => template(SrvCode.published()), /SrvCode\.fromSource/);
  assert.throws(() => template(SrvCode.fromSource(__dirname)), /isn't a copy of srv's source/);
});
