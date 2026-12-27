{
  const key = "yeti-task-theme"
  const system = matchMedia("(prefers-color-scheme: dark)")
  let warned = false
  function withStorage(action) {
    try {
      return action(localStorage)
    } catch (error) {
      if (error?.name !== "SecurityError" && error?.name !== "QuotaExceededError") throw error
      if (!warned) console.warn("Theme storage unavailable. Your choice applies to this page only.")
      warned = true
    }
  }

  const saved = withStorage(storage => storage.getItem(key))
  let choice = saved === "light" || saved === "dark" ? saved : undefined

  function applyTheme() {
    const theme = choice ?? (system.matches ? "dark" : "light")
    document.documentElement.dataset.theme = theme
    const toggle = document.getElementById("theme")
    if (!toggle) return
    const dark = theme === "dark"
    toggle.title = dark ? "Switch to light theme" : "Switch to dark theme"
    toggle.setAttribute("aria-label", toggle.title)
    document.querySelector(".brand img").src = `/brand/yeti-logo-${dark ? "snow" : "ink"}.svg`
  }

  applyTheme()
  system.addEventListener("change", () => {
    if (!choice) applyTheme()
  })
  document.addEventListener("DOMContentLoaded", () => {
    applyTheme()
    document.getElementById("theme").addEventListener("click", () => {
      choice = document.documentElement.dataset.theme === "light" ? "dark" : "light"
      applyTheme()
      withStorage(storage => storage.setItem(key, choice))
    })
  })
}
