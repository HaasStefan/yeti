# Yeti

<img align="right" src="docs/public/yeti.png" width="128" alt="Yeti, a smiling white mascot with shaggy fur">

Yeti is for coding agents working on the same Git repository on NixOS.
Each agent would have its own worktree without a full copy of the files.

Only the command-line client is available. The service is in development.

[Documentation](https://haasstefan.github.io/yeti/) ·
[Command line](docs/specs/cli.md) ·
[Feature map](docs/feature-map.md)

## How worktrees share files

Git normally checks out a separate set of files for each linked worktree.
With [OverlayFS](docs/learn/overlayfs.md), an agent could read a file
from the shared base and get a private copy when it opens the file for writing.

<p align="center">
  <img src="docs/learn/worktrees.svg" width="480" alt="Agent A changes port to 81 and still sees notes. Agent B deletes notes and still sees port 80. Neither change affects the base.">
</p>

Even a one-byte edit can copy a whole file. The [benchmark plan](docs/specs/storage.md)
describes how to compare disk use with Git worktrees.

## Run the documentation locally

Use Node.js 22 with Corepack. Start in the repository root. Corepack uses
the pnpm version in [docs/package.json](docs/package.json).

```sh
cd docs
corepack pnpm install --frozen-lockfile
corepack pnpm dev
```

Open the `/yeti/` URL that VitePress prints. Press Ctrl+C to stop the
server. To build and preview the static site, run these commands in `docs`:

```sh
corepack pnpm build
corepack pnpm preview
```

[Contributing](CONTRIBUTING.md) · [MIT license](LICENSE)
