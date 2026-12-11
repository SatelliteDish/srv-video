// Which of the example's pages is showing. It's after the `#`, as this is all one file.
import { useSyncExternalStore } from 'react';

const here = () => location.hash.slice(1) || '/';

const listen = (changed: () => void) => {
  addEventListener('hashchange', changed);
  return () => removeEventListener('hashchange', changed);
};

export const usePath = (): string => useSyncExternalStore(listen, here);

export const go = (path: string): void => { location.hash = path; };
