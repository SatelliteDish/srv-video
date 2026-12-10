import { authMessage, charCount, cleanCommentBody, commentMessage, commentProblem, nameProblem, ratingMessage, signingName } from '../src/protocol/messages';
import { errorMessage } from '../src/api/http';
import { exportEntries, formatOfFileName, mergeEntries, normalizeFingerprint, parseEntries } from '../src/protocol/access';

test('signed messages match srv-core exactly', () => {
  expect(authMessage('h:1', 'n')).toBe('srv-auth-v1\nh:1\nn');
  expect(commentMessage('h', 'v', null, 5, 'me', 'a\nb')).toBe('srv-comment-v1\nh\nv\n\n5\nme\na\nb');
  expect(commentMessage('h', 'v', 'p', 5, 'me', 'b')).toBe('srv-comment-v1\nh\nv\np\n5\nme\nb');
  expect(ratingMessage('h', { video: 'v' }, 9, 'like')).toBe('srv-rating-v1\nh\nv\n9\nlike');
  expect(ratingMessage('h', { video: 'v' }, 9, null)).toBe('srv-rating-v1\nh\nv\n9\nnone');
  expect(ratingMessage('h', { comment: 'c' }, 9, 'dislike')).toBe('srv-comment-rating-v1\nh\nc\n9\ndislike');
});

test('limits count characters, not UTF-16 units', () => {
  expect(charCount('😀😀')).toBe(2);
  expect(commentProblem('😀'.repeat(2000))).toBeNull();
  expect(commentProblem('😀'.repeat(2001))).toMatch(/at most/);
});

test('comment rules', () => {
  expect(cleanCommentBody('  a\r\nb  ')).toBe('a\nb');
  expect(commentProblem('')).toMatch(/Write/);
  expect(commentProblem('a\nb\tc')).toBeNull();
  expect(commentProblem('a\u0007b')).toMatch(/characters/);
});

test('names', () => {
  expect(signingName(null)).toBe('Anonymous');
  expect(signingName('  ')).toBe('Anonymous');
  expect(signingName(' Sam ')).toBe('Sam');
  expect(nameProblem('Sam')).toBeNull();
  expect(nameProblem('')).not.toBeNull();
  expect(nameProblem('a\nb')).not.toBeNull();
  expect(nameProblem('x'.repeat(65))).not.toBeNull();
});

const fp = (c: string) => c.repeat(64);

describe('access lists, as in access.rs', () => {
  test('CSV with a header, quotes and blank lines', () => {
    const csv = `fingerprint,note\n${fp('a')},"Patreon: jane, gold"\n\n${fp('B')},plain\n${fp('c')}\n`;
    const entries = parseEntries(csv, 'csv');
    expect(entries).toEqual([
      { fingerprint: fp('a'), note: 'Patreon: jane, gold' },
      { fingerprint: fp('b'), note: 'plain' },
      { fingerprint: fp('c'), note: '' },
    ]);
    expect(parseEntries(exportEntries(entries, 'csv'), 'csv')).toEqual(entries);
  });
  test('a bare fingerprint is a whole file', () => expect(parseEntries(fp('a'), 'csv')).toEqual([{ fingerprint: fp('a'), note: '' }]));
  test('says which line is wrong', () => expect(() => parseEntries(`${fp('a')}\nnope\n`, 'csv')).toThrow(/line 2/));
  test('JSON strings and objects', () => {
    const entries = parseEntries(JSON.stringify([fp('a'), { fingerprint: fp('b'), note: 'n' }]), 'json');
    expect(entries).toEqual([{ fingerprint: fp('a'), note: '' }, { fingerprint: fp('b'), note: 'n' }]);
    expect(parseEntries(exportEntries(entries, 'json'), 'json')).toEqual(entries);
  });
  test('rejects bad JSON', () => {
    expect(() => parseEntries('["nope"]', 'json')).toThrow(/entry 1/);
    expect(() => parseEntries('{}', 'json')).toThrow(/array/);
  });
  test('rejects long or multi-line notes', () => {
    expect(() => parseEntries(JSON.stringify([{ fingerprint: fp('a'), note: 'x'.repeat(201) }]), 'json')).toThrow(/200/);
    expect(() => parseEntries(JSON.stringify([{ fingerprint: fp('a'), note: 'a\nb' }]), 'json')).toThrow(/one line/);
  });
  test('merge keeps old notes unless replaced, and counts new accounts', () => {
    const { merged, added } = mergeEntries([{ fingerprint: fp('a'), note: 'old' }, { fingerprint: fp('b'), note: 'old' }], [{ fingerprint: fp('a'), note: '' }, { fingerprint: fp('b'), note: 'new' }, { fingerprint: fp('c'), note: '' }]);
    expect(merged.map((e) => e.note)).toEqual(['old', 'new', '']);
    expect(added).toBe(1);
  });
  test('fingerprints normalise', () => {
    expect(normalizeFingerprint(` ${fp('A')} `)).toBe(fp('a'));
    expect(() => normalizeFingerprint('abc')).toThrow(/fingerprint/);
  });
  test('format from file name', () => {
    expect(formatOfFileName('a.CSV')).toBe('csv');
    expect(formatOfFileName('a.json')).toBe('json');
    expect(formatOfFileName('a.txt')).toBeNull();
  });
});

