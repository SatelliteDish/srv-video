const assert = require('node:assert/strict');
const { createPublicKey, createSign, createVerify } = require('node:crypto');
const { createServer } = require('node:http');
const { test } = require('node:test');

const secrets = require('../lib/secrets');

const PREFIX = '/srv/Videos/Srv';

/** Parameter Store, as far as this is concerned. */
function store(values = {}) {
  return {
    values,
    get: async (name) => values[name] ?? null,
    create: async (name, value) => {
      if (name in values) throw new Error('ParameterAlreadyExists');
      values[name] = value;
    },
    remove: async (name) => { delete values[name]; },
  };
}

const event = (RequestType, more = {}) => ({ RequestType, ResourceProperties: { Prefix: PREFIX }, StackId: 's', RequestId: 'r', LogicalResourceId: 'l', ...more });

test('makes each secret once, and gives back only what CloudFront needs', async () => {
  const parameters = store();
  const made = await secrets.handle(event('Create'), parameters);
  assert.deepEqual(Object.keys(parameters.values).sort(), [`${PREFIX}/cdn-private-key`, `${PREFIX}/origin-secret`, `${PREFIX}/secret`]);
  assert.deepEqual(Object.keys(made).sort(), ['OriginSecret', 'PublicKey']);
  assert.match(made.PublicKey, /^-----BEGIN PUBLIC KEY-----/);
  assert.equal(createPublicKey(made.PublicKey).asymmetricKeyDetails.modulusLength, 2048);
  // The two halves belong together, and the private one is in a form srv reads.
  const key = parameters.values[`${PREFIX}/cdn-private-key`];
  assert.match(key, /^-----BEGIN PRIVATE KEY-----/);
  const signature = createSign('RSA-SHA1').update('a link').sign(key);
  assert.ok(createVerify('RSA-SHA1').update('a link').verify(made.PublicKey, signature));

  const before = { ...parameters.values };
  assert.deepEqual(await secrets.handle(event('Update', { PhysicalResourceId: PREFIX }), parameters), made);
  assert.deepEqual(parameters.values, before);
});

test('carries on from being interrupted', async () => {
  const parameters = store({ [`${PREFIX}/secret`]: 'already' });
  await secrets.handle(event('Create'), parameters);
  assert.equal(parameters.values[`${PREFIX}/secret`], 'already');
  assert.equal(Object.keys(parameters.values).length, 3);
});

test('removes its own secrets and nothing else', async () => {
  const parameters = store({ '/srv/Other/Srv/secret': 'theirs' });
  await secrets.handle(event('Create'), parameters);
  await secrets.handle(event('Delete', { PhysicalResourceId: PREFIX }), parameters);
  assert.deepEqual(parameters.values, { '/srv/Other/Srv/secret': 'theirs' });
  // When there was nothing to begin with, CloudFormation makes an id up.
  await secrets.handle(event('Delete', { PhysicalResourceId: '2026/12/11/[$LATEST]abc' }), { remove: () => assert.fail('it removed something') });
});

test("always answers, and never says what a secret is", async (t) => {
  const answers = [];
  const server = createServer((req, res) => {
    let body = '';
    req.on('data', (chunk) => { body += chunk; }).on('end', () => { answers.push(JSON.parse(body)); res.end(); });
  }).listen(0, '127.0.0.1');
  t.after(() => server.close());
  await new Promise((resolve) => server.once('listening', resolve));
  const ResponseURL = `http://127.0.0.1:${server.address().port}/`;
  const said = t.mock.method(console, 'error', () => {});

  await secrets.answer(event('Create', { ResponseURL }), { logStreamName: 'log' }, store());
  await secrets.answer(event('Create', { ResponseURL }), { logStreamName: 'log' }, { ...store(), create: async () => { throw new Error('AccessDenied'); } });
  const [worked, failed] = answers;
  assert.deepEqual([worked.Status, worked.PhysicalResourceId, worked.NoEcho, worked.StackId, worked.RequestId, worked.LogicalResourceId], ['SUCCESS', PREFIX, true, 's', 'r', 'l']);
  assert.ok(JSON.stringify(worked).length < 4096, "more than CloudFormation takes");
  assert.deepEqual([failed.Status, failed.Reason, failed.Data], ['FAILED', 'AccessDenied. See the log log', {}]);
  assert.equal(said.mock.calls.length, 1);
});

test("isn't confused by the callback Lambda adds", () => assert.equal(secrets.handler.length, 2));
