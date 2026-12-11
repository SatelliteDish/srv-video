// Serves the built site as CloudFront does, with the same code choosing the files.
import { readFileSync, existsSync, statSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { extname, join, normalize } from 'node:path';

const site = join(import.meta.dirname, '..');
const out = join(site, 'out');

interface Request { uri: string; headers: Record<string, { value: string }>; method: string }
type Response = { statusCode: number; headers: Record<string, { value: string }> };

const router = new Function(`${readFileSync(join(site, 'infra/router.js'), 'utf8')}; return handler`)() as (event: { request: Request }) => Request | Response;

const TYPES: Record<string, string> = {
  '.css': 'text/css', '.html': 'text/html', '.js': 'text/javascript', '.json': 'application/json', '.svg': 'image/svg+xml', '.txt': 'text/plain', '.woff2': 'font/woff2',
};

export type Found = { status: 200 | 404; file: string; type: string } | { status: 301; location: string };

/** What's at an address. */
export function find(uri: string, host = 'srv-video.org'): Found {
  const result = router({ request: { uri, method: 'GET', headers: { host: { value: host } } } });
  if ('statusCode' in result) return { status: 301, location: result.headers.location.value };
  const file = join(out, normalize(decodeURIComponent(result.uri)));
  if (file.startsWith(out) && existsSync(file) && statSync(file).isFile()) return { status: 200, file, type: TYPES[extname(file)] ?? 'application/octet-stream' };
  return { status: 404, file: join(out, '404.html'), type: 'text/html' };
}

export const serve = (port: number): Promise<Server> => new Promise((resolve) => {
  const server = createServer((req, res) => {
    const found = find(new URL(req.url ?? '/', 'http://x').pathname);
    if (found.status === 301) res.writeHead(301, { location: found.location.replace('https://srv-video.org', '') }).end();
    else res.writeHead(found.status, { 'content-type': found.type }).end(readFileSync(found.file));
  });
  server.listen(port, '127.0.0.1', () => resolve(server));
});
