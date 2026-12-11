// Stands in for next/navigation.
import { go } from './router.ts';

const router = { push: go };
export const useRouter = () => router;

export class NotFound extends Error {}
export const notFound = (): never => { throw new NotFound('Not found'); };
