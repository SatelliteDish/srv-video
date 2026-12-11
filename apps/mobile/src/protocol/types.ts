// Wire types, matching the serde definitions in srv-core. Field names are the JSON names.
export type Access = 'public' | 'private' | 'teaser';
export type Vote = 'like' | 'dislike';
export type VideoStatus = 'pending' | 'processing' | 'ready' | 'failed';
export type ListKind = 'block' | 'allow';

export interface ErrorBody { error: string }
export interface Health { version: string; uptime_secs: number; build?: string; features?: { server_control: boolean; transcoding: boolean } }
export interface ServerStatus {
  version: string; uptime_secs: number; pid: number; public_url: string;
  bind: string; port: number; feeds: number; videos: number;
}

export interface ChallengeResponse { nonce: string }
export interface TokenResponse { token: string; expires_at: number; fingerprint: string; is_admin: boolean }

export interface FeedFields {
  title: string; link: string; description: string;
  image: string | null;
  related: string[];
}
export interface FeedInfo extends FeedFields {
  slug: string; owner: string; has_image_file: boolean; created_at: number; access: Access;
}
export interface CreateFeed extends FeedFields { slug: string; owner_key: string }

/** `tags`, `references` and `related` have no serde default: always send them, even empty. */
export interface VideoMetadata {
  title: string;
  thumbnail: string | null;
  description: string | null;
  tags: string[];
  references: Record<string, string[]>;
  related: string[];
}
export interface VideoInfo {
  id: string; feed: string; meta: VideoMetadata; mime: string; size: number;
  has_thumbnail: boolean; created_at: number; views: number; status: VideoStatus;
  status_error: string | null; dimensions: [number, number] | null; duration_ms: number | null;
}

export interface AccessEntry { fingerprint: string; note: string }
export interface AccessLists { access: Access; block: AccessEntry[]; allow: AccessEntry[] }

export interface RatingSummary { likes: number; dislikes: number; mine?: Vote | null }
export interface Views { views: number }
export interface Comment {
  id: string; video: string; parent: string | null; author: string; name: string;
  signed_name: string; body: string; created_at: number; audience: string;
  public_key: string; signature: string; rating: RatingSummary;
}
export interface NewComment {
  public_key: string; audience: string; parent: string | null; name: string;
  body: string; created_at: number; signature: string;
}
export interface RateRequest {
  public_key: string; audience: string; vote: Vote | null; rated_at_ms: number; signature: string;
}

export interface UploadedPart { number: number; etag: string }
export interface UploadSession {
  id: string; feed: string; size: number;
  /** The size of every part except the last, which is whatever's left. */
  part_size: number; part_count: number; expires_at: number;
  /** The parts received so far. */
  parts: UploadedPart[];
}
export interface PartUrls { parts: { number: number; url: string }[]; expires_at: number }
