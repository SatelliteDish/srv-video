'use client';
import { usePathname } from 'next/navigation';
import type { ReactNode } from 'react';

/** A link that says when it's to the part of the site you're in. */
export function NavLink({ href, exact = false, children }: { href: string; exact?: boolean; children: ReactNode }) {
  const path = usePathname();
  const current = path === href ? 'page' : !exact && path.startsWith(`${href}/`) ? 'true' : undefined;
  return <a href={href} aria-current={current}>{children}</a>;
}
