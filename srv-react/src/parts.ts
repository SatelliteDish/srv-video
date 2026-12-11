// What the two components share for being customized: their words, class names and messages.
import type { ReactNode } from 'react';

/** Why there's nothing to show, or nothing yet. */
export type Status = 'loading' | 'empty' | 'members-only' | 'not-found' | 'error';

/** Every word the components say. */
export interface Labels {
  loading: string;
  empty: string;
  membersOnly: string;
  notFound: string;
  error: string;
  /** Marks a video that can't be watched here. */
  locked: string;
  showMore: string;
  quality: string;
  /** A quality's name. `size` is its shorter side, such as 720, or null if that isn't known. */
  qualityOption: (size: number | null, original: boolean) => string;
  qualityFailed: string;
  download: string;
  copyLink: string;
  copied: string;
  views: (count: number) => string;
  likes: (count: number) => string;
  replay: string;
  suggestions: string;
  playingNext: (title: string, seconds: number) => string;
  cancel: string;
}

const counted = (count: number, one: string, many: string): string => `${count.toLocaleString()} ${count === 1 ? one : many}`;

export const DEFAULT_LABELS: Labels = {
  loading: 'Loading…',
  empty: 'No videos yet.',
  membersOnly: 'For members. Open it in a srv app to watch.',
  notFound: "This isn't here any more.",
  error: "This couldn't be loaded.",
  locked: 'Members',
  showMore: 'Show more',
  quality: 'Quality',
  qualityOption: (size, original) => (original ? (size === null ? 'Original' : `${size}p (original)`) : `${size}p`),
  qualityFailed: "Couldn't switch to that quality.",
  download: 'Download',
  copyLink: 'Copy srv link',
  copied: 'Copied',
  views: (count) => counted(count, 'view', 'views'),
  likes: (count) => counted(count, 'like', 'likes'),
  replay: 'Replay',
  suggestions: 'Watch next',
  playingNext: (title, seconds) => `Playing “${title}” in ${seconds}`,
  cancel: 'Cancel',
};

const STATUS_LABELS = { loading: 'loading', empty: 'empty', 'members-only': 'membersOnly', 'not-found': 'notFound', error: 'error' } as const;

export const statusText = (status: Status, labels: Labels): string => labels[STATUS_LABELS[status]];

export const withLabels = (labels: Partial<Labels> | undefined): Labels => (labels ? { ...DEFAULT_LABELS, ...labels } : DEFAULT_LABELS);

/** What both components take. `Part` names the pieces that can be given a class. */
export interface Customization<Part extends string> {
  className?: string;
  style?: React.CSSProperties;
  /** Classes for the pieces inside, added to the default ones. */
  classNames?: Partial<Record<Part, string>>;
  /** Replaces any of the built-in words. */
  labels?: Partial<Labels>;
  /** Replaces the messages for when there's nothing to show. */
  renderStatus?: (status: Status) => ReactNode;
}

/** Joins a part's default class with any it's been given. */
export const classes = (...names: (string | false | null | undefined)[]): string => names.filter(Boolean).join(' ');
