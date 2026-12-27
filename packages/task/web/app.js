const fields = {name: "Name", package: "Package", kind: "Kind", tag: "Tag", state: "Outcome", cache: "Cache"}
const missing = "Missing"
const count = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`
const duration = ms => ms == null ? "Unknown" : ms < 1000 ? `${ms} ms` : `${+(ms / 1000).toFixed(3)} s`
const memory = kib => kib < 1024 ? `${kib} KiB` : kib < 1048576 ? `${+(kib / 1024).toFixed(2)} MiB` : `${+(kib / 1048576).toFixed(2)} GiB`
const title = text => text ? text[0].toUpperCase() + text.slice(1) : missing
const failed = state => state === "failed" || state === "interrupted"
const replay = span => span.cache === "hit"
const elapsed = span => span.endMs == null ? null : span.endMs - span.startMs
const runTime = run => run.finishedMs == null ? null : run.finishedMs - run.startedMs
const date = run => new Date(run.startedMs).toLocaleString("en-GB", {dateStyle: "medium", timeStyle: "medium"})
const colors = ["#425f9c", "#3c7192", "#136b96", "#107974", "#00696f", "#5c58b9",
  "#516784", "#4c6475", "#326887", "#276db1", "#005f99", "#4a43c9"]
const tags = node => [...new Set(node.tags.map(tag => tag.normalize()))].sort()
const quote = text => /[\s"\\?]/.test(text) ? JSON.stringify(text) : text

export function term({field, value}) {
  const key = field.includes(":") ? JSON.stringify(field) : quote(field)
  return `${key}:${value == null ? "?" : quote(value)}`
}

export function parseFilters(text) {
  const terms = []
  const part = /(?:"(?:[^"\\]|\\.)*"|[^\s":]+)|:/gy
  const read = () => {
    const token = part.exec(text)?.[0]
    if (!token || token === ":") throw Error('Enter a value after each field, for example kind:build.')
    return token.startsWith('"') ? JSON.parse(token) : token
  }
  text = text.normalize().trim()
  while (part.lastIndex < text.length) {
    const first = read()
    let field = "search"
    let value = first
    if (text[part.lastIndex] === ":") {
      part.lastIndex++
      const known = Object.hasOwn(fields, first) || ["id", "search", "status"].includes(first) || /^labels\..+/.test(first)
      const start = part.lastIndex
      if (text[start] === '"') value = read()
      else {
        while (part.lastIndex < text.length && !/\s/.test(text[part.lastIndex])) part.lastIndex++
        value = text.slice(start, part.lastIndex)
        if (value === "?") value = null
      }
      if (known) field = first === "status" ? "state" : first
      else value = text.slice(start - first.length - 1, part.lastIndex)
    }
    if (value === "" || (field === "search" && value == null) || (part.lastIndex < text.length && !/\s/.test(text[part.lastIndex]))) {
      throw Error(`Check the value for ${field}. Quote values that contain spaces.`)
    }
    terms.push({field, value})
    while (/\s/.test(text[part.lastIndex])) part.lastIndex++
  }
  return terms
}

export function colorKey(node, field, worker = false) {
  if (worker && field === "kind" && !node.kind) return colorKey(node, "name")
  if (field === "off") return {label: "Color off", color: "#565b61"}
  let value
  if (field === "tag") {
    const set = tags(node)
    if (set.length) value = set
  } else if (field.startsWith("labels.")) {
    const key = field.slice(7)
    if (Object.hasOwn(node.labels, key)) value = node.labels[key]
  } else value = node[field]
  if (value == null) return {label: missing, color: "#767a80"}
  const key = JSON.stringify([field, value]).normalize()
  let hash = 2166136261
  for (let i = 0; i < key.length; i++) hash = Math.imul(hash ^ key.charCodeAt(i), 16777619)
  return {label: Array.isArray(value) ? value.join(", ") : value.normalize(), color: colors[((hash ^ (hash >>> 16)) >>> 0) % colors.length]}
}

export function metrics(attempts) {
  const first = attempts[0]
  const last = attempts.at(-1)
  const executions = attempts.filter(span => !replay(span))
  return {
    wall: last?.endMs == null ? null : last.endMs - first.startMs,
    cpu: executions.reduce((sum, span) => sum + span.cpuMs, 0),
    peak: executions.reduce((max, span) => Math.max(max, span.peakKiB), 0),
    retries: Math.max(0, executions.length - 1)
  }
}

export function recordEvents(store, events) {
  for (const event of events) {
    if (event.sequence <= store.sequence) continue
    store.sequence = event.sequence
    store.time = Math.max(store.time, event.elapsedMs)
    if (event.taskId && ["resource", "sample", "retry", "assigned", "cache", "queued", "warning"].includes(event.kind)) {
      if (!store.tasks.has(event.taskId)) store.tasks.set(event.taskId, [])
      store.tasks.get(event.taskId).push(event)
    }
  }
}

const $ = id => document.getElementById(id)
function el(tag, cls, ...contents) {
  const element = document.createElement(tag)
  if (cls) element.className = cls
  element.append(...contents)
  return element
}
function svg(tag, attrs) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag)
  for (const [key, value] of Object.entries(attrs)) element.setAttribute(key, value)
  return element
}
function icon(id) {
  const image = svg("svg", {viewBox: "0 0 24 24", "aria-hidden": true})
  image.append(svg("use", {href: `#${id}`}))
  return image
}
function status(state) {
  const image = icon(failed(state) ? "cross" : state === "succeeded" ? "check" : "clock")
  image.classList.add("status", failed(state) ? "failed" : state === "succeeded" ? "good" : "pending")
  return image
}
function taskIcon(node) {
  const key = `${node.kind ?? ""} ${node.name}`.toLowerCase()
  const image = icon(/bundle|package/.test(key) ? "box" : /test|verify/.test(key) ? "flask" :
    /lint|check/.test(key) ? "list" : /build|compile/.test(key) ? "code" : "layers")
  image.classList.add("taskIcon")
  return image
}
function button(text, action, cls = "link") {
  const element = el("button", cls, text)
  element.type = "button"
  element.onclick = action
  return element
}
function dismiss(label, action) {
  const control = button(icon("cross"), action, "push")
  control.setAttribute("aria-label", label)
  control.title = label
  return control
}
function choice(element, selected, label) {
  element.setAttribute("aria-pressed", selected)
  element.setAttribute("aria-label", label)
  element.title = label
  element.dataset.focus = label
  return element
}
function message(id, text) {
  $(id).textContent = text
  $(id).hidden = !text
}
function empty(heading, ...body) {
  return el("div", "empty", el("h2", "", heading), ...body)
}
function accent(element, node) {
  element.style.setProperty("--accent", colorKey(node, $("color").value, mode === "workers").color)
  return element
}

const runURL = id => `/api/runs/${encodeURIComponent(id)}`
async function api(url, body, signal) {
  const options = body ? {method: "POST", headers: {"Content-Type": "application/json"}, body: JSON.stringify(body)} : {}
  const response = await fetch(url, {...options, signal, cache: "no-store"})
  const reply = await response.json()
  if (!response.ok || !reply.ok) {
    const error = Error(reply.message || `Request failed (${response.status}).`)
    error.status = response.status
    throw error
  }
  return reply.data
}

async function graphRequest(params, signal) {
  const requestId = crypto.randomUUID()
  const cancel = () => api("/api/cancel", {requestId}).catch(() => {})
  signal.addEventListener("abort", cancel, {once: true})
  try {
    const result = await api("/api/graph", {requestId, limit: 100, ...params}, signal)
    signal.throwIfAborted()
    if (result.requestId !== requestId) throw Error("Graph request changed. Refresh the view.")
    return result
  } finally {
    signal.removeEventListener("abort", cancel)
  }
}

