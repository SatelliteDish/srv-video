// Shows the built site: pnpm build && pnpm preview
import { serve } from './serve.ts';

const port = Number(process.env.PORT ?? 3001);
await serve(port);
console.log(`The site is at http://127.0.0.1:${port}`);
