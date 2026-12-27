---
pageClass: brand
prev: false
next: false
---

# Brand

The Yeti mark is a letter Y. It is also a Git fork: one shared trunk
and two private branches. The cuts below each arm are shaggy fur.

<a href="/yeti/brand/yeti-brand.zip" download>Download the brand kit (ZIP)</a>

## Logo

Use the logo when there is room to read the name. The mark replaces the
letter Y, so do not put the mark next to the logo.

<div class="tiles">
<figure><div class="tile snow"><img src="/brand/yeti-logo-ink.svg" width="210" alt="Yeti logo in Ink"></div><figcaption><a href="/yeti/brand/yeti-logo-ink.svg" download>Logo, Ink</a></figcaption></figure>
<figure><div class="tile ink"><img src="/brand/yeti-logo-snow.svg" width="210" alt="Yeti logo in Snow"></div><figcaption><a href="/yeti/brand/yeti-logo-snow.svg" download>Logo, Snow</a></figcaption></figure>
<figure><div class="tile snow"><img src="/brand/yeti-mark-ink.svg" width="150" alt="Yeti mark in Ink"></div><figcaption><a href="/yeti/brand/yeti-mark-ink.svg" download>Mark, Ink</a></figcaption></figure>
<figure><div class="tile ink"><img src="/brand/yeti-mark-snow.svg" width="150" alt="Yeti mark in Snow"></div><figcaption><a href="/yeti/brand/yeti-mark-snow.svg" download>Mark, Snow</a></figcaption></figure>
</div>

### Small sizes

Below 32 px, use the small mark. It has one deep cut on each side, not two.

<div class="sizes">
<img class="light-only" src="/brand/yeti-mark-small-ink.svg" width="16" alt="Small mark at 16 px"><img class="dark-only" src="/brand/yeti-mark-small-snow.svg" width="16" alt="Small mark at 16 px">
<img class="light-only" src="/brand/yeti-mark-small-ink.svg" width="24" alt="Small mark at 24 px"><img class="dark-only" src="/brand/yeti-mark-small-snow.svg" width="24" alt="Small mark at 24 px">
<img class="light-only" src="/brand/yeti-mark-ink.svg" width="48" alt="Full mark at 48 px"><img class="dark-only" src="/brand/yeti-mark-snow.svg" width="48" alt="Full mark at 48 px">
<img class="light-only" src="/brand/yeti-mark-ink.svg" width="96" alt="Full mark at 96 px"><img class="dark-only" src="/brand/yeti-mark-snow.svg" width="96" alt="Full mark at 96 px">
</div>

### App icons

<div class="icons">
<a href="/yeti/brand/yeti-icon-ink.svg" download><img src="/brand/yeti-icon-ink.svg" width="112" alt="App icon, Ink"></a>
<a href="/yeti/brand/yeti-icon-snow.svg" download><img src="/brand/yeti-icon-snow.svg" width="112" alt="App icon, Snow"></a>
<a href="/yeti/brand/yeti-icon-glacier.svg" download><img src="/brand/yeti-icon-glacier.svg" width="112" alt="App icon, Glacier"></a>
</div>

### Rules

- Keep clear space around the logo. Use at least the width of the trunk.
- Set the logo at least 20 px high.
- Use Ink on Snow or Glacier. Use Snow on Ink.
- Do not add a face, outline, shadow or gradient. Do not rotate or stretch it.
- Write the name as Yeti in text and as `yeti` for the command.

## Voice

Say what a part does for an engineer. Use short sentences. The home page
describes the complete system. On all other pages, say if a part runs
today and do not present a planned part as available.

> Your agents deserve a better engineering system

Use this line as the headline. Use this line below it:

> Hermetic, fast and deterministic environments for the agentic era.

## Color

Use Ink and Snow for most of each page. Use Glacier for one important
surface, for example the page footer or social card. Glacier is too light
for text on Snow. Use Deep glacier there.

In the [Task dashboard](specs/task-insights.md#filters-and-colors),
use the same color for each declared task kind across views and runs.
Use a neutral accent for a missing kind and solid very light gray for
cache replay. Keep failures and retries identifiable without color.

<div class="swatches">
<div style="background: #101010; color: #fff"><strong>Ink</strong><code>#101010</code></div>
<div style="background: #ffffff; color: #101010"><strong>Snow</strong><code>#FFFFFF</code></div>
<div style="background: #91d5ff; color: #101010"><strong>Glacier</strong><code>#91D5FF</code></div>
<div style="background: #005f99; color: #fff"><strong>Deep glacier</strong><code>#005F99</code></div>
</div>

## Type

<p class="specimen">Host Grotesk</p>

Use Host Grotesk for headings, text and controls. Set large headings in
bold with -3.5% letter spacing.

<p class="specimen mono">Commit Mono</p>

Use Commit Mono for code, commands, paths and values. Both fonts use the
[SIL Open Font License](https://openfontlicense.org/).

## Syntax highlighting

`yeti-light` and `yeti-dark` use the same color for the same role. Each
color has a contrast ratio of at least 4.5:1 with the code background.

| Role | Name | Light | Dark |
| --- | --- | --- | --- |
| Commands, functions and keys | Glacier | <i style="--c: #005f99"></i>`#005F99` | <i style="--c: #91d5ff"></i>`#91D5FF` |
| Subcommands, flags and constants | Azure | <i style="--c: #1257d6"></i>`#1257D6` | <i style="--c: #5cb0ff"></i>`#5CB0FF` |
| Strings | Melt | <i style="--c: #00696f"></i>`#00696F` | <i style="--c: #8fe6e4"></i>`#8FE6E4` |
| Keywords and variables | Dusk | <i style="--c: #4a43c9"></i>`#4A43C9` | <i style="--c: #a9b8ff"></i>`#A9B8FF` |
| Types | Frost | <i style="--c: #1f5673"></i>`#1F5673` | <i style="--c: #c5e8fb"></i>`#C5E8FB` |
| Punctuation | Steel | <i style="--c: #4c6475"></i>`#4C6475` | <i style="--c: #86a2b5"></i>`#86A2B5` |
| Comments | Mist | <i style="--c: #566b7a"></i>`#566B7A` | <i style="--c: #7890a1"></i>`#7890A1` |
| Errors | Flare | <i style="--c: #b3264a"></i>`#B3264A` | <i style="--c: #ff9db0"></i>`#FF9DB0` |

::: code-group

```sh [Shell]
# Keep a copy of the work
fix=$(yeti inspect fix | jq -er '.data.path')
git -C "$fix" --no-pager log -1 --oneline
yeti remove fix --retain
```

```nix [Nix]
{ pkgs, ... }: {
  # Let Alice use the demo repository
  services.yeti = {
    enable = true;
    repositories.demo = {
      path = "/var/lib/repos/demo";
      uids = [ 1001 ];
    };
  };
}
```

```json [JSON]
{
  "ok": true,
  "data": { "name": "fix", "retained_path": null }
}
```

```rust [Rust]
// Accept a full SHA-1 or SHA-256 commit ID
pub fn valid_commit(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}
```

:::

## Social card

<img class="card" src="/brand/social-card.png" width="1280" height="640" alt="Yeti. Your agents deserve a better engineering system.">

<style src="./.vitepress/theme/docs_01_kit.css"></style>
