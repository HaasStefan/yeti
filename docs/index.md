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

<h1>One source tree.<br><span>Private edits.</span></h1>

Yeti is a design for coding agents on one NixOS machine.
The agents would share a read-only base made from one Git commit.
Each agent would have its own edits, branches and commits.

<div class="actions">

[Start with Linux mounts](./learn/mounts.md)
[View the feature map](./feature-map.md)

</div>
</div>
<img class="mascot" :src="withBase('/yeti.png')" width="1254" height="1254" alt="" fetchpriority="high">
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
