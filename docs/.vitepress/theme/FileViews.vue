<script setup lang="ts">
import { ref } from 'vue'

const actions = {
  Read: { value: '80', result: 'Both agents read the original file.' },
  Edit: { value: '81', result: 'Agent A edits a private copy.' },
  Delete: { value: 'Not found', result: 'A whiteout hides the file from agent A.' }
}
const selected = ref<keyof typeof actions>('Edit')
</script>

<template>
  <div class="switches" role="group" aria-label="What agent A does with port">
    <button
      v-for="(_, action) in actions"
      :key="action"
      type="button"
      :aria-pressed="selected === action"
      @click="selected = action"
    >{{ action }}</button>
  </div>
  <table>
    <thead>
      <tr><th>Base</th><th>Agent A</th><th>Agent B</th></tr>
    </thead>
    <tbody>
      <tr>
        <td>{{ actions.Read.value }}</td>
        <td>{{ actions[selected].value }}</td>
        <td>{{ actions.Read.value }}</td>
      </tr>
    </tbody>
  </table>
  <p role="status">{{ actions[selected].result }}</p>
</template>
