// What a server renders. How the components behave in a browser isn't covered here.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement as h } from 'react';
import { renderToString } from 'react-dom/server';

import { FeedViewer, VideoPlayer } from '../dist/index.js';
import { feed, video } from './feeds.js';

const URL = 'https://h/cats.xml';
const render = (component, props) => renderToString(h(component, props));
const clip = video('a', 1, [], { meta: { title: '<b>Cats</b>', thumbnail: 'https://h/t', description: 'About <i>cats</i>', tags: [], related: [], references: [] } });
const cats = feed([clip, video('b')], { title: 'All cats', description: 'Only cats', image: 'https://h/i' });

test('a feed that was loaded on the server is there straight away', () => {
  const html = render(FeedViewer, { url: URL, initialFeed: cats, onSelect() {}, selectedId: 'b' });
  assert.equal(html.match(/<button/g).length, 2);
  assert.match(html, /&lt;b&gt;Cats&lt;\/b&gt;/);
  assert.match(html, /aria-current="true"[^>]*>(?:(?!<button).)*Video b/);
  assert.doesNotMatch(html, /About|All cats|Only cats|<video|Loading/);
});

test("a feed's text is only shown when asked for", () => {
  assert.match(render(FeedViewer, { url: URL, initialFeed: cats, showHeader: true }), /All cats/);
  assert.doesNotMatch(render(FeedViewer, { url: URL, initialFeed: cats, showHeader: true }), /Only cats/);
  const html = render(FeedViewer, { url: URL, initialFeed: cats, showHeader: true, showDescriptions: true });
  assert.match(html, /Only cats/);
  assert.match(html, /About &lt;i&gt;cats/);
});

test('cards are links, buttons or neither, depending on what they do', () => {
  assert.match(render(FeedViewer, { url: URL, initialFeed: cats, hrefFor: (v) => `/watch/${v.guid}` }), /<a[^>]*href="\/watch\/a"/);
  assert.doesNotMatch(render(FeedViewer, { url: URL, initialFeed: cats }), /<a|<button/);
});

test('shows a page of a long feed at a time', () => {
  const long = feed(Array.from({ length: 30 }, (_, i) => video(`v${i}`)));
  const html = render(FeedViewer, { url: URL, initialFeed: long, pageSize: 5 });
  assert.equal(html.match(/<li/g).length, 5);
  assert.match(html, /Show more/);
  assert.doesNotMatch(render(FeedViewer, { url: URL, initialFeed: long, pageSize: 30 }), /Show more/);
});

test('can show only some of a feed', () => {
  const html = render(FeedViewer, { url: URL, initialFeed: feed([video('a'), video('b'), video('c')]), filter: (v, i) => i > 0 && v.guid !== 'c' });
  assert.match(html, /Video b/);
  assert.doesNotMatch(html, /Video a|Video c|Show more/);
  assert.match(render(FeedViewer, { url: URL, initialFeed: cats, filter: () => false }), /No videos yet/);
});

test('everything can be replaced', () => {
  const html = render(FeedViewer, {
    url: URL, initialFeed: feed([clip], { access: 'teaser' }), className: 'mine', style: { color: 'red' }, classNames: { card: 'my-card', badge: 'my-badge' }, labels: { locked: 'Patrons' },
  });
  assert.match(html, /class="srv-feed mine" style="color:red"/);
  assert.match(html, /srv-card my-card/);
  assert.match(html, /srv-badge my-badge">Patrons/);
  const custom = render(FeedViewer, { url: URL, initialFeed: feed([clip], { access: 'teaser' }), onSelect() {}, renderCard: (v, { locked, selected }) => `${v.guid} ${locked} ${selected}` });
  assert.match(custom, /<button[^>]*>a true false<\/button>/);
  assert.match(render(FeedViewer, { url: URL, initialFeed: feed([]) }), /No videos yet/);
  assert.match(render(FeedViewer, { url: URL, initialFeed: feed([]), renderStatus: (s) => `custom ${s}` }), /custom empty/);
  assert.match(render(FeedViewer, { url: URL }), /Loading/);
});

test('a player has the video and small controls, and no text', () => {
  const html = render(VideoPlayer, { video: clip, feedUrl: URL });
  assert.match(html, /<video[^>]*controls=""/);
  assert.match(html, /poster="https:\/\/h\/t"/);
  assert.match(html, /aspect-ratio:1920 \/ 1080/);
  assert.match(html, /Copy srv link/);
  assert.doesNotMatch(html, /About|<h2|Download/);
});

test('each part of a player can be turned on or off', () => {
  const html = render(VideoPlayer, { video: clip, feedUrl: URL, allowDownload: true, showTitle: true, showDescription: true });
  assert.match(html, /href="https:\/\/h\/stream\/a\?download=1"/);
  assert.match(html, /<h2[^>]*>&lt;b&gt;Cats/);
  assert.match(html, /About &lt;i&gt;cats/);
  const bare = render(VideoPlayer, { video: clip, feedUrl: URL, showCopyLink: false, showCounts: false, showQuality: false });
  assert.doesNotMatch(bare, /srv-controls|<button/);
});

test("a video for members says so, and can't be downloaded", () => {
  const html = render(VideoPlayer, { video: clip, feedUrl: URL, access: 'teaser', allowDownload: true });
  assert.match(html, /For members/);
  assert.match(html, /<video[^>]*hidden/);
  assert.match(html, /Copy srv link/);
  assert.doesNotMatch(html, /download=1/);
  assert.match(render(VideoPlayer, { video: clip, feedUrl: URL, access: 'teaser', renderStatus: (s) => `custom ${s}` }), /custom members-only/);
});

test('links are followed once the page is running', () => {
  assert.match(render(VideoPlayer, { src: `${URL}#a` }), /Loading/);
  assert.match(render(VideoPlayer, { src: '/video/feeds/cats.xml#a' }), /Loading/);
  assert.match(render(VideoPlayer, { src: 'https://h/not-a-video' }), /couldn&#x27;t be loaded/);
});

test('nothing unsafe in a feed is put in a page', () => {
  const bad = video('a', 1, [], { meta: { ...clip.meta, thumbnail: 'javascript:alert(1)' }, sources: [{ url: 'javascript:alert(2)', mime: 'video/mp4', dimensions: null }] });
  for (const html of [render(FeedViewer, { url: URL, initialFeed: feed([bad], { image: 'javascript:alert(3)' }), showHeader: true }), render(VideoPlayer, { video: bad, feedUrl: URL, allowDownload: true })]) {
    assert.doesNotMatch(html, /javascript:/);
  }
});
