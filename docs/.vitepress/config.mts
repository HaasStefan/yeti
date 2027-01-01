import { defineConfig } from 'vitepress'
import { subcommands, yetiDark, yetiLight } from './docs_01_syntax.mts'

const site = 'https://haasstefan.github.io/yeti'
const summary =
  'Hermetic, fast and deterministic environments for coding agents. Your worktrees, builds and CI in one system.'

const primaryLinks = [
  { text: 'Getting started', link: '/getting-started' },
  { text: 'Command line', link: '/specs/cli' }
]

export default defineConfig({
  title: 'Yeti',
  description: summary,
  base: '/yeti/',
  srcExclude: ['**/AGENTS.md'],
  markdown: { theme: { light: yetiLight, dark: yetiDark }, languages: ['shellscript', subcommands] },
  head: [
    ['link', { rel: 'icon', type: 'image/png', sizes: '32x32', href: '/yeti/favicon-32.png' }],
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/yeti/favicon.svg' }],
    ['link', { rel: 'apple-touch-icon', href: '/yeti/apple-touch-icon.png' }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:title', content: 'Yeti' }],
    ['meta', { property: 'og:description', content: summary }],
    ['meta', { property: 'og:image', content: `${site}/brand/social-card.png` }],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }]
  ],
  themeConfig: {
    logo: {
      light: '/brand/yeti-logo-ink.svg',
      dark: '/brand/yeti-logo-snow.svg',
      alt: 'Yeti'
    },
    siteTitle: false,
    nav: primaryLinks,
    socialLinks: [{ icon: 'github', link: 'https://github.com/HaasStefan/yeti' }],
    search: {
      provider: 'local',
      options: {
        translations: {
          button: {
            buttonText: 'Search ',
            buttonAriaLabel: 'Search. K with Control or Command.'
          }
        }
      }
    },
    sidebar: [
      ...primaryLinks,
      { text: 'Roadmap', link: '/roadmap' },
      { text: 'Yeti Containers setup', link: '/containers' },
      { text: 'Yeti Task guide', link: '/task' },
      { text: 'Yeti CI guide', link: '/ci' },
      {
        text: 'Specifications',
        collapsed: true,
        items: [
          { text: 'Feature map', link: '/feature-map' },
          { text: 'NixOS test environment', link: '/specs/environment' },
          { text: 'Committed source', link: '/specs/source' },
          { text: 'Writable views', link: '/specs/overlay' },
          { text: 'Private Git state', link: '/specs/git' },
          { text: 'Daemon and recovery', link: '/specs/daemon' },
          { text: 'Large repository benchmarks', link: '/specs/storage' },
          { text: 'Yeti Containers', link: '/specs/containers' },
          { text: 'Yeti Task', link: '/specs/task' },
          { text: 'Task interface', link: '/specs/task-runtime' },
          { text: 'Task observation', link: '/specs/task-observation' },
          { text: 'Task insights', link: '/specs/task-insights' },
          { text: 'Cache and worktree pages', link: '/specs/task-project' },
          { text: 'Dashboard API', link: '/specs/task-api' },
          { text: 'Task build checks', link: '/specs/task-fixtures' },
          { text: 'Yeti CI', link: '/specs/ci' }
        ]
      },
      {
        text: 'Research',
        collapsed: true,
        items: [
          { text: 'Tracing with eBPF', link: '/specs/observation' },
          { text: 'Prebuilt outputs', link: '/specs/cache' }
        ]
      },
      { text: 'Brand', link: '/brand' }
    ]
  }
})
