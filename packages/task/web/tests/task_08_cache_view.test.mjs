import test from "node:test"
import assert from "node:assert/strict"
import {cacheScope, confirmation, mount, reuseRate} from "../cache.js"

const a = "a".repeat(64)
const b = "b".repeat(64)
const token = "f".repeat(64)

test("task_08_cache_view excludes bypasses and distinguishes no lookups from zero reuse", () => {
  assert.equal(reuseRate({hit: 3, miss: 1, bypass: 2}), .75)
  assert.equal(reuseRate({hit: 0, miss: 2, bypass: 3}), 0)
  assert.equal(reuseRate({hit: 0, miss: 0, bypass: 3}), null)
})

test("task_08_cache_view rejects ambiguous, empty and unbounded eviction selections", () => {
  for (const choice of [null, undefined, [], [a, a], ["../cache"], {all: true, ids: [a]},
    Array.from({length: 101}, (_, i) => i.toString(16).padStart(64, "0"))]) {
    assert.throws(() => cacheScope("demo", choice))
  }
  assert.throws(() => cacheScope("", "all"))
  assert.deepEqual(cacheScope("demo", "all"), {project: "demo", all: true})
})

test("task_08_cache_view confirms the previewed IDs exactly once and expires whole-cache previews", () => {
  const ids = [a, b]
  const scope = cacheScope("demo", ids)
  ids.pop()
  const confirm = confirmation(scope, token, 100)
  assert.deepEqual(confirm(200), {project: "demo", ids: [a, b], token, confirm: true})
  assert.throws(() => confirm(201))
  assert.throws(() => confirmation(scope, "not a token", 0))
  const expired = confirmation(cacheScope("demo", "all"), token, 100)
  assert.throws(() => expired(300100))
})

test("task_08_cache_view permits previews with stale running history and blocks on HTTP 409 busy until refresh", async () => {
  const elements = []
  const el = () => {
    const item = {
      classList: {toggle() {}},
      append() {}, replaceChildren() {}, setAttribute() {}, removeAttribute() {},
      focus() {}, scrollIntoView() {}, showModal() { this.open = true }, close() { this.open = false }
    }
    elements.push(item)
    return item
  }
  const button = (text, click) => Object.assign(el("button"), {click})
  const control = id => elements.findLast(item => item.id === id)
  const checkbox = () => elements.findLast(item => item.type === "checkbox")
  const requests = []
  const api = async (url, body) => {
    if (!body) return {
      project: "demo", server: {uptimeMs: 1200},
      history: {runCount: 1, activeRunCount: 1, trend: [], hit: 0, miss: 0, bypass: 0},
      inventory: {entries: [{id: a, taskId: "build", artifactCount: 1, logicalBytes: 64}],
        entryCount: 1, artifactCount: 1, artifactBytes: 64, logicalBytes: 64}
    }
    requests.push([url, body])
    throw Object.assign(Error("Cache in use"), {status: 409, code: "busy"})
  }
  await mount(el("main"), {api, signal: new AbortController().signal, el, button})
  assert.equal(checkbox().disabled, false)
  assert.equal(control("cacheAll").disabled, false)
  checkbox().checked = true
  checkbox().onchange()
  assert.equal(control("cacheSelected").disabled, false)
  await control("cacheSelected").click()
  assert.deepEqual(requests, [["/api/cache/preview", {project: "demo", ids: [a]}]])
  assert.equal(checkbox().disabled, true)
  assert.equal(control("cacheAll").disabled, true)
  await control("cacheRefresh").click()
  assert.equal(checkbox().disabled, false)
  assert.equal(control("cacheAll").disabled, false)
  assert.equal(requests.length, 1)
})
