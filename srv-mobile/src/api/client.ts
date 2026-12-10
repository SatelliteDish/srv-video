// Talking to one host as one account. Port of srv-core's ApiClient. Bearer tokens only ever go
// to this client's own host: feed URLs are untrusted, so every URL from a feed is checked.
import type { Account } from '../crypto/account';
import { authMessage, commentMessage, ratingMessage, signingName, type Rated } from '../protocol/messages';
import type {
  AccessEntry, AccessLists, Access, ChallengeResponse, Comment, CreateFeed, FeedFields, FeedInfo, Health,
  ListKind, NewComment, PartUrls, RateRequest, RatingSummary, ServerStatus, TokenResponse, UploadSession, UploadedPart, VideoInfo, VideoMetadata, Vote,
} from '../protocol/types';
import { audienceOf, baseOf, isOnHost, signInPolicy } from '../protocol/url';
import { ApiError, checked, parseJson, type Fetch } from './http';

/** Seconds before expiry at which a token is refreshed, so requests never race it. */
const REFRESH_MARGIN = 60;

export interface Session { token: string; expiresAt: number; fingerprint: string; isAdmin: boolean }

/** Plain HTTP to a private address, which the person hasn't agreed to yet. */
export class HttpNeedsConfirmation extends Error {
  constructor(public readonly authority: string) {
    super(`${authority} doesn't use HTTPS, so others on your network could read your sign-in.`);
  }
}

export interface ClientOptions {
  fetch: Fetch;
  devBuild: boolean;
  /** Authorities the person agreed to use over plain HTTP. */
  trustedHttpHosts: ReadonlySet<string>;
  now?: () => number;
}

export class ApiClient {
  readonly baseUrl: string;
  readonly audience: string;
  private session: Session | null = null;
  private pendingLogin: Promise<Session> | null = null;
  private readonly fetch: Fetch;
  private readonly now: () => number;

  /** Throws if this account mustn't sign in here. `url` is the host's base URL. */
  constructor(url: string, readonly account: Account, options: ClientOptions) {
    const policy = signInPolicy(url, options.devBuild);
    if (policy.kind === 'refused') throw new ApiError(0, policy.reason);
    if (policy.kind === 'warn' && !options.trustedHttpHosts.has(policy.authority)) {
      throw new HttpNeedsConfirmation(policy.authority);
    }
    this.baseUrl = baseOf(url)!;
    this.audience = audienceOf(this.baseUrl);
    this.fetch = options.fetch;
    this.now = options.now ?? (() => Date.now());
  }

  private url = (path: string) => `${this.baseUrl}${path}`;
  private nowSecs = () => Math.floor(this.now() / 1000);

