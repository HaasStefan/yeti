import test from "node:test"
import assert from "node:assert/strict"
import {readFileSync} from "node:fs"
import {runInNewContext} from "node:vm"

const script = readFileSync(new URL("../theme.js", import.meta.url), "utf8")

function openPage(storage, dark) {
  const system = new EventTarget()
  system.matches = dark
  const document = new EventTarget()
  const logo = {}
  const toggle = {
    addEventListener(type, handler) { this[type] = handler },
    setAttribute(key, value) { this[key] = value }
  }
  const warnings = []
  document.documentElement = {dataset: {}}
  document.querySelector = () => logo
  document.getElementById = () => null
  runInNewContext(script, {document, matchMedia: () => system, localStorage: storage, console: {warn: (...args) => warnings.push(args)}})
  const initial = document.documentElement.dataset.theme
  document.getElementById = () => toggle
  document.dispatchEvent(new Event("DOMContentLoaded"))
  return {
    initial,
    warnings,
    switchSystem() {
      system.matches = !system.matches
      system.dispatchEvent(new Event("change"))
    },
    click() { toggle.click() },
    check(theme) {
      assert.equal(document.documentElement.dataset.theme, theme)
      assert.equal(toggle["aria-label"], theme === "dark" ? "Switch to light theme" : "Switch to dark theme")
      assert.equal(logo.src, `/brand/yeti-logo-${theme === "dark" ? "snow" : "ink"}.svg`)
    }
  }
}

test("task_02_theme follows the system until an explicit choice, then restores that choice before rendering", () => {
  const storage = {
    getItem(key) { return this[key] ?? "invalid" },
    setItem(key, value) { this[key] = value }
  }
  const page = openPage(storage, true)
  assert.equal(page.initial, "dark")
  page.switchSystem()
  page.check("light")
  page.click()
  page.switchSystem()
  page.switchSystem()
  page.check("dark")
  const reload = openPage(storage, false)
  assert.equal(reload.initial, "dark")
  reload.check("dark")
})

test("task_02_theme remains usable for the page when storage is unavailable", () => {
  for (const name of ["SecurityError", "QuotaExceededError"]) {
    const blocked = () => { throw new DOMException("Private storage details", name) }
    const page = openPage({getItem: name === "SecurityError" ? blocked : () => null, setItem: blocked}, false)
    page.click()
    page.switchSystem()
    page.switchSystem()
    page.check("dark")
    page.click()
    page.check("light")
    assert.deepEqual(page.warnings, [["Theme storage unavailable. Your choice applies to this page only."]])
  }
})

test("task_02_theme surfaces unexpected storage failures on read and write", () => {
  const error = new TypeError("Unexpected failure")
  const fail = () => { throw error }
  assert.throws(() => openPage({getItem: fail}, false), cause => cause === error)
  const page = openPage({getItem: () => null, setItem: fail}, false)
  assert.throws(() => page.click(), cause => cause === error)
  assert.deepEqual(page.warnings, [])
})
