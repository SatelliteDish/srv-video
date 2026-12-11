/** Where the site is. Everything in a feed's namespace starts with this. */
export const SITE = 'https://srv-video.org';
export const NAMESPACE = `${SITE}/ns/1.0`;
export const REPOSITORY = 'https://github.com/SatelliteDish/srv-video';
/** The feed the examples play, which examples/seed.sh in srv's repository makes. */
export const EXAMPLE_FEED = 'patterns';

export interface SiteSettings { videos: string; transfer: string }

/** Used unless `/site.json` says otherwise, which it does when the site has been deployed. */
export const DEFAULT_SETTINGS: SiteSettings = { videos: 'https://videos.srv-video.org', transfer: 'wss://transfer.srv-video.org' };
