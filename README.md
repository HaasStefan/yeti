# Yeti

<img align="right" src="docs/public/yeti.png" width="128" alt="Yeti, a smiling white mascot with shaggy fur">

Yeti is a design for coding agents that edit the same project on one NixOS
machine. **There is no software to install yet.**

[Documentation](https://haasstefan.github.io/yeti/) ·
[Start with Linux mounts](docs/learn/mounts.md) ·
[Feature map and specifications](docs/feature-map.md)

## One source tree, private edits

Git linked worktrees already share Git objects. Git still checks out a
separate set of files for each worktree.

The proposed Rust daemon would seal a read-only copy of the files from one
Git commit. Linux OverlayFS would give each agent a writable view of that
base. Each agent would have private edits, branches and commits. The Git
repositories would share only immutable objects.

<p align="center">
  <img src="docs/learn/worktrees.svg" width="480" alt="Agent A changes port to 81 and still sees notes. Agent B deletes notes and still sees port 80. Neither change affects the base.">
</p>

[OverlayFS](docs/learn/overlayfs.md) can copy a whole file for a one-byte
edit. We plan to [measure disk use](docs/specs/storage.md) before we claim
savings.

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
