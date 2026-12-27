<script setup lang="ts">
import { ref } from 'vue'

const actions = {
  Read: {
    value: 'port = 80',
    result: 'Agent A reads the file from the base. OverlayFS does not make a copy.'
  },
  Edit: {
    value: 'port = 81',
    result: 'OverlayFS makes a private copy for agent A. Only agent A sees the new port.'
  },
  Delete: {
    value: 'File not found',
    result: 'A marker hides the file from agent A. Agent B can still read it.'
  }
}
const selected = ref<keyof typeof actions>('Edit')
</script>

<template>
  <section class="example">
    <div>
      <p class="eyebrow">OverlayFS example</p>
      <h2>One file, two views</h2>
      <p>Choose what agent A does with <code>config.toml</code>.</p>
      <div class="switches" role="group" aria-label="File action for agent A">
        <button
          v-for="(_, action) in actions"
          :key="action"
          type="button"
          :aria-pressed="selected === action"
          @click="selected = action"
        >{{ action }}</button>
      </div>
      <p role="status">{{ actions[selected].result }}</p>
    </div>
    <dl class="views">
      <div class="base">
        <dt>Read-only base</dt>
        <dd>{{ actions.Read.value }}</dd>
      </div>
      <div class="private">
        <dt>Agent A</dt>
        <dd>{{ actions[selected].value }}</dd>
      </div>
      <div>
        <dt>Agent B</dt>
        <dd>{{ actions.Read.value }}</dd>
      </div>
    </dl>
  </section>
</template>
