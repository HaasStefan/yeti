---
layout: page
sidebar: false
title: Yeti
titleTemplate: Worktrees for coding agents
---

<script setup>
import { withBase } from 'vitepress'
import FileViews from './.vitepress/theme/FileViews.vue'
</script>

<main class="yeti">
<div class="intro">
<div>

<p class="eyebrow">Yeti · Design proposal</p>

# One source tree.<br><span>Private edits.</span>

Yeti is a design for coding agents on one NixOS machine.
The agents would share a read-only base made from one Git commit.
Each agent would have its own edits, branches and commits.

<div class="actions">

[Start with Linux mounts](./learn/mounts.md)
[View the feature map](./feature-map.md)

</div>
</div>
<div class="summit" aria-hidden="true">
  <svg viewBox="0 0 540 420" fill="none">
    <circle cx="274" cy="208" r="190" fill="var(--ice)" />
    <path d="M12 306 100 183 150 240 244 118 348 256 414 160 530 306Z" fill="var(--ridge)" />
    <path d="m65 232 35-49 39 45-25-10-12 16-10-23ZM364 233l50-73 55 69-41-25-10 24-13-28Z" fill="var(--snow)" />
    <path d="m0 326 85-56 93 30 158-23 76 8 74-27 54 68Z" fill="var(--ice)" />
    <path d="M0 326H540M39 340h56m318 0h88M73 355h387m-76 14h38m-299 0h47" stroke="var(--ridge)" stroke-width="2" />
    <path d="M96 95v28m-14-14h28m327-21v40m-20-20h40m-73-81v18m-9-9h18M52 172v12m-6-6h12m423-19v14m-7-7h14" stroke="var(--vp-c-brand-1)" stroke-width="3" stroke-linecap="round" />
  </svg>
  <img :src="withBase('/yeti.png')" width="1254" height="1254" alt="" fetchpriority="high">
</div>
</div>

<FileViews />

<section class="guides">

## Learn the basics

1. [Linux mounts](./learn/mounts.md) See how a directory can show a different set of files.
2. [OverlayFS](./learn/overlayfs.md) Follow a file from the shared base to a private copy.
3. [Nix and NixOS](./learn/nixos.md) Compare a package manager with an operating system.
4. [eBPF](./learn/ebpf.md) Learn what the kernel can report about a process.

</section>
<section class="design">

## Read the design

Yeti is not available to install. The proposed Rust command-line tool and daemon
would manage OverlayFS worktrees. The Git repositories would share only
immutable objects. Use the [feature map](./feature-map.md) to find each
specification. Follow the [design discussions on GitHub](https://github.com/HaasStefan/yeti/issues).

</section>
</main>
