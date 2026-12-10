import { ApiClient } from '../src/api/client';
import { ApiError } from '../src/api/http';
import { MAX_PART_ATTEMPTS, partLength, sendFromMemory, sendMissingParts } from '../src/host/parts';
import type { UploadSession } from '../src/protocol/types';

const session = (over: Partial<UploadSession> = {}): UploadSession =>
  ({ id: 'up', feed: 'f', size: 25, part_size: 10, part_count: 3, expires_at: 0, parts: [], ...over });

function fake(put: (url: string, bytes: Uint8Array) => Promise<string>) {
  const urlsAsked: number[][] = [];
  const completed: { number: number; etag: string }[][] = [];
  const client = {
    partUrls: async (_id: string, numbers: number[]) => {
      urlsAsked.push(numbers);
      return { parts: numbers.map((number) => ({ number, url: `/p/${number}` })), expires_at: 0 };
    },
    partTarget: (url: string) => url,
    putPart: (url: string, bytes: Uint8Array) => put(url, bytes),
    completeUpload: async (_id: string, parts: { number: number; etag: string }[]) => {
      completed.push(parts);
      return { id: 'up' };
    },
  } as unknown as ApiClient;
  return { client, urlsAsked, completed };
}

const file = Uint8Array.from({ length: 25 }, (_, i) => i);
const read = async (at: number, length: number) => file.subarray(at, at + length);
const options = { onProgress: () => undefined, wait: async () => undefined };
const memory = (client: ApiClient) => ({ ...options, send: sendFromMemory(client, read) });

test('parts add up to the file', () => {
  expect([1, 2, 3].map((n) => partLength(session(), n))).toEqual([10, 10, 5]);
});

test('sends each part with the right bytes, and finishes', async () => {
  const sent: Record<string, number[]> = {};
  const { client, completed } = fake(async (url, bytes) => { sent[url] = [...bytes]; return `e${url}`; });
  const seen: number[] = [];
  await sendMissingParts(client, session(), { ...memory(client), onProgress: (done) => seen.push(done) });
  expect(sent['/p/3']).toEqual([20, 21, 22, 23, 24]);
  expect(sent['/p/1'].length).toBe(10);
  expect(completed[0].map((p) => p.number)).toEqual([1, 2, 3]);
  expect(seen).toEqual([0, 10, 20, 25]);
});

test('carries on with only what is missing', async () => {
  const urls: string[] = [];
  const { client, completed } = fake(async (url) => { urls.push(url); return 'new'; });
  const seen: number[] = [];
  await sendMissingParts(client, session({ parts: [{ number: 2, etag: 'old' }] }), { ...memory(client), onProgress: (done) => seen.push(done) });
  expect(urls).toEqual(['/p/1', '/p/3']);
  expect(seen[0]).toBe(10);
  expect(completed[0]).toContainEqual({ number: 2, etag: 'old' });
  expect(completed[0].length).toBe(3);
});

test('tries a failed part again with a fresh URL, then gives up', async () => {
  let failures = 2;
  const flaky = fake(async () => { if (failures-- > 0) throw new TypeError('Network request failed'); return 'e'; });
  await sendMissingParts(flaky.client, session({ size: 5, part_count: 1 }), memory(flaky.client));
  expect(flaky.urlsAsked).toEqual([[1], [1], [1]]);
  expect(flaky.completed.length).toBe(1);

  let attempts = 0;
  const broken = fake(async () => { attempts++; throw new TypeError('Network request failed'); });
  await expect(sendMissingParts(broken.client, session({ size: 5, part_count: 1 }), memory(broken.client))).rejects.toThrow('Network');
  expect(attempts).toBe(MAX_PART_ATTEMPTS);
  expect(broken.completed.length).toBe(0);
});

test('progress within a part moves on, and never goes back when one starts over', async () => {
  let tries = 0;
  const { client } = fake(async () => 'e');
  const seen: number[] = [];
  await sendMissingParts(client, session({ size: 5, part_count: 1 }), {
    ...options,
    onProgress: (done) => seen.push(done),
    send: async (_url, _offset, length, onSent) => {
      onSent(3);
      if (tries++ === 0) throw new TypeError('Network request failed');
      onSent(1);
      onSent(length);
      return 'e';
    },
  });
  expect(seen).toEqual([0, 3, 5]);
});

test('does not retry what cannot work, or what was cancelled', async () => {
  let attempts = 0;
  const refused = fake(async () => { attempts++; throw new ApiError(400, 'wrong size'); });
  await expect(sendMissingParts(refused.client, session({ size: 5, part_count: 1 }), memory(refused.client))).rejects.toThrow('wrong size');
  expect(attempts).toBe(1);

  const controller = new AbortController();
  attempts = 0;
  const cancelled = fake(async () => { attempts++; controller.abort(); throw new Error('aborted'); });
  await expect(sendMissingParts(cancelled.client, session(), { ...memory(cancelled.client), signal: controller.signal })).rejects.toThrow();
  expect(attempts).toBe(1);
});

test('notices a file that shrank', async () => {
  const { client } = fake(async () => 'e');
  await expect(sendMissingParts(client, session(), { ...options, send: sendFromMemory(client, async () => new Uint8Array(1)) })).rejects.toThrow(/changed/);
});
