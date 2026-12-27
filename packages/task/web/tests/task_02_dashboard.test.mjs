import test from "node:test"
import assert from "node:assert/strict"
import {clipInterval, cursorSample, layout, metrics, parseFilters, recordEvents, retryBounds, retryConnector, taskColor, term, ticks, timeRange, utilization, visibleTask, workerRows} from "../app.js"

test("task_02_filters preserve IDs, missing fields and quoted NFC metadata", () => {
  const filters = parseFilters('web:test name:"Bu\\\"ild UI" package:? tag:ci labels.owner:Jose\u0301 state:failed cache:miss')
  assert.deepEqual(filters, [
    {field: "search", value: "web:test"},
    {field: "name", value: 'Bu"ild UI'},
    {field: "package", value: null},
    {field: "tag", value: "ci"},
    {field: "labels.owner", value: "José"},
    {field: "state", value: "failed"},
    {field: "cache", value: "miss"}
  ])
  filters.push({field: "labels.space : key", value: "?"})
  assert.deepEqual(parseFilters(filters.map(term).join(" ")), filters)
  assert.throws(() => parseFilters('name:"unclosed'))
  assert.throws(() => parseFilters("kind:"))
})

test("task_02_colors use kind only and normalize custom kinds across runs", () => {
  const common = ["lint", "build", "test", "e2e"].map(kind => taskColor({kind}))
  assert.equal(new Set(common).size, 4)
  assert.equal(taskColor({kind: "É", name: "first"}), taskColor({kind: "E\u0301", name: "second"}))
  assert.equal(taskColor({kind: null, name: "lint"}), taskColor({name: "build"}))
  assert(!common.includes(taskColor({})))
  assert.match(taskColor({kind: "constructor"}), /^#[\da-f]{6}$/)
})

test("task_02_history ignores duplicate events and leaves interrupted spans open", () => {
  const store = {sequence: 0, time: 0, tasks: new Map()}
  const sample = {kind: "sample", taskId: "t", sequence: 1, elapsedMs: 100}
  recordEvents(store, [sample])
  recordEvents(store, [sample, {...sample, sequence: 2, elapsedMs: 150}])
  assert.equal(store.tasks.get("t").length, 2)
  assert.equal(store.time, 150)
  const attempt = {startMs: 20, endMs: 100, cpuMs: 50, peakKiB: 60, cache: "miss"}
  assert.deepEqual(metrics([attempt, {...attempt, startMs: 110, endMs: null}]), {wall: null, cpu: 100, peak: 60, retries: 1})
  assert.deepEqual(metrics([{...attempt, cache: "hit"}]), {wall: 80, cpu: 0, peak: 0, retries: 0})
})

test("task_02_graph places every returned node by server rank without edge input", () => {
  const nodes = Array.from({length: 100}, (_, i) => ({id: `t${i}`, rank: i % 2 ? 10000 : 1}))
  const {positions, width, height} = layout(nodes)
  assert.equal(new Set([...positions.values()].map(p => `${p.x},${p.y}`)).size, nodes.length)
  assert.ok(positions.get("t0").x < positions.get("t1").x)
  assert.ok(width < 1000)
  for (const {x, y} of positions.values()) assert.ok(x < width && y < height)
})

test("task_02_selection restores a visible task and clears the inspector for an empty graph", () => {
  const nodes = [{id: "prepare", attempts: []}, {id: "compile", state: "failed", attempts: []}]
  assert.equal(visibleTask(nodes), undefined)
  assert.equal(visibleTask(nodes, "off-page"), undefined)
  assert.equal(visibleTask(nodes, "test", "compile"), nodes[1])
  assert.equal(visibleTask(nodes, "prepare", "compile"), nodes[0])
  assert.equal(visibleTask([], "compile", "prepare"), undefined)
})

test("task_02_mobile ranks flow down without shrinking tasks or overlapping siblings", () => {
  const nodes = [{id: "a", rank: 0}, {id: "b", rank: 1}, {id: "c", rank: 1}]
  const {positions, width, w, h} = layout(nodes, 360, 90)
  assert.ok(width <= 360 && w > 140)
  assert.ok(positions.get("a").y + h < positions.get("b").y)
  assert.equal(positions.get("b").y, positions.get("c").y)
  assert.ok(positions.get("b").x + w < positions.get("c").x)
})

test("task_02_ticks avoid crowded or fabricated elapsed times", () => {
  assert.deepEqual(ticks(0, 280), [0])
  assert.deepEqual(ticks(3, 920), [0, 1, 2, 3])
  assert.deepEqual(ticks(12000, 358), [0, 3000, 6000, 9000, 12000])
  assert.ok(ticks(12000, 800).length > ticks(12000, 358).length)
  assert.ok(ticks(13001, 780).at(-1) <= 13001)
})

const point = (elapsedMs, cpuMs, memoryKiB, attempt = 1) => ({kind: "resource", attempt, elapsedMs, data: {cpuMs, memoryKiB}})
const task = (events, attempts = [{attempt: 1, startMs: 0, endMs: 500}]) => ({events, attempts})
const usage = (...tasks) => utilization(tasks, node => node.events)

test("task_02_resource charts divide elapsed CPU by actual interval length and sum overlap only", () => {
  const a = task([point(0, 7, 1024), point(150, 232, 4096)])
  const b = task([point(100, 20, 2048), point(200, 70, 2048)])
  assert.deepEqual(usage(a, b).segments, [
    {start: 0, end: 100, cores: 1.5, fromMiB: 1, toMiB: 3, joined: false},
    {start: 100, end: 150, cores: 2, fromMiB: 5, toMiB: 6, joined: true},
    {start: 150, end: 200, cores: .5, fromMiB: 2, toMiB: 2, joined: true}
  ])
})

test("task_02_resource charts preserve gaps and exclude invalid intervals, resets and cache hits", () => {
  const a = task([point(0, 0, 1024), point(50, 50, 1024), point(50, 50, 1024), point(49, 50, 0),
    point(80, 0, 1024), point(100, 10, 1024), point(101, 11, 1024)], [{attempt: 1, startMs: 0, endMs: 100}])
  const b = task([point(100, 0, 0), point(130, 45, 1024)])
  const hit = task([point(10, 0, 0), point(130, 100, 0)], [{attempt: 1, cache: "hit"}])
  assert.deepEqual(usage(a, b, hit).segments.map(({start, end, cores, joined}) => [start, end, cores, joined]), [
    [0, 50, 1, false], [80, 100, .5, false], [100, 130, 1.5, false]
  ])
})

test("task_02_resource traces never join retries or treat a final peak as current memory", () => {
  const store = {sequence: 0, time: 0, tasks: new Map()}
  const start = {kind: "resource", taskId: "t", sequence: 1, attempt: 1, elapsedMs: 100, data: {cpuMs: 30, memoryKiB: 72}}
  const end = {...start, sequence: 2, elapsedMs: 200, data: {cpuMs: 50, memoryKiB: 21}}
  const retry = {...start, sequence: 3, elapsedMs: 300, attempt: 2}
  const peak = {...retry, sequence: 4, kind: "sample", data: {cpuMs: 35, peakKiB: 90}}
  recordEvents(store, [start, end, retry, peak])
  const attempts = [{attempt: 1, startMs: 0, endMs: 200}, {attempt: 2, startMs: 280, endMs: 350}]
  const result = usage(task(store.tasks.get("t"), attempts))
  assert.deepEqual(result, {
    sampled: 1, total: 2,
    segments: [{start: 100, end: 200, cores: .2, fromMiB: 72 / 1024, toMiB: 21 / 1024, joined: false}]
  })
  assert.deepEqual(usage(task([peak], attempts)).segments, [])
})

test("task_02_workers retain server lanes across filtered pages and select attempts, not task types", () => {
  const lint = [4, 3, 1, 2].map(worker => ({
    id: `lint:${worker}`, name: `Lint ${worker}`, kind: "lint",
    attempts: [{attempt: 1, worker, startMs: 0, endMs: 120}]
  }))
  const retry = {attempt: 2, worker: 3, startMs: 150, endMs: 200}
  lint[0].attempts.push(retry)
  const later = {id: "restore", attempts: [{attempt: 1, worker: 3, startMs: 230, endMs: 250, cache: "hit"}]}
  const rows = workerRows([later, ...lint])
  assert.deepEqual(rows.map(row => row.worker), [1, 2, 3, 4])
  assert.deepEqual(rows[2].entries.map(({node, span}) => [node.id, span.attempt]), [["lint:3", 1], ["lint:4", 2], ["restore", 1]])
  assert.deepEqual(workerRows([lint[0]])[0], {worker: 3, entries: [{node: lint[0], span: retry, index: 1}]})
  assert.equal(new Set(lint.map(taskColor)).size, 1)
})

test("task_02_cursor interpolates memory, uses interval CPU and distinguishes zero from a gap", () => {
  const {segments} = usage(task([point(10, 0, 0), point(110, 0, 0), point(210, 150, 4096)]),
    task([point(300, 0, 1024), point(400, 10, 1024)]))
  assert.deepEqual(cursorSample(segments, 40), {cores: 0, memoryMiB: 0})
  assert.deepEqual(cursorSample(segments, 110), {cores: 1.5, memoryMiB: 0})
  assert.deepEqual(cursorSample(segments, 135), {cores: 1.5, memoryMiB: 1})
  assert.deepEqual(cursorSample(segments, 210), {cores: 1.5, memoryMiB: 4})
  for (const time of [0, 250, 401]) assert.equal(cursorSample(segments, time), null)
})

test("task_02_time_range normalizes reverse drags, keeps pan width and clips intervals", () => {
  const range = timeRange(100, 80, 60)
  assert.deepEqual(range, {start: 60, end: 80})
  assert.deepEqual(timeRange(100, 90, 110), {start: 80, end: 100})
  assert.deepEqual(timeRange(100, -5, 15), {start: 0, end: 20})
  assert.deepEqual(timeRange(100, 100, 100), {start: 99, end: 100})
  assert.deepEqual(clipInterval(40, 70, range), {left: 0, right: .5})
  assert.deepEqual(clipInterval(75, 95, range), {left: .75, right: 1})
  assert.equal(clipInterval(0, 60, range), null)
  assert.equal(clipInterval(80, 81, range), null)
})

test("task_02_retry_connector bends between adjacent and cross-lane attempts only when both are visible", () => {
  for (const boundary of [0, 50, 100]) {
    const [end, start] = retryBounds(boundary, boundary, 100)
    assert(end >= 3 && start <= 97 && start > end)
  }
  assert.deepEqual(retryBounds(30, 70, 100), [30, 70])
  const end = {x: 30, y: 14}
  const same = retryConnector(end, {x: 42, y: 14})
  assert.match(same, /^M30 14 C\d+ (?!14 )\d+ .*42 14$/)
  assert.match(retryConnector(end, {x: 30, y: 79}), /^M30 14 C\d+ 14 \d+ 79 30 79$/)
  assert.equal(retryConnector(null, end), null)
  assert.equal(retryConnector(end, null), null)
})
