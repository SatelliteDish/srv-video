// Sessions in DynamoDB. There are two kinds of item: `s#<session>`, with who's in it, and
// `c#<connection>`, which says which session a connection is in. Both go by themselves once `expires`
// has passed, though that can take DynamoDB days, so everything here checks it as well.
import { ConditionalCheckFailedException, TransactionCanceledException, type DynamoDBClient } from '@aws-sdk/client-dynamodb';
import { BatchWriteCommand, DynamoDBDocumentClient, GetCommand, TransactWriteCommand, UpdateCommand } from '@aws-sdk/lib-dynamodb';

import type { Store } from './rules.ts';

interface Session { sender: string; receiver?: string; size: number; expires: number }

const sessionKey = (id: string) => ({ pk: `s#${id}` });
const connectionKey = (id: string) => ({ pk: `c#${id}` });

export function dynamoStore(client: DynamoDBClient, table: string): Store {
  const db = DynamoDBDocumentClient.from(client);
  const get = async <T>(Key: { pk: string }) => (await db.send(new GetCommand({ TableName: table, Key, ConsistentRead: true }))).Item as T | undefined;

  /** Says a connection is in a session, unless it's in one already. */
  const enter = (connection: string, session: string, expires: number) => ({
    Put: { TableName: table, Item: { ...connectionKey(connection), session, expires }, ConditionExpression: 'attribute_not_exists(pk)' },
  });

  return {
    async create(session, sender, expires) {
      try {
        await db.send(new TransactWriteCommand({
          TransactItems: [
            enter(sender, session, expires),
            { Put: { TableName: table, Item: { ...sessionKey(session), sender, size: 0, expires }, ConditionExpression: 'attribute_not_exists(pk)' } },
          ],
        }));
        return true;
      } catch (e) {
        if (failedChecks(e)?.[0]) return false;
        throw e;
      }
    },

    async join(session, receiver, now) {
      const found = await get<Session>(sessionKey(session));
      if (!found) return (await get(connectionKey(receiver))) ? 'in-session' : 'not-found';
      try {
        await db.send(new TransactWriteCommand({
          TransactItems: [
            enter(receiver, session, found.expires),
            {
              Update: {
                TableName: table,
                Key: sessionKey(session),
                UpdateExpression: 'SET receiver = :receiver',
                ConditionExpression: 'attribute_exists(pk) AND attribute_not_exists(receiver) AND expires > :now',
                ExpressionAttributeValues: { ':receiver': receiver, ':now': now },
              },
            },
          ],
        }));
        return { sender: found.sender };
      } catch (e) {
        const failed = failedChecks(e);
        if (failed) return failed[0] ? 'in-session' : 'not-found';
        throw e;
      }
    },

    async count(connection, size, limit, now) {
      const link = await get<{ session: string }>(connectionKey(connection));
      if (!link) return 'not-found';
      try {
        const { Attributes } = await db.send(new UpdateCommand({
          TableName: table,
          Key: sessionKey(link.session),
          UpdateExpression: 'SET #size = #size + :size',
          ConditionExpression: 'attribute_exists(receiver) AND expires > :now AND #size <= :most',
          ExpressionAttributeNames: { '#size': 'size' },
          ExpressionAttributeValues: { ':size': size, ':now': now, ':most': limit - size },
          ReturnValues: 'ALL_NEW',
        }));
        const session = Attributes as Session;
        return { peer: session.sender === connection ? session.receiver! : session.sender };
      } catch (e) {
        if (!(e instanceof ConditionalCheckFailedException)) throw e;
        // Which of them it was.
        const session = await get<Session>(sessionKey(link.session));
        if (!session || session.expires <= now) return 'not-found';
        return session.receiver ? 'limit' : 'not-joined';
      }
    },

    async end(connection) {
      const link = await get<{ session: string }>(connectionKey(connection));
      if (!link) return { peer: null };
      // Deleting the session first, and seeing who was in it as it goes, means that someone joining at
      // the same moment is either told or refused.
      const { Attributes } = await db.send(new UpdateCommand({
        TableName: table,
        Key: sessionKey(link.session),
        UpdateExpression: 'SET expires = :over',
        // Not 0, as DynamoDB never clears up what expired years ago.
        ExpressionAttributeValues: { ':over': Math.floor(Date.now() / 1000) - 60 },
        ReturnValues: 'ALL_OLD',
      }));
      const session = Attributes as Session | undefined;
      const inIt = [session?.sender, session?.receiver].filter((id) => id !== undefined);
      // Not a transaction, as both devices usually hang up at once, and two would cancel each other.
      const keys = [sessionKey(link.session), ...[...new Set([connection, ...inIt])].map(connectionKey)];
      await db.send(new BatchWriteCommand({ RequestItems: { [table]: keys.map((Key) => ({ DeleteRequest: { Key } })) } }));
      return { peer: inIt.find((id) => id !== connection) ?? null };
    },
  };
}

/** Which parts of a transaction had a condition that wasn't met, or null if that isn't what went wrong. */
function failedChecks(e: unknown): boolean[] | null {
  if (!(e instanceof TransactionCanceledException)) return null;
  const failed = (e.CancellationReasons ?? []).map((reason) => reason.Code === 'ConditionalCheckFailed');
  // Two at once can also cancel each other, which is the same as the other one having got there first.
  const clashed = (e.CancellationReasons ?? []).map((reason) => reason.Code === 'TransactionConflict');
  return failed.includes(true) ? failed : clashed.includes(true) ? clashed : null;
}