const fresh = () => ({index: 0, cursors: [null], left: 0, top: 0, zoom: 1, limit: 100})
const views = {waterfall: fresh(), graph: fresh()}
let mode = "waterfall"
let timelineMode = "waterfall"
const grouping = {waterfall: "name", workers: "kind"}
const paletteKey = () => mode === "workers" ? "workers" : "waterfall"
let filters = []
let branches = {expanded: [], collapsed: []}
let scope = {}
let detail, events, selected, attempt, pollTimer, request, session
let comparing, compareRequest, logRequest, pickerRequest
let minimized = false
let labelKeys = new Set()
const viewKey = () => mode === "graph" ? "graph" : "waterfall"
const current = () => views[viewKey()]
const activeSpan = () => selected?.attempts.find(span => span.attempt === attempt) ?? selected?.attempts.at(-1)
const taskEvents = node => (events.tasks.get(node.id) ?? []).filter(event => event.sequence <= current().page.sequence)
const activeTerms = () => filters.map(term).join(" ")
const mobile = () => matchMedia("(max-width: 760px)").matches

function buildQuery() {
  const query = {runId: detail.run.id, snapshotVersion: detail.snapshotVersion, sequence: "latest", filters}
  if (mode === "graph") Object.assign(query, scope, branches)
  if (mode !== "graph" && current().target) query.filters = [...filters, {field: "id", value: current().target}]
  return query
}

function updateRun() {
  const {run, taskCount} = detail
  document.title = `Run ${run.id} · ${run.project} · Yeti Task`
  $("project").textContent = run.project
  $("run").textContent = `Run #${run.id}`
  $("outcome").replaceChildren(status(run.state), title(run.state))
  const summary = $("summary")
  summary.replaceChildren()
  if (runTime(run) != null) summary.append(el("span", "row", icon("clock"), el("code", "", duration(runTime(run)))))
  summary.append(el("span", "row", icon("layers"), count(taskCount, "task")))
  if (run.revision) {
    const revision = el("span", "row", icon("commit"), el("code", "", run.revision.slice(0, 8)))
    revision.title = run.revision
    summary.append(revision)
  }
  summary.append(el("span", "row date", icon("calendar"), date(run)))
  summary.title = `Event ${events.sequence}`
  updateHistory()
  $("welcome").hidden = true
  $("dashboard").hidden = false
}

function setInspector(open) {
  $("inspector").hidden = !open
  for (const item of document.querySelectorAll("#rail, header, .tools, #filters, #visual")) item.inert = open && mobile()
}

function clearView() {
  for (const id of ["canvas", "page", "connections", "patterns", "key", "scope"]) $(id).replaceChildren()
  setInspector(false)
  $("workerTip").hidden = true
}

function switchRun(id) {
  session?.abort()
  request?.abort()
  request = null
  clearTimeout(pollTimer)
  session = new AbortController()
  detail = selected = attempt = undefined
  minimized = false
  events = {sequence: 0, time: 0, tasks: new Map()}
  labelKeys = new Set()
  views.waterfall = fresh()
  views.graph = fresh()
  resetScope()
  if (mode === "graph") $("direction").value = "all"
  clearView()
  closeLogs()
  closeCompare()
  message("notice", "")
  $("dashboard").hidden = true
  $("latest").hidden = true
  $("welcome").hidden = false
  $("welcome").textContent = "Loading local run…"
  poll(id, session.signal)
}

async function poll(id, signal) {
  let delay = 2200
  try {
    if (!id || (detail && detail.run.state !== "running")) {
      const {runs, next} = await api("/api/runs?limit=25", null, signal)
      signal.throwIfAborted()
      id ??= runs[0]?.id
      updateHistory(runs, next)
      $("latest").hidden = !runs.length || runs[0].id === id
      $("latest").onclick = () => switchRun(runs[0].id)
      if (!id) $("welcome").replaceChildren(empty("No runs yet", el("p", "", "Start a build in this repository. This page updates automatically."), el("code", "", "yeti task run")))
    }
    if (id && (!detail || detail.run.state === "running" || $("refresh").dataset.state !== "online")) {
      const latest = await api(`${runURL(id)}?attempts=0`, null, signal)
      signal.throwIfAborted()
      const changed = detail?.sequence !== latest.sequence || detail?.run.state !== latest.run.state
      detail = latest
      updateRun()
      if (!request && (!current().page || (changed && !current().page.next && !current().index))) loadPage()
      const previousSequence = events.sequence
      while (events.sequence < latest.sequence) {
        const page = await api(`${runURL(id)}/events?after=${events.sequence}&limit=500`, null, signal)
        signal.throwIfAborted()
        const before = events.sequence
        recordEvents(events, page.events)
        if (events.sequence === before) throw Error("Waiting for the next event page.")
      }
      updateRun()
      if (current().page && !request && previousSequence !== events.sequence) render()
    }
    $("connectionState").textContent = detail?.run.state === "running" ? "Live" : "Local server"
    $("refresh").dataset.state = "online"
    message("connection", "")
    if (detail && detail.run.state !== "running") delay = 10000
  } catch (error) {
    if (signal.aborted) return
    delay = 4500
    $("connectionState").textContent = "Reconnect"
    $("refresh").dataset.state = "offline"
    message("connection", `${error.message} Check that yeti task serve is running. Retrying automatically.`)
    if (!detail) $("welcome").replaceChildren(empty("Connection unavailable", button("Retry now", refresh)))
  }
  if (!signal.aborted) pollTimer = setTimeout(() => poll(id, signal), delay)
}

function refresh() {
  session?.abort()
  clearTimeout(pollTimer)
  session = new AbortController()
  $("refresh").dataset.state = "connecting"
  poll(detail?.run.id, session.signal)
  if (detail) resetPage()
}

export function visibleTask(nodes, activeId, previousId) {
  return nodes.find(node => node.id === activeId)
    ?? nodes.find(node => node.id === previousId)
}

function restoreSelection(view) {
  const visible = visibleTask(view.page.nodes, selected?.id, view.selection)
  if (selected?.id !== visible?.id) {
    attempt = visible && visible.id === view.selection ? view.attempt : undefined
    closeLogs()
  }
  selected = visible
  if (comparing && comparing.task !== selected?.id) compareWith(comparing.run)
}

async function loadPage(index = 0, cursor = null) {
  request?.abort()
  const controller = request = new AbortController()
  const view = current()
  const {signal} = controller
  message("notice", "")
  $("canvas").setAttribute("aria-busy", "true")
  if (!view.page) {
    clearView()
    $("canvas").append(empty("Loading tasks…"))
  }
  try {
    const params = cursor == null ? {query: buildQuery()} : {viewId: view.page.viewId, cursor}
    const page = index === 0 && view.index > 0 ? view.first :
      await graphRequest({...params, limit: view.limit}, signal)
    signal.throwIfAborted()
    if (cursor != null && page.viewId !== view.page.viewId) throw Error("The graph view changed. Refresh the query.")
    if (view.page && view.index === index) savePosition()
    if (!index) view.first = page
    view.page = page
    view.cursors[index] = cursor
    if (view.index !== index) view.left = view.top = view.otherTop = 0
    view.index = index
    for (const node of page.nodes) for (const key of Object.keys(node.labels)) labelKeys.add(key)
    restoreSelection(view)
    render()
    $("canvas").scrollTo(view.left, view.top)
  } catch (error) {
    if (signal.aborted) return
    if (error.status === 409 && cursor != null) return resetPage()
    if (error.status === 413 && view.limit > 1) {
      views[viewKey()] = {...fresh(), target: view.target, limit: Math.floor(view.limit / 2)}
      return loadPage()
    }
    message("notice", `${error.message} `)
    $("notice").append(button("Retry query", resetPage))
    if (!view.page) $("canvas").replaceChildren(empty("Could not load tasks"))
  } finally {
    if (request === controller) {
      request = null
      $("canvas").setAttribute("aria-busy", "false")
    }
  }
}

