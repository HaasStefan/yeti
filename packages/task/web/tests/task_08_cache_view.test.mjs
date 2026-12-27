import test from "node:test"
import assert from "node:assert/strict"
import {cacheScope, confirmation, reuseRate} from "../cache.js"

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
