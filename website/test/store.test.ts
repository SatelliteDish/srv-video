// Both stores have to do the same. DynamoDB's is only checked if there's one to check it against:
//   docker run --rm -p 8000:8000 amazon/dynamodb-local
//   DYNAMODB=http://127.0.0.1:8000 pnpm test
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { describe, test } from 'node:test';

import { CreateTableCommand, DynamoDBClient, ScanCommand } from '@aws-sdk/client-dynamodb';

import { dynamoStore } from '../relay/dynamo.ts';
import { memoryStore } from '../relay/memory.ts';
import type { Store } from '../relay/rules.ts';

const NOW = Math.floor(Date.now() / 1000);
const id = () => randomUUID();

function check(name: string, make: () => Promise<Store>, options: { skip?: string } = {}) {
  describe(name, options, () => {
    test('a session has two places, and connections have one session', async () => {
      const store = await make();
      const [session, a, b, c] = [id(), id(), id(), id()];
      assert.equal(await store.create(session, a, NOW + 60), true);
      assert.equal(await store.create(id(), a, NOW + 60), false);
      assert.equal(await store.join(session, a, NOW), 'in-session');
      assert.equal(await store.join(id(), b, NOW), 'not-found');
      assert.deepEqual(await store.join(session, b, NOW), { sender: a });
      assert.equal(await store.join(session, c, NOW), 'not-found');
      assert.equal(await store.join(session, b, NOW), 'in-session');
      assert.equal(await store.create(id(), b, NOW + 60), false);
    });

    test('only one of many joining at once gets in', async () => {
      const store = await make();
      const session = id();
      await store.create(session, id(), NOW + 60);
      const results = await Promise.all(Array.from({ length: 12 }, () => store.join(session, id(), NOW)));
      assert.equal(results.filter((r) => typeof r === 'object').length, 1);
      assert.equal(results.filter((r) => r === 'not-found').length, 11);
    });

    test('what passes through is counted, both ways', async () => {
      const store = await make();
      const [session, a, b] = [id(), id(), id()];
      assert.equal(await store.count(a, 1, 10, NOW), 'not-found');
      await store.create(session, a, NOW + 60);
      assert.equal(await store.count(a, 1, 10, NOW), 'not-joined');
      await store.join(session, b, NOW);
      assert.deepEqual(await store.count(a, 6, 10, NOW), { peer: b });
      assert.deepEqual(await store.count(b, 4, 10, NOW), { peer: a });
      assert.equal(await store.count(a, 1, 10, NOW), 'limit');
    });

    test('sessions run out', async () => {
      const store = await make();
      const [session, a, b] = [id(), id(), id()];
      await store.create(session, a, NOW + 60);
      assert.equal(await store.join(session, b, NOW + 60), 'not-found');
      await store.join(session, b, NOW);
      assert.equal(await store.count(a, 1, 10, NOW + 60), 'not-found');
    });

    test('either can end it, or both at once, or someone who never started', async () => {
      const store = await make();
      assert.deepEqual(await store.end(id()), { peer: null });
      for (const who of ['sender', 'receiver', 'both']) {
        const [session, a, b] = [id(), id(), id()];
        await store.create(session, a, NOW + 60);
        await store.join(session, b, NOW);
        if (who === 'both') await Promise.all([store.end(a), store.end(b)]);
        else assert.deepEqual(await store.end(who === 'sender' ? a : b), { peer: who === 'sender' ? b : a });
        assert.equal(await store.join(session, id(), NOW), 'not-found');
        assert.equal(await store.count(a, 1, 10, NOW), 'not-found');
        assert.equal(await store.count(b, 1, 10, NOW), 'not-found');
      }
      const [session, a] = [id(), id()];
      await store.create(session, a, NOW + 60);
      assert.deepEqual(await store.end(a), { peer: null });
      assert.equal(await store.join(session, id(), NOW), 'not-found');
    });
  });
}

check('in memory', async () => memoryStore());

const endpoint = process.env.DYNAMODB;
const client = new DynamoDBClient({ endpoint, region: 'us-east-1', credentials: { accessKeyId: 'x', secretAccessKey: 'x' } });
const table = `transfers-${randomUUID()}`;
let made: Promise<unknown> | null = null;

check('in DynamoDB', async () => {
  await (made ??= client.send(new CreateTableCommand({
    TableName: table,
    BillingMode: 'PAY_PER_REQUEST',
    KeySchema: [{ AttributeName: 'pk', KeyType: 'HASH' }],
    AttributeDefinitions: [{ AttributeName: 'pk', AttributeType: 'S' }],
  })));
  return dynamoStore(client, table);
}, endpoint ? {} : { skip: 'needs DYNAMODB' });

test('DynamoDB keeps nothing once sessions end', { skip: endpoint ? false : 'needs DYNAMODB' }, async () => {
  const store = dynamoStore(client, table);
  const count = async () => (await client.send(new ScanCommand({ TableName: table, ConsistentRead: true }))).Count!;
  const before = await count();
  const [session, a, b] = [id(), id(), id()];
  await store.create(session, a, NOW + 60);
  await store.join(session, b, NOW);
  assert.equal(await count(), before + 3);
  await Promise.all([store.end(a), store.end(b)]);
  assert.equal(await count(), before);
});
