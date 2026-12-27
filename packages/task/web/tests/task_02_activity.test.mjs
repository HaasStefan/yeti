import test from "node:test"
import assert from "node:assert/strict"
import {attemptActivity} from "../app.js"

const first = {taskId: "build", attempt: 1, startMs: 300, endMs: 600, state: "failed", cache: "miss"}
const retry = {...first, attempt: 2, startMs: 900, endMs: 1200, state: "succeeded"}
const point = (attempt, elapsedMs, cpuMs, memoryKiB) => ({
  taskId: "build", kind: "resource", attempt, elapsedMs, data: {cpuMs, memoryKiB}
})

test("task_02_activity keeps recorded waits and retries but plots only the selected attempt", () => {
  const records = [
    {taskId: "build", kind: "queued", attempt: 1, elapsedMs: 100},
    point(1, 300, 0, 512),
    point(1, 600, 750, 2048),
    {taskId: "build", kind: "queued", attempt: 2, elapsedMs: 650},
    point(2, 900, 0, 1024),
    {...point(2, 950, 400, 65536), taskId: "other"},
    {...point(2, 1000, 9400, 65536), kind: "guestResource"},
    point(2, 1100, 300, 4096),
    {...point(2, 1200, 480, 16384), kind: "sample"}
  ]
  const chart = attemptActivity([first, retry], retry, records)
  assert.equal(chart.origin, 100)
  assert.equal(chart.end, 1200)
  assert.deepEqual(chart.phases.map(p => [p.kind, p.start, p.end]), [
    ["queue", 100, 300], ["execution", 300, 600], ["queue", 650, 900], ["retry", 900, 1200]
  ])
  assert.deepEqual(chart.segments, [
    {start: 900, end: 1100, cores: 1.5, fromMiB: 1, toMiB: 4, joined: false}
  ])
  const failure = attemptActivity([first, retry], first, records)
  assert.equal(failure.segments[0].cores, 2.5)
  assert.deepEqual(failure.phases, chart.phases)
})

test("task_02_activity retains timing without inventing telemetry or open ends", () => {
  const records = [point(1, 300, 0, 0), point(1, 450, 0, 0)]
  const hit = {...first, cache: "hit", state: "succeeded"}
  const replay = attemptActivity([hit], hit, records)
  assert.equal(replay.phases[0].kind, "replay")
  assert.equal(replay.end, 600)
  assert.deepEqual(replay.segments, [])
  const legacy = attemptActivity([first], first, [{...records[1], kind: "sample"}])
  assert.equal(legacy.end, 600)
  assert.deepEqual(legacy.segments, [])
  const running = {...first, state: "running", endMs: null}
  const active = attemptActivity([running], running, records)
  assert.equal(active.phases[0].open, true)
  assert.equal(active.end, 450)
  assert.equal(active.segments[0].cores, 0)
  assert.equal(attemptActivity([running], running, []).end, running.startMs)
})
