import { defineConfig } from 'vitepress'
import { subcommands, yetiDark, yetiLight } from './docs_01_syntax.mts'

const primaryLinks = [
  { text: 'Getting started', link: '/getting-started' },
  { text: 'Roadmap', link: '/roadmap' },
  { text: 'Command line', link: '/specs/cli' }
]

export default defineConfig({
  title: 'Yeti',
  description: 'Yeti documentation for private Git worktrees on NixOS.',
  base: '/yeti/',
  srcExclude: ['**/AGENTS.md'],
  markdown: { theme: { light: yetiLight, dark: yetiDark }, languages: ['shellscript', subcommands] },
  head: [['link', { rel: 'icon', type: 'image/png', href: '/yeti/yeti-icon.png' }]],
  themeConfig: {
    logo: { src: '/yeti.png', alt: '' },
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
      { text: 'Yeti Containers setup', link: '/containers' },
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
          { text: 'Task insights', link: '/specs/task-insights' }
        ]
      },
      {
        text: 'Research',
        collapsed: true,
        items: [
          { text: 'Tracing with eBPF', link: '/specs/observation' },
          { text: 'Prebuilt outputs', link: '/specs/cache' }
        ]
      }
    ]
  }
})