  private async post<T>(path: string, body: unknown): Promise<T> {
    const response = await this.fetch(this.url(path), { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
    return parseJson<T>(await checked(response));
  }

  private async login(): Promise<Session> {
    const public_key = this.account.publicKeyPem;
    const { nonce } = await this.post<ChallengeResponse>('/api/v1/auth/challenge', { public_key });
    const signature = this.account.sign(authMessage(this.audience, nonce));
    const t = await this.post<TokenResponse>('/api/v1/auth/token', { public_key, nonce, audience: this.audience, signature });
    return { token: t.token, expiresAt: t.expires_at, fingerprint: t.fingerprint, isAdmin: t.is_admin };
  }

  /** The current session, logging in first if there isn't one or it's about to expire. */
  async currentSession(): Promise<Session> {
    if (this.session && this.session.expiresAt > this.nowSecs() + REFRESH_MARGIN) return this.session;
    // Concurrent callers share one login: a nonce is single-use.
    this.pendingLogin ??= this.login().finally(() => { this.pendingLogin = null; });
    this.session = await this.pendingLogin;
    return this.session;
  }

  /** An authenticated request, logging in again once if the token was rejected. */
  async authed(url: string, init: RequestInit = {}): Promise<string> {
    const send = async () => {
      const { token } = await this.currentSession();
      return this.fetch(url, { ...init, headers: { ...(init.headers as Record<string, string>), authorization: `Bearer ${token}` } });
    };
    let response = await send();
    if (response.status === 401) {
      this.session = null;
      response = await send();
    }
    return checked(response);
  }

  private async json<T>(url: string, method = 'GET', body?: unknown): Promise<T> {
    const init: RequestInit = body === undefined ? { method } : { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) };
    return parseJson<T>(await this.authed(url, init));
  }

  private requireSameHost(url: string): void {
    if (!isOnHost(url, this.baseUrl)) throw new ApiError(0, `${url} isn't on ${this.baseUrl}`);
  }

  /** Fetches a feed signed in, so the host includes this account's access tokens. */
  async fetchFeedXml(url: string): Promise<string> {
    this.requireSameHost(url);
    return this.authed(url);
  }

  // ---- Server ----
  health = (): Promise<Health> => this.fetch(this.url('/api/v1/health')).then(checked).then((b) => parseJson<Health>(b));
  serverStatus = () => this.json<ServerStatus>(this.url('/api/v1/server'));

  // ---- Feeds ----
  listFeeds = () => this.json<FeedInfo[]>(this.url('/api/v1/feeds'));
  getFeed = (slug: string) => this.json<FeedInfo>(this.feedPath(slug));
  createFeed(slug: string, fields: FeedFields) {
    const body: CreateFeed = { slug, owner_key: this.account.publicKeyPem, ...fields };
    return this.json<FeedInfo>(this.url('/api/v1/feeds'), 'POST', body);
  }
  updateFeed = (slug: string, fields: FeedFields) => this.json<FeedInfo>(this.feedPath(slug), 'PUT', fields);
  deleteFeed = (slug: string) => this.json<void>(this.feedPath(slug), 'DELETE');
  removeFeedImage = (slug: string) => this.json<FeedInfo>(`${this.feedPath(slug)}/image`, 'DELETE');
  feedImageUrl = (slug: string) => `${this.feedPath(slug)}/image`;
  /** Where viewers follow the feed. */
  feedUrl = (slug: string) => this.url(`/feeds/${encodeURIComponent(slug)}.xml`);
  private feedPath = (slug: string) => this.url(`/api/v1/feeds/${encodeURIComponent(slug)}`);

  // ---- Access ----
  accessLists = (slug: string) => this.json<AccessLists>(`${this.feedPath(slug)}/access`);
  setAccess = (slug: string, access: Access) => this.json<AccessLists>(`${this.feedPath(slug)}/access`, 'PUT', { access });
  setAccessList = (slug: string, kind: ListKind, entries: AccessEntry[]) =>
    this.json<AccessLists>(`${this.feedPath(slug)}/access/${kind}`, 'PUT', entries);

  // ---- Videos ----
  /** All of a feed's videos, however many pages that takes. */
  async listVideos(slug: string): Promise<VideoInfo[]> {
    const videos: VideoInfo[] = [];
    let after: string | null = null;
    do {
      const query: string = after ? `?after=${encodeURIComponent(after)}` : '';
      const page: { videos: VideoInfo[]; next: string | null } = await this.json(`${this.feedPath(slug)}/videos${query}`);
      videos.push(...page.videos);
      after = page.next;
    } while (after);
    return videos;
  }
  /** Starts an upload. See src/host/parts.ts for sending it. */
  startUpload = (slug: string, meta: VideoMetadata, size: number) => this.json<UploadSession>(`${this.feedPath(slug)}/uploads`, 'POST', { meta, size });
  uploadSession = (id: string) => this.json<UploadSession>(this.uploadUrl(id));
  abortUpload = (id: string) => this.json<void>(this.uploadUrl(id), 'DELETE');
  partUrls = (id: string, numbers: number[]) => this.json<PartUrls>(`${this.uploadUrl(id)}/parts`, 'POST', { numbers });
  completeUpload = (id: string, parts: UploadedPart[]) =>
    this.json<VideoInfo>(`${this.uploadUrl(id)}/complete`, 'POST', { parts: [...parts].sort((a, b) => a.number - b.number) });
  private uploadUrl = (id: string) => this.url(`/api/v1/uploads/${encodeURIComponent(id)}`);
  /** Where a part's URL really goes, as one starting with `/` is relative to this host. */
  partTarget(url: string): string {
    const target = url.startsWith('/') ? this.url(url) : url;
    if (!/^https?:\/\//i.test(target)) throw new ApiError(400, `This host gave an odd place to upload to: ${target}`);
    return target;
  }
  /**
   * Sends one part, returning its etag. No login goes with it: the URL is the permission, and it
   * can be on another service that shouldn't see this host's tokens.
   */
  async putPart(target: string, bytes: Uint8Array, signal?: AbortSignal): Promise<string> {
    const response = await this.fetch(target, { method: 'PUT', body: bytes as unknown as BodyInit, signal });
    await checked(response);
    const etag = response.headers.get('etag');
    if (!etag) throw new ApiError(400, "This host didn't say it received a part.");
    return etag;
  }
  /** Replaces all of a video's metadata. */
  updateVideo = (id: string, meta: VideoMetadata) => this.json<VideoInfo>(this.url(`/api/v1/videos/${encodeURIComponent(id)}`), 'PUT', meta);
  /** Sets or replaces a thumbnail. Separate from the upload: see src/host/upload.ts. */
  setVideoThumbnail = (id: string, image: Uint8Array) => this.authed(this.url(`/api/v1/videos/${encodeURIComponent(id)}/thumbnail`), {
    method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: image as unknown as BodyInit,
  }).then((b) => parseJson<VideoInfo>(b));
  setFeedImage = (slug: string, image: Uint8Array) => this.authed(`${this.feedPath(slug)}/image`, {
    method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: image as unknown as BodyInit,
  }).then((b) => parseJson<FeedInfo>(b));
  deleteVideo = (id: string) => this.json<void>(this.url(`/api/v1/videos/${encodeURIComponent(id)}`), 'DELETE');

  // ---- Comments, ratings ----
  async postComment(commentUrl: string, video: string, parent: string | null, body: string): Promise<Comment> {
    this.requireSameHost(commentUrl);
    const name = signingName(this.account.username);
    const trimmed = body.trim();
    const created_at = this.nowSecs();
    const comment: NewComment = {
      public_key: this.account.publicKeyPem, audience: this.audience, parent, name, body: trimmed, created_at,
      signature: this.account.sign(commentMessage(this.audience, video, parent, created_at, name, trimmed)),
    };
    return this.json<Comment>(commentUrl, 'POST', comment);
  }
  async myComments(commentUrl: string): Promise<Comment[]> { this.requireSameHost(commentUrl); return this.json<Comment[]>(commentUrl); }
  deleteComment = (id: string) => this.json<void>(this.url(`/api/v1/comments/${encodeURIComponent(id)}`), 'DELETE');

  private rateRequest(target: Rated, vote: Vote | null): RateRequest {
    const rated_at_ms = this.now();
    return {
      public_key: this.account.publicKeyPem, audience: this.audience, vote, rated_at_ms,
      signature: this.account.sign(ratingMessage(this.audience, target, rated_at_ms, vote)),
    };
  }
  async myRating(ratingUrl: string): Promise<RatingSummary> { this.requireSameHost(ratingUrl); return this.json<RatingSummary>(ratingUrl); }
  async rate(ratingUrl: string, video: string, vote: Vote | null): Promise<RatingSummary> {
    this.requireSameHost(ratingUrl);
    return this.json<RatingSummary>(ratingUrl, 'PUT', this.rateRequest({ video }, vote));
  }
  rateComment = (id: string, vote: Vote | null) =>
    this.json<RatingSummary>(this.url(`/api/v1/comments/${encodeURIComponent(id)}/rating`), 'PUT', this.rateRequest({ comment: id }, vote));
}
