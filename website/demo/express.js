// Added by srv-video.org, where there's no Express behind this page. The rest of it is as it is in the
// example. Its feed comes from a srv host somewhere else, and its notes are only kept in this page.
{
  const fetchReally = window.fetch;
  const videos = fetchReally('/site.json').then((r) => (r.ok ? r.json() : {})).catch(() => ({})).then((s) => s.videos ?? 'https://videos.srv-video.org');
  const notes = [];
  const json = (value) => Promise.resolve(new Response(JSON.stringify(value), { headers: { 'content-type': 'application/json' } }));
  window.fetch = async (url, init) => {
    if (url === '/api/notes') {
      if (init?.method === 'POST') notes.unshift({ text: String(JSON.parse(init.body).text).slice(0, 280) });
      return json(notes);
    }
    if (String(url).startsWith('/video/')) return fetchReally((await videos) + url.slice('/video'.length), init);
    return fetchReally(url, init);
  };
}
