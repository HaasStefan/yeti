import test from "node:test"
import assert from "node:assert/strict"
import {bindTimeDrag, captionGeometry, clipInterval, cursorSample, guestUtilization, metrics, overlapsTime, overviewGesture, panTime, parseFilters, plotTime, recordEvents, retryConnector, taskColor, taskCursor, term, ticks, timeRange, touchTarget, utilization, viewportFor, visibleTask, workerRows} from "../app.js"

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

test("task_02_selection restores a visible task and clears the inspector for an empty timeline", () => {
  const nodes = [{id: "prepare", attempts: []}, {id: "compile", state: "failed", attempts: []}]
  assert.equal(visibleTask(nodes), undefined)
  assert.equal(visibleTask(nodes, "off-page"), undefined)
  assert.equal(visibleTask(nodes, "test", "compile"), nodes[1])
  assert.equal(visibleTask(nodes, "prepare", "compile"), nodes[0])
  assert.equal(visibleTask([], "compile", "prepare"), undefined)
})

test("task_02_task_cursor stops paging after the final task even with a server cursor", () => {
  const page = {nodes: Array(77), next: "cursor"}
  assert.equal(taskCursor(page, 0, 100, 500), null)
  page.nodes = Array(100)
  assert.equal(taskCursor(page, 0, 100, 200), "cursor")
  assert.equal(taskCursor(page, 1, 100, 200), null)
  assert.equal(page.next, "cursor")
})

test("task_02_viewport keeps timeline scroll independent of other views and pending pages", () => {
  const timeline = {index: 0, top: 400}
  const rows = {scrollTop: 425}
  const painted = {mode: "waterfall", view: timeline, index: 0, viewport: rows}
  const logs = {mode: "logs", view: timeline, index: 0, viewport: {scrollTop: 900}}
  const position = shown => viewportFor(shown, "waterfall", timeline)?.scrollTop ?? timeline.top
  assert.equal(position(painted), 425)
  assert.equal(position(logs), 400)
  assert.equal(position(undefined), 400)
  assert.equal(position({...painted, mode: "workers"}), 400)
  assert.equal(position({...painted, view: {...timeline}}), 400)
  timeline.index = 1
  assert.equal(position(painted), 400)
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
  assert.deepEqual(touchTarget(42, 57, 0, 57, 398), {left: 33, width: 24})
  assert.deepEqual(touchTarget(42, 57, 42, 398, 398), {left: 42, width: 24})
  assert.deepEqual(touchTarget(0, 9.2, 0, 11.5, 358), {left: 0, width: 11.5})
})

test("task_02_focus_range projects inside the current zoom and retains only overlapping worker attempts", () => {
  const zoom = {start: 200, end: 800}
  const range = timeRange(1000, plotTime(zoom, .75), plotTime(zoom, .25))
  assert.deepEqual(range, {start: 350, end: 650})
  assert.deepEqual([plotTime(zoom, -.1), plotTime(zoom, 1.1)], [200, 800])
  const tasks = [{id: "build", attempts: [
    {worker: 1, startMs: 100, endMs: 350},
    {worker: 5, startMs: 600, endMs: null}
  ]}, {id: "cache", attempts: [{worker: 3, startMs: 300, endMs: 351, cache: "hit"}]}]
  const rows = workerRows(tasks, range)
  assert.deepEqual(rows.map(row => row.worker), [3, 5])
  assert.equal(rows[1].entries[0].index, 1)
  assert.equal(overlapsTime({startMs: 400, endMs: 400}, range), false)
  assert.equal(overlapsTime({startMs: 650, endMs: 800}, range), false)
  assert.equal(overlapsTime({startMs: 650, endMs: null}, range), false)
})

test("task_02_timeline_pan follows the grab direction and preserves the zoom width at both bounds", () => {
  const initial = {start: 200, end: 600}
  assert.deepEqual(panTime(1000, initial, -.25), {start: 300, end: 700})
  assert.deepEqual(panTime(1000, initial, .25), {start: 100, end: 500})
  assert.deepEqual(panTime(1000, initial, -1.2), {start: 600, end: 1000})
  assert.deepEqual(panTime(1000, initial, .8), {start: 0, end: 400})
  assert.deepEqual(panTime(1000, {start: 0, end: 1000}, -.4), {start: 0, end: 1000})
  assert.equal(overviewGesture(true, 210.4, 200, 220.8), "pan")
  assert.equal(overviewGesture(true, 200, 200, 220.8), "start")
  assert.equal(overviewGesture(true, 220.8, 200, 220.8), "end")
})

