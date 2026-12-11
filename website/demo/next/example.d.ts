// The example's own pages, which are plain JavaScript.
declare module 'example/app/*' {
  import type { ReactElement } from 'react';

  const Page: (props: never) => ReactElement | Promise<ReactElement>;
  export default Page;
}
