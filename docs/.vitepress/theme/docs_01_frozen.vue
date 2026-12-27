<script setup lang="ts">
import { withBase } from 'vitepress'

const alt = 'The number 404 frozen inside a block of ice.'
</script>

<template>
  <main class="frozen">
    <img
      v-for="theme in ['light', 'dark']"
      :key="theme"
      :class="theme"
      :src="withBase(`/frozen-404-${theme}.webp`)"
      :alt="alt"
      width="1800"
      height="1120"
      loading="lazy"
    />
    <div class="copy">
      <h1>Page not found</h1>
      <div>
        <p>The link is wrong, or the page has moved.</p>
        <p class="actions">
          <a class="primary" :href="withBase('/')">Go to the home page</a>
          <a :href="withBase('/getting-started')">Get started</a>
        </p>
      </div>
    </div>
  </main>
</template>

<style scoped>
.frozen {
  max-width: 1120px;
  margin: 0 auto;
  padding: 0 24px 72px;
  overflow-x: clip;
}

img {
  display: block;
  width: min(100%, 96vh);
  height: auto;
  margin: 0 auto;
}

.dark img.light,
html:not(.dark) img.dark {
  display: none;
}

.copy {
  display: grid;
  grid-template-columns: 5fr 7fr;
  gap: 16px 48px;
  align-items: start;
}

h1 {
  font-size: clamp(36px, 4.4vw, 56px);
  font-weight: 700;
  line-height: 1.02;
  letter-spacing: -0.035em;
  text-wrap: balance;
}

p {
  font-size: 18px;
  line-height: 1.5;
  color: var(--vp-c-text-2);
}

.actions {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  margin-top: 24px;
}

.actions a {
  padding: 12px 20px;
  font-size: 16px;
  font-weight: 600;
  line-height: 1.25;
  color: var(--vp-c-text-1);
  border: 1px solid var(--vp-c-border);
  border-radius: 10px;
}

.actions .primary {
  color: var(--vp-c-neutral-inverse);
  background: var(--vp-c-neutral);
  border-color: var(--vp-c-neutral);
}

.actions a:hover {
  color: var(--yeti-ink);
  background: var(--yeti-glacier);
  border-color: var(--yeti-glacier);
}

@media (max-width: 720px) {
  .copy {
    grid-template-columns: 1fr;
  }

  img {
    width: calc(100% + 72px);
    max-width: none;
    margin: 24px -36px 8px;
  }
}
</style>
