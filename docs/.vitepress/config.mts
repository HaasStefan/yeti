import { defineConfig } from 'vitepress'

export default defineConfig({
  title: 'Yeti',
  description: 'A design for private coding agent worktrees on NixOS with Linux OverlayFS.',
  base: '/yeti/',
  srcExclude: ['**/AGENTS.md'],
  head: [['link', { rel: 'icon', type: 'image/png', href: '/yeti/favicon.png' }]],
  themeConfig: {
    logo: { src: '/favicon.png', alt: '' },
    nav: [
      { text: 'Learn', link: '/learn/mounts', activeMatch: '^/learn/' },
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
        text: 'Learn',
        items: [
          { text: 'Linux mounts', link: '/learn/mounts' },
          { text: 'OverlayFS', link: '/learn/overlayfs' },
          { text: 'Nix and NixOS', link: '/learn/nixos' },
          { text: 'eBPF', link: '/learn/ebpf' }
        ]
      },
      {
        text: 'Design',
        items: [
          { text: 'Feature map', link: '/feature-map' },
          { text: 'Software factory', link: '/specs/factory' },
          { text: 'Website brand', link: '/specs/brand' },
          { text: 'NixOS machine', link: '/specs/environment' },
          { text: 'Committed source', link: '/specs/source' },
          { text: 'Writable views', link: '/specs/overlay' },
          { text: 'Private Git state', link: '/specs/git' },
          { text: 'Daemon and recovery', link: '/specs/daemon' },
          { text: 'Command line', link: '/specs/cli' },
          { text: 'Large repository benchmarks', link: '/specs/storage' }
        ]
      },
      {
        text: 'Research',
        items: [
          { text: 'Optional eBPF observation', link: '/specs/observation' },
          { text: 'Prebuilt outputs', link: '/specs/cache' }
        ]
      }
    ]
  }
})
