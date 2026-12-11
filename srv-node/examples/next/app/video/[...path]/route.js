// Everything srv serves, under /video: feeds, video, and the API its apps use.
import { srv } from '../../../lib/srv';

export const dynamic = 'force-dynamic';

const handle = (request) => srv().fetch(request);

// OPTIONS is for other sites showing these videos.
export { handle as GET, handle as HEAD, handle as POST, handle as PUT, handle as DELETE, handle as OPTIONS };