function resetPage() {
  const {target, zoom} = current()
  views[viewKey()] = {...fresh(), target, zoom}
  loadPage()
}

function savePosition() {
  current().left = $("canvas").scrollLeft
  current().top = $("canvas").scrollTop
}

function showMode(next) {
  if (next !== mode) {
    current().selection = selected?.id
    current().attempt = attempt
    savePosition()
    request?.abort()
    request = null
    $("canvas").setAttribute("aria-busy", "false")
    mode = next
    if (mode !== "graph" && timelineMode !== mode) {
      timelineMode = mode
      const view = current()
      const top = view.top
      view.top = view.otherTop ?? 0
      view.otherTop = top
    }
  }
  for (const id of ["waterfall", "workers", "graph"]) $(id).setAttribute("aria-pressed", id === mode)
  $("graphTools").hidden = mode !== "graph"
  $("canvas").classList.toggle("graph", mode === "graph")
  $("canvas").setAttribute("aria-label", mode === "graph" ? "Task graph. Drag background to pan. Use arrow keys between nodes." :
    mode === "workers" ? "Virtual worker waterfall" : "Task waterfall")
  if (mode === "graph" && !Object.keys(scope).length) scopeFromInputs()
  const view = current()
  if (!view.page || (!view.index && !view.page.next && view.page.sequence < detail.sequence)) return loadPage()
  message("notice", "")
  restoreSelection(view)
  render()
  $("canvas").scrollTo(view.left, view.top)
}

function select(node, number) {
  const changed = selected?.id !== node.id
  const opening = $("inspector").hidden
  minimized = false
  if (!changed && number == null) number = attempt
  if (changed || activeSpan()?.attempt !== number) closeLogs()
  selected = node
  attempt = number
  current().selection = node.id
  current().attempt = number
  if (comparing && comparing.task !== node.id) compareWith(comparing.run)
  render()
  if (changed) $("taskBody").scrollTop = 0
  if (mode === "graph") revealSelection()
  if (mobile() && opening) $("taskHeader").querySelector("button").focus({preventScroll: true})
}

function revealSelection() {
  $("canvas").querySelector('[aria-pressed="true"]')?.scrollIntoView({block: "nearest", inline: "nearest"})
}

function closeInspector() {
  const active = $("canvas").querySelector('[aria-pressed="true"]')?.dataset.focus
  closeLogs()
  closeCompare()
  selected = attempt = undefined
  for (const view of Object.values(views)) view.selection = view.attempt = undefined
  render()
  const target = [...$("canvas").querySelectorAll("[data-focus]")].find(item => item.dataset.focus === active)
  if (target) target.focus()
  else $("canvas").focus()
}

function applyFilters(next) {
  filters = next
  for (const filter of filters) if (filter.field.startsWith("labels.")) labelKeys.add(filter.field.slice(7))
  $("terms").value = activeTerms()
  $("clear").hidden = !filters.length
  views.graph = fresh()
  views.waterfall = fresh()
  showFilters()
  loadPage()
}

function showFilters() {
  const chips = $("filters")
  chips.replaceChildren()
  for (const [i, item] of filters.entries()) {
    const chip = button(`${term(item)} ×`, () => applyFilters(filters.filter((_, index) => index !== i)), "tag")
    chip.title = `Remove ${term(item)}`
    chips.append(chip)
  }
  if (current().target) chips.append(button(`Located ${current().target} ×`, () => {
    delete current().target
    resetPage()
  }, "tag"))
}

function resetScope() {
  scope = {}
  branches = {expanded: [], collapsed: []}
  $("anchors").reset()
  $("direction").disabled = false
}

function scopeFromInputs() {
  const direction = $("direction").value
  const from = $("from").value.trim()
  const to = $("to").value.trim()
  scope = {depth: $("depth").valueAsNumber}
  if (from) scope.from = from
  if (to) scope.to = to
  if (!from && !to && direction !== "all" && selected) Object.assign(scope, {selected: selected.id, direction})
  $("direction").disabled = Boolean(from || to)
}

function queryGraph() {
  if (!$("anchors").reportValidity()) return
  $("paths").open = false
  scopeFromInputs()
  branches = {expanded: [], collapsed: []}
  views.graph = fresh()
  showMode("graph")
}

function focusGraph(direction, id = selected.id) {
  minimized = mobile()
  resetScope()
  $("direction").value = direction
  if (direction !== "both") $("depth").value = 1
  scope = {selected: id, direction, depth: $("depth").valueAsNumber}
  views.graph = fresh()
  return showMode("graph")
}

function changeDepth(step) {
  $("depth").stepUp(step)
  if (!$("anchors").reportValidity()) return
  if ($("paths").open) return
  scope.depth = $("depth").valueAsNumber
  resetPage()
}

function toggleBranch(taskId, direction, action) {
  const matches = pair => pair.taskId === taskId && pair.direction === direction
  const active = branches[action].some(matches)
  for (const key of Object.keys(branches)) branches[key] = branches[key].filter(pair => !matches(pair))
  if (!active) branches[action].push({taskId, direction})
  resetPage()
}

function interval(element, start, end, extent) {
  element.style.left = `min(${100 * start / extent}%, 100% - 3px)`
  element.style.width = `${100 * Math.max(0, end - start) / extent}%`
  return element
}

const measured = event => event.kind === "sample" || event.kind === "resource"

export function utilization(nodes, eventsFor) {
  const changes = new Map()
  const change = time => {
    if (!changes.has(time)) changes.set(time, {add: [], remove: []})
    return changes.get(time)
  }
  let total = 0, sampled = 0
  for (const node of nodes) {
    const attempts = new Map()
    for (const span of node.attempts) {
      if (replay(span)) continue
      attempts.set(span.attempt, {span})
      total++
    }
    for (const event of eventsFor(node)) {
      if (event.kind !== "resource") continue
      const group = attempts.get(event.attempt)
      if (!group) continue
      const {span, previous} = group
      const end = event.elapsedMs
      if (end < span.startMs || (span.endMs != null && end > span.endMs) || end < previous?.elapsedMs) continue
      const {cpuMs, memoryKiB} = event.data
      if (![cpuMs, memoryKiB].every(value => Number.isFinite(value) && value >= 0)) {
        group.previous = null
        continue
      }
      group.previous = event
      if (!previous || end === previous.elapsedMs || cpuMs < previous.data.cpuMs) continue
      const start = previous.elapsedMs
      const cores = (cpuMs - previous.data.cpuMs) / (end - start)
      const from = previous.data.memoryKiB / 1024
      const slope = (memoryKiB / 1024 - from) / (end - start)
      change(start).add.push({group, cores, start, from, slope})
      change(end).remove.push(group)
      if (!group.sampled) sampled++
      group.sampled = true
    }
  }
  const active = new Map()
  const segments = []
  let start, joined = false
  for (const end of [...changes.keys()].sort((a, b) => a - b)) {
    if (active.size) {
      let cores = 0, fromMiB = 0, toMiB = 0
      for (const point of active.values()) {
        cores += point.cores
        fromMiB += point.from + (start - point.start) * point.slope
        toMiB += point.from + (end - point.start) * point.slope
      }
      segments.push({start, end, cores, fromMiB, toMiB, joined})
    }
    const {add, remove} = changes.get(end)
    joined = add.some(point => active.has(point.group))
    for (const group of remove) active.delete(group)
    joined ||= active.size > 0
    for (const point of add) active.set(point.group, point)
    start = end
  }
  return {segments, sampled, total}
}