test('errors that are not JSON fall back to the status', () => {
  expect(errorMessage(400, JSON.stringify({ error: 'bad metadata' }))).toBe('bad metadata');
  expect(errorMessage(404, 'video not ready')).toBe('Not found');
  expect(errorMessage(503, '')).toBe('Busy');
  expect(errorMessage(418, '{"error":5}')).toBe('Request failed (418)');
});

describe('format', () => {
  const { formatTime, humanSize, formatDate, plural, parseTags, suggestSlug, SLUG_RULE, truncate } = jest.requireActual('../src/protocol/format');
  test('times', () => {
    expect(formatTime(0)).toBe('0:00');
    expect(formatTime(65)).toBe('1:05');
    expect(formatTime(3725)).toBe('1:02:05');
    expect(formatTime(NaN)).toBe('0:00');
  });
  test('sizes use binary units, like the desktop', () => {
    expect(humanSize(500)).toBe('500 B');
    expect(humanSize(1536)).toBe('1.5 KiB');
    expect(humanSize(5 * 1024 ** 3)).toBe('5.0 GiB');
  });
  test('dates are UTC', () => expect(formatDate(0)).toBe('1970-01-01'));
  test('plurals', () => { expect(plural(1, 'view')).toBe('1 view'); expect(plural(2, 'view')).toBe('2 views'); });
  test('truncation counts characters', () => { expect(truncate('😀😀😀', 2)).toBe('😀…'); expect(truncate('ab', 2)).toBe('ab'); });
  test('tags', () => expect(parseTags(' cats, #dogs,,cats , ')).toEqual(['cats', 'dogs']));
  test('slugs match the host', () => {
    expect(suggestSlug('  My Cool Videos!! ')).toBe('my-cool-videos');
    for (const ok of ['a', 'a-b', '0a', 'a'.repeat(64)]) expect(SLUG_RULE.test(ok)).toBe(true);
    for (const bad of ['', '-a', 'a-', 'A', 'a b', 'a'.repeat(65)]) expect(SLUG_RULE.test(bad)).toBe(false);
  });
});

describe('friendly errors', () => {
  const { friendlyError } = jest.requireActual('../src/api/errors');
  const { signInPolicy } = jest.requireActual('../src/protocol/url');
  test('a refusal keeps its own advice, even though it mentions TLS', () => {
    const policy = signInPolicy('http://example.com', false);
    expect(friendlyError(new Error(policy.reason))).toBe(policy.reason);
  });
  test('the network stack\'s errors are translated', () => {
    expect(friendlyError(new Error('fetch failed: javax.net.ssl.SSLException: Unable to parse TLS packet'))).toMatch(/http:\/\//);
    expect(friendlyError(new Error('fetch failed: java.net.UnknownHostException: x'))).toMatch(/reach the host/);
    expect(friendlyError(new Error('The host took too long to answer.'))).toBe('The host took too long to answer.');
  });
  test('server messages get an explanation', () => {
    expect(friendlyError(new Error('this login was meant for a different host'))).toMatch(/public_url/);
    expect(friendlyError(new Error("the timestamp is too far from this host's clock; check your computer's time"))).toMatch(/clock/);
  });
});