test("task_02_caption_midpoint stays on the full attempt when zoom and pan clip either edge", () => {
  const right = captionGeometry(300, 900, {start: 0, end: 400}, 800)
  const left = captionGeometry(300, 900, {start: 700, end: 1100}, 800)
  assert.equal(right.fullWidth, 1200)
  assert.equal(right.center, 600)
  assert.equal(left.fullWidth, right.fullWidth)
  assert.equal(left.center, -200)
  assert.deepEqual(captionGeometry(300, 900, {start: 500, end: 700}, 800), {center: 400, fullWidth: 2400})
})

test("task_02_retry_connector routes below touching and cross-lane attempts only when both are visible", () => {
  const end = {left: 0, right: 60, bottom: 14}
  const next = {left: 60, right: 130, bottom: 14}
  const same = retryConnector(end, next)
  const [x, y, , bend] = same.match(/[\d.]+/g).map(Number)
  assert(x > end.left && x < end.right && y === end.bottom && bend > y)
  const cross = retryConnector(end, {...next, bottom: 79})
  const [u, v] = cross.match(/[\d.]+/g).map(Number).slice(-2)
  assert(u > next.left && u < next.right && v === 79)
  assert.match(cross, /Q.*V.*Q/)
  assert.equal(retryConnector(null, end), null)
  assert.equal(retryConnector(end, null), null)
})

test("task_02_live_overview defers refresh through movement and flushes once on release or cancel", () => {
  for (const finish of ["onpointerup", "onpointercancel", "onlostpointercapture"]) {
    const target = {isConnected: true, setPointerCapture() {}}
    const redraws = []
    const event = {pointerId: 1, isPrimary: true, button: 0}
    let end = 2
    const defer = bindTimeDrag(target, () => ({}), (event, drag) => {
      drag.moved = true
      end = event.clientX
    }, assert.fail, () => redraws.push(end))
    target.onpointerdown(event)
    target.onpointermove({...event, clientX: 5})
    assert(defer())
    assert(defer())
    target.onpointerup({...event, pointerId: 2})
    assert.deepEqual(redraws, [])
    target.onpointermove({...event, clientX: 8})
    target[finish]({...event, clientX: 9})
    target.onlostpointercapture(event)
    assert.deepEqual(redraws, [finish === "onpointerup" ? 9 : 8])
    assert(!defer())
  }
})

test("task_02_guest_resource tracks guest work independent of tasks, stopping at telemetry loss", () => {
  const store = {sequence: 0, time: 0, tasks: new Map()}
  const guest = (sequence, time, cpu, memory) => ({...point(time, cpu, memory), kind: "guestResource", sequence, attempt: null})
  const events = [guest(1, 0, 0, 1024), guest(2, 100, 150, 2048),
    {kind: "guestResourceUnavailable", elapsedMs: 150, sequence: 3},
    guest(4, 300, 240, 4096), guest(5, 300, 240, 4096), guest(6, 400, 240, 4096)]
  recordEvents(store, events)
  recordEvents(store, events)
  const {segments} = guestUtilization(store.guest)
  assert.equal(segments.length, 2)
  assert.deepEqual(cursorSample(segments, 50), {cores: 1.5, memoryMiB: 1.5})
  assert.equal(cursorSample(segments, 200), null)
  assert.deepEqual(cursorSample(segments, 350), {cores: 0, memoryMiB: 4})
  assert.equal(cursorSample(segments, 401), null)
  assert.deepEqual(guestUtilization(events.slice(3, 5)).segments, [])
})

test("task_02_idle_baseline reports idle and cache-only zeros, never a missing execution sample", () => {
  const tasks = [task([], [{attempt: 1, startMs: 0, endMs: 100, cache: "hit"}]),
    task([], [{attempt: 1, startMs: 100, endMs: 200}]),
    task([point(160, 0, 1024), point(300, 280, 2048)], [{attempt: 1, startMs: 160, endMs: 300}])]
  const {segments} = utilization(tasks, node => node.events, 400)
  const idle = {cores: 0, memoryMiB: 0}
  assert.deepEqual(cursorSample(segments, 50), idle)
  assert.equal(cursorSample(segments, 100), null)
  assert.equal(cursorSample(segments, 120), null)
  assert.equal(cursorSample(segments, 175), null)
  assert.equal(cursorSample(segments, 220).cores, 2)
  assert.deepEqual(cursorSample(segments, 350), idle)
  assert.deepEqual(cursorSample(utilization([tasks[0]], node => node.events, 400).segments, 25), idle)
})