function traceTrack(field, {segments, sampled, total}, extent) {
  const cpu = field === "cpu"
  const name = cpu ? "CPU utilization" : "Current memory"
  const unit = cpu ? "cores" : "MiB"
  const peak = segments.reduce((max, point) => cpu ? Math.max(max, point.cores) : Math.max(max, point.fromMiB, point.toMiB), 0)
  const value = `${peak >= 1000 ? Math.round(peak) : +peak.toPrecision(3)} ${unit}`
  const scale = el("code", "push scale", value)
  if (mobile()) scale.prepend("Max ")
  else scale.append(el("span", "", "0"))
  const fixed = el("div", "fixed", name, scale)
  const description = `${name} · ${sampled} of ${count(total, "attempt")} sampled · maximum ${value}`
  fixed.title = description
  const chart = svg("svg", {viewBox: "0 0 1000 100", preserveAspectRatio: "none", role: "img", "aria-label": description})
  const x = time => +(1000 * time / extent).toFixed(3)
  const y = amount => +(95 - 84 * amount / (peak || 1)).toFixed(3)
  let line = "", fill = "", left
  for (const point of segments) {
    const start = x(point.start)
    const from = y(cpu ? point.cores : point.fromMiB)
    const to = y(cpu ? point.cores : point.toMiB)
    if (!point.joined) {
      if (line) fill += `V95H${left}Z`
      left = start
    }
    const part = `${point.joined ? "L" : "M"}${start} ${from}L${x(point.end)} ${to}`
    line += part
    fill += part
  }
  chart.append(svg("path", {class: "area", d: `${fill}V95H${left}Z`}),
    svg("path", {class: "curve", d: line, "vector-effect": "non-scaling-stroke"}))
  return el("div", "lane metric", fixed, el("div", `plot trace ${field}`, chart))
}

export function ticks(total, width) {
  if (!total) return [0]
  const goal = total / Math.max(2, Math.floor(width / 65))
  const magnitude = Math.pow(10, Math.floor(Math.log10(goal)))
  const step = Math.max(1, [1, 2, 3, 5, 10].find(n => n * magnitude >= goal) * magnitude)
  return Array.from({length: Math.floor(total / step) + 1}, (_, i) => i * step)
}

export function workerRows(nodes) {
  const rows = new Map()
  for (const node of nodes) {
    for (const [index, span] of node.attempts.entries()) {
      if (!Number.isInteger(span.worker) || span.worker < 1) continue
      if (!rows.has(span.worker)) rows.set(span.worker, {worker: span.worker, entries: []})
      rows.get(span.worker).entries.push({node, span, index})
    }
  }
  for (const {entries} of rows.values()) entries.sort((a, b) => a.span.startMs - b.span.startMs)
  return [...rows.values()].sort((a, b) => a.worker - b.worker)
}

function workerTip(bar, label) {
  const tip = $("workerTip")
  bar.removeAttribute("title")
  bar.onmouseenter = bar.onfocus = () => {
    tip.textContent = label
    tip.hidden = false
    const rect = bar.getBoundingClientRect()
    const left = rect.left + (rect.width - tip.offsetWidth) / 2
    tip.style.left = `${Math.max(8, Math.min(left, innerWidth - tip.offsetWidth - 8))}px`
    tip.style.top = `${Math.max(8, rect.top - tip.offsetHeight - 3)}px`
  }
  bar.onmouseleave = bar.onblur = () => { tip.hidden = true }
}

function blockLabel(node, width, duplicates) {
  const text = duplicates.has(node.name) ? node.id : node.name
  if (text.length * 6 + 8 <= width || !node.kind) return text
  const parts = text.split(/[\s:/._-]+/)
  if (parts.length < 2) return text
  const type = node.kind.toLowerCase()
  if (parts[0].toLowerCase() === type) return text.slice(parts[0].length).replace(/^[\s:/._-]+/, "")
  if ([type, `${type}s`].includes(parts.at(-1).toLowerCase())) return text.slice(0, -parts.at(-1).length).replace(/[\s:/._-]+$/, "")
  return text
}

function waterfall(nodes) {
  const timeline = el("div", "timeline")
  const axis = el("div", "plot")
  const patterns = new Map()
  const names = new Set(), duplicates = new Set()
  const recordsByTask = new Map()
  const times = []
  const limit = current().page.sequence
  for (const node of nodes) {
    if (names.has(node.name)) duplicates.add(node.name)
    names.add(node.name)
    const records = taskEvents(node)
    recordsByTask.set(node, records)
    for (const span of node.attempts) times.push(span.endMs ?? span.startMs)
    for (const event of records) times.push(event.elapsedMs)
  }
  const total = times.reduce((max, time) => Math.max(max, time),
    limit >= detail.sequence ? runTime(detail.run) ?? events.time : 0)
  const extent = total || 1
  const width = $("canvas").clientWidth - (mobile() ? 0 : 204)
  const marks = ticks(total, width)
  timeline.style.setProperty("--step", `${100 * (marks[1] ?? extent) / extent}%`)
  for (const time of marks) {
    const tick = el("span", "tick", time ? duration(time) : "0")
    tick.style.left = `${time / extent * 100}%`
    if (time / extent > .93) tick.classList.add("last")
    axis.append(tick)
  }
  const workers = mode === "workers"
  const rows = workers ? workerRows(nodes) : [...nodes]
    .sort((a, b) => (a.attempts[0]?.startMs ?? Infinity) - (b.attempts[0]?.startMs ?? Infinity))
    .map(node => ({task: node, entries: node.attempts.map((span, index) => ({node, span, index}))}))
  const heading = `${workers ? "Workers" : "Tasks"} (${rows.length})`
  timeline.append(el("div", "lane axis", el("div", "fixed", heading, el("span", "push", workers ? "Busy" : "Duration")), axis))
  if (!rows.length) timeline.append(empty("No worker assignments", button("Show tasks", () => showMode("waterfall"))))
  for (const {worker, task, entries} of rows) {
    const active = workers ? activeSpan()?.worker === worker : selected?.id === task.id
    let fixed
    if (workers) {
      const busy = entries.some(({span}) => span.endMs == null) ? "Open" :
        duration(entries.reduce((total, {span}) => total + elapsed(span), 0))
      fixed = el("div", "fixed", `Worker ${worker}`, el("code", "push", busy))
      fixed.title = `Virtual worker ${worker} · ${count(entries.length, "span")} on this page · ${busy}`
    } else {
      const {wall} = metrics(task.attempts)
      const wallText = wall == null ? task.state ?? "Idle" : duration(wall)
      fixed = choice(button(status(task.state), () => select(task), "fixed"), active, `${task.name} ${wallText} · ${task.id} · ${title(task.state)}`)
      fixed.append(el("span", "name", task.name), " ", el("code", "push", wallText))
    }
    const plot = el("div", "plot")
    if (!entries.length) plot.append(el("span", "flag", task.state ? title(task.state) : "No execution"))
    for (const {node, span, index} of entries) {
      const records = recordsByTask.get(node)
      const retry = index > 0 && !replay(span)
      const text = replay(span) ? "Cache replay" : retry ? `Retry ${index}` : `Attempt ${span.attempt}`
      const start = span.startMs
      const last = records.findLast(event => measured(event) && event.attempt === span.attempt)
      const end = span.endMs ?? last?.elapsedMs ?? start
      const queue = records.find(event => event.kind === "queued" && (event.attempt ?? 1) === span.attempt)
      const prev = node.attempts[index - 1]
      if (!workers && queue && queue.elapsedMs < start) {
        const wait = interval(el("span", "queue"), queue.elapsedMs, start, extent)
        wait.title = `Queued for ${duration(start - queue.elapsedMs)}`
        plot.append(wait)
        patterns.set("queueKey", "Queued")
      } else if (!workers && prev?.endMs < start) plot.append(interval(el("span", "retryGap"), prev.endMs, start, extent))
      const style = failed(span.state) ? "failed" : replay(span) ? "replay" : span.state === "running" ? "running" : ""
      if (style) patterns.set(style, style === "replay" ? text : title(span.state))
      if (retry) patterns.set("retry", "Retry")
      const prefix = workers ? `${node.name} · Worker ${worker} · ${node.kind || node.name} · ` : ""
      const label = `${prefix}${node.id} · ${text} · ${title(span.state)} · ${duration(elapsed(span))} · ${duration(start)} to ${span.endMs == null ? "open" : duration(end)}`
      const bar = button("", () => select(node, span.attempt), `span ${style} ${retry ? "retry" : ""}`)
      const mark = el("span", "mark")
      if (retry) mark.append(icon("restart"))
      if (style === "failed") mark.append(icon("cross"))
      const pixels = width * (end - start) / extent
      if (workers && pixels >= 34) mark.append(el("span", "blockName", blockLabel(node, pixels, duplicates)))
      else if (!workers && (style === "failed" || retry) && span.endMs != null && pixels >= 80) mark.append(el("span", "", duration(elapsed(span))))
      bar.append(mark)
      choice(bar, selected?.id === node.id && activeSpan()?.attempt === span.attempt, label)
      if (workers) workerTip(bar, label)
      plot.append(interval(accent(bar, node), start, end, extent))
    }
    timeline.append(el("div", `lane${workers ? " worker" : ""}${active ? " selected" : ""}`, fixed, plot))
  }
  const usage = utilization(nodes, node => recordsByTask.get(node))
  if (usage.segments.length) {
    timeline.append(traceTrack("cpu", usage, extent), traceTrack("memory", usage, extent))
    if (usage.sampled < usage.total) timeline.append(el("div", "resourceNote", `${usage.sampled} of ${count(usage.total, "attempt")} sampled`))
  } else if (usage.total && events.sequence >= limit) {
    const finished = nodes.flatMap(node => node.attempts).filter(span => !replay(span) && span.endMs != null)
    const note = el("div", "resourceNote", "No interval samples")
    if (finished.length) {
      const {cpu, peak} = metrics(finished)
      note.append(el("span", "row", "CPU time", el("code", "", duration(cpu))),
        el("span", "row", "Peak per attempt", el("code", "", memory(peak))))
    }
    timeline.append(note)
  }
  $("patterns").replaceChildren(...Array.from(patterns, ([cls, label]) => el("span", "row",
    cls === "retry" ? icon("restart") : el("i", `pattern ${cls}`), label)))
  return timeline
}

