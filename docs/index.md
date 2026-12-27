---
layout: page
title: Your agents deserve a better engineering system
pageClass: yeti-home
sidebar: false
---

<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'

const belief =
  'Agents should not write code in one environment and have it checked in another. Yeti brings the development environment, the build and CI into one opinionated system, made for your software factory.'.split(' ')
const home = ref<HTMLElement>()
let stop: (() => void) | undefined
let gone = false

onMounted(async () => {
  const { start } = await import('./.vitepress/theme/docs_01_stage')
  if (!gone && home.value) stop = start(home.value)
})

onUnmounted(() => {
  gone = true
  stop?.()
})
</script>

<div ref="home" class="home">
<section class="hero">
<div class="scene" aria-hidden="true">
<canvas></canvas>
<svg class="fallback" viewBox="-232 -216 464 432"><path d="M-7.6 -63.9A9 9 0 0 0 7.6 -63.9L97 -204.1A17 17 0 0 1 111.3 -212L204.6 -212A17 17 0 0 1 220.8 -189.8L187.6 -87.2A8 8 0 0 1 174.9 -83.5L160 -95.8A8 8 0 0 0 147.1 -91.4L121 21.2A8 8 0 0 1 108 25.5L91.2 11.2A8 8 0 0 0 78 17.3L78 195A17 17 0 0 1 61 212L0 212L-61 212A17 17 0 0 1 -78 195L-78 17.3A8 8 0 0 0 -91.2 11.2L-108 25.5A8 8 0 0 1 -121 21.2L-147.1 -91.4A8 8 0 0 0 -160 -95.8L-174.9 -83.5A8 8 0 0 1 -187.6 -87.2L-220.8 -189.8A17 17 0 0 1 -204.6 -212L-111.3 -212A17 17 0 0 1 -97 -204.1Z"/></svg>
</div>
<div class="copy">

# <span class="row"><span>Your agents</span></span> <span class="row"><span>deserve a better</span></span> <span class="row"><span>engineering</span></span> <span class="row"><span>system</span></span> {#top}

Hermetic, fast and deterministic environments for the agentic era. Worktrees and Containers run today. Task and CI come next.

<div class="actions">

[Get started](./getting-started.md){.primary}
[Roadmap](./roadmap.md)

</div>
</div>
</section>

<section class="belief">
<p class="scrub" :style="{ '--n': belief.length }"><template v-for="(word, i) in belief" :key="i"><span :style="{ '--i': i }">{{ word }}</span>{{ ' ' }}</template></p>
</section>

<section class="parts">

## Four parts, one system

<ol>
<li><h3>Worktrees</h3><div>

<p class="status ready">Runs on NixOS today</p>

Git worktrees make your disk run out of space. Yeti worktrees work under pressure, especially in large repositories.

Every agent gets a private worktree. They all share one read-only copy of the source.

[See the commands](./specs/cli.md)

</div></li>
<li><h3>Containers</h3><div>

<p class="status ready">Runs on Linux, macOS and Windows</p>

“Works on my machine” used to be a joke. With Yeti Containers, it is proof.

Each repository gets its own NixOS virtual machine, built from pinned inputs. The same checks pass on all three systems. Hardware acceleration on Windows is not tested yet.

[Set up a container](./containers.md)

</div></li>
<li><h3>Task</h3><div>

<p class="status">Designed. Comes next</p>

You already built your project locally. Why build it again in CI?

Yeti Task will watch what each task reads and reuse the result until one of those files changes. You will not list input files.

[Read the design](./specs/task.md)

</div></li>
<li><h3>CI</h3><div>

<p class="status">Planned after Task</p>

Yeti Task and Yeti CI let you skip CI.

CI will share its cache with your local builds. Only tasks without a valid result will run, spread across many workers.

