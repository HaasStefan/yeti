import test from "node:test"
import assert from "node:assert/strict"
import {logGroups, logReader} from "../app.js"

test("task_02_log_groups preserve retries, replays and tasks with no attempt", () => {
  const failed = {taskId: "build", attempt: 1, state: "failed"}
  const retry = {taskId: "build", attempt: 2, state: "succeeded"}
  const replay = {taskId: "lint", attempt: 1, cache: "hit"}
  const build = {id: "build", attempts: [failed, retry]}
  const lint = {id: "lint", attempts: [replay]}
  const skipped = {id: "test", attempts: []}
  const page = [build, lint, skipped]
  assert.deepEqual(logGroups(page), [
    {node: build, span: failed}, {node: build, span: retry}, {node: lint, span: replay}, {node: skipped}
  ])
  assert.deepEqual(logGroups(page, "build", 2), [{node: build, span: retry}])
  assert.deepEqual(logGroups(page, "lint", 2), [])
})

test("task_02_log_streams keep raw text, separate streams and server byte offsets", async () => {
  const calls = []
  const read = logReader("run/42", new AbortController().signal, async url => {
    const {pathname, searchParams} = new URL(url, "http://127.0.0.1")
    assert.equal(pathname, "/api/runs/run%2F42/logs")
    calls.push(Object.fromEntries(searchParams))
    return {text: "<script>🦀\n", next: 13}
  })
  const span = {taskId: "web:build/ui+test", attempt: 2}
  const first = await read(span, "stderr")
  assert.equal(first.text, "<script>🦀\n")
  await read(span, "stderr", first.next)
  await read(span, "stdout")
  const identity = {task: span.taskId, attempt: "2"}
  assert.deepEqual(calls, [
    {...identity, stream: "stderr", offset: "0", limit: "16384"},
    {...identity, stream: "stderr", offset: "13", limit: "65536"},
    {...identity, stream: "stdout", offset: "0", limit: "16384"}
  ])
})

test("task_02_log_cancellation drops queued reads and ignores late replies", async () => {
  const controller = new AbortController()
  const gate = Promise.withResolvers()
  let started = 0
  const read = logReader("live", controller.signal, async (_, body, signal) => {
    assert.equal(signal, controller.signal)
    started++
    await gate.promise
    return {text: "obsolete", next: null}
  })
  assert.equal(started, 0)
  const pending = Promise.allSettled(Array.from({length: 12}, (_, attempt) =>
    read({taskId: "lint", attempt}, "stdout")))
  await Promise.resolve()
  assert.equal(started, 4)
  controller.abort()
  gate.resolve()
  for (const result of await pending) {
    assert.equal(result.status, "rejected")
    assert.equal(result.reason.name, "AbortError")
  }
  assert.equal(started, 4)
})