export function layout(nodes, available = 960, nodeHeight = 68) {
  const ranks = new Map()
  for (const node of nodes) {
    if (!ranks.has(node.rank)) ranks.set(node.rank, [])
    ranks.get(node.rank).push(node)
  }
  const rows = Math.max(...Array.from(ranks.values(), group => group.length))
  const positions = new Map()
  const columns = [...ranks.keys()].sort((a, b) => a - b)
  const vertical = available < 600
  const pad = vertical ? 8 : 22
  const gap = vertical ? 12 : 42
  const across = vertical ? rows : columns.length
  const w = Math.max(135, Math.min(180, Math.floor((available - 2 * pad - (across - 1) * gap) / across)))
  const h = nodeHeight
  const dx = w + gap
  const dy = h + (vertical ? 38 : 22)
  for (const [column, rank] of columns.entries()) {
    const group = ranks.get(rank)
    for (const [row, node] of group.entries()) {
      const lane = row + (rows - group.length) / 2
      positions.set(node.id, {x: pad + dx * (vertical ? lane : column), y: pad + dy * (vertical ? column : lane)})
    }
  }
  return {positions, vertical, w, h, width: (across - 1) * dx + w + pad * 2, height: ((vertical ? columns.length : rows) - 1) * dy + h + pad * 2}
}

function wires(edges, {positions, w, h, vertical}) {
  const layer = svg("svg", {class: "wires", "aria-hidden": true})
  const offscreen = []
  const point = (x, y) => vertical ? `${y} ${x}` : `${x} ${y}`
  for (const {from, to} of edges) {
    const left = positions.get(from)
    const right = positions.get(to)
    if (!left || !right) {
      offscreen.push(el("code", "", `${from} → ${to}`))
      continue
    }
    const active = selected?.id === from || selected?.id === to
    const x = vertical ? left.y + h : left.x + w
    const y = vertical ? left.x + w / 2 : left.y + h / 2
    const u = (vertical ? right.y : right.x) - 3
    const v = vertical ? right.x + w / 2 : right.y + h / 2
    const mid = (x + u) / 2
    const path = u - x < 50
      ? `M${point(x, y)} C${point(mid, y)} ${point(mid, v)} ${point(u, v)}`
      : `M${point(x, y)} Q${point(x+16, y)} ${point(x+16, y-12)} L${point(x+16, 4)} L${point(u-16, 4)} L${point(u-16, v-12)} Q${point(u-16, v)} ${point(u, v)}`
    const line = svg("path", {d: `${path} m${point(-4,-3)} l${point(4,3)} ${point(-4,3)}`, class: active ? "active" : ""})
    if (active) layer.append(line)
    else layer.prepend(line)
  }
  if (offscreen.length) $("connections").append(el("details", "", el("summary", "", `${count(offscreen.length, "connection")} across pages`), el("div", "wrap", ...offscreen)))
  return layer
}

function graph(nodes, edges) {
  const available = $("canvas").clientWidth
  const {w} = layout(nodes, available)
  const drawing = el("div", "drawing")
  for (const node of nodes) {
    const {wall, retries} = metrics(node.attempts)
    const cached = node.cache === "hit" && node.state === "succeeded"
    const outcome = cached ? "Cache replay" : title(node.state ?? "idle")
    const name = el("span", "nodeTitle", node.name)
    const tile = button(name, () => select(node), "node")
    const kind = `${node.package ?? missing} / ${node.kind ?? missing}`
    const timing = outcome + (wall == null ? "" : ` ${duration(wall)}`)
    const context = [node.id, kind]
    if (cached) context.push(title(node.state))
    if (retries) context.push(count(retries, "retry", "retries"))
    choice(tile, node.id === selected?.id, `${node.name} ${timing} · ${context.join(" · ")}`)
    tile.style.width = `${w}px`
    tile.append(" ", el("span", "entry", outcome, " ", el("code", "push", wall == null ? "" : duration(wall))))
    drawing.append(accent(tile, node))
  }
  $("canvas").replaceChildren(drawing)
  const tiles = [...drawing.children]
  const size = layout(nodes, available, Math.max(64, ...tiles.map(tile => tile.offsetHeight)))
  drawing.style.width = `${size.width}px`
  drawing.style.height = `${size.height}px`
  tiles.forEach((tile, index) => {
    const {x, y} = size.positions.get(nodes[index].id)
    Object.assign(tile.style, {left: `${x}px`, top: `${y}px`, height: `${size.h}px`})
  })
  drawing.prepend(wires(edges, size))
  const world = el("div", "world", drawing)
  const view = current()
  sizeGraph(world, view.zoom)
  return world
}

function sizeGraph(world, zoom) {
  const drawing = world.firstElementChild
  drawing.style.transform = `scale(${zoom})`
  world.style.width = `${parseFloat(drawing.style.width) * zoom}px`
  world.style.height = `${parseFloat(drawing.style.height) * zoom}px`
  $("fit").textContent = `${Math.round(zoom * 100)}%`
  $("fit").setAttribute("aria-label", `Fit graph. Current zoom ${Math.round(zoom * 100)} percent`)
}

