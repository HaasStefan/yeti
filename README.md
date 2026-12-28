<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/public/brand/yeti-logo-snow.svg">
    <img src="docs/public/brand/yeti-logo-ink.svg" height="72" alt="Yeti">
  </picture>
</h1>

**Your agents deserve a better engineering system.**

Yeti is an opinionated engineering system for coding agents and the
software factory. It has four parts:

| Part | What it does | State |
| --- | --- | --- |
| [Worktrees](docs/specs/cli.md) | Gives each agent a private Git worktree. All worktrees share one read-only copy of the source. | Runs on NixOS |
| [Containers](docs/containers.md) | Runs each repository in its own NixOS virtual machine. | Runs on Linux, macOS and Windows |
| [Task](docs/task.md) | Runs tasks in the guest and reuses results across worktrees. | [Merged in #44](https://github.com/HaasStefan/yeti/pull/44) |
| [CI](docs/ci.md) | Runs the Task graph on one or more guests with an optional remote cache. | [Guest checks passed at `56c5645`](docs/specs/ci.md#guest-results) |

[Get started on NixOS](docs/getting-started.md) to build the Rust client
and service from source, make a commit and keep your work.
On Linux, macOS or Windows, use [Yeti Containers](docs/containers.md)
to run the service in a NixOS virtual machine.

[Documentation](https://haasstefan.github.io/yeti/) ·
[Command line](docs/specs/cli.md) ·
[Roadmap](docs/roadmap.md)

## How worktrees share files

Git normally checks out a separate set of files for each linked worktree.
Yeti uses [OverlayFS](docs/specs/overlay.md) to share a read-only copy of
the commit. When an agent edits a file, Linux copies it into that worktree.

<p align="center">
  <img src="docs/learn/worktrees.svg" width="480" alt="Agent A changes port to 81 and still sees notes. Agent B deletes notes and still sees port 80. Neither change affects the base.">
</p>

Even a one-byte edit can copy a whole file. See the
[measured disk use](docs/specs/storage.md#measured-disk-use) for 1, 2 and
16 workspaces compared with Git worktrees.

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
