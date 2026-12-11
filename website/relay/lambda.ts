// The transfer server on AWS: API Gateway holds the connections, and calls this for each message.
// Nothing here logs what's in a message, or who's sending it.
import { ApiGatewayManagementApiClient, GoneException, PostToConnectionCommand } from '@aws-sdk/client-apigatewaymanagementapi';
import { DynamoDBClient } from '@aws-sdk/client-dynamodb';
import type { APIGatewayProxyResultV2, APIGatewayProxyWebsocketEventV2 } from 'aws-lambda';

import { dynamoStore } from './dynamo.ts';
import { createRelay, type Send } from './rules.ts';

const api = new ApiGatewayManagementApiClient({ endpoint: process.env.API_ENDPOINT });
const store = dynamoStore(new DynamoDBClient({}), process.env.TABLE!);

const send: Send = async (connection, message) => {
  try {
    await api.send(new PostToConnectionCommand({ ConnectionId: connection, Data: JSON.stringify(message) }));
    return true;
  } catch (e) {
    if (e instanceof GoneException) return false;
    throw e;
  }
};

const relay = createRelay(store, send);

export async function handler(event: APIGatewayProxyWebsocketEventV2): Promise<APIGatewayProxyResultV2> {
  const { connectionId, eventType } = event.requestContext;
  try {
    if (eventType === 'MESSAGE') await relay.message(connectionId, event.isBase64Encoded ? '' : (event.body ?? ''));
    else if (eventType === 'DISCONNECT') await relay.disconnect(connectionId);
  } catch (e) {
    console.error(e instanceof Error ? `${e.name}: ${e.message}` : 'Something was thrown that is not an error');
    if (eventType === 'MESSAGE') await send(connectionId, { type: 'error', code: 'internal', message: 'Something went wrong. Start again' }).catch(() => {});
  }
  return { statusCode: 200 };
}