function zoom(factor) {
  const canvas = $("canvas")
  const world = canvas.querySelector(".world")
  if (!world) return
  const drawing = world.firstElementChild
  const prev = current().zoom
  const next = factor ? Math.min(2, Math.max(.25, prev * factor)) :
    Math.max(mobile() ? .8 : .25, Math.min(1, canvas.clientWidth / drawing.offsetWidth, canvas.clientHeight / drawing.offsetHeight))
  const x = (canvas.scrollLeft + canvas.clientWidth / 2) / prev
  const y = (canvas.scrollTop + canvas.clientHeight / 2) / prev
  current().zoom = next
  sizeGraph(world, next)
  canvas.scrollTo(factor ? x * next - canvas.clientWidth / 2 : 0, factor ? y * next - canvas.clientHeight / 2 : 0)
}

function metadata(node) {
  const rows = el("dl")
  const add = (field, value) => {
    value = value?.normalize() ?? null
    const item = {field, value}
    const active = filters.some(filter => filter.field === field && filter.value === value)
    const chip = button(value ?? missing, () => {
      applyFilters(active ? filters.filter(filter => term(filter) !== term(item)) : [...filters, item])
    })
    rows.append(el("dt", "", fields[field] ?? field), el("dd", "", choice(chip, active, `${active ? "Remove" : "Add"} filter ${term(item)}`)))
  }
  for (const field of ["name", "package", "kind", "tag", "state", "cache"]) {
    if (field === "tag" && node.tags.length) for (const tag of tags(node)) add(field, tag)
    else add(field, node[field])
  }
  for (const key of labelKeys) add(`labels.${key}`, Object.hasOwn(node.labels, key) ? node.labels[key] : null)
  return rows
}

function branchTools(node) {
  const tools = el("div", "branch")
  const anchors = el("div", "row", button("Focus here", () => focusGraph("both")))
  for (const anchor of ["from", "to"]) anchors.append(button(`Set ${title(anchor)}`, () => {
    $(anchor).value = node.id
    queryGraph()
  }))
  for (const direction of ["upstream", "downstream"]) {
    const text = direction === "upstream" ? "prerequisite" : "dependent"
    const group = el("div", "row", button(count(node[direction], text), () => focusGraph(direction), "link grow"))
    if (mode !== "graph") {
      tools.append(group)
      continue
    }
    for (const key of ["expanded", "collapsed"]) {
      const text = key === "expanded" ? "Expand" : "Collapse"
      const active = branches[key].some(pair => pair.taskId === node.id && pair.direction === direction)
      const control = button(text, () => toggleBranch(node.id, direction, key), "")
      control.disabled = !node[direction]
      group.append(choice(control, active, `${text} ${direction} of ${node.id}`))
    }
    tools.append(group)
  }
  if (mode === "graph") tools.append(anchors)
  return tools
}

async function linkSelection() {
  minimized = mobile()
  if (mode !== "graph") {
    if (views.graph.page?.nodes.some(node => node.id === selected.id)) await showMode("graph")
    else await focusGraph("both")
  } else {
    if (!views.waterfall.page?.nodes.some(node => node.id === selected.id)) {
      views.waterfall = {...fresh(), target: selected.id}
    }
    await showMode(timelineMode)
  }
  revealSelection()
}

function inspect(node) {
  const header = $("taskHeader")
  const box = $("facts")
  const details = $("details")
  const open = [...details.querySelectorAll("details[open]")].map(item => item.className)
  header.replaceChildren()
  box.replaceChildren()
  details.replaceChildren()
  const section = (label, cls, ...children) => {
    const item = el("details", cls, el("summary", "", icon("right"), label), ...children)
    item.open = open.includes(cls)
    details.append(item)
  }
  const close = dismiss("Close inspector", closeInspector)
  if (!node) {
    header.append(el("h2", "", "Compare runs"), close)
    return
  }
  accent(header, node)
  const records = taskEvents(node)
  const span = activeSpan()
  header.append(taskIcon(node), el("h2", "", node.name), close)
  const actions = el("div", "row", el("code", "grow", node.id),
    button(mode === "graph" ? title(timelineMode) : "Graph", linkSelection))
  if (mobile()) actions.append(button("Compare", () => historyPicker(true)))
  if (span) actions.append(button("Logs", () => openLogs("stdout"), "framed"))
  const result = el("div", "row result", status(span?.state ?? node.state), title(span?.state ?? node.state ?? "not executed"))
  if (span && node.attempts.length > 1) {
    const dropdown = el("select")
    dropdown.setAttribute("aria-label", "Attempt")
    dropdown.dataset.focus = "Attempt"
    for (const item of node.attempts) {
      const label = replay(item) ? "Cache replay" : `Attempt ${item.attempt}${failed(item.state) ? ` · ${title(item.state)}` : ""}`
      dropdown.add(new Option(label, item.attempt))
    }
    dropdown.value = span.attempt
    dropdown.onchange = () => select(node, Number(dropdown.value))
    dropdown.classList.add("push")
    result.append(dropdown)
  } else if (span && replay(span)) result.append(el("span", "push muted", "Cache replay"))
  box.append(actions, result)
  if (mode === "graph") details.append(branchTools(node))
  else section("Dependencies", "related", branchTools(node))
  section("Metadata", "metadata", metadata(node))
  const stats = el("dl")
  const stat = (key, value) => stats.append(el("dt", "", key), el("dd", "", value))
  if (span) {
    const record = kind => records.find(event => event.kind === kind && event.attempt === span.attempt)
    const assigned = record("assigned")?.data
    const queued = record("queued")?.elapsedMs
    const cache = record("cache")?.data
    const previous = records.find(event => event.kind === "retry" && event.attempt === span.attempt - 1)
    const last = records.findLast(event => measured(event) && event.attempt === span.attempt)
    stat("Start", duration(span.startMs))
    if (span.worker != null) stat("Virtual worker", span.worker)
    if (span.endMs != null) stat("Duration", duration(elapsed(span)))
    else if (last) stat("Last sample", duration(last.elapsedMs))
    if (queued != null && queued <= span.startMs) stat("Queued", duration(span.startMs - queued))
    if (!replay(span)) {
      const measurement = span.endMs == null ? last?.data : span
      if (measurement) {
        stat("CPU time", duration(measurement.cpuMs))
        if (measurement.peakKiB != null) stat("Peak memory", memory(measurement.peakKiB))
        else if (measurement.memoryKiB != null) stat("Current memory", memory(measurement.memoryKiB))
      }
      if (span.exitCode != null) stat("Exit code", span.exitCode)
    }
    stat("Cache", title(span.cache))
    box.append(stats)
    if (previous) box.append(el("p", "retryNote", icon("restart"), `Retry: ${previous.data.reason ?? "failed attempt"}`))
    if (span.reason && !previous) box.append(el("p", failed(span.state) ? "bad" : "muted", span.reason))
    if (cache?.reason && cache.reason !== span.reason) box.append(el("p", "muted", `Cache ${span.cache}: ${cache.reason}`))
    const activity = el("div", "muted")
    if (previous && span.reason) activity.append(el("p", "", span.reason))
    if (assigned) activity.append(el("p", "", `Reserved ${assigned.cpu} CPU · ${assigned.memoryMiB} MiB`))
    if (cache?.weak) activity.append(el("p", "mono", `Weak: ${cache.weak}`))
    if (cache?.strong) activity.append(el("p", "mono", `Strong: ${cache.strong}`))
    for (const event of records.filter(item => item.attempt === span.attempt)) {
      const value = event.kind === "resource" ? ` · CPU ${duration(event.data.cpuMs)} · Memory ${memory(event.data.memoryKiB)}` :
        event.kind === "sample" ? ` · CPU ${duration(event.data.cpuMs)} · Peak ${memory(event.data.peakKiB)}` :
        event.data.reason ? ` · ${event.data.reason}` : ""
      activity.append(el("p", "", `${duration(event.elapsedMs)} · ${event.kind}${value}`))
    }
    if (activity.childElementCount) section("Activity", "activity", activity)
  }
}

