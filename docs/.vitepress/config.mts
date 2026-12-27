import { defineConfig } from 'vitepress'

export default defineConfig({
  title: 'Yeti',
  description: 'Yeti documentation for private Git worktrees on NixOS.',
  base: '/yeti/',
  srcExclude: ['**/AGENTS.md'],
  head: [['link', { rel: 'icon', type: 'image/png', href: '/yeti/favicon.png' }]],
  themeConfig: {
    logo: { src: '/favicon.png', alt: '' },
    nav: [
      { text: 'Guides', link: '/learn/mounts', activeMatch: '^/learn/' },
      { text: 'Feature map', link: '/feature-map', activeMatch: '^/(feature-map|specs/)' }
    ],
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
      {
        text: 'Guides',
        items: [
          { text: 'Linux mounts', link: '/learn/mounts' },
          { text: 'OverlayFS worktrees', link: '/learn/overlayfs' },
          { text: 'Nix and NixOS', link: '/learn/nixos' },
          { text: 'eBPF', link: '/learn/ebpf' }
        ]
      },
      {
        text: 'Specifications',
        collapsed: true,
        items: [
          { text: 'Feature map', link: '/feature-map' },
          { text: 'Command line', link: '/specs/cli' },
          { text: 'NixOS test environment', link: '/specs/environment' },
          { text: 'Committed source', link: '/specs/source' },
          { text: 'Writable views', link: '/specs/overlay' },
          { text: 'Private Git state', link: '/specs/git' },
          { text: 'Daemon and recovery', link: '/specs/daemon' },
          { text: 'Large repository benchmarks', link: '/specs/storage' },
          { text: 'Build and release', link: '/specs/factory' },
          { text: 'Website style', link: '/specs/brand' }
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
