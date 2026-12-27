import { h } from 'vue'
import DefaultTheme from 'vitepress/theme-without-fonts'
import '@fontsource-variable/host-grotesk/index.css'
import '@fontsource/commit-mono/400.css'
import '@fontsource/commit-mono/400-italic.css'
import '@fontsource/commit-mono/700.css'
import Frozen from './docs_01_frozen.vue'
import './docs_01_brand.css'

export default {
  extends: DefaultTheme,
  Layout: () => h(DefaultTheme.Layout, null, { 'not-found': () => h(Frozen) })
}