function renderPage(view) {
  const {index, page, cursors} = view
  const bar = $("page")
  bar.replaceChildren()
  if (mode === "graph") {
    const focus = scope.from || scope.to ? `${scope.from ?? "Any"} → ${scope.to ?? "Any"}` : scope.selected ? `Focus: ${scope.selected}` : "All tasks"
    $("scope").textContent = `${focus} · ${count(page.edges.length, "edge")}`
    for (const [action, pairs] of Object.entries(branches)) for (const {taskId, direction} of pairs) {
      bar.append(button(`${taskId} ${direction} ${action} ×`, () => toggleBranch(taskId, direction, action), "tag"))
    }
  }
  if (page.sequence < detail.sequence) bar.append(button(`Event ${page.sequence} · Show latest`, resetPage))
  if (page.next != null || index) {
    const prev = button("Previous", () => loadPage(index - 1, cursors[index - 1]), "")
    prev.disabled = !index
    const next = button("Next", () => loadPage(index + 1, page.next), "")
    next.disabled = page.next == null
    bar.append(el("span", "push", `Page ${index + 1}`), prev, next)
  }
}

function renderColorOptions() {
  const color = $("color")
  const selectedKey = grouping[paletteKey()]
  if (selectedKey.startsWith("labels.")) labelKeys.add(selectedKey.slice(7))
  const labels = [...labelKeys].sort().map(key => `labels.${key}`)
  color.replaceChildren()
  for (const [key, label] of Object.entries(fields)) color.add(new Option(label, key))
  for (const key of labels) color.add(new Option(key, key))
  color.add(new Option("Off", "off"))
  color.value = selectedKey
  $("group").textContent = `by ${fields[selectedKey] ?? (selectedKey === "off" ? "None" : selectedKey)}`
  $("fields").replaceChildren(...["id", ...Object.keys(fields), ...labels].map(key => new Option(`${key}:`, `${key}:`)))
}

function render() {
  const view = current()
  if (!view.page) return
  const {nodes, edges, empty: reason} = view.page
  const canvas = $("canvas")
  const left = canvas.scrollLeft, top = canvas.scrollTop
  const focused = document.activeElement.dataset.focus
  setInspector(selected ? !minimized || !mobile() : Boolean(comparing) && !mobile())
  $("direction").disabled = !selected || Boolean($("from").value || $("to").value)
  $("workerTip").hidden = true
  renderColorOptions()
  $("visual").dataset.color = $("color").value
  renderPage(view)
  showFilters()
  $("tasks").replaceChildren(...nodes.map(node => new Option(node.name, node.id)))
  $("connections").replaceChildren()
  $("patterns").replaceChildren()
  $("key").replaceChildren()
  const seen = new Set()
  for (const node of nodes) {
    const {label, color} = colorKey(node, $("color").value, mode === "workers")
    if (seen.has(label + color)) continue
    seen.add(label + color)
    $("key").append(accent(el("span", "", el("i", "swatch"), label), node))
  }
  if (reason === "no_path") {
    canvas.replaceChildren(empty("No path within depth", "Check the direction of From and To.", button("Increase depth", () => changeDepth(1))))
  } else if (reason === "no_matches" || (!nodes.length && !edges.length)) {
    canvas.replaceChildren(empty("No matching tasks", filters.length ? button("Clear filters", () => applyFilters([])) : "Select another run or change the graph query."))
  } else if (!nodes.length) {
    canvas.replaceChildren(empty("Connections across pages", ...edges.map(edge => el("code", "", `${edge.from} → ${edge.to}`))))
  } else canvas.replaceChildren(mode === "graph" ? graph(nodes, edges) : waterfall(nodes))
  inspect(selected)
  renderComparison()
  canvas.scrollTo(left, top)
  if (focused) [...document.querySelectorAll("[data-focus]")].find(element => element.dataset.focus === focused)?.focus({preventScroll: true})
}

function closeCompare() {
  compareRequest?.abort()
  comparing = null
  $("comparison").hidden = true
  $("compare").textContent = "Compare"
  $("compare").prepend(icon("columns"))
}

async function compareWith(run) {
  compareRequest?.abort()
  compareRequest = new AbortController()
  const {signal} = compareRequest
  comparing = {run, task: selected?.id}
  $("compare").replaceChildren(icon("columns"), `vs #${run.id}`)
  renderComparison()
  if (!selected) return
  try {
    const page = await graphRequest({query: {
      runId: run.id, snapshotVersion: detail.snapshotVersion, sequence: "latest",
      filters: [{field: "id", value: selected.id}]
    }}, signal)
    comparing.other = page.nodes[0] ?? null
  } catch (error) {
    if (signal.aborted) return
    comparing.error = error.message
  }
  renderComparison()
}

function renderComparison() {
  if (!comparing) return
  const {run, other, task, error} = comparing
  const box = $("comparison")
  box.hidden = false
  box.replaceChildren(el("div", "row", el("strong", "", "Run comparison"), dismiss("End comparison", () => {
    closeCompare()
    render()
  })))
  if (!selected) return box.append(`Select a task to compare with run #${run.id}.`)
  if (error) return box.append(el("p", "bad", error))
  if (other === undefined) return box.append("Loading comparison…")
  if (!other) return box.append(`${task} not found in run #${run.id}.`)
  const table = el("table")
  table.append(el("tr", "", ...["Task", `#${detail.run.id}`, `#${run.id}`].map(key => el("th", "", key))))
  const values = [selected, other].map(node => {
    const {wall, cpu, peak, retries} = metrics(node.attempts)
    const measured = node.attempts.some(span => !replay(span)) && node.attempts.every(span => span.endMs != null)
    return [title(node.state), duration(wall), measured ? duration(cpu) : "N/A", measured ? memory(peak) : "N/A", retries, node.cache ?? missing]
  })
  for (const [i, label] of ["Outcome", "Duration", "CPU time", "Peak memory", "Retries", "Cache"].entries()) {
    table.append(el("tr", "", el("th", "", label), ...values.map(row => el("td", "", row[i]))))
  }
  box.append(table)
}

function closeLogs() {
  logRequest?.abort()
  $("output").hidden = true
  $("output").replaceChildren()
}

async function openLogs(stream, offset = 0) {
  logRequest?.abort()
  logRequest = new AbortController()
  const {signal} = logRequest
  const span = activeSpan()
  attempt = span.attempt
  const box = $("output")
  const tab = key => choice(button(key, () => openLogs(key), ""), stream === key, `View ${key}`)
  const header = el("div", "row", icon("terminal"), tab("stdout"), tab("stderr"), dismiss("Close logs", closeLogs))
  const text = el("pre", "", "Loading logs…")
  text.tabIndex = 0
  box.hidden = false
  box.replaceChildren(header, text)
  text.focus({preventScroll: true})
  text.scrollIntoView({block: "nearest"})
  const params = new URLSearchParams({task: selected.id, attempt: span.attempt, stream, offset, limit: 16384})
  try {
    const page = await api(`${runURL(detail.run.id)}/logs?${params}`, null, signal)
    signal.throwIfAborted()
    text.textContent = page.text || `No ${stream} recorded.`
    const actions = el("div", "wrap", el("small", "", `Byte ${offset}`))
    if (offset) actions.append(button("Start", () => openLogs(stream)))
    if (page.next != null) actions.append(button("Next page", () => openLogs(stream, page.next)))
    actions.append(button("Refresh", () => openLogs(stream, offset), "push link"))
    box.append(actions)
  } catch (error) {
    if (!signal.aborted) text.textContent = error.message
  }
}

