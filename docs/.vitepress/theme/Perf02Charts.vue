<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'

const interactive = ref(false)
onMounted(() => { interactive.value = true })

const charts = reactive([
  {
    title: 'Extra disk space (MiB)',
    divisor: 1_048_576,
    maximum: 3600,
    decimals: 1,
    selected: 2,
    stages: [
      { name: 'After creation', values: [[219308032, 224382976], [438611968, 228478976], [3508867072, 285822976]] },
      { name: 'After rewrite', values: [[219308032, 232775680], [438611968, 245264384], [3508867072, 420106240]] },
      { name: 'After build', values: [[219832320, 233299968], [439660544, 246312960], [3517255680, 428494848]] }
    ]
  },
  {
    title: 'Operation + flush (seconds)',
    divisor: 1_000_000_000,
    maximum: 60,
    decimals: 2,
    selected: 0,
    stages: [
      { name: 'Create', values: [[3630228702, 10461062788], [7711696040, 11819152992], [59808154663, 35564955599]] },
      { name: 'Build', values: [[768212999, 835982506], [1025449044, 972742066], [3558330461, 3928962204]] },
      { name: 'Cleanup', values: [[1480401560, 2611503138], [2758220946, 4217309742], [30089280336, 27496962041]] }
    ]
  }
])

function format(value: number, digits = 0) {
  return value.toLocaleString('en-US', { minimumFractionDigits: digits, maximumFractionDigits: digits })
}
</script>

<template>
  <figure v-for="chart in charts" :key="chart.title">
    <figcaption>
      <strong>{{ chart.title }}</strong>
      <div role="radiogroup" :aria-label="chart.title">
        <label v-for="(stage, i) in chart.stages" :key="stage.name">
          <input v-model="chart.selected" type="radio" :name="chart.title" :value="i" :disabled="!interactive">
          {{ stage.name }}
        </label>
      </div>
    </figcaption>
    <div aria-live="polite" aria-atomic="true">
      <div v-for="(pair, i) in chart.stages[chart.selected].values" :key="i" class="pair">
        <span class="count">{{ [1, 2, 16][i] }} {{ i === 0 ? 'workspace' : 'workspaces' }}</span>
        <template v-for="(raw, method) in pair" :key="method">
          <span>{{ method === 0 ? 'Git' : 'Yeti' }}</span>
          <div class="track" aria-hidden="true">
            <div :class="{ git: method === 0 }" :style="{ width: `${raw / chart.divisor / chart.maximum * 100}%` }" />
          </div>
          <span class="value">{{ format(raw / chart.divisor, chart.decimals) }}</span>
        </template>
      </div>
    </div>
    <div class="axis" aria-hidden="true">
      <div>
        <span v-for="tick in [0, 1, 2, 3]" :key="tick">{{ format(chart.maximum * tick / 3) }}</span>
      </div>
    </div>
  </figure>
</template>

<style scoped>
figure {
  margin: 24px 0;
  font-size: 14px;
  line-height: 1.5;
  font-variant-numeric: tabular-nums;
}

figcaption {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 8px;
  font-size: 16px;
}

[role="radiogroup"] {
  display: flex;
  background: var(--vp-c-bg-soft);
  border-radius: 6px;
  padding: 3px;
  font-size: 13px;
}

label {
  position: relative;
  padding: 6px 10px;
  border-radius: 4px;
  text-align: center;
}

input {
  position: absolute;
  inset: 0;
  margin: 0;
  width: 100%;
  height: 100%;
  opacity: 0;
}

input:enabled {
  cursor: pointer;
}

label:hover:has(:enabled) {
  text-decoration: underline;
}

label:has(:checked) {
  background: var(--vp-c-text-1);
  color: var(--vp-c-bg);
  font-weight: 600;
}

label:has(:focus-visible) {
  outline: 2px solid var(--vp-c-text-1);
  outline-offset: 2px;
}

.pair, .axis {
  display: grid;
  grid-template-columns: 8rem 2.5rem 1fr 4.5rem;
  align-items: center;
}

.pair {
  padding: 6px 0;
  border-top: 1px solid var(--vp-c-divider);
}

.count {
  grid-row: span 2;
  font-weight: 500;
}

.track {
  display: flex;
  align-items: center;
  height: 100%;
  background: linear-gradient(to right, var(--vp-c-divider) 1px, transparent 1px) 0 0 / calc(100% / 3) 100%;
}

.track > div {
  height: 10px;
  background: var(--vp-c-text-1);
}

.track .git {
  background: repeating-linear-gradient(135deg, var(--vp-c-text-2) 0 2px, var(--vp-c-bg-soft) 2px 4px);
}

.value {
  text-align: right;
}

.axis > div {
  grid-column: 3;
  display: flex;
  justify-content: space-between;
  color: var(--vp-c-text-3);
  font-size: 12px;
}

.axis span {
  width: 0;
  display: flex;
  justify-content: center;
}

@media (max-width: 600px) {
  .pair, .axis {
    grid-template-columns: 2.5rem 1fr 4rem;
  }

  .count {
    grid-area: auto / 1 / auto / -1;
  }

  .axis > div {
    grid-column: 2;
  }

  [role="radiogroup"] {
    width: 100%;
  }

  label {
    flex: auto;
    padding-inline: 2px;
    align-content: center;
  }
}
</style>
