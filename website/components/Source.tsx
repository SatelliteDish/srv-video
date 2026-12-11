'use client';
import { useId, useState, type KeyboardEvent } from 'react';

/** The files of an example, one at a time. */
export function Source({ files, label }: { files: { name: string; html: string }[]; label: string }) {
  const [shown, setShown] = useState(0);
  const id = useId();
  const onKey = (e: KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const next = (shown + step + files.length) % files.length;
    setShown(next);
    document.getElementById(`${id}-${next}`)?.focus();
  };
  return (
    <div className="files">
      <div role="tablist" aria-label={label} onKeyDown={onKey}>
        {files.map(({ name }, i) => (
          <button key={name} id={`${id}-${i}`} role="tab" type="button" aria-selected={i === shown} aria-controls={`${id}-panel`} tabIndex={i === shown ? 0 : -1} onClick={() => setShown(i)}>{name}</button>
        ))}
      </div>
      <div role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-${shown}`} dangerouslySetInnerHTML={{ __html: files[shown].html }} />
    </div>
  );
}
