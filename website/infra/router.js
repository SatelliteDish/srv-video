// Finds the file for an address. This runs in CloudFront, as a CloudFront Function, and scripts/preview.ts
// runs the same code locally. It can only use what cloudfront-js-2.0 has.
function handler(event) {
  var request = event.request;
  var uri = request.uri;
  var host = request.headers.host.value;

  var moved = function (location) {
    return { statusCode: 301, statusDescription: 'Moved Permanently', headers: { location: { value: location } } };
  };
  if (host.startsWith('www.')) return moved('https://' + host.slice(4) + uri);
  if (uri === '/') return Object.assign(request, { uri: '/index.html' });
  // The whole address, as one starting with // would be to another site.
  if (uri.endsWith('/')) return moved('https://' + host + uri.replace(/\/+$/, ''));
  // Pages are files ending in .html, with addresses that don't. The 1.0 in the namespace isn't a kind of
  // file, as those start with a letter.
  if (!/\.[a-z][a-z0-9]*$/i.test(uri)) request.uri = uri + '.html';
  return request;
}
