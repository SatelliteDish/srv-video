// The site's banner: a few rows of Rule 30, from where it's wide enough to fill the page, which is also one of its videos. Each cell is on if
// exactly one of the cell above-left, or the pair above and above-right, is.
const FIRST = 90;
const ROWS = 28;
const WIDTH = 160;

function cells() {
  const margin = FIRST + ROWS;
  let row = Array.from({ length: WIDTH + margin * 2 }, (_, x) => x === WIDTH / 2 + margin);
  let path = '';
  for (let y = -FIRST; y < ROWS; y++) {
    if (y >= 0) row.slice(margin, margin + WIDTH).forEach((on, x) => { if (on) path += `M${x} ${y}h1v1h-1z`; });
    row = row.map((on, x) => Boolean(row[x - 1]) !== (on || Boolean(row[x + 1])));
  }
  return path;
}

const PATH = cells();

export function Rule30() {
  return (
    <svg viewBox={`0 0 ${WIDTH} ${ROWS}`} preserveAspectRatio="xMidYMin slice" shapeRendering="crispEdges" aria-hidden="true">
      <path d={PATH} fill="currentColor" />
    </svg>
  );
}
