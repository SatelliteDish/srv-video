export interface S3Options {
  bucket: string;
  region: string;
  /** For services other than AWS. */
  endpoint?: string;
  /** Without these, they come from `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`. */
  accessKey?: string;
  secretKey?: string;
  sessionToken?: string;
  /** Whether the bucket goes in the path. By default, it does with an `endpoint`. */
  pathStyle?: boolean;
  /** Send viewers through CloudFront rather than to the bucket. */
  cdn?: { url: string; keyId: string; privateKey: string };
}

export interface SrvConfig {
  /** Where the host can be reached, including the path it's mounted under. */
  publicUrl: string;
  /** A folder for it to keep things in. */
  dataDir: string;
  /** Account fingerprints that administer this host. */
  admins?: string[];
  /** Signs logins. Needed if several processes serve one host. Otherwise, one's kept in `dataDir`. */
  secret?: string;
  /** A `postgres://` URL. Without one, the database is SQLite in `dataDir`. */
  databaseUrl?: string;
  /** Keep video in S3. Without this, it's in `dataDir`. Required with Next.js, for seeking to work well. */
  s3?: S3Options;
  maxUploadBytes?: number;
  /** Whether to convert uploads and offer other resolutions. On by default, and needs ffmpeg. */
  transcoding?: boolean;
  /** Conversions happen somewhere else, so videos wait for that even without ffmpeg here. */
  convertElsewhere?: boolean;
  ffmpegPath?: string;
  ffprobePath?: string;
  /** Whether to convert uploads in this process. On by default. Turn it off on serverless platforms. */
  worker?: boolean;
}

export interface Srv {
  /** Handles a request the WHATWG way. */
  fetch(request: Request): Promise<Response>;
  /** Middleware for Express: `app.use('/video', srv.express())`. Use it before any body parser. */
  express(): (req: any, res: any, next: (error?: unknown) => void) => void;
  /** Route handlers for Next.js: `export const { GET, HEAD, POST, PUT, DELETE, OPTIONS } = srv.next();` */
  next(): Record<'GET' | 'HEAD' | 'POST' | 'PUT' | 'DELETE' | 'OPTIONS', (request: Request) => Promise<Response>>;
  /** Stops everything in progress, and background work. Node can't exit until this is called. */
  close(): void;
}

/** Creates a host. Keep one per process, and call `close()` when shutting down. */
export function createSrv(config: SrvConfig): Srv;
/** The same host each time, however many times this runs, as Next.js reloads code in development. */
export function sharedSrv(config: SrvConfig): Srv;