let historyRuns = [], olderRuns
function updateHistory(runs, next) {
  if (runs) {
    historyRuns = runs
    olderRuns = next
  }
  const current = detail?.run
  const visible = [...historyRuns]
  if (current && !visible.some(run => run.id === current.id)) visible.unshift(current)
  const list = $("historyList")
  const options = visible.map(item => {
    const active = item.id === current?.id
    const run = active ? current : item
    const control = button(status(run.state), () => switchRun(run.id), "runChoice")
    const time = date(run).split(", ")[1]
    const elapsed = runTime(run)
    control.append(el("strong", "", `Run #${run.id}`), el("code", "push", elapsed == null ? title(run.state) : duration(elapsed)),
      el("span", "when", time ?? date(run)), el("code", "push", run.revision?.slice(0, 8) || ""))
    control.title = `Run #${run.id} · ${title(run.state)} · ${date(run)}`
    control.append(el("span", "srOnly", title(run.state)))
    if (active) control.setAttribute("aria-current", "true")
    return control
  })
  if (olderRuns != null) options.push(button("All runs", () => historyPicker()))
  const focused = document.activeElement
  list.replaceChildren(...options)
  options.find(option => option.title && option.title === focused.title)?.focus({preventScroll: true})
}

async function historyPicker(compare = false, before = null) {
  pickerRequest?.abort()
  pickerRequest = new AbortController()
  const {signal} = pickerRequest
  const picker = $("picker")
  const list = $("choices")
  $("pickerTitle").textContent = compare ? "Compare with run" : "Select run"
  if (!before) list.replaceChildren()
  if (!picker.open) picker.showModal()
  $("older").hidden = true
  message("historyMessage", "")
  const params = new URLSearchParams({limit: 25})
  if (before) params.set("before", before)
  try {
    const {runs, next} = await api(`/api/runs?${params}`, null, signal)
    signal.throwIfAborted()
    for (const run of runs) {
      const option = button(status(run.state), () => {
        picker.close()
        if (compare) {
          compareWith(run)
          if (!selected && !mobile()) render()
          if (selected) $("comparison").scrollIntoView({block: "nearest"})
        }
        else switchRun(run.id)
      }, "runChoice")
      option.disabled = run.id === detail?.run.id
      option.append(el("strong", "", `#${run.id}`), el("span", "muted", date(run)), el("code", "muted", run.revision?.slice(0, 8) || ""),
        el("span", "push", `${title(run.state)}${runTime(run) == null ? "" : ` · ${duration(runTime(run))}`}`))
      list.append(option)
    }
    if (!list.children.length) list.append(empty("No runs yet"))
    $("older").hidden = next == null
    $("older").onclick = () => historyPicker(compare, next)
  } catch (error) {
    if (!signal.aborted) message("historyMessage", error.message)
  }
}

function bindCanvas() {
  const canvas = $("canvas")
  canvas.onscroll = () => { $("workerTip").hidden = true }
  let drag
  canvas.onpointerdown = event => {
    if (mode !== "graph" || event.target.closest("button") || event.button || event.pointerType === "touch") return
    drag = {x: event.clientX + canvas.scrollLeft, y: event.clientY + canvas.scrollTop}
    canvas.setPointerCapture(event.pointerId)
    canvas.classList.add("dragging")
  }
  canvas.onpointermove = event => {
    if (drag) canvas.scrollTo(drag.x - event.clientX, drag.y - event.clientY)
  }
  canvas.onlostpointercapture = () => {
    drag = null
    canvas.classList.remove("dragging")
  }
  canvas.onkeydown = event => {
    if (!event.key.startsWith("Arrow")) return
    const selector = mode === "workers" ? ".span" : ".node, button.fixed"
    const buttons = [...canvas.querySelectorAll(selector)]
    if (!buttons.length) return
    const first = buttons.find(element => element.getAttribute("aria-pressed") === "true") ?? buttons[0]
    const current = event.target.closest(selector)
    if (!current && event.target !== canvas) return
    const horizontal = event.key === "ArrowLeft" || event.key === "ArrowRight"
    if (horizontal && mode === "waterfall") return
    event.preventDefault()
    if (!current) return first.focus()
    const sign = ["ArrowLeft", "ArrowUp"].includes(event.key) ? -1 : 1
    const position = current.getBoundingClientRect()
    let distance = Infinity, next
    for (const button of buttons) {
      const point = button.getBoundingClientRect()
      const dx = point.left - position.left, dy = point.top - position.top
      const forward = sign * (horizontal ? dx : dy)
      const score = forward + 2 * Math.abs(horizontal ? dy : dx)
      if (forward > 0 && score < distance) {
        distance = score
        next = button
      }
    }
    next?.focus()
  }
}

function start() {
  for (const image of document.querySelectorAll("svg:not([hidden])")) image.setAttribute("viewBox", "0 0 24 24")
  $("runs").onclick = () => historyPicker()
  $("picker").onclose = () => pickerRequest?.abort()
  $("compare").onclick = () => historyPicker(true)
  $("refresh").onclick = refresh
  $("waterfall").onclick = () => showMode("waterfall")
  $("workers").onclick = () => showMode("workers")
  $("graph").onclick = () => showMode("graph")
  $("color").onchange = () => {
    grouping[paletteKey()] = $("color").value
    render()
  }
  $("terms").oninput = () => { $("clear").hidden = !filters.length && !$("terms").value }
  $("clear").onclick = () => {
    $("clear").blur()
    applyFilters([])
  }
  $("search").onsubmit = event => {
    event.preventDefault()
    try {
      applyFilters(parseFilters($("terms").value))
      $("terms").blur()
    } catch (error) {
      message("notice", error.message)
    }
  }
  $("anchors").onsubmit = event => {
    event.preventDefault()
    queryGraph()
  }
  $("from").oninput = $("to").oninput = () => { $("direction").disabled = Boolean($("from").value || $("to").value) }
  $("more").onclick = () => changeDepth(1)
  $("less").onclick = () => changeDepth(-1)
  $("resetGraph").onclick = () => {
    resetScope()
    queryGraph()
  }
  $("smaller").onclick = () => zoom(1 / 1.2)
  $("larger").onclick = () => zoom(1.2)
  $("fit").onclick = () => zoom()
  document.addEventListener("click", event => {
    for (const menu of document.querySelectorAll(".menu[open]")) if (!menu.contains(event.target)) menu.open = false
  })
  document.addEventListener("keydown", event => {
    if (event.key === "Escape" && !$("picker").open) {
      const menu = document.querySelector(".menu[open]")
      if (menu) menu.open = false
      else if (event.target === $("terms")) $("terms").blur()
      else if (!$("output").hidden) closeLogs()
      else if (!$("inspector").hidden || selected) closeInspector()
    }
    if (event.key === "/" && !event.target.closest("input, select, dialog") && detail && !$("visual").inert) {
      event.preventDefault()
      $("terms").focus()
    }
  })
  let previousWidth
  new ResizeObserver(([entry]) => {
    const width = entry.contentRect.width
    if (width && width !== previousWidth && current().page) {
      previousWidth = width
      render()
      if (selected && mode === "graph") revealSelection()
    }
  }).observe($("canvas"))
  bindCanvas()
  renderColorOptions()
  switchRun()
}

if (typeof document !== "undefined") start()
