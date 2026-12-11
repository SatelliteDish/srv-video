// Stands in for next/link.
import type { ComponentProps } from 'react';

export default function Link({ href, ...props }: ComponentProps<'a'>) {
  return <a href={`#${href}`} {...props} />;
}
