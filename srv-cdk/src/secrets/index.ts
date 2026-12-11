// Makes the secrets a host needs, which CloudFormation can't: it has no way to make an RSA key, or an
// encrypted parameter. Runs in Lambda, as a custom resource, and is the only thing that ever sees them
// all. They're made once and then left alone, as replacing them would sign everyone out, and stop links
// from working.
import { createPublicKey, generateKeyPairSync, randomBytes } from 'node:crypto';

export interface Parameters {
  /** Null if there isn't one. */
  get(name: string): Promise<string | null>;
  /** Fails if there's one already. */
  create(name: string, value: string): Promise<void>;
  remove(name: string): Promise<void>;
}

export interface Event {
  RequestType: 'Create' | 'Update' | 'Delete';
  ResponseURL: string;
  StackId: string;
  RequestId: string;
  LogicalResourceId: string;
  PhysicalResourceId?: string;
  ResourceProperties: { Prefix: string };
}

const SECRETS = {
  /** Signs logins. */
  secret: () => randomBytes(32).toString('hex'),
  /** What CloudFront tells the host, so nothing can get to it any other way. */
  'origin-secret': () => randomBytes(32).toString('hex'),
  /** Signs links to video. */
  'cdn-private-key': () =>
    generateKeyPairSync('rsa', { modulusLength: 2048, privateKeyEncoding: { type: 'pkcs8', format: 'pem' }, publicKeyEncoding: { type: 'spki', format: 'pem' } }).privateKey,
};

async function existing(parameters: Parameters, name: string, make: () => string): Promise<string> {
  const found = await parameters.get(name);
  if (found !== null) return found;
  const made = make();
  await parameters.create(name, made);
  return made;
}

/** What CloudFormation gets back: only what it has to pass on to CloudFront. */
export async function handle(event: Pick<Event, 'RequestType' | 'ResourceProperties' | 'PhysicalResourceId'>, parameters: Parameters): Promise<Record<string, string>> {
  // What's being removed isn't always what's asked for now, if the name ever changes.
  const prefix = event.RequestType === 'Delete' ? (event.PhysicalResourceId ?? event.ResourceProperties.Prefix) : event.ResourceProperties.Prefix;
  if (event.RequestType === 'Delete') {
    // Something that failed before it began has an id that isn't a name of ours.
    if (prefix.startsWith('/srv/')) for (const name of Object.keys(SECRETS)) await parameters.remove(`${prefix}/${name}`);
    return {};
  }
  await existing(parameters, `${prefix}/secret`, SECRETS.secret);
  const originSecret = await existing(parameters, `${prefix}/origin-secret`, SECRETS['origin-secret']);
  const privateKey = await existing(parameters, `${prefix}/cdn-private-key`, SECRETS['cdn-private-key']);
  return { OriginSecret: originSecret, PublicKey: createPublicKey(privateKey).export({ type: 'spki', format: 'pem' }).toString() };
}

/* Only there in Lambda, so it isn't a dependency. */
function parameterStore(): Parameters {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const { SSMClient, GetParameterCommand, PutParameterCommand, DeleteParameterCommand } = require('@aws-sdk/client-ssm');
  const client = new SSMClient({});
  const unlessMissing = (e: unknown): null => {
    if ((e as Error).name === 'ParameterNotFound') return null;
    throw e;
  };
  return {
    get: (name) => client.send(new GetParameterCommand({ Name: name, WithDecryption: true })).then((r: { Parameter: { Value: string } }) => r.Parameter.Value, unlessMissing),
    create: async (name, value) => { await client.send(new PutParameterCommand({ Name: name, Value: value, Type: 'SecureString', Overwrite: false })); },
    remove: async (name) => { await client.send(new DeleteParameterCommand({ Name: name })).catch(unlessMissing); },
  };
}

/** CloudFormation waits an hour if it isn't answered, so this always answers. */
export async function answer(event: Event, context: { logStreamName: string }, parameters: Parameters): Promise<void> {
  const reply = {
    Status: 'SUCCESS',
    Reason: '',
    PhysicalResourceId: event.RequestType === 'Delete' ? (event.PhysicalResourceId ?? 'none') : event.ResourceProperties.Prefix,
    StackId: event.StackId,
    RequestId: event.RequestId,
    LogicalResourceId: event.LogicalResourceId,
    NoEcho: true,
    Data: {} as Record<string, string>,
  };
  try {
    reply.Data = await handle(event, parameters);
  } catch (e) {
    // Never the event or an answer, which have secrets in them.
    console.error(`${event.RequestType} failed: ${(e as Error).name}: ${(e as Error).message}`);
    reply.Status = 'FAILED';
    reply.Reason = `${(e as Error).message}. See the log ${context.logStreamName}`;
    // So that cleaning up after a failure to create doesn't look for anything.
    if (event.RequestType === 'Create') reply.PhysicalResourceId = event.ResourceProperties.Prefix;
  }
  const response = await fetch(event.ResponseURL, { method: 'PUT', headers: { 'content-type': '' }, body: JSON.stringify(reply) });
  if (!response.ok) throw new Error(`CloudFormation answered ${response.status}`);
}

/** Only takes two arguments, as Lambda gives a third that isn't one of these. */
export const handler = (event: Event, context: { logStreamName: string }): Promise<void> => answer(event, context, parameterStore());
