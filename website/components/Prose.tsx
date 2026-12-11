/** Text from srv's own docs, which was made into HTML when the site was built. */
export const Prose = ({ html }: { html: string }) => <div className="prose" dangerouslySetInnerHTML={{ __html: html }} />;
