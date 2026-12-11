// Feeds to test with. Not a test itself.
export const channel = (inner) =>
  `<?xml version="1.0"?><rss version="2.0" xmlns:srv="https://srv-video.org/ns/1.0"><channel><title>Cats &amp; dogs</title><link>https://x</link><description>d</description>${inner}</channel></rss>`;
export const owner = '<srv:owner><srv:RSAKeyValue><srv:Modulus>2615</srv:Modulus><srv:Exponent>65537</srv:Exponent></srv:RSAKeyValue></srv:owner>';
export const sources =
  '<srv:sources><srv:source url="https://h/stream/a" mime="video/mp4" width="1920" height="1080"/><srv:source url="https://h/stream/a/hls" mime="application/vnd.apple.mpegurl"/></srv:sources>';
export const item = (meta = '<srv:Title>A clip</srv:Title>', extra = '') =>
  `<item><title>A clip</title><guid isPermaLink="false">g1</guid><srv:Meta>${meta}</srv:Meta>${extra}${sources}</item>`;

const DAY = 86_400;

/** A video uploaded on a day, or with no date. */
export const video = (guid, day = null, tags = [], more = {}) => ({
  guid,
  published: day === null ? null : day * DAY,
  meta: { title: `Video ${guid}`, thumbnail: null, description: null, tags, related: [], references: [] },
  commentUrl: null,
  ratingUrl: null,
  viewsUrl: null,
  sources: [{ url: `https://h/stream/${guid}`, mime: 'video/mp4', dimensions: [1920, 1080] }],
  ...more,
});

export const feed = (videos, more = {}) => ({ title: 'Feed', link: '', description: '', image: null, access: 'public', related: [], videos, ...more });
