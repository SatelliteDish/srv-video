// Finds srv's elements by their XML namespace, whatever prefix a feed gives it. fast-xml-parser only
// knows names as they're written, so what it gives is gone over once to give srv's elements the one
// prefix the rest of the parser looks for. Does the same as core/src/feed/namespace.rs.
export const SRV_NAMESPACE = 'https://srv-video.org/ns/1.0';

export type Node = Record<string, unknown>;

export const isNode = (v: unknown): v is Node => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Elements that are always a list. Of any others, only the first counts. */
const REPEATED = new Set(['item', 'srv:related', 'srv:Tag', 'srv:Related', 'srv:Reference', 'srv:source']);

/** What each prefix means, with '' for names that have none. */
type Scope = ReadonlyMap<string, string>;

function scopeIn(element: unknown, outer: Scope): Scope {
  if (!isNode(element)) return outer;
  const declared = Object.entries(element).filter(([name]) => name === '@xmlns' || name.startsWith('@xmlns:'));
  if (declared.length === 0) return outer;
  return new Map([...outer, ...declared.map(([name, url]): [string, string] => [name.slice('@xmlns:'.length), String(url)])]);
}

/**
 * Gives the elements in srv's namespace, and no others, the prefix `srv:`. Left out are elements
 * using that prefix for another namespace, and ones from elsewhere inside srv's. `declared` is whether
 * the feed declares the namespace, which is what makes it a srv feed.
 */
export function normalize(doc: Node): { doc: Node; declared: boolean } {
  let declared = false;

  const visit = (element: unknown, scope: Scope, insideOurs: boolean): unknown => {
    if (!isNode(element)) return element;
    // No prototype, so that an element can have any name.
    const out: Node = Object.create(null) as Node;
    for (const [name, value] of Object.entries(element)) {
      if (name.startsWith('@') || name === '#text') {
        out[name] = value;
        continue;
      }
      const colon = name.indexOf(':');
      const prefix = colon === -1 ? '' : name.slice(0, colon);
      for (const child of Array.isArray(value) ? value : [value]) {
        const inner = scopeIn(child, scope);
        if (inner !== scope && [...inner.values()].includes(SRV_NAMESPACE)) declared = true;
        const ours = inner.get(prefix) === SRV_NAMESPACE;
        if (!ours && (insideOurs || prefix === 'srv')) continue;
        const key = ours ? `srv:${name.slice(colon + 1)}` : name;
        if (REPEATED.has(key)) ((out[key] ??= []) as unknown[]).push(visit(child, inner, ours));
        else out[key] ??= visit(child, inner, ours);
      }
    }
    return out;
  };

  return { doc: visit(doc, new Map(), false) as Node, declared };
}
