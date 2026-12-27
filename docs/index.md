---
title: Yeti Worktrees
titleTemplate: Documentation
sidebar: false
aside: false
prev: false
next: false
---

<div class="yeti-index">

<h1><img src="/yeti.png" width="72" height="72" alt="">Yeti Worktrees</h1>

Yeti gives each coding agent a private Git worktree on NixOS.
Agents share one copy of the source, not their edits or commits.

- [**Getting started** <span>Build Yeti from source on NixOS</span>](./getting-started.md)
- [**Yeti Containers** <span>Run worktrees in a virtual machine (in progress)</span>](./containers.md)
- [**Command line** <span>Arguments, JSON replies and exit codes</span>](./specs/cli.md)
- [**Roadmap** <span>Current work and proposals</span>](./roadmap.md)

With the service running and access to `demo`, create a workspace from `main`:

```sh
yeti create demo main fix
yeti inspect fix
```

The JSON reply gives the directory for `fix` in `data.path`.

</div>

<style scoped>
.yeti-index h1 {
  display: flex;
  align-items: center;
  gap: 0.75rem;
}

.yeti-index .language-sh button.copy {
  opacity: 1;
}

.yeti-index .lang {
  display: none;
}

.yeti-index ul {
  padding: 0;
  margin: 1.75rem 0;
  list-style: none;
  border-top: 1px solid var(--vp-c-divider);
}

.yeti-index li {
  margin: 0;
  border-bottom: 1px solid var(--vp-c-divider);
}

.yeti-index li a {
  display: grid;
  grid-template-columns: 9rem 1fr auto;
  align-items: center;
  gap: 0.75rem;
  padding: 0.875rem 0;
  text-decoration: none;
}

.yeti-index li a::after {
  content: '→';
}

.yeti-index li span {
  font-size: 0.9375rem;
  line-height: 1.5;
  color: var(--vp-c-text-2);
  font-weight: 400;
}

.yeti-index li a:hover strong {
  text-decoration: underline;
  text-underline-offset: 4px;
}

@media (max-width: 640px) {
  .yeti-index h1 {
    font-size: 1.5rem;
  }

  .yeti-index h1 img {
    width: 3.5rem;
    height: auto;
  }

  .yeti-index ul {
    margin: 1.25rem 0;
  }

  .yeti-index li a {
    grid-template-columns: 1fr auto;
    gap: 0.125rem 1rem;
    padding: 0.75rem 0;
  }

  .yeti-index li a::after {
    grid-area: 1 / 2 / 3;
  }
}
</style>
