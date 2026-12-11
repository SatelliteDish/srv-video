/** Every page of the docs, in order. The build fails if one is missing, or isn't there any more. */
export const DOCS: { title: string; pages: string[] }[] = [
  { title: 'Start here', pages: ['README', 'concepts', 'installing', 'accounts', 'other-devices'] },
  { title: 'Watching', pages: ['watching/in-the-app', 'watching/on-your-phone', 'watching/on-the-command-line'] },
  {
    title: 'Hosting',
    pages: [
      'choosing-a-setup', 'hosting/getting-started', 'hosting/hosting-in-the-app', 'hosting/srv-host-commands', 'hosting/docker',
      'hosting/https', 'hosting/running-as-a-service', 'hosting/access', 'hosting/video-conversion', 'hosting/configuration',
    ],
  },
  { title: 'Looking after it', pages: ['upgrading', 'troubleshooting'] },
];

/** The pages of the format, which are all shown on one, in order. `id` is what their anchors start with. */
export const SPEC: { file: string; id: string; label: string; title?: string }[] = [
  { file: 'README', id: 'overview', label: 'Introduction', title: 'Overview' },
  { file: 'Feeds', id: 'feeds', label: 'Layer 1' },
  { file: 'AccountsAndAccess', id: 'accounts', label: 'Layer 2' },
  { file: 'Interaction', id: 'interaction', label: 'Layer 3' },
  { file: 'Management', id: 'management', label: 'Layer 4' },
  { file: 'OpenIssues', id: 'open-issues', label: 'Draft' },
];

export const docUrl = (page: string): string => (page === 'README' ? '/docs' : `/docs/${page}`);