[Read the design](./specs/task.md#distributed-execution)

</div></li>
</ol>
</section>

<section class="disk">
<div>

## <span>88%</span> less disk space with 16 worktrees

Git needs 3.3 GiB of extra space for 16 worktrees. Yeti needs 0.4 GiB, because Linux copies a file only when an agent changes it. That saves 2.9 GiB.

A single worktree uses slightly more disk with Yeti. These are medians of three trials on a repository with 50,003 synthetic files.

[Compare storage and timing](./specs/storage.md#measured-disk-use)

</div>
<figure>
<figcaption>Extra disk space after a build, in MiB</figcaption>
<ul>
<li><p>1 worktree</p>
<div class="git"><span>Git</span><div><i style="--mib:209.6"></i></div><span>209.6</span></div>
<div class="yeti"><span>Yeti</span><div><i style="--mib:222.5"></i></div><span>222.5</span></div></li>
<li><p>2 worktrees</p>
<div class="git"><span>Git</span><div><i style="--mib:419.3"></i></div><span>419.3</span></div>
<div class="yeti"><span>Yeti</span><div><i style="--mib:234.9"></i></div><span>234.9</span></div></li>
<li><p>16 worktrees</p>
<div class="git"><span>Git</span><div><i style="--mib:3354.3"></i></div><span>3,354.3</span></div>
<div class="yeti"><span>Yeti</span><div><i style="--mib:408.6"></i><b>88% less</b></div><span>408.6</span></div></li>
</ul>
</figure>
</section>

<section class="session">

## Built for agents to operate

<div class="step">
<div>

### Every answer is one line of JSON

An agent reads the reply and the exit code. There are no prompts to answer.

[See all commands and exit codes](./specs/cli.md)

</div>
<div class="vp-doc">

```sh
# This worktree has no edits
yeti remove check
```

```json
{"ok":true,"data":{"name":"check","retained_path":null}}
```

</div>
</div>
<div class="step">
<div>

### A refusal says what to do next

Yeti does not remove a worktree if work could be lost. The reply names the command that keeps it.

[See how this is tested](./specs/verification.md)

</div>
<div class="vp-doc">

```sh
# This one has unsaved edits
yeti remove fix
```

```json
{"ok":false,"error":"needs_retention","message":"Save the changes with yeti remove fix --retain."}
```

</div>
</div>
</section>

<section class="opinions">
<div>

## Yeti has opinions

We build Yeti the same way. One command runs every check, on your machine and in GitHub Actions.

[See the software factory](./specs/factory.md)

</div>
<ul>
<li>

### The task graph is the heart of the build system

The graph will be the only source of truth for what runs and what must run first. You will [write it in TypeScript](./specs/task.md#task-graph).

</li>
<li>

### Missing dependencies fail the build

If a task reads a file that another task writes, the graph must say so. If it does not, Yeti Task will stop and [name both tasks](./specs/task.md#file-observation).

</li>
<li>

### If it works on a dev machine, it also works in CI

Agents, developers and CI should build in the same pinned NixOS system. [Yeti Containers](./containers.md) give you that system today, as a virtual machine and not a Docker container. Yeti CI will use it too.

</li>
<li>

### Never run the same build twice

If no input changed, the result already exists. Yeti Task will [reuse it](./specs/task.md#local-cache) in your other worktrees. Yeti CI will share it between machines.

</li>
</ul>
</section>

<footer class="foot">
<div class="start">

## Start with Worktrees

Build Yeti from source on NixOS. On Linux, macOS or Windows, [run it in a virtual machine](./containers.md).

<div class="actions">

[Get started](./getting-started.md){.primary}
[View on GitHub](https://github.com/HaasStefan/yeti)

</div>
</div>
<nav aria-label="Footer">

[Command line](./specs/cli.md)
[Roadmap](./roadmap.md)
[Feature map](./feature-map.md)
[Benchmarks](./specs/storage.md)
[Brand](./brand.md)
[MIT license](https://github.com/HaasStefan/yeti/blob/main/LICENSE)

</nav>
<svg class="wordmark" viewBox="-228 -216 1096 436" fill="currentColor" aria-hidden="true"><g style="--i:0"><path d="M-4.9 -47A6 6 0 0 0 4.9 -47L118 -207.8A10 10 0 0 1 126.2 -212L214.2 -212A10 10 0 0 1 223.7 -198.9L185.9 -82.9A6 6 0 0 1 176.1 -80.4L161.1 -94.4A6 6 0 0 0 151.5 -92.5L95.4 28.7A6 6 0 0 1 86 30.7L68 14.8A6 6 0 0 0 58 19.3L58 202A10 10 0 0 1 48 212L0 212L-48 212A10 10 0 0 1 -58 202L-58 19.3A6 6 0 0 0 -68 14.8L-86 30.7A6 6 0 0 1 -95.4 28.7L-151.5 -92.5A6 6 0 0 0 -161.1 -94.4L-176.1 -80.4A6 6 0 0 1 -185.9 -82.9L-223.7 -198.9A10 10 0 0 1 -214.2 -212L-126.2 -212A10 10 0 0 1 -118 -207.8Z"/></g><g style="--i:1"><path transform="translate(200 212) scale(0.6057)" d="M281 12Q205 12 147 -20.5Q89 -53 56 -110.5Q23 -168 23 -244Q23 -321 55.5 -381Q88 -441 146 -474.5Q204 -508 281 -508Q355 -508 411 -476Q467 -444 498.5 -389Q530 -334 530 -264Q530 -254 530 -242Q530 -235.4 529.4 -228.5Q528 -217 516.7 -217L132 -217Q117 -217 117 -232L117 -282Q117 -297 132 -297L383 -297Q399 -297 396.9 -313.9Q390 -350.3 363 -374Q330 -403 282 -403Q246 -403 216 -387Q186 -371 168.5 -339.5Q151 -308 151 -259L151 -231Q151 -189 168 -158Q185 -127 214 -110.5Q243 -94 280 -94Q318 -94 344 -111Q366 -125.4 379.5 -147.7Q384 -156 393.3 -156L495.9 -156Q516 -156 509.5 -137.1Q495.3 -101.1 469.5 -70.5Q437 -32 389 -10Q341 12 281 12Z"/></g><g style="--i:2"><path transform="translate(200 212) scale(0.6057)" d="M804 0Q754 0 719.5 -11.5Q685 -23 668 -56.5Q651 -90 651 -153L651 -372Q651 -387 636 -387L581 -387Q566 -387 566 -402L566 -481Q566 -496 581 -496L636 -496Q651 -496 651 -511L651 -614Q651 -629 666 -629L766 -629Q781 -629 781 -614L781 -511Q781 -496 796 -496L891 -496Q906 -496 906 -481L906 -402Q906 -387 891 -387L796 -387Q781 -387 781 -372L781 -169Q781 -144 786 -131.5Q791 -119 805 -115Q819 -111 843 -111L888 -111Q903 -111 903 -96L903 -15Q903 0 888 0L804 0Z"/></g><g style="--i:3"><path transform="translate(200 212) scale(0.6057)" d="M973 -15L973 -481Q973 -496 988 -496L1088 -496Q1103 -496 1103 -481L1103 -15Q1103 0 1088 0L988 0Q973 0 973 -15ZM976 -593L976 -689Q976 -704 991 -704L1087 -704Q1102 -704 1102 -689L1102 -593Q1102 -578 1087 -578L991 -578Q976 -578 976 -593Z"/></g></svg>
</footer>
</div>

<style src="./.vitepress/theme/docs_01_index.css"></style>
